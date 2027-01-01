//! The face of the look "Night City", in the place of Jarvis: the netrunner of `netrunner.rs`, as she holds herself and what
//! her visor shows while Claude does this or that. At the start she is cast up from below, and with the side panel open she
//! then flies into her place.

use crate::{
    jarvis::{self, Mood},
    netrunner::{self, View},
    theme,
    vector::{Drawing, shine},
};
use egui::{Color32, Mesh, Pos2, Rect, Vec2, vec2};

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let n = ((x - from) / (to - from)).clamp(0.0, 1.0);
    n * n * (3.0 - 2.0 * n)
}

/// The gold of her eyes and of the data in her skin.
const IRIS: Color32 = Color32::from_rgb(255, 204, 20);

/// What her visor is drawn with: never the gold of her eyes.
pub fn visor_color(mood: Mood) -> Color32 {
    match mood {
        Mood::Asking | Mood::Limit => Color32::from_rgb(255, 70, 200),
        Mood::Retrying | Mood::Offline => mood.color(),
        _ => theme::eye(),
    }
}

/// Where she is in a place of this middle and half this width: a little high, as her shoulders are wide.
fn view(middle: Pos2, size: f32) -> View {
    let flat = theme::flat_cyber();
    let middle = middle - vec2(0.0, 0.08 * size);
    View { middle, size, turn: Vec2::ZERO, gaze: Vec2::ZERO, open: 1.0, mouth: 0.0, flat, t: 0.0, visor_t: 0.0 }
}

/// The picture at `t` seconds.
pub fn draw(mood: Mood, t: f32, place: Rect, pixels_per_point: f32) -> Drawing {
    let mut d = Drawing::new(pixels_per_point);
    let wave = |speed: f32| (t * speed).sin();
    // A blink takes a quarter of a second, every few seconds.
    let blink = |at: f32| 1.0 - (1.0 - (at - 0.12).abs() / 0.12).clamp(0.0, 1.0);
    let mut her = view(place.center(), place.width() / 2.0);
    // Alive, but calm.
    (her.t, her.visor_t) = (t, t);
    her.turn = vec2(0.45 * wave(0.7), 0.15 * wave(1.1));
    her.gaze = her.turn;
    her.open = blink(t % 4.3);
    let mut light = 1.0;
    // Every few seconds the picture is bad for a moment.
    let mut tear = if (t % 3.4) > 3.15 { 0.03 } else { 0.0 };
    match mood {
        // Still, but for two blinks, a glint on the glass and a moment of bad reception: nothing to draw in between.
        Mood::Idle => {
            let round = t % jarvis::REST;
            let moving = round < 1.6;
            (her.turn, her.gaze, her.t) = (Vec2::ZERO, Vec2::ZERO, 0.0);
            her.visor_t = if moving { round } else { 0.0 };
            her.open = blink(round - 0.2) * blink(round - 0.55);
            tear = if (0.9..1.25).contains(&round) { 0.04 } else { 0.0 };
        }
        // Her eyes go round after something.
        Mood::Background => {
            let (y, x) = (t * 1.2).sin_cos();
            (her.turn, her.gaze) = (vec2(x, y) * 0.35, vec2(x, y));
        }
        Mood::Waiting => {}
        // She looks up.
        Mood::Thinking => {
            (her.turn, her.gaze, her.open) = (vec2(0.5 + 0.12 * wave(0.9), -0.75), vec2(0.6, -1.0), 0.8 * her.open);
        }
        // She speaks.
        Mood::Writing => her.mouth = ((t * 11.0).sin() * (t * 4.3).sin()).abs(),
        // Her eyes go along the lines.
        Mood::Reading => {
            let way = (t * 0.55).fract();
            // Slowly there, quickly back.
            let x = if way < 0.85 { way / 0.85 } else { 1.0 - (way - 0.85) / 0.15 } * 2.0 - 1.0;
            (her.turn, her.gaze, her.open) = (vec2(0.3 * x, 0.35), vec2(x, 0.5), 0.85 * her.open);
        }
        Mood::Editing | Mood::Working => her.turn *= 0.4,
        Mood::Running | Mood::Agents => {}
        // Her eyes half shut with the effort.
        Mood::Compacting => {
            (her.turn, her.gaze, her.open) = (Vec2::ZERO, Vec2::ZERO, 0.35);
            light = 0.85 + 0.15 * wave(7.0);
        }
        // The picture breaks up.
        Mood::Retrying => tear = if (t % 1.1) > 0.6 { 0.09 } else { 0.035 },
        // She looks at the owner, blinks, and glances at the question.
        Mood::Asking => {
            let (open, side) = jarvis::look(t);
            let side = side / 0.36;
            (her.turn, her.gaze, her.open) = (vec2(0.6 * side, 0.0), vec2(side, 0.0), 1.1 * open);
            tear = 0.0;
        }
        // She rests.
        Mood::Limit => {
            (her.turn, her.gaze, her.open) = (vec2(0.0, 0.4), Vec2::ZERO, 0.0);
            (light, tear) = (0.65, 0.0);
        }
        Mood::Offline => {
            (her.turn, her.gaze, her.open) = (Vec2::ZERO, Vec2::ZERO, 0.0);
            (her.t, her.visor_t, light, tear) = (0.0, 0.0, 0.5, 0.0);
        }
    }
    netrunner::draw(&mut d, her, IRIS, Some((mood, visor_color(mood))));
    let step = (t * 12.0).floor();
    for v in &mut d.mesh.vertices {
        if tear > 0.0 {
            // One wave over her height, so that no piece of her is pulled apart.
            let y = (v.pos.y - her.middle.y) / her.size;
            v.pos.x += (y * 23.0 + step * 2.7).sin() * (y * 7.0 + step).sin() * tear * her.size;
        }
        if light < 1.0 {
            v.color = v.color.gamma_multiply(light);
        }
    }
    d
}

