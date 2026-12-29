//! Playlists: each chosen folder is a separate playlist. The music files are never changed.
use crate::engine::Repeat;
use crate::lang::tr;
use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::ItemKey;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Dirs {
    pub base: PathBuf,
    pub data: PathBuf,
    pub covers: PathBuf,
}

impl Dirs {
    pub fn new(base: &Path) -> std::io::Result<Self> {
        let d = Self { base: base.into(), data: base.join("Data"), covers: base.join("Data").join("Covers") };
        // Early versions used Russian folder names. Rename them so that playlists survive the update.
        let old = base.join("Данные");
        if old.is_dir() && !d.data.exists() {
            std::fs::rename(&old, &d.data)?;
        }
        let old = d.data.join("Обложки");
        if old.is_dir() && !d.covers.exists() {
            std::fs::rename(&old, &d.covers)?;
        }
        std::fs::create_dir_all(&d.covers)?;
        Ok(d)
    }
}

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Track {
    /// Path inside the playlist folder, separated by "/"
    pub file: String,
    pub size: u64,
    pub mtime: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub dur: f32,
    pub ready: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub enum Sort {
    #[default]
    File,
    Title,
    Artist,
    Newest,
}

impl Sort {
    pub fn all() -> [(Sort, &'static str); 4] {
        [(Sort::File, tr("as in folder", "как в папке")), (Sort::Title, tr("by title", "по названию")), (Sort::Artist, tr("by artist", "по исполнителю")), (Sort::Newest, tr("newest first", "сначала новые"))]
    }
}

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Playlist {
    pub id: u64,
    pub name: String,
    pub dir: PathBuf,
    /// Take only files from the folder itself, not from subfolders
    pub flat: bool,
    /// Cover chosen by the user
    pub cover: Option<String>,
    /// Cover found in the folder or in the tags
    pub auto_cover: Option<String>,
    pub sort: Sort,
    pub missing: bool,
    pub tracks: Vec<Track>,
}

impl Playlist {
    pub fn path(&self, t: &Track) -> PathBuf {
        t.file.split('/').fold(self.dir.clone(), |p, s| p.join(s))
    }
    pub fn art(&self) -> Option<&String> {
        self.cover.as_ref().or(self.auto_cover.as_ref())
    }
    pub fn length(&self) -> f32 {
        self.tracks.iter().map(|t| t.dur).sum()
    }
    pub fn arrange(&mut self) {
        match self.sort {
            Sort::File => self.tracks.sort_by(|a, b| natural(&a.file, &b.file)),
            Sort::Title => self.tracks.sort_by_cached_key(|t| (norm(&t.title), norm(&t.artist))),
            Sort::Artist => self.tracks.sort_by_cached_key(|t| (t.artist.is_empty(), norm(&t.artist), norm(&t.album), t.file.clone())),
            Sort::Newest => self.tracks.sort_by_cached_key(|t| (std::cmp::Reverse(t.mtime), t.file.clone())),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub lists: Vec<Playlist>,
    pub next_id: u64,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub noise: bool,
    pub shown: u64,
    pub last: Option<(u64, String, f32)>,
    pub win: Option<[f32; 2]>,
    pub maximized: bool,
}

impl Default for Store {
    fn default() -> Self {
        Self { lists: vec![], next_id: 1, volume: 0.8, shuffle: false, repeat: Repeat::All, noise: true, shown: 0, last: None, win: None, maximized: false }
    }
}

impl Store {
    pub fn load(d: &Dirs) -> Self {
        for n in ["sloy.json", "sloy.old.json"] {
            let p = d.data.join(n);
            if let Ok(s) = std::fs::read(&p) {
                match serde_json::from_slice(&s) {
                    Ok(v) => return v,
                    Err(_) => {
                        let _ = std::fs::copy(&p, p.with_extension("damaged"));
                    }
                }
            }
        }
        Self::default()
    }
    /// Write a temporary file first, then swap: after a failure the old file is still intact.
    pub fn save(&self, d: &Dirs) -> std::io::Result<()> {
        use std::io::Write;
        let (main, tmp) = (d.data.join("sloy.json"), d.data.join("sloy.tmp"));
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec(self)?)?;
        f.sync_all()?;
        drop(f);
        if main.exists() {
            let _ = std::fs::copy(&main, d.data.join("sloy.old.json"));
        }
        std::fs::rename(&tmp, &main)
    }
    pub fn find(&self, id: u64) -> Option<usize> {
        self.lists.iter().position(|l| l.id == id)
    }
    /// Adds a folder. If it is already there, returns its number and false.
    pub fn add(&mut self, dir: PathBuf, flat: bool) -> (u64, bool) {
        if let Some(l) = self.lists.iter().find(|l| l.dir == dir) {
            return (l.id, false);
        }
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().to_string());
        self.lists.push(Playlist { id, name, dir, flat, ..Playlist::default() });
        (id, true)
    }
}

pub fn is_music(p: &Path) -> bool {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(e.as_str(), "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "m4b" | "aac" | "aif" | "aiff" | "caf" | "mka" | "webm" | "mp2")
}

fn is_image(p: &Path) -> bool {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(e.as_str(), "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif")
}

fn walk(root: &Path, flat: bool) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut music, mut images, mut stack) = (vec![], vec![], vec![(root.to_path_buf(), 0)]);
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            // "._name" files are macOS metadata, not music
            if e.file_name().to_string_lossy().starts_with("._") {
                continue;
            }
            let p = e.path();
            if t.is_dir() {
                if !flat && depth < 10 {
                    stack.push((p, depth + 1));
                }
            } else if is_music(&p) {
                music.push(p);
            } else if is_image(&p) {
                images.push(p);
            }
        }
    }
    (music, images)
}

