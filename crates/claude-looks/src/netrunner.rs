//! The woman of "Night City": a netrunner with long hair, drawn by code. In 3D her face is a surface with depth that is lit
//! and turns; flat she is an illustration of the same lines. `x` to the right, `y` down, `z` to who looks; 1 is half her place.

use crate::vector::{Drawing, shine};
use egui::{Color32, Pos2, Vec2, vec2};

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let n = ((x - from) / (to - from)).clamp(0.0, 1.0);
    n * n * (3.0 - 2.0 * n)
}

fn noise(a: u32, b: u32) -> f32 {
    let n = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA6B);
    let n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((n ^ (n >> 13)) & 0xFFFF) as f32 / 65535.0
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn clear(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

/// A smooth line through these points, with `steps` pieces between two of them.
fn spline(p: &[[f32; 2]], steps: usize) -> Vec<[f32; 2]> {
    let last = p.len() - 1;
    let mut all = Vec::with_capacity(last * steps + 1);
    for i in 0..last {
        let [a, b, c, d] = [p[i.saturating_sub(1)], p[i], p[i + 1], p[(i + 2).min(last)]];
        for n in 0..steps {
            let t = n as f32 / steps as f32;
            all.push(std::array::from_fn(|k| {
                0.5 * (2.0 * b[k]
                    + (c[k] - a[k]) * t
                    + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * t * t
                    + (3.0 * b[k] - a[k] - 3.0 * c[k] + d[k]) * t * t * t)
            }));
        }
    }
    all.push(p[last]);
    all
}

/// Half the width of her face at each height: a full forehead, soft cheeks and a small chin.
const OUTLINE: [[f32; 2]; 12] = [
    [-0.64, 0.0],
    [-0.6, 0.19],
    [-0.48, 0.31],
    [-0.28, 0.365],
    [-0.08, 0.365],
    [0.07, 0.345],
    [0.2, 0.3],
    [0.31, 0.235],
    [0.4, 0.162],
    [0.458, 0.108],
    [0.49, 0.06],
    [0.502, 0.0],
];
const CHIN: f32 = 0.502;
const CROWN: f32 = -0.64;

fn half_width(y: f32) -> f32 {
    let all = spline(&OUTLINE, 6);
    let n = all.partition_point(|p| p[0] < y).clamp(1, all.len() - 1);
    let (a, b) = (all[n - 1], all[n]);
    a[1] + (b[1] - a[1]) * ((y - a[0]) / (b[0] - a[0]).max(1e-6)).clamp(0.0, 1.0)
}

/// How far the skin comes to the front.
fn depth(x: f32, y: f32) -> f32 {
    let bump = |cx: f32, cy: f32, sx: f32, sy: f32| (-((x - cx) / sx).powi(2) - ((y - cy) / sy).powi(2)).exp();
    let round = (1.0 - (x / 0.43).powi(2) - ((y + 0.06) / 0.7).powi(2)).max(0.0).sqrt();
    // The bridge of the nose grows down to its small tip.
    let along = smooth(-0.1, 0.17, y) * (1.0 - smooth(0.175, 0.235, y));
    let nose = 0.062 * along * (-(x / 0.038).powi(2)).exp() + 0.028 * bump(0.0, 0.17, 0.045, 0.035);
    let eyes = bump(0.17, -0.02, 0.095, 0.065) + bump(-0.17, -0.02, 0.095, 0.065);
    let cheeks = bump(0.23, 0.1, 0.11, 0.1) + bump(-0.23, 0.1, 0.11, 0.1);
    let lips = bump(0.0, 0.305, 0.09, 0.04);
    0.4 * round + nose - 0.045 * eyes + 0.022 * cheeks + 0.032 * lips + 0.028 * bump(0.0, 0.45, 0.09, 0.06)
        + 0.012 * bump(0.0, -0.13, 0.25, 0.05)
}

/// How she is seen.
#[derive(Clone, Copy)]
pub struct View {
    pub middle: Pos2,
    pub size: f32,
    /// To the right and down, from -1 to 1.
    pub turn: Vec2,
    pub gaze: Vec2,
    /// The eyes and the mouth, 0 to 1.
    pub open: f32,
    pub mouth: f32,
    pub flat: bool,
    /// For her hair.
    pub t: f32,
}

impl View {
    /// `much`: how much of the turn of her head this part takes.
    fn turned(&self, [x, y, z]: [f32; 3], much: f32) -> [f32; 3] {
        if self.flat {
            return [x + 0.025 * much * self.turn.x, y + 0.015 * much * self.turn.y, z];
        }
        let (sin, cos) = (self.turn.x * 0.36 * much).sin_cos();
        let (x, z) = (x * cos + z * sin, z * cos - x * sin);
        let (down, level) = (self.turn.y * 0.2 * much).sin_cos();
        let y = y - 0.15;
        [x, 0.15 + y * level + z * down, z * level - y * down]
    }

    fn see(&self, v: [f32; 3], much: f32) -> Pos2 {
        let [x, y, z] = self.turned(v, much);
        let near = if self.flat { 1.0 } else { 1.0 / (1.0 - 0.1 * z) };
        self.middle + vec2(x, y) * near * self.size
    }

    /// A point on her skin, `above` it.
    fn skin(&self, x: f32, y: f32, above: f32) -> Pos2 {
        self.see([x, y, depth(x, y) + above], 1.0)
    }
}

/// The colour of her skin at a point, with the light on it.
fn skin_color(view: &View, x: f32, y: f32) -> Color32 {
    let (fair, warm, shade) = (rgb(255, 224, 208), rgb(236, 178, 166), rgb(150, 90, 126));
    // Under the hair and at the sides it is darker.
    let side = (x.abs() / half_width(y).max(0.05)).min(1.0);
    let under_hair = 1.0 - smooth(-0.52, -0.36, y - 0.5 * x.abs() * x.abs());
    if view.flat {
        let mut c = fair.lerp_to_gamma(warm, 0.7 * smooth(0.6, 1.0, side) + 0.25 * smooth(0.25, 0.5, y));
        c = c.lerp_to_gamma(shade, 0.35 * under_hair);
        return c.lerp_to_gamma(rgb(255, 70, 190), 0.3 * smooth(0.88, 1.0, side) * f32::from(x > 0.0));
    }
    let e = 0.012;
    let (dx, dy) = ((depth(x + e, y) - depth(x - e, y)) / (2.0 * e), (depth(x, y + e) - depth(x, y - e)) / (2.0 * e));
    let n = view.turned([-dx, -dy, 1.0], 1.0);
    // The turn moves the point it turns around, not a direction.
    let o = view.turned([0.0, 0.0, 0.0], 1.0);
    let n: [f32; 3] = std::array::from_fn(|k| n[k] - o[k]);
    let long = n.iter().map(|k| k * k).sum::<f32>().sqrt().max(1e-6);
    let [nx, ny, nz] = n.map(|k| k / long);
    // From above, a little from the left.
    let key = (-0.34 * nx - 0.5 * ny + 0.8 * nz).max(0.0);
    let light = (0.24 + 0.9 * key).min(1.0);
    let c = shade.lerp_to_gamma(warm, smooth(0.35, 0.7, light)).lerp_to_gamma(fair, smooth(0.65, 0.97, light));
    let c = c.lerp_to_gamma(shade, 0.35 * under_hair);
    // Neon from both sides.
    let rim = (1.0 - nz).clamp(0.0, 1.0).powf(1.5) * smooth(0.5, 0.92, side);
    c.lerp_to_gamma(rgb(255, 60, 180), (1.6 * rim * smooth(0.0, 0.5, nx)).min(0.85))
        .lerp_to_gamma(rgb(60, 220, 255), (1.5 * rim * smooth(0.0, 0.5, -nx)).min(0.75))
}

struct Pen<'a> {
    d: &'a mut Drawing,
    view: View,
}

