//! Colors, fonts, icons and CRT-style effects.
use eframe::egui::text::LayoutJob;
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

const fn c(h: u32) -> Color32 {
    Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

pub const BG: Color32 = c(0x0D0B12);
pub const PANEL: Color32 = c(0x15121C);
pub const RAISED: Color32 = c(0x1F1B28);
pub const LINE: Color32 = c(0x332D40);
pub const INK: Color32 = c(0xD9D4DE);
pub const MUTED: Color32 = c(0x968EA3);
/// Red from the shadows under the wires
pub const RED: Color32 = c(0xE5525F);
/// Cold monitor light
pub const CRT: Color32 = c(0x9CC3E6);

macro_rules! font {
    ($d:ident, $n:literal, $f:literal) => {
        $d.font_data.insert($n.into(), Arc::new(FontData::from_static(include_bytes!(concat!("../assets/", $f, ".ttf")))));
    };
}

pub fn setup(ctx: &egui::Context) {
    let mut d = FontDefinitions::empty();
    font!(d, "ui", "IBMPlexSans_400Regular");
    font!(d, "bold", "IBMPlexSans_600SemiBold");
    font!(d, "light", "IBMPlexSans_300Light");
    font!(d, "mono", "IBMPlexMono_400Regular");
    font!(d, "mono-b", "IBMPlexMono_500Medium");
    for n in ["ui", "bold", "light", "mono", "mono-b"] {
        d.families.insert(FontFamily::Name(n.into()), vec![n.into(), "ui".into()]);
    }
    d.families.insert(FontFamily::Proportional, vec!["ui".into()]);
    d.families.insert(FontFamily::Monospace, vec!["mono".into(), "ui".into()]);
    ctx.set_fonts(d);
    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [(Small, ui(12.0)), (Body, ui(14.0)), (Button, ui(14.0)), (Heading, bold(18.0)), (Monospace, mono(12.0))].into();
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 7.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.menu_margin = egui::Margin::same(6);
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = RAISED;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = CornerRadius::same(2);
        v.menu_corner_radius = CornerRadius::same(2);
        v.extreme_bg_color = BG;
        v.selection.bg_fill = c(0x5B2632);
        v.selection.stroke = Stroke::new(1.0, INK);
        for (w, f, l) in [
            (&mut v.widgets.noninteractive, BG, LINE),
            (&mut v.widgets.inactive, RAISED, LINE),
            (&mut v.widgets.hovered, LINE, MUTED),
            (&mut v.widgets.active, LINE, RED),
            (&mut v.widgets.open, LINE, LINE),
        ] {
            w.bg_fill = f;
            w.weak_bg_fill = f;
            w.bg_stroke = Stroke::new(1.0, l);
            w.fg_stroke = Stroke::new(1.0, INK);
            w.corner_radius = CornerRadius::same(2);
            w.expansion = 0.0;
        }
    });
}

fn f(n: &str, s: f32) -> FontId {
    FontId::new(s, FontFamily::Name(n.into()))
}
pub fn ui(s: f32) -> FontId {
    FontId::proportional(s)
}
pub fn bold(s: f32) -> FontId {
    f("bold", s)
}
pub fn light(s: f32) -> FontId {
    f("light", s)
}
pub fn mono(s: f32) -> FontId {
    FontId::monospace(s)
}
pub fn mono_b(s: f32) -> FontId {
    f("mono-b", s)
}

pub fn fit(ui: &Ui, s: &str, font: FontId, c: Color32, w: f32, rows: usize) -> Arc<Galley> {
    let mut j = LayoutJob::simple(s.replace('\n', " "), font, c, w.max(1.0));
    j.wrap.max_rows = rows;
    j.wrap.break_anywhere = rows == 1;
    ui.ctx().fonts_mut(|f| f.layout_job(j))
}

/// Title with the color fringing of a misaligned CRT.
pub fn ghost(ui: &Ui, at: Pos2, g: &Arc<Galley>, shift: f32) {
    let p = ui.painter();
    p.galley_with_override_text_color(at - vec2(shift, 0.0), g.clone(), RED.gamma_multiply(0.55));
    p.galley_with_override_text_color(at + vec2(shift, 0.0), g.clone(), CRT.gamma_multiply(0.45));
    p.galley(at, g.clone(), INK);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Shuffle,
    Repeat,
    RepeatOne,
    Volume,
    Mute,
    Find,
    Close,
    Dots,
    Image,
    Wires,
    Noise,
}