/// Subfolders that contain music, and whether the folder itself does.
pub fn subfolders(root: &Path) -> (Vec<PathBuf>, bool) {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|r| r.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).filter(|p| !walk(p, false).0.is_empty()).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| natural(&a.to_string_lossy(), &b.to_string_lossy()));
    (v, !walk(root, true).0.is_empty())
}

fn secs(t: std::io::Result<SystemTime>) -> u64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

pub struct Scan {
    pub tracks: Vec<Track>,
    images: Vec<PathBuf>,
}

/// Quick scan of the folder. None means it is unavailable.
pub fn list(pl: &Playlist) -> Option<Scan> {
    std::fs::read_dir(&pl.dir).ok()?;
    let (music, images) = walk(&pl.dir, pl.flat);
    let old: HashMap<&str, &Track> = pl.tracks.iter().map(|t| (t.file.as_str(), t)).collect();
    let tracks = music
        .into_iter()
        .filter_map(|p| {
            let m = p.metadata().ok()?;
            let file = p.strip_prefix(&pl.dir).ok()?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            let (size, mtime) = (m.len(), secs(m.modified()));
            if let Some(t) = old.get(file.as_str())
                && (t.size, t.mtime) == (size, mtime)
            {
                return Some((*t).clone());
            }
            let title = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            Some(Track { file, size, mtime, title, ..Track::default() })
        })
        .collect();
    Some(Scan { tracks, images })
}

/// Reads titles and durations of new files in several threads.
pub fn read_tags(pl: &Playlist, tracks: &mut [Track], done: &AtomicUsize) {
    let mut todo: Vec<&mut Track> = tracks.iter_mut().filter(|t| !t.ready).collect();
    if todo.is_empty() {
        return;
    }
    let n = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 6);
    let chunk = todo.len().div_ceil(n);
    std::thread::scope(|s| {
        for part in todo.chunks_mut(chunk) {
            s.spawn(move || {
                for t in part {
                    let p = pl.path(t);
                    guard(|| tags(&p, t));
                    t.ready = true;
                    done.fetch_add(1, Relaxed);
                }
            });
        }
    });
}

pub fn guard<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().flatten()
}

fn probe(p: &Path, pics: bool) -> Option<lofty::file::TaggedFile> {
    let mut o = ParseOptions::new();
    o.read_cover_art(pics);
    let pr = Probe::open(p).ok()?.options(o).guess_file_type().ok()?;
    pr.read().ok()
}

fn tags(p: &Path, t: &mut Track) -> Option<()> {
    let f = probe(p, false);
    if let Some(f) = &f {
        t.dur = f.properties().duration().as_secs_f32();
        let get = |k: ItemKey| f.tags().iter().find_map(|g| g.get_string(k).map(|s| repair(s.trim())).filter(|s| !s.is_empty()));
        if let Some(s) = get(ItemKey::TrackTitle) {
            t.title = s;
            t.artist = get(ItemKey::TrackArtist).or_else(|| get(ItemKey::AlbumArtist)).unwrap_or_default();
        } else {
            t.artist = get(ItemKey::TrackArtist).unwrap_or_default();
            // "Artist - Title.mp3"
            let name = t.title.replace('_', " ");
            if let Some((a, b)) = name.split_once(" - ")
                && !b.trim().is_empty()
            {
                let a = a.trim().trim_start_matches(|c: char| c.is_ascii_digit() || ". ".contains(c));
                if t.artist.is_empty() {
                    t.artist = a.into();
                }
                t.title = b.trim().into();
            } else {
                t.title = name;
            }
        }
        t.album = get(ItemKey::AlbumTitle).unwrap_or_default();
    }
    if t.dur == 0.0 {
        t.dur = crate::engine::open(p).ok().and_then(|s| rodio::Source::total_duration(&s)).map_or(0.0, |d| d.as_secs_f32());
    }
    Some(())
}