impl Pen<'_> {
    /// A line of changing width, with soft edges: where, how wide (in her parts), which colour.
    fn ribbon(&mut self, points: &[(Pos2, f32, Color32)]) {
        if points.len() < 2 {
            return;
        }
        let soft = self.d.soft();
        let last = points.len() - 1;
        let mut all = Vec::with_capacity(points.len() * 4);
        for (n, &(p, wide, color)) in points.iter().enumerate() {
            let way = (points[(n + 1).min(last)].0 - points[n.saturating_sub(1)].0).normalized().rot90();
            let wide = wide * self.view.size;
            let (inside, outside) = ((wide - soft).max(0.0) / 2.0, (wide + soft) / 2.0);
            let color = color.gamma_multiply((wide / soft).min(1.0));
            for (off, s) in [(-outside, 0.0), (-inside, 1.0), (inside, 1.0), (outside, 0.0)] {
                all.push((p + way * off, color.gamma_multiply(s)));
            }
        }
        self.d.sheet(4, all.into_iter());
    }

    /// What lies between two lines of as many points, in `rows` steps from one to the other, with a soft rim.
    fn between(&mut self, a: &[Pos2], b: &[Pos2], rows: usize, color: impl Fn(usize, f32) -> Color32) {
        let n = a.len();
        let all: Vec<_> = (0..=rows)
            .flat_map(|r| {
                let f = r as f32 / rows as f32;
                (0..n).map(move |k| (r, f, k))
            })
            .map(|(_, f, k)| (a[k] + (b[k] - a[k]) * f, color(k, f)))
            .collect();
        self.d.sheet(n, all.into_iter());
        for (line, f) in [(a, 0.0), (b, 1.0)] {
            let edge: Vec<_> = (0..n).map(|k| (line[k], self.d.soft() / self.view.size, color(k, f))).collect();
            self.ribbon(&edge);
        }
    }

    /// Light or shade that gets less to the outside.
    fn soft_spot(&mut self, x: f32, y: f32, (wide, high): (f32, f32), color: Color32) {
        const ROUND: usize = 24;
        let points: Vec<_> = [0.0, 0.45, 0.75, 1.0]
            .into_iter()
            .flat_map(|r: f32| {
                (0..=ROUND).map(move |n| {
                    let (sin, cos) = (n as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos();
                    (r, x + cos * wide * r, y + sin * high * r)
                })
            })
            .map(|(r, x, y)| (self.view.skin(x, y, 0.004), clear(color, (1.0 - r * r).powi(2))))
            .collect();
        self.d.sheet(ROUND + 1, points.into_iter());
    }

    /// A line on her skin.
    fn on_skin(&mut self, points: &[[f32; 2]], wide: f32, color: Color32) {
        let all = spline(points, 8);
        let last = (all.len() - 1) as f32;
        let all: Vec<_> = (all.iter().enumerate())
            .map(|(n, p)| {
                let end = (std::f32::consts::PI * n as f32 / last).sin().max(0.0).powf(0.45);
                (self.view.skin(p[0], p[1], 0.012), wide * end, color)
            })
            .collect();
        self.ribbon(&all);
    }
}

/// How deep a lock of hair is where it is, and how much of the turn it takes.
fn lock_point(x: f32, y: f32, layer: f32) -> ([f32; 3], f32) {
    // It hangs free below her chin, and stays with her shoulders there.
    let free = smooth(0.3, 0.9, y);
    let z = if layer < 0.0 { layer } else { depth(x.clamp(-0.34, 0.34), y.clamp(-0.55, 0.3)) * 0.72 + layer };
    ([x, y, z], 1.0 - 0.72 * free)
}

