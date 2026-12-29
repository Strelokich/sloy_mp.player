use crate::engine::{self, Order, Repeat};
use crate::library::{self, Dirs, Playlist, Store, Track, filter, natural, repair};
use rodio::Source;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[test]
fn file_order() {
    let mut v = vec!["10.mp3", "2.mp3", "1.mp3", "диск 2/1.mp3", "диск 10/1.mp3", "диск 2/01.mp3"];
    v.sort_by(|a, b| natural(a, b));
    assert_eq!(v[..3], ["1.mp3", "2.mp3", "10.mp3"]);
    assert_eq!(v[5], "диск 10/1.mp3");
}

#[test]
fn tag_repair() {
    let bad: String = encoding_rs::WINDOWS_1251.encode("Кино - Группа крови").0.iter().map(|b| *b as char).collect();
    assert_eq!(repair(&bad), "Кино - Группа крови");
    assert_eq!(repair("Björk"), "Björk");
    assert_eq!(repair("Café Déjà"), "Café Déjà");
    assert_eq!(repair("Сплин"), "Сплин");
}

#[test]
fn search() {
    let t = |a: &str, b: &str| Track { title: a.into(), artist: b.into(), ..Track::default() };
    let v = [t("Ёлка", "Кино"), t("Duvet", "Boa"), t("Звезда", "Кино")];
    assert_eq!(filter(&v, "елка"), [0]);
    assert_eq!(filter(&v, "rbyj"), [0, 2]);
    assert_eq!(filter(&v, "кино зв"), [2]);
    assert_eq!(filter(&v, " ").len(), 3);
    assert!(filter(&v, "zzz").is_empty());
}

fn order(shuffle: bool, repeat: Repeat, n: usize, at: usize) -> Order {
    let mut o = Order { n: 0, order: vec![], at: 0, shuffle, repeat, seed: 12345 };
    o.set(n, at);
    o
}

#[test]
fn queue() {
    let mut o = order(false, Repeat::Off, 3, 1);
    assert_eq!(o.cur(), 1);
    assert!(o.next(true) && o.cur() == 2);
    assert!(!o.next(true)); // the end
    let mut o = order(false, Repeat::All, 2, 1);
    assert!(o.next(true) && o.cur() == 0);
    o.prev();
    assert_eq!(o.cur(), 1);
    let mut o = order(false, Repeat::One, 2, 0);
    assert!(o.next(true) && o.cur() == 0);
    assert!(o.next(false) && o.cur() == 1);
    assert!(!order(true, Repeat::All, 0, 0).next(true));
}

#[test]
fn shuffle_without_repeats() {
    let mut o = order(true, Repeat::All, 20, 7);
    assert_eq!(o.cur(), 7);
    for _ in 0..5 {
        let mut seen = vec![o.cur()];
        for _ in 1..20 {
            o.next(true);
            seen.push(o.cur());
        }
        let last = o.cur();
        seen.sort();
        assert_eq!(seen, (0..20).collect::<Vec<_>>());
        o.next(true);
        assert_ne!(o.cur(), last);
    }
}

/// SLOY_MUSIC=folder cargo test checks real files
#[test]
fn real_files() {
    let Some(d) = std::env::var_os("SLOY_MUSIC").map(PathBuf::from) else { return };
    let tmp = std::env::temp_dir().join("sloy-test");
    let _ = std::fs::remove_dir_all(&tmp);
    let dirs = Dirs::new(&tmp).unwrap();
    let mut s = Store::default();
    s.add(d.clone(), false);
    assert!(!s.add(d, false).1);
    let mut pl: Playlist = s.lists[0].clone();
    let mut sc = library::list(&pl).unwrap();
    library::read_tags(&pl, &mut sc.tracks, &Default::default());
    println!("cover: {:?}", library::find_cover(&dirs, &pl, &sc));
    pl.tracks = sc.tracks;
    pl.arrange();
    for t in &pl.tracks {
        let p = pl.path(t);
        let r = check(&p);
        println!("{} | {} | {} | {:.1} s | {r:?}", t.file, t.artist, t.title, t.dur);
    }
}

/// (seconds decoded, loudness, seconds left after a jump to 2/3)
fn check(p: &Path) -> Result<(f32, f32, Result<f32, String>), String> {
    let len = |s: &mut dyn Iterator<Item = f32>, rate: f32| {
        let (mut n, mut e) = (0usize, 0.0f32);
        for v in s {
            n += 1;
            e += v * v;
        }
        (n as f32 / rate, (e / n.max(1) as f32).sqrt())
    };
    let mut s = engine::open(p)?;
    let rate = s.sample_rate().get() as f32 * s.channels().get() as f32;
    let (dur, loud) = len(&mut s, rate);
    let mut s = engine::open(p)?;
    let seek = s.try_seek(Duration::from_secs_f32(dur * 2.0 / 3.0)).map(|_| len(&mut s, rate).0).map_err(|e| e.to_string());
    Ok((dur, loud, seek))
}