pub fn icon(p: &egui::Painter, c: Pos2, i: Icon, col: Color32, k: f32) {
    let s = Stroke::new(1.5 * k.max(0.9), col);
    let at = |x: f32, y: f32| c + vec2(x, y) * k;
    let line = |v: &[(f32, f32)]| {
        p.add(Shape::line(v.iter().map(|a| at(a.0, a.1)).collect(), s));
    };
    let fill = |v: &[(f32, f32)]| {
        p.add(Shape::convex_polygon(v.iter().map(|a| at(a.0, a.1)).collect(), col, Stroke::NONE));
    };
    match i {
        Icon::Play => fill(&[(-4.5, -7.0), (7.0, 0.0), (-4.5, 7.0)]),
        Icon::Pause => {
            fill(&[(-5.5, -6.5), (-1.8, -6.5), (-1.8, 6.5), (-5.5, 6.5)]);
            fill(&[(1.8, -6.5), (5.5, -6.5), (5.5, 6.5), (1.8, 6.5)]);
        }
        Icon::Next => {
            fill(&[(-6.0, -6.0), (3.5, 0.0), (-6.0, 6.0)]);
            fill(&[(4.0, -6.0), (6.0, -6.0), (6.0, 6.0), (4.0, 6.0)]);
        }
        Icon::Prev => {
            fill(&[(6.0, -6.0), (6.0, 6.0), (-3.5, 0.0)]);
            fill(&[(-6.0, -6.0), (-4.0, -6.0), (-4.0, 6.0), (-6.0, 6.0)]);
        }
        Icon::Shuffle => {
            line(&[(-8.0, -4.5), (-4.0, -4.5), (3.0, 4.5), (8.0, 4.5)]);
            line(&[(-8.0, 4.5), (-4.0, 4.5), (-1.8, 1.7)]);
            line(&[(0.8, -1.7), (3.0, -4.5), (8.0, -4.5)]);
            line(&[(5.5, -7.0), (8.0, -4.5), (5.5, -2.0)]);
            line(&[(5.5, 2.0), (8.0, 4.5), (5.5, 7.0)]);
        }
        Icon::Repeat | Icon::RepeatOne => {
            line(&[(-7.5, 0.5), (-7.5, -4.5), (7.0, -4.5)]);
            line(&[(4.5, -7.0), (7.2, -4.5), (4.5, -2.0)]);
            line(&[(7.5, -0.5), (7.5, 4.5), (-7.0, 4.5)]);
            line(&[(-4.5, 7.0), (-7.2, 4.5), (-4.5, 2.0)]);
            if i == Icon::RepeatOne {
                p.circle_filled(at(0.0, 0.0), 2.0 * k, col);
            }
        }
        Icon::Volume | Icon::Mute => {
            fill(&[(-8.0, -2.5), (-5.0, -2.5), (-5.0, 2.5), (-8.0, 2.5)]);
            fill(&[(-5.0, -2.5), (-0.5, -6.5), (-0.5, 6.5), (-5.0, 2.5)]);
            if i == Icon::Mute {
                line(&[(3.0, -3.0), (8.0, 3.0)]);
                line(&[(8.0, -3.0), (3.0, 3.0)]);
            } else {
                line(&[(2.5, -3.0), (3.8, 0.0), (2.5, 3.0)]);
                line(&[(5.2, -5.5), (7.5, 0.0), (5.2, 5.5)]);
            }
        }
        Icon::Find => {
            p.circle_stroke(at(-1.5, -1.5), 4.8 * k, s);
            line(&[(2.0, 2.0), (6.5, 6.5)]);
        }
        Icon::Close => {
            line(&[(-4.5, -4.5), (4.5, 4.5)]);
            line(&[(-4.5, 4.5), (4.5, -4.5)]);
        }
        Icon::Dots => {
            for x in [-5.0, 0.0, 5.0] {
                p.circle_filled(at(x, 0.0), 1.6 * k, col);
            }
        }
        Icon::Image => {
            line(&[(-8.0, -6.0), (8.0, -6.0), (8.0, 6.0), (-8.0, 6.0), (-8.0, -6.0)]);
            line(&[(-8.0, 4.0), (-3.0, -1.0), (1.0, 3.0), (4.0, 0.0), (8.0, 4.0)]);
        }
        Icon::Wires => {
            line(&[(-5.0, -8.0), (-5.0, 8.0)]);
            line(&[(-8.0, -5.0), (-2.0, -5.0)]);
            line(&[(-3.0, -5.0), (1.0, -2.0), (8.0, -3.5)]);
            line(&[(-3.0, -1.0), (2.0, 3.0), (8.0, 1.5)]);
        }
        Icon::Noise => {
            for (y, a, b) in [(-6.0, -7.0, 3.0), (-3.0, -3.0, 7.0), (0.0, -8.0, 0.0), (3.0, -1.0, 8.0), (6.0, -6.0, 4.0)] {
                line(&[(a, y), (b, y)]);
            }
        }
    }
}