fn hair_color(along: f32, y: f32, own: f32) -> Color32 {
    let (root, mid, tip) = (rgb(34, 10, 52), rgb(112, 30, 118), rgb(236, 62, 170));
    let c = root.lerp_to_gamma(mid, smooth(0.05, 0.55, along)).lerp_to_gamma(tip, smooth(0.5, 1.0, along));
    // A band of shine round her head.
    let shine = (1.0 - ((y + 0.47) / 0.085).abs()).max(0.0) * 0.5 + (1.0 - ((y - 0.34) / 0.12).abs()).max(0.0) * 0.22;
    c.lerp_to_gamma(rgb(255, 178, 236), shine * own)
}

/// One lock: `path` is its middle, `wide` its width at the widest. `n` gives it its own shade, sway and strands.
fn lock(pen: &mut Pen, path: &[[f32; 2]], wide: f32, layer: f32, n: u32, strands: u32, dim: f32) {
    let line = spline(path, 12);
    let last = (line.len() - 1) as f32;
    let view = pen.view;
    let at = |k: usize, side: f32| {
        let along = k as f32 / last;
        let [x, y] = line[k];
        let sway = (view.t * 1.3 + y * 3.4 + noise(n, 3) * 6.0).sin() * 0.014 * smooth(-0.2, 0.9, y);
        let before = line[k.saturating_sub(1)];
        let after = line[(k + 1).min(line.len() - 1)];
        let way = vec2(after[0] - before[0], after[1] - before[1]).normalized().rot90();
        // Full in the middle, fine at the tip.
        let full = (0.35 + 0.65 * smooth(0.0, 0.3, along)) * (1.0 - smooth(0.62, 1.0, along) * 0.94);
        let (v, much) = lock_point(x + sway + way.x * side * wide * full / 2.0, y + way.y * side * wide * full / 2.0, layer);
        (view.see(v, much), along, y, full)
    };
    let cross: &[(f32, f32)] = &[(-1.0, 0.5), (-0.5, 0.9), (0.0, 1.12), (0.5, 0.82), (1.0, 0.45)];
    let shade = |side: f32, by: f32, k: usize| {
        let (p, along, y, _) = at(k, side);
        let c = hair_color(along, y, by);
        (p, Color32::BLACK.lerp_to_gamma(c, by.min(1.0) * dim))
    };
    let all: Vec<_> = (0..line.len())
        .flat_map(|k| {
            let soft = pen.d.soft();
            let (first, _) = shade(-1.0, 0.5, k);
            let (end, _) = shade(1.0, 0.45, k);
            let out = (first - end).normalized() * soft;
            let mut row = vec![(first + out, Color32::TRANSPARENT)];
            row.extend(cross.iter().map(|&(side, by)| shade(side, by, k)));
            row.push((end - out, Color32::TRANSPARENT));
            row
        })
        .collect();
    pen.d.sheet(cross.len() + 2, all.into_iter());
    // Single hairs of light and of dark on it.
    for s in 0..strands {
        let side = -0.85 + 1.7 * (s as f32 + noise(n, s + 20) * 0.6) / strands as f32;
        let (from, to) = (noise(n, s + 40) * 0.25, 0.75 + noise(n, s + 60) * 0.3);
        let bright = noise(n, s + 80);
        let points: Vec<_> = (0..line.len())
            .filter(|k| (from..=to).contains(&(*k as f32 / last)))
            .map(|k| {
                let (p, along, y, full) = at(k, side * (1.0 + 0.15 * (k as f32 / last * 9.0 + bright * 6.0).sin()));
                let end = (std::f32::consts::PI * ((along - from) / (to - from).max(0.01)).clamp(0.0, 1.0)).sin();
                let c = if bright > 0.4 {
                    hair_color(along, y, 1.0).lerp_to_gamma(rgb(255, 170, 240), 0.35)
                } else {
                    rgb(24, 6, 38)
                };
                (p, 0.0045 * full, clear(c, end.max(0.0) * 0.85 * dim))
            })
            .collect();
        pen.ribbon(&points);
    }
}

/// The hair behind her: one mass that falls over her shoulders, with locks on it.
fn hair_behind(pen: &mut Pen) {
    let right = spline(
        &[[0.0, -0.79], [0.27, -0.73], [0.45, -0.53], [0.5, -0.22], [0.52, 0.1], [0.62, 0.4], [0.66, 0.68], [0.58, 0.96]],
        10,
    );
    let view = pen.view;
    let side = |s: f32| -> Vec<Pos2> {
        right
            .iter()
            .map(|p| {
                let sway = (view.t * 1.1 + p[1] * 3.0 + s).sin() * 0.018 * smooth(0.0, 0.9, p[1]);
                let (v, much) = lock_point(s * p[0] + sway, p[1], -0.22);
                view.see(v, much)
            })
            .collect()
    };
    let (a, b) = (side(-1.0), side(1.0));
    let ys: Vec<f32> = right.iter().map(|p| p[1]).collect();
    pen.between(&a, &b, 14, |k, f| {
        let edge = (2.0 * f - 1.0).abs();
        let c = hair_color(smooth(-0.6, 1.1, ys[k]), ys[k], 0.4);
        Color32::BLACK.lerp_to_gamma(c, 0.38 + 0.42 * edge * edge)
    });
    for (n, s) in [-1.0_f32, 1.0].into_iter().enumerate() {
        let n = n as u32 * 10;
        let m = |p: &[[f32; 2]]| p.iter().map(|p| [s * p[0], p[1]]).collect::<Vec<_>>();
        lock(pen, &m(&[[0.1, -0.74], [0.38, -0.55], [0.47, -0.16], [0.46, 0.24], [0.59, 0.56], [0.54, 0.97]]), 0.17, -0.18, n + 1, 5, 0.72);
        lock(pen, &m(&[[0.18, -0.6], [0.4, -0.28], [0.35, 0.18], [0.46, 0.5], [0.4, 0.78], [0.48, 0.99]]), 0.14, -0.14, n + 2, 5, 0.66);
        lock(pen, &m(&[[0.28, -0.3], [0.31, 0.2], [0.25, 0.46], [0.32, 0.7], [0.26, 0.93]]), 0.13, -0.1, n + 3, 4, 0.55);
    }
}

