//! The player window.
use crate::engine::{Cmd, Engine, Repeat, State};
use crate::lang::{self, russian, tr};
use crate::library::{self, Dirs, Playlist, Sort, Store, Track, filter};
use crate::sys;
use crate::theme::{self, BG, CRT, INK, Icon, LINE, MUTED, PANEL, RAISED, RED, Rng, blank_cover, bold, button, fit, ghost, icon, light, mono, mono_b, scanlines};
use crate::wires::Wires;
use eframe::egui::{self, Align, Align2, Color32, Frame, Key, Layout, Margin, Modifiers, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

enum Msg {
    Missing(u64),
    Same(u64),
    Listed(u64, Vec<Track>),
    Tagged(u64, Vec<Track>, Option<String>),
    ScanDone,
    Folders(Vec<(PathBuf, bool)>, Option<String>),
    Cover(u64, Option<String>),
    CoverBad,
    Texture(String, Option<egui::ColorImage>),
}

enum Dialog {
    None,
    Rename(u64, String, bool),
    Remove(u64),
}

pub struct App {
    dirs: Dirs,
    store: Store,
    engine: Engine,
    wires: Wires,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    tex: HashMap<String, Option<TextureHandle>>,
    tex_tx: Sender<String>,
    query: String,
    focus_search: bool,
    wide: bool,
    dialog: Dialog,
    toast: Option<(String, Instant)>,
    scanning: bool,
    again: bool,
    scanned: Instant,
    todo: Arc<AtomicUsize>,
    done: Arc<AtomicUsize>,
    picking: bool,
    focused: bool,
    /// What is playing: (change number, playlist, track)
    cur: Option<(usize, usize)>,
    cur_key: (u32, u64),
    serial: u32,
    glitch: f32,
    drag: Option<f32>,
    dirty: bool,
    saved: Instant,
    reveal: bool,
    title: String,
}

const SIDE: f32 = 300.0;
const BAR: f32 = 96.0;

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, dirs: Dirs, store: Store) -> Self {
        let ctx = cc.egui_ctx.clone();
        theme::setup(&ctx);
        let (tx, rx) = channel();
        let (tex_tx, tex_rx) = channel::<String>();
        let (t, d, c) = (tx.clone(), dirs.clone(), ctx.clone());
        std::thread::spawn(move || {
            for n in tex_rx {
                let img = library::guard(|| image::open(d.covers.join(&n)).ok()).map(|i| {
                    let i = i.to_rgb8();
                    egui::ColorImage::from_rgb([i.width() as usize, i.height() as usize], &i)
                });
                if t.send(Msg::Texture(n, img)).is_err() {
                    return;
                }
                c.request_repaint();
            }
        });
        let c = ctx.clone();
        let engine = Engine::start(store.volume, store.shuffle, store.repeat, move || c.request_repaint());
        sys::media_keys(engine.clone());
        if let Some((list, file, pos)) = &store.last
            && let Some(l) = store.lists.iter().find(|l| l.id == *list)
            && let Some(at) = l.tracks.iter().position(|t| t.file == *file)
        {
            engine.send(Cmd::Load { list: *list, queue: l.tracks.iter().map(|t| l.path(t)).collect(), at, pos: *pos, play: false });
        }
        let mut a = Self {
            dirs,
            store,
            engine,
            wires: Wires::new(),
            tx,
            rx,
            tex: HashMap::new(),
            tex_tx,
            query: String::new(),
            focus_search: false,
            wide: false,
            dialog: Dialog::None,
            toast: None,
            scanning: false,
            again: false,
            scanned: Instant::now(),
            todo: Arc::default(),
            done: Arc::default(),
            picking: false,
            focused: true,
            cur: None,
            cur_key: (u32::MAX, 0),
            serial: 0,
            glitch: 1.0,
            drag: None,
            dirty: false,
            saved: Instant::now(),
            reveal: false,
            title: String::new(),
        };
        a.scan(&ctx);
        a
    }

    fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    fn work(&self, ctx: &egui::Context, f: impl FnOnce(Sender<Msg>, Dirs) + Send + 'static) {
        let (tx, d, c) = (self.tx.clone(), self.dirs.clone(), ctx.clone());
        std::thread::spawn(move || {
            f(tx, d);
            c.request_repaint();
        });
    }

    /// Compares playlists with the folders on disk.
    fn scan(&mut self, ctx: &egui::Context) {
        if self.scanning {
            self.again = true;
            return;
        }
        self.scanning = true;
        self.scanned = Instant::now();
        let lists = self.store.lists.clone();
        let (todo, done, c) = (self.todo.clone(), self.done.clone(), ctx.clone());
        todo.store(0, Relaxed);
        done.store(0, Relaxed);
        self.work(ctx, move |tx, d| {
            for pl in lists {
                let Some(mut s) = library::list(&pl) else {
                    let _ = tx.send(Msg::Missing(pl.id));
                    continue;
                };
                let key = |v: &[Track]| {
                    let mut k: Vec<_> = v.iter().map(|t| (t.file.clone(), t.size, t.mtime)).collect();
                    k.sort();
                    k
                };
                let art = pl.auto_cover.as_ref().is_some_and(|f| d.covers.join(f).exists());
                let same = s.tracks.iter().all(|t| t.ready) && key(&s.tracks) == key(&pl.tracks);
                if same && (art || pl.cover.is_some() || s.tracks.is_empty()) {
                    let _ = tx.send(Msg::Same(pl.id));
                    continue;
                }
                if !same {
                    let _ = tx.send(Msg::Listed(pl.id, s.tracks.clone()));
                    c.request_repaint();
                    todo.fetch_add(s.tracks.iter().filter(|t| !t.ready).count(), Relaxed);
                    library::read_tags(&pl, &mut s.tracks, &done);
                }
                let cover = if art { pl.auto_cover.clone() } else { library::find_cover(&d, &pl, &s) };
                let _ = tx.send(Msg::Tagged(pl.id, s.tracks, cover));
                c.request_repaint();
            }
            let _ = tx.send(Msg::ScanDone);
        });
    }

    fn pick(&mut self, ctx: &egui::Context, split: bool) {
        if std::mem::replace(&mut self.picking, true) {
            return;
        }
        self.work(ctx, move |tx, _| {
            let (mut out, mut err) = (vec![], None);
            if split {
                if let Some(root) = sys::pick_folder(tr("Folder that contains your music folders", "Папка, в которой лежат папки с музыкой")) {
                    let (subs, own) = library::subfolders(&root);
                    if subs.is_empty() && !own {
                        err = Some(tr("There is no music in this folder", "В этой папке нет музыки").into());
                    }
                    if own {
                        out.push((root, true));
                    }
                    out.extend(subs.into_iter().map(|p| (p, false)));
                }
            } else {
                out = sys::pick_folders(tr("Music folder", "Папка с музыкой")).into_iter().map(|p| (p, false)).collect();
            }
            let _ = tx.send(Msg::Folders(out, err));
        });
    }

    fn pick_cover(&mut self, ctx: &egui::Context, id: u64) {
        if std::mem::replace(&mut self.picking, true) {
            return;
        }
        self.work(ctx, move |tx, d| {
            let m = match sys::pick_image() {
                None => Msg::Cover(id, None),
                Some(p) => std::fs::read(p).ok().and_then(|b| library::save_cover(&d, &b, &format!("own{id}"))).map_or(Msg::CoverBad, |f| Msg::Cover(id, Some(f))),
            };
            let _ = tx.send(m);
        });
    }

    fn drop_cover(&mut self, name: Option<String>) {
        if let Some(n) = name {
            let _ = std::fs::remove_file(self.dirs.covers.join(&n));
            self.tex.remove(&n);
        }
    }

    fn requeue(&self, i: usize) {
        let l = &self.store.lists[i];
        self.engine.send(Cmd::Queue { list: l.id, queue: l.tracks.iter().map(|t| l.path(t)).collect() });
    }

    fn play(&mut self, i: usize, at: usize) {
        let l = &self.store.lists[i];
        if l.tracks.is_empty() {
            return;
        }
        self.engine.send(Cmd::Load { list: l.id, queue: l.tracks.iter().map(|t| l.path(t)).collect(), at, pos: 0.0, play: true });
    }

    fn messages(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Missing(id) => {
                    if let Some(i) = self.store.find(id) {
                        self.store.lists[i].missing = true;
                    }
                }
                Msg::Same(id) => {
                    if let Some(i) = self.store.find(id) {
                        self.store.lists[i].missing = false;
                    }
                }
                Msg::Listed(id, t) => {
                    if let Some(i) = self.store.find(id) {
                        self.set_tracks(i, t);
                    }
                }
                Msg::Tagged(id, t, art) => {
                    if let Some(i) = self.store.find(id) {
                        self.store.lists[i].auto_cover = art;
                        self.set_tracks(i, t);
                    }
                }
                Msg::ScanDone => {
                    self.scanning = false;
                    if std::mem::take(&mut self.again) {
                        self.scan(ctx);
                    }
                }
                Msg::Folders(v, err) => {
                    self.picking = false;
                    if let Some(e) = err {
                        self.say(e);
                    }
                    self.add(ctx, v);
                }
                Msg::Cover(id, f) => {
                    self.picking = false;
                    if let (Some(i), Some(f)) = (self.store.find(id), f) {
                        let old = self.store.lists[i].cover.replace(f);
                        self.drop_cover(old);
                        self.glitch = 0.0;
                        self.dirty = true;
                    }
                }
                Msg::CoverBad => {
                    self.picking = false;
                    self.say(tr("This picture can't be opened. Try a JPG or PNG.", "Картинка не открывается. Попробуйте JPG или PNG."));
                }
                Msg::Texture(n, img) => {
                    let o = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
                    let t = img.map(|i| ctx.load_texture(&n, i, o));
                    self.tex.insert(n, t);
                }
            }
        }
    }

    fn set_tracks(&mut self, i: usize, t: Vec<Track>) {
        let l = &mut self.store.lists[i];
        l.missing = false;
        l.tracks = t;
        l.arrange();
        self.requeue(i);
        self.cur_key.0 = u32::MAX;
        self.dirty = true;
    }

    fn add(&mut self, ctx: &egui::Context, v: Vec<(PathBuf, bool)>) {
        let (mut new, mut last) = (0, None);
        for (p, flat) in v {
            let (id, fresh) = self.store.add(p, flat);
            new += usize::from(fresh);
            last = last.or(Some((id, fresh)));
        }
        let Some((id, _)) = last else { return };
        self.store.shown = id;
        self.query.clear();
        self.dirty = true;
        if new == 0 {
            self.say(tr("This folder is already added", "Эта папка уже добавлена"));
        } else {
            self.scan(ctx);
        }
    }

    fn texture(&mut self, name: Option<&String>) -> Option<egui::TextureId> {
        let n = name?;
        if let Some(t) = self.tex.get(n) {
            return t.as_ref().map(|t| t.id());
        }
        self.tex.insert(n.clone(), None);
        let _ = self.tex_tx.send(n.clone());
        None
    }

    fn paint_cover(&mut self, p: &egui::Painter, r: Rect, i: usize, big: bool) {
        let art = self.store.lists[i].art().cloned();
        let Some(id) = self.texture(art.as_ref()) else {
            let l = &self.store.lists[i];
            blank_cover(p, r, &l.name, i + 1);
            if big && self.store.noise {
                scanlines(p, r, 26);
            }
            return;
        };
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if big && self.store.noise && self.glitch < 0.45 {
            // glitch on track change: strips of the picture shift sideways
            p.image(id, r, full, Color32::WHITE);
            let mut g = Rng((self.glitch * 28.0) as u64 * 77 + 5);
            let n = 14;
            for s in 0..n {
                let (a, b) = (s as f32 / n as f32, (s + 1) as f32 / n as f32);
                let dx = if g.f() > 0.45 { (g.f() - 0.5) * r.width() * 0.28 * (1.0 - self.glitch / 0.45) } else { 0.0 };
                let q = Rect::from_min_max(pos2(r.left() + dx, r.top() + r.height() * a), pos2(r.right() + dx, r.top() + r.height() * b));
                let c = if dx.abs() > 8.0 { Color32::from_rgb(255, 190, 200) } else { Color32::WHITE };
                p.with_clip_rect(r).image(id, q, Rect::from_min_max(pos2(0.0, a), pos2(1.0, b)), c);
            }
        } else {
            p.image(id, r, full, Color32::WHITE);
        }
        if big && self.store.noise {
            scanlines(p, r, 26);
        }
    }

    // ───────────── playlists ─────────────

    fn side(&mut self, ui: &mut Ui, st: &State) {
        let ctx = ui.ctx().clone();
        let f = Frame::new().fill(PANEL).inner_margin(Margin { left: 14, right: 6, top: 14, bottom: 10 });
        egui::Panel::left("side").exact_size(SIDE).resizable(false).show_separator_line(false).frame(f).show(ui, |ui| {
            ui.horizontal(|ui| {
                let g = fit(ui, tr("sloy", "слой"), light(30.0), INK, 120.0, 1);
                let (r, _) = ui.allocate_exact_size(vec2(100.0, 38.0), Sense::hover());
                ghost(ui, r.left_top() + vec2(2.0, -3.0), &g, if self.store.noise { 1.4 } else { 0.0 });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    if button(ui, Icon::Noise, if self.store.noise { tr("Turn static off", "Помехи: выключить") } else { tr("Turn static on", "Помехи: включить") }, self.store.noise, 32.0).clicked() {
                        self.store.noise ^= true;
                        self.dirty = true;
                    }
                });
            });
            ui.add_space(6.0);
            let foot = 44.0;
            let h = ui.available_height() - foot;
            egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for i in 0..self.store.lists.len() {
                    if i < self.store.lists.len() {
                        self.side_row(ui, i, st);
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let w = ui.available_width() - 50.0;
                let b = ui.add_sized(vec2(w, 36.0), egui::Button::new(RichText::new(tr("Add folder", "Добавить папку")).font(bold(14.0))));
                if b.on_hover_text(tr("You can pick several at once or drop them into the window", "Можно выбрать сразу несколько или перетащить их в окно")).clicked() {
                    self.pick(&ctx, false);
                }
                let d = button(ui, Icon::Dots, tr("More", "Ещё способ"), false, 36.0);
                egui::Popup::menu(&d).show(|ui| {
                    if ui.button(tr("Add each subfolder as its own playlist…", "Каждую подпапку — отдельным плейлистом…")).clicked() {
                        self.pick(&ctx, true);
                    }
                    if ui.button(tr("Переключить на русский", "Switch to English")).clicked()
                        && let Err(e) = lang::switch(&self.dirs.base)
                    {
                        self.say(e.to_string());
                    }
                });
            });
        });
    }

    fn side_row(&mut self, ui: &mut Ui, i: usize, st: &State) {
        let l = &self.store.lists[i];
        let (id, name, missing) = (l.id, l.name.clone(), l.missing);
        let info = if missing { tr("folder unavailable", "папка недоступна").into() } else { tracks(l.tracks.len()) };
        let on = self.store.shown == id && !self.wide;
        let live = st.list == id && st.path.is_some();
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 10.0, 62.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if !ui.is_rect_visible(r) {
            return;
        }
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 2.0, if on { RAISED } else { Color32::from_rgb(26, 22, 34) });
        }
        if on {
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(2.0, r.height())), 0.0, RED);
        }
        let c = Rect::from_min_size(r.min + vec2(10.0, 7.0), Vec2::splat(48.0));
        let p = ui.painter().clone();
        self.paint_cover(&p, c, i, false);
        let x = c.right() + 12.0;
        let w = r.right() - x - 30.0;
        let g = fit(ui, &name, bold(14.0), INK, w, 1);
        p.galley(pos2(x, r.top() + 12.0), g, INK);
        let col = if missing { RED } else { MUTED };
        p.text(pos2(x, r.top() + 41.0), Align2::LEFT_CENTER, info, mono(11.5), col);
        let e = pos2(r.right() - 16.0, r.center().y);
        if resp.hovered() || egui::Popup::is_id_open(ui.ctx(), resp.id.with("d")) {
        } else if live {
            // a trembling wire means this playlist is playing
            let pts: Vec<Pos2> = (0..=16)
                .map(|k| {
                    let t = k as f32 / 16.0;
                    let a = self.wires.band[1] * 8.0 * (t * std::f32::consts::PI).sin();
                    pos2(e.x - 11.0 + 22.0 * t, e.y + a * (t * 12.0 + st.pos * 20.0).sin())
                })
                .collect();
            p.add(Shape::line(pts, Stroke::new(1.6, RED)));
        } else {
            p.text(e, Align2::CENTER_CENTER, format!("{:02}", i + 1), mono(11.5), MUTED);
        }
        let dr = Rect::from_center_size(e, Vec2::splat(28.0));
        let d = ui.interact(dr, resp.id.with("dots"), Sense::click());
        if resp.hovered() || d.hovered() {
            if d.hovered() {
                p.rect_filled(dr, 2.0, LINE);
            }
            icon(&p, e, Icon::Dots, INK, 0.9);
        }
        egui::Popup::menu(&d).show(|ui| self.list_menu(ui, id));
        egui::Popup::context_menu(&resp).show(|ui| self.list_menu(ui, id));
        if resp.double_clicked() {
            self.play(i, 0);
        }
        if resp.clicked() {
            if self.store.shown != id {
                self.query.clear();
                self.reveal = live;
            }
            self.store.shown = id;
            self.wide = false;
            self.dirty = true;
        }
    }

    fn list_menu(&mut self, ui: &mut Ui, id: u64) {
        let Some(i) = self.store.find(id) else { return };
        let ctx = ui.ctx().clone();
        ui.set_min_width(200.0);
        if ui.button(tr("Choose cover…", "Выбрать обложку…")).clicked() {
            self.pick_cover(&ctx, id);
        }
        if self.store.lists[i].cover.is_some() && ui.button(tr("Restore original cover", "Вернуть исходную обложку")).clicked() {
            let old = self.store.lists[i].cover.take();
            self.drop_cover(old);
            self.dirty = true;
            self.scan(&ctx);
        }
        if ui.button(tr("Rename", "Переименовать")).clicked() {
            self.dialog = Dialog::Rename(id, self.store.lists[i].name.clone(), true);
        }
        if i > 0 && ui.button(tr("Move up", "Поднять выше")).clicked() {
            self.store.lists.swap(i, i - 1);
            self.cur_key.0 = u32::MAX;
            self.dirty = true;
        }
        if i + 1 < self.store.lists.len() && ui.button(tr("Move down", "Опустить ниже")).clicked() {
            self.store.lists.swap(i, i + 1);
            self.cur_key.0 = u32::MAX;
            self.dirty = true;
        }
        if ui.button(RichText::new(tr("Remove from player", "Убрать из плеера")).color(RED)).clicked() {
            self.dialog = Dialog::Remove(id);
        }
    }

    // ───────────── open playlist ─────────────

    fn main(&mut self, ui: &mut Ui, st: &State) {
        let ctx = ui.ctx().clone();
        let r = ui.available_rect_before_wrap();
        let sky_h = (r.height() * 0.36).clamp(120.0, 300.0);
        let sky = Rect::from_min_size(r.min, vec2(r.width(), sky_h));
        ui.painter().rect_filled(r, 0.0, BG);
        self.wires.paint(ui.painter(), sky, self.store.noise);
        let Some(i) = self.store.find(self.store.shown) else {
            self.empty(ui, r, sky);
            return;
        };
        let sr = ui.interact(sky, egui::Id::unique("sky"), Sense::click());
        if sr.on_hover_text(tr("Expand the wires (F)", "Развернуть провода (F)")).clicked() {
            self.wide = true;
        }

        let cs = (sky_h * 0.66).clamp(104.0, 176.0);
        let c = Rect::from_min_size(pos2(r.left() + 28.0, sky.bottom() + 64.0 - cs), Vec2::splat(cs));
        let p = ui.painter().clone();
        p.rect_filled(c.expand(4.0), 0.0, BG);
        self.paint_cover(&p, c, i, true);
        let cr = ui.interact(c, egui::Id::unique("cover"), Sense::click());
        if cr.hovered() {
            p.rect_filled(c, 0.0, Color32::from_black_alpha(150));
            icon(&p, c.center() - vec2(0.0, 12.0), Icon::Image, INK, 1.3);
            p.text(c.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, tr("Change cover", "Сменить обложку"), bold(13.0), INK);
        }
        let id = self.store.lists[i].id;
        if cr.clicked() {
            self.pick_cover(&ctx, id);
        }

        let l = &self.store.lists[i];
        let x = c.right() + 22.0;
        let w = r.right() - x - 24.0;
        let g = fit(ui, &l.name, light(30.0), INK, w, 1);
        ghost(ui, pos2(x, sky.bottom() + 6.0), &g, if self.store.noise { 1.5 } else { 0.0 });
        let mut s = tracks(l.tracks.len());
        if l.length() > 0.0 {
            s += &format!(" · {}", long(l.length()));
        }
        s += &format!(" · {}", l.dir.display());
        let g = fit(ui, &s, mono(12.0), MUTED, w, 1);
        p.galley(pos2(x, sky.bottom() + 47.0), g, MUTED);

        // ── buttons ──
        let tools = Rect::from_min_size(pos2(r.left() + 28.0, c.bottom() + 12.0), vec2(r.width() - 52.0, 36.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(tools).layout(Layout::left_to_right(Align::Center)), |ui| {
            let live = st.list == id && st.path.is_some();
            let go = live && st.playing;
            let b = egui::Button::new(RichText::new(if go { tr("Pause", "Пауза") } else { tr("Play", "Слушать") }).font(bold(14.0)).color(BG)).fill(RED).stroke(Stroke::NONE);
            if ui.add_enabled(!self.store.lists[i].tracks.is_empty(), b).clicked() {
                if live {
                    self.engine.send(Cmd::Toggle);
                } else {
                    let n = self.store.lists[i].tracks.len();
                    let at = if self.store.shuffle { (Rng(Instant::now().elapsed().as_nanos() as u64 ^ self.saved.elapsed().as_nanos() as u64).f() * n as f32) as usize } else { 0 };
                    self.play(i, at.min(n - 1));
                }
            }
            let d = button(ui, Icon::Dots, tr("Cover, name, order", "Обложка, название, порядок"), false, 34.0);
            egui::Popup::menu(&d).show(|ui| self.list_menu(ui, id));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let e = ui.add(egui::TextEdit::singleline(&mut self.query).id(egui::Id::unique("find")).hint_text(tr("Find a song", "Найти песню")).desired_width(190.0).margin(Margin { left: 30, right: 8, top: 7, bottom: 7 }));
                icon(ui.painter(), pos2(e.rect.left() + 15.0, e.rect.center().y), Icon::Find, MUTED, 0.9);
                if std::mem::take(&mut self.focus_search) {
                    e.request_focus();
                }
                let old = self.store.lists[i].sort;
                let mut new = old;
                egui::ComboBox::from_id_salt("sort").width(150.0).selected_text(Sort::all().iter().find(|s| s.0 == old).unwrap().1).show_ui(ui, |ui| {
                    for (v, n) in Sort::all() {
                        ui.selectable_value(&mut new, v, n);
                    }
                });
                if new != old {
                    self.store.lists[i].sort = new;
                    self.store.lists[i].arrange();
                    self.requeue(i);
                    self.cur_key.0 = u32::MAX;
                    self.dirty = true;
                }
                if self.scanning && self.todo.load(Relaxed) > self.done.load(Relaxed) {
                    ui.label(RichText::new(format!("{} {}/{}", tr("reading tags", "читаю теги"), self.done.load(Relaxed), self.todo.load(Relaxed))).font(mono(11.5)).color(MUTED));
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
            });
        });

        // ── songs ──
        let top = tools.bottom() + 12.0;
        ui.painter().hline(r.left() + 28.0..=r.right() - 24.0, top, Stroke::new(1.0, LINE));
        let body = Rect::from_min_max(pos2(r.left() + 16.0, top + 4.0), pos2(r.right() - 6.0, r.bottom()));
        let ids = filter(&self.store.lists[i].tracks, &self.query);
        let l = &self.store.lists[i];
        if ids.is_empty() {
            let s = if !self.query.trim().is_empty() {
                tr("No matching songs", "Такой песни здесь нет")
            } else if l.missing {
                tr("Folder unavailable. Connect the drive and the playlist will come back by itself.", "Папка недоступна. Подключите диск или флешку — плейлист вернётся сам.")
            } else if self.scanning {
                tr("Reading the folder…", "Слушаю папку…")
            } else {
                tr("There is no music in this folder", "В этой папке нет музыки")
            };
            ui.painter().text(body.center(), Align2::CENTER_CENTER, s, theme::ui(15.0), MUTED);
            return;
        }
        let cur = self.cur.filter(|c| c.0 == i).map(|c| c.1);
        let mut play = None;
        let mut art = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let rh = 34.0;
            let mut a = egui::ScrollArea::vertical().auto_shrink(false).id_salt(("songs", id));
            if std::mem::take(&mut self.reveal)
                && let Some(n) = cur.and_then(|c| ids.iter().position(|x| *x == c))
            {
                a = a.vertical_scroll_offset((n as f32 * rh - body.height() * 0.4).max(0.0));
            }
            a.show_rows(ui, rh, ids.len(), |ui, range| {
                for n in range {
                    let k = ids[n];
                    let t = &l.tracks[k];
                    let on = cur == Some(k);
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 14.0, rh), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &t.title));
                    let p = ui.painter();
                    if resp.hovered() || on {
                        p.rect_filled(r, 2.0, if resp.hovered() { RAISED } else { PANEL });
                    }
                    let y = r.center().y;
                    let nx = pos2(r.left() + 30.0, y);
                    if resp.hovered() || on {
                        icon(p, nx - vec2(8.0, 0.0), if on && st.playing { Icon::Pause } else { Icon::Play }, if on { RED } else { INK }, 0.75);
                    } else {
                        p.text(nx, Align2::RIGHT_CENTER, format!("{}", k + 1), mono(12.0), MUTED);
                    }
                    let wide = r.width() > 760.0;
                    let x0 = r.left() + 48.0;
                    let full = r.width() - 48.0 - 70.0;
                    let (a, b) = if wide { (full * 0.46, full * 0.27) } else { (full * 0.6, full * 0.4) };
                    let put = |s: &str, x: f32, w: f32, f, c| {
                        let g = fit(ui, s, f, c, w - 16.0, 1);
                        p.galley(pos2(x, y - g.size().y / 2.0), g, c);
                    };
                    put(&t.title, x0, a, if on { bold(14.0) } else { theme::ui(14.0) }, if on { RED } else { INK });
                    put(&t.artist, x0 + a, b, theme::ui(13.0), MUTED);
                    if wide {
                        put(&t.album, x0 + a + b, full - a - b, theme::ui(13.0), MUTED);
                    }
                    if t.dur > 0.0 {
                        p.text(pos2(r.right() - 10.0, y), Align2::RIGHT_CENTER, clock(t.dur), mono(12.0), MUTED);
                    }
                    let path = l.path(t);
                    egui::Popup::context_menu(&resp).show(|ui| {
                        if ui.button(tr("Show file in folder", "Показать файл в папке")).clicked() {
                            sys::reveal(&path);
                        }
                        if ui.button(tr("Use this song's picture as the cover", "Взять картинку песни для обложки")).clicked() {
                            art = Some(path.clone());
                        }
                    });
                    if resp.clicked() {
                        play = Some((k, on));
                    }
                }
            });
        });
        if let Some((k, on)) = play {
            if on {
                self.engine.send(Cmd::Toggle);
            } else {
                self.play(i, k);
            }
        }
        if let Some(p) = art {
            let d = &self.dirs;
            match library::guard(|| library::picture(&p)).and_then(|b| library::save_cover(d, &b, &format!("own{id}"))) {
                Some(f) => {
                    let old = self.store.lists[i].cover.replace(f);
                    self.drop_cover(old);
                    self.glitch = 0.0;
                    self.dirty = true;
                }
                None => self.say(tr("This file has no picture", "В этом файле нет картинки")),
            }
        }
    }

    fn empty(&mut self, ui: &mut Ui, r: Rect, sky: Rect) {
        let ctx = ui.ctx().clone();
        let body = Rect::from_min_max(pos2(r.left(), sky.bottom()), r.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(body.height() * 0.2);
                let g = fit(ui, tr("The wires are quiet", "В проводах тихо"), light(32.0), INK, body.width(), 1);
                let (q, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ghost(ui, q.min, &g, if self.store.noise { 1.6 } else { 0.0 });
                ui.add_space(4.0);
                ui.label(RichText::new(tr("Choose a folder with music and it becomes a playlist.\nThe next folder becomes the next one.", "Выберите папку с музыкой — она станет плейлистом.\nСледующая папка станет следующим.")).color(MUTED).size(15.0));
                ui.add_space(14.0);
                if ui.add(egui::Button::new(RichText::new(tr("Choose folder", "Выбрать папку")).font(bold(15.0)).color(BG)).fill(RED).stroke(Stroke::NONE)).clicked() {
                    self.pick(&ctx, false);
                }
            });
        });
    }

    /// Wires across the whole window.
    fn wide(&mut self, ui: &mut Ui) {
        let r = ui.available_rect_before_wrap();
        self.wires.paint(ui.painter(), r, self.store.noise);
        // shadow at the bottom keeps the title readable on a bright sky
        let mut m = egui::Mesh::default();
        let sh = Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * 0.42), r.max);
        for (y, c) in [(sh.top(), Color32::TRANSPARENT), (sh.bottom(), BG)] {
            m.colored_vertex(pos2(r.left(), y), c);
            m.colored_vertex(pos2(r.right(), y), c);
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(1, 3, 2);
        ui.painter().add(Shape::mesh(m));
        if let Some((i, k)) = self.cur {
            let c = Rect::from_min_size(pos2(r.left() + 40.0, r.bottom() - 214.0), Vec2::splat(180.0));
            let p = ui.painter().clone();
            self.paint_cover(&p, c, i, true);
            let t = &self.store.lists[i].tracks[k];
            let x = c.right() + 26.0;
            let w = r.right() - x - 40.0;
            let g = fit(ui, &t.title, light(44.0), INK, w, 2);
            let y = c.bottom() - 34.0 - g.size().y;
            ghost(ui, pos2(x, y), &g, if self.store.noise { 2.0 } else { 0.0 });
            let g = fit(ui, &t.artist, theme::ui(18.0), INK, w, 1);
            p.galley(pos2(x + 2.0, c.bottom() - 28.0), g, INK);
        }
        let b = Rect::from_min_size(pos2(r.right() - 52.0, r.top() + 14.0), Vec2::splat(38.0));
        let resp = ui.interact(b, egui::Id::unique("unwide"), Sense::click());
        ui.painter().rect_filled(b, 2.0, if resp.hovered() { LINE } else { BG });
        icon(ui.painter(), b.center(), Icon::Close, INK, 1.1);
        let back = ui.interact(r, egui::Id::unique("wide"), Sense::click()).double_clicked();
        if resp.on_hover_text(tr("Back to playlists (Esc)", "К плейлистам (Esc)")).clicked() || back {
            self.wide = false;
        }
    }

    // ───────────── controls ─────────────

    fn bar(&mut self, ui: &mut Ui, st: &State) {
        let f = Frame::new().fill(PANEL);
        egui::Panel::bottom("bar").exact_size(BAR).resizable(false).show_separator_line(false).frame(f).show(ui, |ui| {
            let r = ui.max_rect();
            let p = ui.painter().clone();
            let wire = Rect::from_min_size(r.min, vec2(r.width(), 18.0));
            let has = st.path.is_some();
            // ── seek wire along the top edge ──
            let resp = ui.interact(wire.translate(vec2(0.0, -4.0)).expand2(vec2(0.0, 3.0)), egui::Id::unique("seek"), Sense::click_and_drag());
            let dur = if st.dur > 0.0 { st.dur } else { self.cur.map_or(0.0, |(i, k)| self.store.lists[i].tracks[k].dur) };
            let y = r.top() + 5.0;
            let f_at = |x: f32| ((x - r.left()) / r.width()).clamp(0.0, 1.0);
            if has && dur > 0.0 {
                if let Some(q) = resp.interact_pointer_pos()
                    && (resp.dragged() || resp.clicked() || resp.drag_started())
                {
                    self.drag = Some(f_at(q.x));
                }
                if (resp.drag_stopped() || resp.clicked())
                    && let Some(d) = self.drag.take()
                {
                    self.engine.send(Cmd::Seek(d * dur));
                }
            }
            let v = self.drag.unwrap_or(if dur > 0.0 { (st.pos / dur).clamp(0.0, 1.0) } else { 0.0 });
            let hot = r.left() + r.width() * v;
            p.hline(r.left()..=r.right(), y, Stroke::new(1.5, LINE));
            if has {
                let n = ((hot - r.left()) / 5.0) as usize + 1;
                let pts: Vec<Pos2> = (0..=n)
                    .map(|k| {
                        let t = k as f32 / n as f32;
                        let x = r.left() + (hot - r.left()) * t;
                        let a = (t * std::f32::consts::PI).sin() * self.wires.band[2] * 3.2;
                        pos2(x, y + a * (x * 0.09 - st.pos * 22.0).sin())
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(2.0, RED)));
                p.circle_filled(pos2(hot, y), if resp.hovered() || resp.dragged() { 6.5 } else { 4.0 }, RED);
            }
            if let Some(q) = resp.hover_pos()
                && has
                && dur > 0.0
            {
                let s = clock(f_at(q.x) * dur);
                let g = fit(ui, &s, mono(12.0), INK, 80.0, 1);
                let b = Rect::from_center_size(pos2(q.x.clamp(r.left() + 34.0, r.right() - 34.0), r.top() - 18.0), g.size() + vec2(12.0, 6.0));
                let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("st")));
                top.rect_filled(b, 2.0, RAISED);
                top.galley(b.min + vec2(6.0, 3.0), g, INK);
            }

            // ── now playing ──
            let mid = r.top() + 53.0;
            let ctl = 230.0;
            let right = 250.0f32.min(r.width() * 0.28);
            if let Some((i, k)) = self.cur {
                let c = Rect::from_min_size(pos2(r.left() + 16.0, mid - 30.0), Vec2::splat(60.0));
                self.paint_cover(&p, c, i, true);
                let l = &self.store.lists[i];
                let t = &l.tracks[k];
                let x = c.right() + 14.0;
                let w = r.center().x - ctl / 2.0 - x - 12.0;
                let g = fit(ui, &t.title, bold(15.0), INK, w, 1);
                p.galley(pos2(x, mid - 21.0), g, INK);
                let s = if t.artist.is_empty() { l.name.clone() } else { t.artist.clone() };
                let g = fit(ui, &s, theme::ui(13.0), MUTED, w, 1);
                p.galley(pos2(x, mid + 3.0), g, MUTED);
                let id = l.id;
                if ui.interact(c, egui::Id::unique("goto"), Sense::click()).on_hover_text(tr("Open this playlist", "Открыть этот плейлист")).clicked() {
                    self.store.shown = id;
                    self.query.clear();
                    self.wide = false;
                    self.reveal = true;
                }
            } else if !self.store.lists.is_empty() {
                p.text(pos2(r.left() + 24.0, mid), Align2::LEFT_CENTER, tr("Nothing is playing", "Ничего не играет"), theme::ui(14.0), MUTED);
            }

            let c = Rect::from_center_size(pos2(r.center().x, mid), vec2(ctl, 48.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(c).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if button(ui, Icon::Shuffle, if self.store.shuffle { tr("Shuffle: on", "Вперемешку: включено") } else { tr("Shuffle: off", "Вперемешку: выключено") }, self.store.shuffle, 34.0).clicked() {
                    self.store.shuffle ^= true;
                    self.engine.send(Cmd::Shuffle(self.store.shuffle));
                    self.dirty = true;
                }
                if button(ui, Icon::Prev, tr("Previous (Ctrl+←)", "Назад (Ctrl+←)"), false, 38.0).clicked() {
                    self.engine.send(Cmd::Prev);
                }
                let (b, resp) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr("Play or pause", "Пуск или пауза")));
                ui.painter().circle_filled(b.center(), 23.0, if resp.hovered() { INK } else { RED });
                icon(ui.painter(), b.center() + vec2(if st.playing { 0.0 } else { 1.0 }, 0.0), if st.playing { Icon::Pause } else { Icon::Play }, BG, 1.25);
                if resp.on_hover_text(if st.playing { tr("Pause (Space)", "Пауза (пробел)") } else { tr("Play (Space)", "Пуск (пробел)") }).clicked() {
                    self.toggle(st);
                }
                if button(ui, Icon::Next, tr("Next (Ctrl+→)", "Дальше (Ctrl+→)"), false, 38.0).clicked() {
                    self.engine.send(Cmd::Next);
                }
                let (ic, tip, next) = match self.store.repeat {
                    Repeat::Off => (Icon::Repeat, tr("Repeat: off", "Повтор: выключен"), Repeat::All),
                    Repeat::All => (Icon::Repeat, tr("Repeat: whole playlist", "Повтор: весь плейлист"), Repeat::One),
                    Repeat::One => (Icon::RepeatOne, tr("Repeat: one song", "Повтор: одна песня"), Repeat::Off),
                };
                if button(ui, ic, tip, self.store.repeat != Repeat::Off, 34.0).clicked() {
                    self.store.repeat = next;
                    self.engine.send(Cmd::Repeat(next));
                    self.dirty = true;
                }
            });

            let c = Rect::from_min_max(pos2(r.right() - right - 14.0, mid - 20.0), pos2(r.right() - 14.0, mid + 20.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(c).layout(Layout::right_to_left(Align::Center)), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if button(ui, Icon::Wires, tr("Full-window wires (F)", "Провода во весь экран (F)"), self.wide, 34.0).clicked() {
                    self.wide ^= true;
                }
                let (vr, resp) = ui.allocate_exact_size(vec2(84.0, 30.0), Sense::click_and_drag());
                let bar = vr.shrink2(vec2(6.0, 0.0));
                if let Some(q) = resp.interact_pointer_pos() {
                    self.volume((q.x - bar.left()) / bar.width());
                }
                if resp.hovered() {
                    let d = ui.input(|i| i.smooth_scroll_delta().y);
                    if d != 0.0 {
                        self.volume(self.store.volume + d * 0.002);
                    }
                }
                let v = self.store.volume;
                let y = vr.center().y;
                ui.painter().hline(bar.left()..=bar.right(), y, Stroke::new(2.0, LINE));
                ui.painter().hline(bar.left()..=bar.left() + bar.width() * v, y, Stroke::new(2.0, INK));
                ui.painter().circle_filled(pos2(bar.left() + bar.width() * v, y), 4.5, INK);
                resp.on_hover_text(format!("{} {:.0}%", tr("Volume", "Громкость"), v * 100.0));
                if button(ui, if v < 0.005 { Icon::Mute } else { Icon::Volume }, tr("Mute or unmute", "Выключить или вернуть звук"), false, 32.0).clicked() {
                    let id = egui::Id::unique("oldvol");
                    let old = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.8);
                    if v > 0.005 {
                        ui.data_mut(|d| d.insert_temp(id, v));
                        self.volume(0.0);
                    } else {
                        self.volume(old);
                    }
                }
                if has && dur > 0.0 && right > 230.0 {
                    let now = self.drag.map_or(st.pos, |d| d * dur);
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("{} / {}", clock(now), clock(dur))).font(mono_b(12.0)).color(CRT));
                }
            });
        });
    }

    fn volume(&mut self, v: f32) {
        self.store.volume = v.clamp(0.0, 1.0);
        self.engine.send(Cmd::Volume(self.store.volume));
        self.dirty = true;
    }

    fn toggle(&mut self, st: &State) {
        if st.path.is_some() {
            self.engine.send(Cmd::Toggle);
        } else if let Some(i) = self.store.find(self.store.shown) {
            self.play(i, 0);
        }
    }

    fn keys(&mut self, ctx: &egui::Context, st: &State) {
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let typing = ctx.memory(|m| m.focused().is_some());
        if hit(Modifiers::COMMAND, Key::F) {
            self.wide = false;
            self.focus_search = true;
        }
        if !matches!(self.dialog, Dialog::None) || egui::Popup::is_any_open(ctx) {
            return;
        }
        if hit(Modifiers::COMMAND, Key::ArrowRight) {
            self.engine.send(Cmd::Next);
        }
        if hit(Modifiers::COMMAND, Key::ArrowLeft) {
            self.engine.send(Cmd::Prev);
        }
        if hit(Modifiers::NONE, Key::Escape) {
            if self.wide {
                self.wide = false;
            } else {
                self.query.clear();
            }
        }
        if typing {
            return;
        }
        if hit(Modifiers::NONE, Key::Space) {
            self.toggle(st);
        }
        if st.path.is_some() {
            if hit(Modifiers::NONE, Key::ArrowRight) {
                self.engine.send(Cmd::Seek(st.pos + 5.0));
            }
            if hit(Modifiers::NONE, Key::ArrowLeft) {
                self.engine.send(Cmd::Seek(st.pos - 5.0));
            }
        }
        if hit(Modifiers::NONE, Key::ArrowUp) {
            self.volume(self.store.volume + 0.05);
        }
        if hit(Modifiers::NONE, Key::ArrowDown) {
            self.volume(self.store.volume - 0.05);
        }
        // on the Russian layout the F key types «А»
        let f = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key, physical_key, pressed: true, repeat: false, modifiers, .. } if (*key == Key::F || *physical_key == Some(Key::F)) && modifiers.is_none())));
        if f && !self.store.lists.is_empty() {
            self.wide ^= true;
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let mut done = false;
        let frame = Frame::popup(&ctx.global_style()).inner_margin(22.0);
        match &mut self.dialog {
            Dialog::None => return,
            Dialog::Rename(id, name, focus) => {
                let id = *id;
                let mut save = false;
                let m = egui::Modal::new(egui::Id::unique("ren")).frame(frame).show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.label(RichText::new(tr("Playlist name", "Название плейлиста")).font(bold(16.0)).color(INK));
                    ui.add_space(4.0);
                    let e = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
                    if std::mem::take(focus) {
                        e.request_focus();
                    }
                    ui.label(RichText::new(tr("The folder on disk keeps its name.", "Папка на диске не переименуется.")).color(MUTED).size(13.0));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let ok = !name.trim().is_empty();
                        let b = egui::Button::new(RichText::new(tr("Save", "Сохранить")).color(BG)).fill(RED).stroke(Stroke::NONE);
                        save = ui.add_enabled(ok, b).clicked() || ok && ui.input(|i| i.key_pressed(Key::Enter));
                        done = ui.button(tr("Cancel", "Отмена")).clicked();
                    });
                });
                done |= m.should_close() || save;
                if save {
                    let n = name.trim().to_string();
                    if let Some(i) = self.store.find(id) {
                        self.store.lists[i].name = n;
                        self.dirty = true;
                    }
                }
            }
            Dialog::Remove(id) => {
                let id = *id;
                let name = self.store.lists.iter().find(|l| l.id == id).map(|l| l.name.clone()).unwrap_or_default();
                let mut yes = false;
                let m = egui::Modal::new(egui::Id::unique("rem")).frame(frame).show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.label(RichText::new(tr("Remove playlist?", "Убрать плейлист?")).font(bold(16.0)).color(INK));
                    ui.add_space(4.0);
                    ui.label(RichText::new(if russian() { format!("«{name}» исчезнет из плеера. Папка и песни на диске останутся.") } else { format!("“{name}” will disappear from the player. The folder and songs stay on disk.") }).color(INK));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        yes = ui.add(egui::Button::new(RichText::new(tr("Remove", "Убрать")).color(BG)).fill(RED).stroke(Stroke::NONE)).clicked();
                        done = ui.button(tr("Cancel", "Отмена")).clicked();
                    });
                });
                done |= m.should_close() || yes;
                if yes && let Some(i) = self.store.find(id) {
                    let l: Playlist = self.store.lists.remove(i);
                    self.engine.send(Cmd::Queue { list: l.id, queue: vec![] });
                    self.drop_cover(l.cover);
                    self.drop_cover(l.auto_cover);
                    if self.store.shown == id {
                        self.store.shown = self.store.lists.get(i.min(self.store.lists.len().saturating_sub(1))).map_or(0, |l| l.id);
                    }
                    self.cur = None;
                    self.cur_key.0 = u32::MAX;
                    self.dirty = true;
                }
            }
        }
        if done {
            self.dialog = Dialog::None;
        }
    }

    fn overlay(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let r = ctx.content_rect();
            let l = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            l.rect_filled(r, 0.0, BG.gamma_multiply(0.9));
            l.rect_stroke(r.shrink(16.0), 0.0, Stroke::new(2.0, RED), StrokeKind::Inside);
            l.text(r.center(), Align2::CENTER_CENTER, tr("Drop the folder to make it a playlist", "Отпустите папку — она станет плейлистом"), light(26.0), INK);
        }
        let Some((s, at)) = &self.toast else { return };
        if at.elapsed() > Duration::from_secs(6) {
            self.toast = None;
            return;
        }
        let s = s.clone();
        let a = egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Tooltip).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -BAR - 16.0)).show(ctx, |ui| {
            Frame::new().fill(INK).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.set_max_width(560.0);
                ui.label(RichText::new(s).color(BG).size(14.0));
            });
        });
        if a.response.interact(Sense::click()).clicked() {
            self.toast = None;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn save(&mut self, st: &State) {
        self.saved = Instant::now();
        self.dirty = false;
        self.store.last = self.cur.map(|(i, k)| (self.store.lists[i].id, self.store.lists[i].tracks[k].file.clone(), st.pos));
        if let Err(e) = self.store.save(&self.dirs) {
            self.say(format!("{}: {e}", tr("Playlists could not be saved", "Не удалось сохранить плейлисты")));
        }
    }

    fn locate(&mut self, st: &State) {
        if self.cur_key == (st.serial, st.list) {
            return;
        }
        self.cur_key = (st.serial, st.list);
        self.cur = None;
        if let (Some(i), Some(p)) = (self.store.find(st.list), &st.path) {
            let l = &self.store.lists[i];
            self.cur = l.tracks.iter().position(|t| l.path(t) == *p).map(|k| (i, k));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.messages(&ctx);
        let st = self.engine.now();
        self.locate(&st);
        if let Some(e) = self.engine.take_error() {
            self.say(e);
        }
        let dt = ctx.input(|i| i.stable_dt);
        if st.serial != self.serial {
            self.serial = st.serial;
            self.glitch = 0.0;
            self.dirty = true;
        }
        self.glitch += dt.min(0.1);
        self.wires.step(&self.engine.scope, st.playing, dt);

        let title = match self.cur {
            Some((i, k)) if st.playing => {
                let t = &self.store.lists[i].tracks[k];
                if t.artist.is_empty() { format!("{} · {}", t.title, tr("Sloy", "Слой")) } else { format!("{} — {} · {}", t.artist, t.title, tr("Sloy", "Слой")) }
            }
            _ => tr("Sloy", "Слой").into(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            let dirs: Vec<(PathBuf, bool)> = dropped.into_iter().filter(|p| p.is_dir()).map(|p| (p, false)).collect();
            if dirs.is_empty() {
                self.say(tr("Drop a whole folder: a playlist is a folder", "Перетащите папку целиком: плейлист — это папка"));
            }
            self.add(&ctx, dirs);
        }
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused && self.scanned.elapsed() > Duration::from_secs(5) {
            self.scan(&ctx);
        }
        self.focused = focused;

        self.keys(&ctx, &st);
        self.bar(ui, &st);
        if self.wide {
            egui::CentralPanel::default().frame(Frame::new()).show(ui, |ui| self.wide(ui));
        } else {
            self.side(ui, &st);
            egui::CentralPanel::default().frame(Frame::new().fill(BG)).show(ui, |ui| self.main(ui, &st));
        }
        self.dialogs(&ctx);
        self.overlay(&ctx);

        let min = ctx.input(|i| {
            let v = i.viewport();
            let (max, min) = (v.maximized.unwrap_or(false), v.minimized.unwrap_or(false));
            self.store.maximized = max;
            if !max && !min
                && let Some(r) = v.inner_rect
                && r.width() > 400.0
            {
                self.store.win = Some([r.width(), r.height()]);
            }
            min
        });
        // redraw continuously only while there is something to show
        let calm = self.wires.band.iter().all(|b| *b < 0.01);
        if min {
            ctx.request_repaint_after(Duration::from_secs(2));
        } else if st.playing || !calm || self.glitch < 0.5 {
            ctx.request_repaint_after(Duration::from_millis(if focused { 16 } else { 40 }));
        }
        if self.dirty && self.saved.elapsed() > Duration::from_secs(3) || st.playing && self.saved.elapsed() > Duration::from_secs(30) {
            self.save(&st);
        } else if self.dirty {
            ctx.request_repaint_after(Duration::from_secs(3));
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        let st = self.engine.now();
        self.save(&st);
    }
}

fn tracks(n: usize) -> String {
    if !russian() {
        return format!("{n} {}", if n == 1 { "song" } else { "songs" });
    }
    let w = match (n % 10, n % 100) {
        (_, 11..=14) => "песен",
        (1, _) => "песня",
        (2..=4, _) => "песни",
        _ => "песен",
    };
    format!("{n} {w}")
}

fn clock(s: f32) -> String {
    let s = s.max(0.0) as u32;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn long(s: f32) -> String {
    let m = (s / 60.0).round().max(1.0) as u32;
    let (h, min) = (tr("h", "ч"), tr("min", "мин"));
    if m >= 60 { format!("{} {h} {} {min}", m / 60, m % 60) } else { format!("{m} {min}") }
}