/// The start at `t` (0 to 1): light casts her from below, then she opens her eyes.
pub fn start(t: f32, middle: Pos2, size: f32, pixels_per_point: f32) -> Drawing {
    let mut d = Drawing::new(pixels_per_point);
    let mut her = view(middle, size * 0.92);
    her.open = smooth(0.62, 0.72, t);
    (her.t, her.visor_t) = (t * 2.0, t * 2.0);
    let awake = (t > 0.72).then_some((Mood::Idle, visor_color(Mood::Idle)));
    netrunner::draw(&mut d, her, IRIS, awake);
    // How high she is there by now: from below her shoulders to above her head.
    let front = 1.1 - 2.0 * smooth(0.04, 0.62, t);
    let settled = smooth(0.5, 0.7, t);
    for v in &mut d.mesh.vertices {
        let y = (v.pos.y - her.middle.y) / her.size;
        let there = smooth(front - 0.06, front + 0.06, y);
        // Bright where she is just being made, and not yet quite still.
        let new = (1.0 - (y - front - 0.08).abs() / 0.14).max(0.0) * (1.0 - settled);
        v.pos.x += (y * 31.0 + t * 40.0).sin() * 0.05 * her.size * (1.0 - settled) * smooth(0.3, 0.0, y - front);
        v.color = v
            .color
            .lerp_to_gamma(shine(theme::eye(), 1.0), 0.5 * new * f32::from(v.color.a() > 0))
            .gamma_multiply(there);
    }
    let color = theme::accent();
    // The frame around her, from the corners.
    let grown = smooth(0.0, 0.25, t);
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let corner = vec2(x * 0.92, y);
        for to in [vec2(-x * 0.24, 0.0), vec2(0.0, -y * 0.24)] {
            let ends = (middle + corner * size, middle + (corner + to * grown) * size);
            d.line(ends, size * 0.014, (color.gamma_multiply(grown), color.gamma_multiply(grown)));
        }
    }
    // The moment she wakes up.
    let flash = (1.0 - (t - 0.72).abs() / 0.09).max(0.0);
    if flash > 0.0 {
        d.line_halo(
            (middle + vec2(-1.0, -0.12) * size, middle + vec2(1.0, -0.12) * size),
            size * 0.5,
            theme::eye().gamma_multiply(0.8 * flash),
        );
    }
    d
}

/// `t` from 0 to 1 on her way into her place: the lowest of her first, and torn on the way.
pub fn on_the_way(mesh: &mut Mesh, (middle, size): (Pos2, f32), place: Rect, t: f32) {
    for v in &mut mesh.vertices {
        let at = (v.pos - middle) / size;
        let wait = 0.5 * (1.0 - ((at.y + 1.0) / 2.0).clamp(0.0, 1.0));
        let s = ((t - wait) / 0.5).clamp(0.0, 1.0);
        let s = s * s * s;
        let to = place.center() + at * place.width() / 2.0;
        let off = (at.y * 40.0 + t * 30.0).sin() * size * 0.12 * (s * (1.0 - s) * 4.0);
        v.pos += (to - v.pos) * s + vec2(off, 0.0);
        v.color = v.color.gamma_multiply(((1.0 - s) / 0.2).min(1.0));
    }
}