/// Neck, shoulders and the high collar.
fn body(pen: &mut Pen) {
    let view = pen.view;
    let lines = |half: &[[f32; 2]], z: f32, much: f32| {
        let right = spline(half, 8);
        let see = |s: f32| right.iter().map(|p| view.see([s * p[0], p[1], z], much)).collect::<Vec<_>>();
        (see(-1.0), see(1.0), right)
    };
    let (a, b, neck) = lines(&[[0.125, 0.24], [0.105, 0.44], [0.115, 0.6], [0.17, 0.74], [0.2, 0.86]], 0.06, 0.45);
    pen.between(&a, &b, 10, |k, f| {
        let y = neck[k][1];
        let edge = (2.0 * f - 1.0).abs().powi(2);
        let (fair, shade) = (rgb(240, 190, 176), rgb(112, 62, 108));
        // The shadow of her chin lies on it.
        let c = fair.lerp_to_gamma(shade, (1.0 - smooth(0.46, 0.66, y - 0.06 * edge)).max(0.7 * edge));
        c.lerp_to_gamma(rgb(255, 60, 180), 0.5 * edge * f32::from(f > 0.5))
    });
    // Shoulders.
    let (a, b, all) = lines(&[[0.14, 0.66], [0.24, 0.74], [0.45, 0.8], [0.6, 0.9], [0.66, 0.995]], 0.02, 0.15);
    let low: Vec<Pos2> = all.iter().map(|p| view.see([-p[0], 0.995, 0.02], 0.15)).collect();
    let low_r: Vec<Pos2> = all.iter().map(|p| view.see([p[0], 0.995, 0.02], 0.15)).collect();
    let jacket = |k: usize, f: f32| rgb(52, 34, 74).lerp_to_gamma(rgb(14, 8, 24), f + 0.3 * k as f32 / all.len() as f32);
    pen.between(&a, &low, 6, jacket);
    pen.between(&b, &low_r, 6, jacket);
    let middle: Vec<Pos2> = [0.66, 0.995].iter().flat_map(|y| [view.see([-0.14, *y, 0.03], 0.15), view.see([0.14, *y, 0.03], 0.15)]).collect();
    pen.between(&middle[0..2], &middle[2..4], 6, |_, f| rgb(46, 28, 66).lerp_to_gamma(rgb(14, 8, 24), f));
    for s in [-1.0_f32, 1.0] {
        let p = |x: f32, y: f32, z: f32| view.see([s * x, y, z], 0.3);
        // The collar stands up beside her neck, open in front.
        let outer = spline(&[[0.135, 0.54], [0.2, 0.63], [0.235, 0.76], [0.17, 0.93]], 8);
        let inner = spline(&[[0.1, 0.64], [0.092, 0.72], [0.066, 0.82], [0.02, 0.9]], 8);
        let a: Vec<_> = outer.iter().map(|q| p(q[0], q[1], 0.1)).collect();
        let b: Vec<_> = inner.iter().map(|q| p(q[0], q[1], 0.17)).collect();
        pen.between(&a, &b, 5, |k, f| {
            let c = rgb(66, 44, 96).lerp_to_gamma(rgb(20, 12, 34), smooth(0.0, 1.0, k as f32 / 24.0));
            c.lerp_to_gamma(rgb(110, 76, 150), (1.0 - f) * 0.4)
        });
        let edge = |all: &[Pos2], wide: f32, color: Color32| all.iter().map(|q| (*q, wide, color)).collect::<Vec<_>>();
        pen.ribbon(&edge(&a, 0.014, rgb(248, 230, 50)));
        pen.ribbon(&edge(&b, 0.01, rgb(90, 230, 250)));
        // Seams and small lights on the shoulders.
        let seam = spline(&[[0.23, 0.8], [0.34, 0.86], [0.4, 0.99]], 8);
        let seam: Vec<_> = seam.iter().map(|q| (p(q[0], q[1], 0.06), 0.008, rgb(150, 60, 150))).collect();
        pen.ribbon(&seam);
        for (n, y) in [0.885, 0.915, 0.945].into_iter().enumerate() {
            let lit = 0.45 + 0.55 * (view.t * 2.0 - n as f32).sin().max(0.0);
            let x = 0.44 + 0.02 * n as f32;
            pen.ribbon(&[(p(x, y, 0.06), 0.012, clear(rgb(90, 230, 250), lit)), (p(x + 0.06, y + 0.01, 0.06), 0.012, clear(rgb(90, 230, 250), lit))]);
        }
    }
}

