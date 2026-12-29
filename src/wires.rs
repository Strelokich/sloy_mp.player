//! Sky and wires. The wires are the sound analyzer:
//! each trembles on its own frequency band, bass at the bottom, cymbals at the top.
use crate::engine::Scope;
use crate::theme::{RED, Rng, scanlines};
use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};
use rustfft::{FftPlanner, num_complex::Complex32};
use std::f32::consts::PI;
use std::sync::atomic::Ordering::Relaxed;

pub const BANDS: usize = 7;
const N: usize = 2048;

pub struct Wires {
    fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
    pub band: [f32; BANDS],
    peak: f32,
    phase: [f32; BANDS],
    pulse: Vec<(usize, f32, f32)>, // wire, position, speed
    wave: Vec<f32>,
    day: f32,
    rng: Rng,
    time: f32,
}

impl Wires {
    pub fn new() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(N),
            band: [0.0; BANDS],
            peak: 0.05,
            phase: [0.0; BANDS],
            pulse: vec![],
            wave: vec![0.0; 256],
            day: 0.0,
            rng: Rng(7),
            time: 0.0,
        }
    }

    pub fn step(&mut self, s: &Scope, playing: bool, dt: f32) {
        let dt = dt.min(0.1);
        self.time += dt;
        self.day += (f32::from(playing) - self.day) * (dt * 1.6).min(1.0);
        let mut now = [0.0f32; BANDS];
        if playing {
            let x = s.last(N);
            let mut b: Vec<Complex32> = x.iter().enumerate().map(|(i, v)| Complex32::new(v * (0.5 - 0.5 * (2.0 * PI * i as f32 / N as f32).cos()), 0.0)).collect();
            self.fft.process(&mut b);
            let hz = s.rate.load(Relaxed) as f32 / N as f32;
            const EDGE: [f32; BANDS + 1] = [30.0, 90.0, 200.0, 450.0, 1100.0, 2600.0, 6000.0, 15000.0];
            for (k, v) in now.iter_mut().enumerate() {
                let (a, z) = ((EDGE[k] / hz).max(1.0) as usize, ((EDGE[k + 1] / hz) as usize).min(N / 2));
                let z = z.max(a + 1);
                let e: f32 = b[a..z].iter().map(|c| c.norm_sqr()).sum::<f32>() / N as f32;
                // high frequencies are naturally quieter, so even them out
                *v = e.sqrt() * (1.0 + k as f32 * 0.55);
            }
            self.wave = x[N - 1024..].chunks(4).map(|c| c.iter().sum::<f32>() / 4.0).collect();
            let top = now.iter().fold(0.0f32, |a, b| a.max(*b));
            self.peak = top.max(self.peak * (1.0 - dt * 0.25)).max(0.02);
        }
        for k in 0..BANDS {
            let v = (now[k] / self.peak).min(1.0);
            let old = self.band[k];
            if v > old + 0.3 && v > 0.6 && self.pulse.len() < 24 {
                self.pulse.push((k, 0.0, 0.35 + self.rng.f() * 0.35));
            }
            self.band[k] = if v > old { old + (v - old) * (dt * 28.0).min(1.0) } else { old + (v - old) * (dt * 5.0).min(1.0) };
            self.phase[k] = (self.phase[k] + dt * (9.0 + k as f32 * 5.0)) % (2000.0 * PI);
        }
        for p in &mut self.pulse {
            p.1 += p.2 * dt;
        }
        self.pulse.retain(|p| p.1 < 1.0);
    }

    pub fn paint(&self, p: &Painter, r: Rect, noise: bool) {
        let p = p.with_clip_rect(r.intersect(p.clip_rect()));
        let mix = |a: [u8; 3], b: [u8; 3]| {
            let f = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * self.day) as u8;
            Color32::from_rgb(f(0), f(1), f(2))
        };
        // washed-out sky; night when there is no music
        let sky = [(0.0, mix([24, 20, 34], [126, 117, 146])), (0.55, mix([38, 31, 48], [188, 176, 188])), (1.0, mix([58, 40, 56], [222, 208, 200]))];
        let mut m = Mesh::default();
        for (y, c) in sky {
            let y = r.top() + r.height() * y;
            m.colored_vertex(pos2(r.left(), y), c);
            m.colored_vertex(pos2(r.right(), y), c);
        }
        for i in [0u32, 2] {
            m.add_triangle(i, i + 1, i + 2);
            m.add_triangle(i + 1, i + 3, i + 2);
        }
        p.add(Shape::mesh(m));

        let (w, h) = (r.width(), r.height());
        let k = (h / 260.0).clamp(0.6, 2.6);
        let dark = mix([10, 8, 14], [28, 20, 32]);
        let bass = self.band[0].max(self.band[1]);

        // distant roofs
        let mut g = Rng(41);
        let far = mix([30, 24, 38], [150, 136, 150]);
        let mut x = r.left() - 20.0;
        while x < r.right() {
            let (bw, bh) = ((30.0 + g.f() * 60.0) * k, (18.0 + g.f() * 34.0) * k);
            p.rect_filled(Rect::from_min_max(pos2(x, r.bottom() - bh - 14.0 * k), pos2(x + bw, r.bottom())), 0.0, far);
            x += bw;
        }

        // poles
        let gap = (430.0 * k).min(w * 0.62);
        let start = r.left() + w * 0.86;
        let n = (w / gap) as i32 + 2;
        let pole = |i: i32| pos2(start - i as f32 * gap, r.top());
        let arm = |i: i32, wire: usize| -> Pos2 {
            // three crossarms: three wires on the top and middle ones, a cable on the bottom one
            let (row, col) = (wire / 3, wire % 3);
            let y = h * [0.17, 0.31, 0.46][row];
            let dx = if row == 2 { -5.0 } else { [-34.0, 14.0, 34.0][col] };
            pole(i) + vec2(dx * k, y)
        };
        let near = mix([16, 12, 22], [44, 33, 50]);

        // wires
        for wire in 0..BANDS {
            let band = BANDS - 1 - wire;
            let amp = self.band[band] * [15.0, 13.0, 11.0, 9.0, 7.0, 6.0, 5.0][band] * k;
            let modes = 1.0 + band as f32 * 1.6;
            let ph = self.phase[band];
            let sag = h * (0.10 + 0.035 * (wire % 3) as f32);
            let th = if wire == 6 { 2.6 } else { 1.25 } * k.min(1.6);
            let at = |a: Pos2, b: Pos2, t: f32, i: i32| {
                let mut q = a + (b - a) * t;
                q.y += sag * 4.0 * t * (1.0 - t);
                let env = (PI * t).sin();
                q.y += amp * env * ((modes * PI * t).sin() * ph.cos() * 0.7 + ((modes + 1.0) * PI * t).sin() * (ph * 1.31 + i as f32).cos() * 0.5);
                if wire == 6 {
                    // the thick cable draws the sound wave itself
                    let f = t * (self.wave.len() - 1) as f32;
                    let j = (f as usize).min(self.wave.len() - 2);
                    let v = self.wave[j] + (self.wave[j + 1] - self.wave[j]) * (f - j as f32);
                    q.y += v * env * 26.0 * k * self.day;
                }
                q
            };
            for i in -1..n {
                let (a, b) = (arm(i + 1, wire), arm(i, wire));
                if b.x < r.left() || a.x > r.right() {
                    continue;
                }
                let steps = 96;
                let pts: Vec<Pos2> = (0..=steps).map(|s| at(a, b, s as f32 / steps as f32, i)).collect();
                p.add(Shape::line(pts, Stroke::new(th, near)));
            }
            for (_, t, _) in self.pulse.iter().filter(|x| BANDS - 1 - x.0 == wire) {
                let x = r.left() + w * t;
                let i = ((start - x) / gap).floor() as i32;
                let (a, b) = (arm(i + 1, wire), arm(i, wire));
                let q = at(a, b, ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0), i);
                p.circle_filled(q, 5.5 * k.min(1.5), RED.gamma_multiply(0.28));
                p.circle_filled(q, 2.2 * k.min(1.5), RED);
            }
        }
        for i in -1..n {
            let b = pole(i);
            let s = |t: f32| Stroke::new(t * k, near);
            p.line_segment([pos2(b.x, r.top() + h * 0.09), pos2(b.x + 2.0 * k, r.bottom())], s(6.0));
            for (y, a, z) in [(0.17, -42.0, 42.0), (0.31, -42.0, 42.0), (0.46, -14.0, 10.0)] {
                let y = r.top() + h * y + 5.0 * k;
                p.line_segment([pos2(b.x + a * k, y), pos2(b.x + z * k, y)], s(3.2));
            }
            for wire in 0..6 {
                let q = arm(i, wire);
                p.line_segment([q, q + vec2(0.0, 5.0 * k)], s(3.4));
            }
            // transformer
            let t = Rect::from_min_size(pos2(b.x + 5.0 * k, r.top() + h * 0.4), vec2(17.0, 30.0) * k);
            p.rect_filled(t, 3.0 * k, near);
            p.line_segment([pos2(b.x, t.top() + 6.0 * k), pos2(t.left(), t.top() + 6.0 * k)], s(2.0));
        }

        // nearby roofs: solid shadow with red blotches inside
        let mut g = Rng(97);
        let mut tops = vec![];
        let mut x = r.left() - 30.0;
        while x < r.right() {
            let bw = (90.0 + g.f() * 130.0) * k;
            let y = r.bottom() - (16.0 + g.f() * 26.0) * k;
            let ridge = y - (g.f() * 18.0) * k;
            let v = vec![pos2(x, r.bottom() + 2.0), pos2(x, y), pos2(x + bw * 0.5, ridge), pos2(x + bw + 1.0, y), pos2(x + bw + 1.0, r.bottom() + 2.0)];
            p.add(Shape::convex_polygon(v, dark, Stroke::NONE));
            tops.push((x, bw, y));
            if g.f() > 0.45 {
                let ax = x + bw * (0.2 + g.f() * 0.5);
                p.line_segment([pos2(ax, y), pos2(ax, y - 30.0 * k)], Stroke::new(1.2 * k, dark));
                for j in 0..4 {
                    let yy = y - (30.0 - j as f32 * 4.0) * k;
                    p.line_segment([pos2(ax - (4.0 + j as f32) * k, yy), pos2(ax + (4.0 + j as f32) * k, yy)], Stroke::new(1.0 * k, dark));
                }
            }
            x += bw;
        }
        for _ in 0..(w / 2.6) as usize {
            let (i, u, v, s) = (g.f(), g.f(), g.f(), g.f());
            let (x, bw, y) = tops[(i * tops.len() as f32) as usize % tops.len()];
            let q = pos2(x + bw * u, y + 5.0 * k + (r.bottom() - y) * v);
            let a = 0.05 + 0.10 * s + 0.30 * bass * s;
            p.circle_filled(q, (0.7 + 6.0 * s * s * s) * k, Color32::from_rgb(140, 26, 48).gamma_multiply(a));
        }

        if noise {
            scanlines(&p, r, 22);
            // rolling bar, as when filming a screen
            let y = r.top() + (self.time * 0.09).fract() * (h + 80.0) - 40.0;
            p.rect_filled(Rect::from_min_max(pos2(r.left(), y), pos2(r.right(), y + 34.0)), 0.0, Color32::from_white_alpha(5));
        }
    }
}