pub fn button(ui: &mut Ui, i: Icon, tip: &str, on: bool, size: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if resp.hovered() {
        ui.painter().rect_filled(r, 2.0, RAISED);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(r, 2.0, Stroke::new(1.0, CRT), StrokeKind::Inside);
    }
    icon(ui.painter(), r.center(), i, if on { RED } else { INK }, (size / 34.0).max(1.0));
    resp.on_hover_text(tip)
}

/// Scan lines.
pub fn scanlines(p: &egui::Painter, r: Rect, a: u8) {
    let mut m = Mesh::default();
    let c = Color32::from_black_alpha(a);
    let mut y = r.top();
    while y < r.bottom() {
        m.add_colored_rect(Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), (y + 1.0).min(r.bottom()))), c);
        y += 3.0;
    }
    p.add(Shape::mesh(m));
}

pub fn seed(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

pub struct Rng(pub u64);
impl Rng {
    pub fn f(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Placeholder cover: a node diagram, unique for each folder.
pub fn blank_cover(p: &egui::Painter, r: Rect, name: &str, num: usize) {
    const C: [(u32, u32, u32); 6] = [
        (0x2A2036, 0xC9BFD4, 0xE5525F),
        (0x3B1520, 0xE8C9C6, 0x9CC3E6),
        (0x17303A, 0xBFD9DC, 0xE5525F),
        (0xBDB4BE, 0x2A2231, 0xB0263A),
        (0x26324C, 0xC4D2EA, 0xF0B7A0),
        (0x4A3A44, 0xE6D8D3, 0x9CC3E6),
    ];
    let mut g = Rng(seed(name));
    let (bg, ln, hot) = C[(g.f() * 6.0) as usize % 6];
    let (bg, ln, hot) = (c(bg), c(ln), c(hot));
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    p.rect_filled(r, 0.0, bg);
    let k = r.width();
    let pt: Vec<Pos2> = (0..9).map(|_| r.min + vec2(0.1 + g.f() * 0.8, 0.08 + g.f() * 0.66) * k).collect();
    let main = (g.f() * 9.0) as usize % 9;
    let s = Stroke::new((k / 170.0).max(0.6), ln.gamma_multiply(0.7));
    for (i, a) in pt.iter().enumerate() {
        // wires run past the edge, like on the poles
        p.line_segment([*a, pt[(i * 5 + 2) % 9]], s);
        if i % 3 == 0 {
            p.line_segment([*a, pos2(if g.f() > 0.5 { r.right() } else { r.left() }, r.top() + g.f() * k)], s);
        }
        p.circle_filled(*a, k / 70.0, ln);
    }
    for n in 1..4 {
        p.circle_stroke(pt[main], k * 0.05 * n as f32, s);
    }
    p.circle_filled(pt[main], k * 0.03, hot);
    if k > 90.0 {
        p.text(pos2(r.left() + k * 0.07, r.bottom() - k * 0.05), egui::Align2::LEFT_BOTTOM, format!("{num:02}"), light(k * 0.2), ln);
    }
}