/// Her face, its far parts first.
fn face(pen: &mut Pen) {
    const ROWS: usize = 56;
    const COLUMNS: usize = 30;
    let view = pen.view;
    let soft = view.size.recip() * pen.d.soft();
    let mut points = Vec::new();
    for r in 0..=ROWS {
        let f = r as f32 / ROWS as f32;
        // Finer at the ends, where the outline bends.
        let y = CROWN + (CHIN - CROWN) * (0.5 - 0.5 * (f * std::f32::consts::PI).cos()) ;
        let half = half_width(y);
        for c in 0..=COLUMNS + 2 {
            let u = ((c as f32 - 1.0) / COLUMNS as f32 * 2.0 - 1.0).clamp(-1.0, 1.0);
            // Finer at the sides.
            let x = half * (u * std::f32::consts::FRAC_PI_2).sin();
            let rim = c == 0 || c == COLUMNS + 2;
            let color = if rim { Color32::TRANSPARENT } else { skin_color(&view, x, y) };
            let x = if rim { x + soft * u.signum() } else { x };
            points.push((view.skin(x, y, 0.0), color));
        }
    }
    // From the side that is turned away.
    let wide = COLUMNS + 3;
    if view.turn.x > 0.0 {
        pen.d.sheet(wide, points.into_iter());
    } else {
        let flipped: Vec<_> = points.chunks(wide).flat_map(|row| row.iter().rev().copied()).collect();
        pen.d.sheet(wide, flipped.into_iter());
    }
}

/// One eye. `s`: -1 left of who looks, 1 right.
fn eye(pen: &mut Pen, s: f32, iris_color: Color32) {
    let view = pen.view;
    let (cx, cy) = (0.168 * s, -0.018);
    let open = view.open.clamp(0.0, 1.12);
    const N: usize = 24;
    // `k` from the inner corner (-1) to the outer one (1), which is a little higher.
    let x = |k: f32| cx + 0.108 * k * s;
    let tilt = |k: f32| -0.017 * k;
    let bow = |k: f32, p: f32| (1.0 - k * k).max(0.0).powf(p);
    let low = move |k: f32| cy + tilt(k) + 0.043 * bow(k, 0.85);
    // Closed, it lies in a soft bow near the lower lid.
    let up = move |k: f32| {
        let up = cy + tilt(k) - 0.057 * bow(k, 0.72) * (1.0 - 0.1 * k);
        let shut = cy + tilt(k) + 0.026 * bow(k, 0.9);
        shut + (up - shut) * open
    };
    let ks: Vec<f32> = (0..=N).map(|n| n as f32 / N as f32 * 2.0 - 1.0).collect();
    let on = |f: &dyn Fn(f32) -> f32| ks.iter().map(|k| view.skin(x(*k), f(*k), 0.01)).collect::<Vec<_>>();
    // Colour above it.
    pen.soft_spot(cx + 0.015 * s, cy - 0.06, (0.15, 0.075), clear(rgb(214, 50, 150), 0.5));
    if open > 0.06 {
        let (a, b) = (on(&up), on(&low));
        pen.between(&a, &b, 4, |k, f| {
            let side = (k as f32 / N as f32 * 2.0 - 1.0).abs();
            rgb(246, 238, 246).lerp_to_gamma(rgb(162, 132, 176), (1.0 - smooth(0.0, 0.5, f)).max(0.6 * side * side))
        });
        // The iris: upright pieces, each cut to what the lids leave.
        let (ix, iy) = (cx + view.gaze.x * 0.034, cy + 0.004 + view.gaze.y * 0.012);
        let round = |pen: &mut Pen, rx: f32, ry: f32, color: &dyn Fn(f32, f32) -> Color32| {
            const C: usize = 22;
            let mut top = Vec::new();
            let mut bottom = Vec::new();
            for n in 0..=C {
                let px = ix + rx * -((n as f32 / C as f32) * std::f32::consts::PI).cos();
                let h = ry * (1.0 - ((px - ix) / rx).powi(2)).max(0.0).sqrt();
                let k = ((px - cx) / (0.108 * s)).clamp(-1.0, 1.0);
                let (from, to) = ((iy - h).max(up(k)), (iy + h).min(low(k)));
                let to = to.max(from);
                top.push((px, from));
                bottom.push((px, to));
            }
            let a: Vec<_> = top.iter().map(|p| view.skin(p.0, p.1, 0.012)).collect();
            let b: Vec<_> = bottom.iter().map(|p| view.skin(p.0, p.1, 0.012)).collect();
            pen.between(&a, &b, 6, |k, f| {
                let y = top[k].1 + (bottom[k].1 - top[k].1) * f;
                color((top[k].0 - ix) / rx, (y - iy) / ry)
            });
        };
        let deep = iris_color.lerp_to_gamma(rgb(20, 16, 70), 0.78);
        round(pen, 0.056, 0.058, &|dx, dy| {
            let far = (dx * dx + dy * dy).sqrt();
            let c = deep.lerp_to_gamma(iris_color, smooth(-0.35, 0.65, dy));
            let c = c.lerp_to_gamma(Color32::WHITE, 0.55 * smooth(0.35, 0.8, dy) * (1.0 - smooth(0.6, 0.85, far)));
            c.lerp_to_gamma(rgb(16, 8, 44), smooth(0.72, 0.98, far))
        });
        round(pen, 0.022, 0.025, &|_, _| rgb(10, 6, 30));
        // The light in it.
        for (dx, dy, r, a) in [(-0.019, -0.022, 0.017, 1.0), (0.021, 0.022, 0.0085, 0.85)] {
            let k = ((ix + dx - cx) / (0.108 * s)).clamp(-1.0, 1.0);
            if up(k) < iy + dy - r * 0.6 {
                let at = view.skin(ix + dx, iy + dy, 0.016);
                pen.d.disc(at, r * view.size, clear(Color32::WHITE, a));
            }
        }
        pen.d.glow(view.skin(ix, iy, 0.02), 0.11 * view.size, iris_color, 0.22 * open.min(1.0));
    }
    // The lashes: a full line above that ends in a wing, single ones at its end, and a fine line below.
    let dark = rgb(38, 8, 40);
    let lid: Vec<_> = ks.iter().map(|k| (view.skin(x(*k), up(*k), 0.016), 0.008 + 0.022 * smooth(-1.0, 0.7, *k), dark)).collect();
    pen.ribbon(&lid);
    let (ex, ey) = (x(1.0), up(1.0));
    let wing = spline(&[[ex - 0.012 * s, ey + 0.002], [ex + 0.022 * s, ey - 0.012], [ex + 0.048 * s, ey - 0.04]], 6);
    let last = (wing.len() - 1) as f32;
    let wing: Vec<_> = wing.iter().enumerate().map(|(n, p)| (view.skin(p[0], p[1], 0.016), 0.024 * (1.0 - n as f32 / last), dark)).collect();
    pen.ribbon(&wing);
    for (n, k) in [0.15_f32, 0.42, 0.66, 0.86].into_iter().enumerate() {
        let (px, py) = (x(k), up(k));
        let long = 0.022 + 0.006 * n as f32;
        let lash = spline(&[[px, py], [px + long * 0.35 * s, py - long * 0.75 * open.max(0.4)], [px + long * s, py - long * open.max(0.4)]], 5);
        let last = (lash.len() - 1) as f32;
        let lash: Vec<_> = lash.iter().enumerate().map(|(n, p)| (view.skin(p[0], p[1], 0.018), 0.009 * (1.0 - n as f32 / last), dark)).collect();
        pen.ribbon(&lash);
    }
    let under: Vec<_> = (ks.iter().enumerate())
        .map(|(n, k)| (view.skin(x(*k), low(*k) + 0.002, 0.012), 0.007 * smooth(0.3, 0.9, n as f32 / N as f32), clear(dark, 0.8)))
        .collect();
    pen.ribbon(&under);
    // The fold of the lid, and the brow.
    pen.on_skin(&[[x(-0.75), cy - 0.058], [x(0.05), cy - 0.082], [x(0.85), cy - 0.071]], 0.007, clear(rgb(140, 70, 120), 0.75));
    let brow = spline(&[[x(-1.0), cy - 0.128], [x(-0.35), cy - 0.142], [x(0.5), cy - 0.151], [x(1.22), cy - 0.122]], 10);
    let last = (brow.len() - 1) as f32;
    let brow: Vec<_> = (brow.iter().enumerate())
        .map(|(n, p)| {
            let f = n as f32 / last;
            (view.skin(p[0], p[1], 0.014), 0.023 * (1.0 - 0.8 * f) * (0.6 + 0.4 * smooth(0.0, 0.2, f)), rgb(78, 26, 80))
        })
        .collect();
    pen.ribbon(&brow);
}