/// Old Russian mp3 files store windows-1251 tags disguised as latin-1: «Êèíî» → «Кино».
pub fn repair(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect();
    let high = s.chars().filter(|c| ('\u{80}'..='\u{ff}').contains(c)).count();
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    if high < 2 || s.chars().any(|c| c as u32 > 0xFF) || high * 10 < letters * 6 {
        return s;
    }
    let b: Vec<u8> = s.chars().map(|c| c as u32 as u8).collect();
    encoding_rs::WINDOWS_1251.decode_without_bom_handling(&b).0.into_owned()
}

/// Picture embedded in the file.
pub fn picture(p: &Path) -> Option<Vec<u8>> {
    let f = probe(p, true)?;
    let all: Vec<_> = f.tags().iter().flat_map(|t| t.pictures()).collect();
    all.iter().find(|p| p.pic_type() == PictureType::CoverFront).or(all.first()).map(|p| p.data().to_vec())
}

/// Crops to a centered square and saves to Data/Covers.
pub fn save_cover(d: &Dirs, raw: &[u8], name: &str) -> Option<String> {
    let img = guard(|| image::load_from_memory(raw).ok())?;
    let s = img.width().min(img.height());
    let sq = img.crop_imm((img.width() - s) / 2, (img.height() - s) / 2, s, s);
    let sq = if s > 700 { sq.resize_exact(700, 700, image::imageops::FilterType::Triangle) } else { sq };
    // a new name every time, so the picture refreshes on screen at once
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let file = format!("{name}-{stamp}.jpg");
    let f = std::fs::File::create(d.covers.join(&file)).ok()?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), 90).encode_image(&sq.to_rgb8()).ok()?;
    Some(file)
}

/// Finds a cover: cover.jpg in the folder, otherwise a picture from the songs.
pub fn find_cover(d: &Dirs, pl: &Playlist, s: &Scan) -> Option<String> {
    let name = format!("auto{}", pl.id);
    let score = |p: &PathBuf| {
        let n = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let known = ["cover", "folder", "front", "обложка", "album", "artwork"].iter().position(|k| n.contains(k));
        (p.parent() != Some(pl.dir.as_path()), known.unwrap_or(9), n)
    };
    let mut im: Vec<&PathBuf> = s.images.iter().filter(|p| score(p).1 < 9 || p.parent() == Some(pl.dir.as_path())).collect();
    im.sort_by_cached_key(|p| score(p));
    im.iter()
        .take(4)
        .find_map(|p| save_cover(d, &std::fs::read(p).ok()?, &name))
        .or_else(|| s.tracks.iter().take(15).find_map(|t| save_cover(d, &guard(|| picture(&pl.path(t)))?, &name)))
}

// ───────────── search and order ─────────────

pub fn norm(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ё' => o.push('е'),
            c if c.is_alphanumeric() => o.push(c),
            _ if !o.is_empty() && !o.ends_with(' ') => o.push(' '),
            _ => {}
        }
    }
    o.truncate(o.trim_end().len());
    o
}

/// A query typed in the wrong keyboard layout.
fn swap(s: &str) -> String {
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбюё";
    let f = |c: char, a: &str, b: &str| a.chars().position(|x| x == c).and_then(|i| b.chars().nth(i));
    s.chars().flat_map(char::to_lowercase).map(|c| f(c, EN, RU).or_else(|| f(c, RU, EN)).unwrap_or(c)).collect()
}

pub fn filter(tracks: &[Track], q: &str) -> Vec<usize> {
    if q.trim().is_empty() {
        return (0..tracks.len()).collect();
    }
    let run = |q: String| -> Vec<usize> {
        let w: Vec<&str> = q.split(' ').filter(|w| !w.is_empty()).collect();
        if w.is_empty() {
            return vec![];
        }
        (0..tracks.len())
            .filter(|i| {
                let t = &tracks[*i];
                let h = norm(&format!("{} {} {}", t.title, t.artist, t.album));
                w.iter().all(|x| h.contains(x))
            })
            .collect()
    };
    let r = run(norm(q));
    if r.is_empty() { run(norm(&swap(q))) } else { r }
}

/// "2.mp3" goes before "10.mp3".
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut x, mut y) = (a.as_str(), b.as_str());
    loop {
        let (Some(c), Some(d)) = (x.chars().next(), y.chars().next()) else {
            return x.len().cmp(&y.len());
        };
        if c.is_ascii_digit() && d.is_ascii_digit() {
            let cut = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let (i, j) = (cut(x), cut(y));
            let (m, n) = (x[..i].trim_start_matches('0'), y[..j].trim_start_matches('0'));
            match m.len().cmp(&n.len()).then_with(|| m.cmp(n)) {
                Equal => (x, y) = (&x[i..], &y[j..]),
                o => return o,
            }
        } else {
            // the folder separator goes before any other character
            let k = |c: char| if c == '/' { '\0' } else { c };
            match k(c).cmp(&k(d)) {
                Equal => (x, y) = (&x[c.len_utf8()..], &y[d.len_utf8()..]),
                o => return o,
            }
        }
    }
}