fn nose(pen: &mut Pen) {
    let shade = rgb(166, 88, 120);
    if pen.view.flat {
        pen.on_skin(&[[0.012, 0.08], [0.034, 0.16], [0.018, 0.192]], 0.009, clear(shade, 0.7));
    } else {
        pen.soft_spot(0.035, 0.205, (0.04, 0.022), clear(shade, 0.45));
    }
    pen.on_skin(&[[-0.034, 0.188], [-0.022, 0.2], [-0.008, 0.196]], 0.01, clear(shade, 0.85));
    pen.on_skin(&[[0.008, 0.196], [0.022, 0.2], [0.034, 0.188]], 0.01, clear(shade, 0.85));
    pen.soft_spot(-0.008, 0.155, (0.022, 0.018), clear(Color32::WHITE, 0.7));
}

fn lips(pen: &mut Pen) {
    let view = pen.view;
    let open = view.mouth.clamp(0.0, 1.0) * 0.055;
    let y = 0.302;
    const WIDE: f32 = 0.106;
    const N: usize = 28;
    let ks: Vec<f32> = (0..=N).map(|n| n as f32 / N as f32 * 2.0 - 1.0).collect();
    let bow = |k: f32, p: f32| (1.0 - k * k).max(0.0).powf(p);
    // Where they meet, with the corners a little up.
    let seam = move |k: f32| y - 0.019 * k * k * k * k + 0.006 * bow(k, 1.0) - 0.006 * (-(k / 0.22).powi(2)).exp();
    let top = move |k: f32| {
        // Two small hills and the dip between them.
        let hills = 0.039 * bow(k, 0.9) - 0.012 * (-(k / 0.17).powi(2)).exp();
        seam(k) - hills.max(0.0)
    };
    let upper_low = move |k: f32| seam(k) - open * 0.25 * bow(k, 0.8);
    let lower_top = move |k: f32| seam(k) + open * 0.75 * bow(k, 0.8);
    let bottom = move |k: f32| lower_top(k) + 0.05 * bow(k, 0.75);
    let on = |f: &dyn Fn(f32) -> f32| ks.iter().map(|k| view.skin(WIDE * k, f(*k), 0.01)).collect::<Vec<_>>();
    pen.soft_spot(0.0, y + 0.075 + open * 0.75, (0.09, 0.03), clear(rgb(140, 66, 112), 0.4));
    if open > 0.004 {
        let (a, b) = (on(&upper_low), on(&lower_top));
        pen.between(&a, &b, 5, |_, f| rgb(60, 8, 38).lerp_to_gamma(rgb(150, 40, 76), smooth(0.55, 1.0, f)));
        // Her teeth.
        let teeth = move |k: f32| upper_low(k * 0.8) + (open * 0.28 * bow(k, 0.5));
        let (a, b): (Vec<_>, Vec<_>) = ks
            .iter()
            .map(|k| (view.skin(WIDE * 0.8 * k, upper_low(k * 0.8), 0.011), view.skin(WIDE * 0.8 * k, teeth(*k), 0.011)))
            .unzip();
        pen.between(&a, &b, 2, |_, _| rgb(236, 226, 238));
    }
    let (rose, dark, gloss) = (rgb(224, 60, 122), rgb(150, 28, 92), rgb(255, 186, 212));
    let (a, b) = (on(&top), on(&upper_low));
    pen.between(&a, &b, 5, |_, f| rose.lerp_to_gamma(dark, 0.25 + 0.55 * f));
    let (a, b) = (on(&lower_top), on(&bottom));
    pen.between(&a, &b, 8, |n, f| {
        let k = n as f32 / N as f32 * 2.0 - 1.0;
        let c = dark.lerp_to_gamma(rose, smooth(0.0, 0.45, f));
        let c = c.lerp_to_gamma(gloss, 0.65 * (-((f - 0.52) / 0.2).powi(2) - ((k + 0.18) / 0.42).powi(2)).exp());
        c.lerp_to_gamma(rgb(166, 44, 104), smooth(0.75, 1.0, f))
    });
    let line: Vec<_> = ks.iter().map(|k| (view.skin(WIDE * 1.04 * k, upper_low(*k), 0.014), 0.007 * bow(*k * 0.9, 0.3), rgb(110, 14, 66))).collect();
    pen.ribbon(&line);
    // The light on the upper one, and in the corners.
    for s in [-1.0, 1.0] {
        pen.on_skin(&[[s * 0.012, y - 0.036], [s * 0.035, y - 0.033], [s * 0.065, y - 0.018]], 0.006, clear(gloss, 0.7));
    }
    pen.d.disc(view.skin(-0.022, lower_top(-0.2) + 0.022, 0.02), 0.0085 * view.size, clear(Color32::WHITE, 0.85));
}

/// What a netrunner has under her skin and at her temple.
fn implants(pen: &mut Pen, light: Color32) {
    let view = pen.view;
    let dim = rgb(150, 84, 128);
    let seams: [&[[f32; 2]]; 3] = [
        &[[0.31, -0.11], [0.285, 0.03], [0.215, 0.115], [0.135, 0.13]],
        &[[0.285, 0.03], [0.29, 0.13], [0.23, 0.26], [0.13, 0.39]],
        &[[-0.33, 0.02], [-0.29, 0.16], [-0.2, 0.29]],
    ];
    for (n, seam) in seams.into_iter().enumerate() {
        pen.on_skin(seam, 0.007, clear(dim, 0.8));
        // A pulse of data runs along it.
        let line = spline(seam, 10);
        let head = (view.t * 0.45 + n as f32 * 0.37).fract() * 1.5 - 0.25;
        let last = (line.len() - 1) as f32;
        let all: Vec<_> = (line.iter().enumerate())
            .map(|(k, p)| {
                let near = (1.0 - (k as f32 / last - head).abs() / 0.28).max(0.0);
                (view.skin(p[0], p[1], 0.014), 0.0085, clear(light, 0.25 + 0.75 * near))
            })
            .collect();
        pen.ribbon(&all);
    }
    for (x, y) in [(0.135, 0.13), (0.13, 0.39), (-0.2, 0.29)] {
        let at = view.skin(x, y, 0.016);
        pen.d.disc(at, 0.012 * view.size, light);
        pen.d.glow(at, 0.045 * view.size, light, 0.4);
    }
}

/// The small unit at her temple, over her hair.
fn temple(pen: &mut Pen, light: Color32) {
    let view = pen.view;
    let (v, much) = lock_point(0.385, -0.02, 0.1);
    let at = view.see(v, much);
    let r = view.size;
    pen.d.glow(at, 0.13 * r, light, 0.3);
    pen.d.disc(at, 0.056 * r, rgb(30, 18, 46));
    pen.d.ring(at, 0.056 * r, 0.011 * r, rgb(248, 230, 50));
    for n in 0..3 {
        let from = view.t * 0.35 + n as f32 / 3.0;
        pen.d.arc(at, (0.026 * r, 0.04 * r), (from, from + 0.2), |_| light);
    }
    pen.d.disc(at, 0.012 * r, Color32::WHITE);
}

/// Her hair in front: the parting, the locks beside her face and the fringe across her forehead.
fn hair_front(pen: &mut Pen) {
    // The top of her head, down to where the fringe begins.
    let view = pen.view;
    let top = spline(&[[-0.45, -0.32], [-0.41, -0.57], [-0.22, -0.75], [0.04, -0.795], [0.27, -0.73], [0.43, -0.54], [0.45, -0.28]], 10);
    let under = spline(&[[-0.34, -0.16], [-0.31, -0.38], [-0.22, -0.48], [-0.12, -0.57], [0.06, -0.45], [0.27, -0.32], [0.355, -0.14]], 10);
    let see = |all: &[[f32; 2]]| {
        all.iter()
            .map(|p| {
                let (v, much) = lock_point(p[0], p[1], 0.07);
                view.see(v, much)
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (see(&top), see(&under));
    pen.between(&a, &b, 10, |k, f| {
        let y = top[k][1] + (under[k][1] - top[k][1]) * f;
        let across = k as f32 / (top.len() - 1) as f32;
        let c = hair_color(0.28 + 0.3 * (across - 0.4).abs() + 0.2 * f, y, 0.9);
        let streak = 0.82 + 0.18 * (across * 57.0 + f * 3.0).sin();
        Color32::BLACK.lerp_to_gamma(c, streak)
    });
    // Beside the face, on both sides.
    lock(pen, &[[-0.13, -0.7], [-0.36, -0.46], [-0.4, -0.1], [-0.355, 0.2], [-0.45, 0.48], [-0.34, 0.74], [-0.4, 0.97]], 0.175, 0.09, 31, 9, 1.0);
    lock(pen, &[[-0.2, -0.62], [-0.335, -0.33], [-0.325, 0.02], [-0.38, 0.28], [-0.27, 0.55], [-0.29, 0.8]], 0.085, 0.12, 32, 5, 0.92);
    lock(pen, &[[0.0, -0.75], [0.31, -0.6], [0.42, -0.28], [0.385, 0.08], [0.41, 0.36], [0.33, 0.62], [0.42, 0.97]], 0.17, 0.08, 33, 9, 1.0);
    lock(pen, &[[0.22, -0.6], [0.35, -0.34], [0.34, 0.0], [0.31, 0.22], [0.4, 0.5], [0.27, 0.8]], 0.075, 0.11, 34, 5, 0.9);
    // The fringe, swept from the parting to the side.
    lock(pen, &[[-0.13, -0.74], [0.03, -0.6], [0.18, -0.4], [0.3, -0.22], [0.37, -0.04], [0.43, 0.14]], 0.19, 0.115, 35, 10, 1.0);
    lock(pen, &[[-0.12, -0.73], [-0.04, -0.54], [0.06, -0.35], [0.19, -0.23], [0.34, -0.15]], 0.11, 0.13, 36, 6, 0.93);
    lock(pen, &[[-0.14, -0.74], [-0.24, -0.57], [-0.3, -0.36], [-0.34, -0.14], [-0.4, 0.06]], 0.14, 0.125, 37, 7, 0.96);
    // A streak of cyan.
    let streak = spline(&[[-0.15, -0.69], [-0.34, -0.45], [-0.375, -0.12], [-0.335, 0.18], [-0.42, 0.46], [-0.33, 0.72], [-0.36, 0.9]], 10);
    let last = (streak.len() - 1) as f32;
    for (off, wide, a) in [(0.0, 0.015, 0.8), (0.026, 0.005, 0.6)] {
        let all: Vec<_> = (streak.iter().enumerate())
            .map(|(n, p)| {
                let f = n as f32 / last;
                let sway = (view.t * 1.3 + p[1] * 3.4 + noise(31, 3) * 6.0).sin() * 0.014 * smooth(-0.2, 0.9, p[1]);
                let (v, much) = lock_point(p[0] + off + sway, p[1], 0.125);
                let end = (std::f32::consts::PI * f).sin().max(0.0).powf(0.6);
                (view.see(v, much), wide * end, clear(rgb(76, 232, 252), a * end))
            })
            .collect();
        pen.ribbon(&all);
    }
    // Loose hairs.
    for n in 0..14_u32 {
        let s = if n % 2 == 0 { -1.0 } else { 1.0 };
        let x = 0.3 + 0.2 * noise(n, 11);
        let path = spline(&[[s * 0.1, -0.77], [s * x, -0.5], [s * (x - 0.03), -0.05 + 0.3 * noise(n, 12)], [s * (x + 0.09 * (noise(n, 13) - 0.3)), 0.35 + 0.55 * noise(n, 14)]], 10);
        let last = (path.len() - 1) as f32;
        let all: Vec<_> = (path.iter().enumerate())
            .map(|(k, p)| {
                let sway = (view.t * 1.6 + p[1] * 4.0 + n as f32).sin() * 0.018 * smooth(-0.3, 0.8, p[1]);
                let (v, much) = lock_point(p[0] + sway, p[1], 0.11);
                (view.see(v, much), 0.0038, clear(rgb(206, 96, 196), 0.75 * (1.0 - k as f32 / last * 0.8)))
            })
            .collect();
        pen.ribbon(&all);
    }
}

/// All of her, `iris` the colour of her eyes and implants.
pub fn draw(d: &mut Drawing, view: View, iris: Color32) {
    let mut pen = Pen { d, view };
    hair_behind(&mut pen);
    body(&mut pen);
    face(&mut pen);
    for s in [-1.0, 1.0] {
        pen.soft_spot(0.215 * s, 0.115, (0.12, 0.075), clear(rgb(255, 84, 130), 0.3));
    }
    nose(&mut pen);
    lips(&mut pen);
    implants(&mut pen, iris);
    for s in [-1.0, 1.0] {
        eye(&mut pen, s, iris);
    }
    hair_front(&mut pen);
    temple(&mut pen, iris);
    // Light from her eyes on the air.
    let at = view.skin(0.0, 0.0, 0.1);
    pen.d.glow(at, 0.9 * view.size, shine(rgb(150, 60, 220), 1.0), 0.05);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn a_picture_of_her_is_small_enough_for_the_phone_and_stays_in_her_place() {
        for flat in [false, true] {
            for (turn, mouth) in [(vec2(-1.0, -1.0), 0.0), (vec2(1.0, 1.0), 1.0), (Vec2::ZERO, 0.3)] {
                let mut d = Drawing::new(2.0);
                let view = View { middle: pos2(0.0, 0.0), size: 100.0, turn, gaze: turn, open: 1.0, mouth, flat, t: 3.0 };
                draw(&mut d, view, rgb(110, 240, 250));
                assert!(d.mesh.is_valid() && d.mesh.vertices.iter().all(|v| v.pos.is_finite()));
                assert!(d.mesh.vertices.len() < 60_000, "{}", d.mesh.vertices.len());
                let seen = d.mesh.vertices.iter().filter(|v| v.color.a() > 8);
                let out: Vec<_> = seen.filter(|v| v.pos.x.abs() > 101.0 || v.pos.y.abs() > 108.0).collect();
                assert!(out.is_empty(), "{:?}", out.first().map(|v| v.pos));
            }
        }
    }
}
