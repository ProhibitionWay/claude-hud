//! Jarvis: a small figure of light in the side panel that shows what Claude does, with a movement of its own for each.
//! He is a 3D model, seen from all round in `jarvis.jpg` (`docs/JARVIS.md`); the light around him is drawn.

use crate::{
    theme,
    vector::{Drawing, Piece, WHOLE, on_circle, shine},
};
use egui::{self, Color32, Pos2, RichText, TextureHandle, Ui, pos2, vec2};
use std::time::Duration;

/// 64 views of the model, in rows of 8, each turned a little more, and below them the ring he hangs in. Light on black.
pub const SHEET: &[u8] = include_bytes!("jarvis.jpg");
/// How large the model and the picture of the ring are, as a part of the orb.
const MODEL: f32 = 0.93;
const FRAME: f32 = 1.08;
/// The lights in that ring: how many, and between which radii.
const CELLS: usize = 48;
const CELL: (f32, f32) = (0.835, 0.927);

/// The height it needs in the side panel.
pub const HEIGHT: f32 = 122.0;
/// How wide and high the orb is.
const SIZE: f32 = 116.0;
/// Pictures in a second while something moves.
const RATE: f32 = 30.0;
/// At rest a light goes round once in so many seconds, and takes so long for it.
pub const REST: f32 = 9.0;
pub const ROUND: f32 = 1.5;
/// The tail of that light, as a part of the way round.
pub const TAIL: f32 = 0.12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Idle,
    /// Only commands or agents in the background.
    Background,
    /// The request is sent, nothing came back yet.
    Waiting,
    Thinking,
    Writing,
    Reading,
    Editing,
    Running,
    Agents,
    /// Any other tool.
    Working,
    Compacting,
    Retrying,
    Asking,
    Limit,
    Offline,
}

impl Mood {
    pub const ALL: [Mood; 15] = [
        Mood::Idle,
        Mood::Background,
        Mood::Waiting,
        Mood::Thinking,
        Mood::Writing,
        Mood::Reading,
        Mood::Editing,
        Mood::Running,
        Mood::Agents,
        Mood::Working,
        Mood::Compacting,
        Mood::Retrying,
        Mood::Asking,
        Mood::Limit,
        Mood::Offline,
    ];

    pub fn of_tool(name: &str) -> Mood {
        match name {
            "Read" | "Grep" | "Glob" | "LS" | "WebFetch" | "WebSearch" | "ToolSearch" | "NotebookRead" => Mood::Reading,
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => Mood::Editing,
            "Bash" | "PowerShell" | "BashOutput" | "Monitor" => Mood::Running,
            "Task" | "Agent" => Mood::Agents,
            _ => Mood::Working,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mood::Idle => "Ready",
            Mood::Background => "In the background",
            Mood::Waiting => "Waiting for Claude",
            Mood::Thinking => "Thinking",
            Mood::Writing => "Writing",
            Mood::Reading => "Reading",
            Mood::Editing => "Editing",
            Mood::Running => "Running a command",
            Mood::Agents => "Agents at work",
            Mood::Working => "Using a tool",
            Mood::Compacting => "Compacting",
            Mood::Retrying => "Trying again",
            Mood::Asking => "Waiting for you",
            Mood::Limit => "Usage limit",
            Mood::Offline => "Not running",
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Mood::Asking | Mood::Limit => theme::warn(),
            Mood::Retrying => theme::bad(),
            Mood::Offline => theme::dim(),
            _ => theme::accent(),
        }
    }
}

/// How big he is in the eye that waits for an answer.
const PUPIL: f32 = 0.62;
/// Half of how wide that eye is.
const WIDE: f32 = 0.77;

/// How far that eye is open, 0 to 1, and how far it looks to the right, where the question is.
pub fn look(t: f32) -> (f32, f32) {
    let t = t % 5.0;
    // It blinks twice.
    let blink = [0.3, 0.75].map(|at| 1.0 - (t - at).abs() / 0.18).into_iter().fold(0.0, f32::max);
    let smooth = |from: f32| {
        let n = ((t - from) / 0.3).clamp(0.0, 1.0);
        n * n * (3.0 - 2.0 * n)
    };
    (1.0 - blink, 0.36 * (smooth(2.2) - smooth(3.7)))
}

/// Half the height between the lids.
pub fn lid(dx: f32, open: f32) -> f32 {
    0.68 * (1.0 - dx * dx).max(0.0) * open
}

/// The core, with its light around it.
pub fn core(d: &mut Drawing, middle: Pos2, size: f32, strength: f32, color: Color32) {
    d.glow(middle, size * 0.62, color, 0.5 * strength);
    d.disc(middle, size * 0.22, color.gamma_multiply(0.25 + 0.6 * strength));
    d.ring(middle, size * 0.27, size * 0.022, color.gamma_multiply(0.7 * strength));
    d.glow(middle, size * 0.2, Color32::WHITE, 0.75 * strength);
}

/// A light on its way round, with a tail of `long`. `from`: the tail does not reach behind this turn.
pub fn comet(d: &mut Drawing, at: (Pos2, f32, f32), head: f32, long: f32, from: f32, color: Color32) {
    let (middle, r, wide) = at;
    let (start, end) = ((head - long).max(from), head.min(from + 1.0));
    if end <= start {
        return;
    }
    let fade = |turn: f32| (1.0 - (head - turn) / long).clamp(0.0, 1.0).powf(1.6);
    d.halo(middle, r, wide * 4.5, (start, end), |turn| color.gamma_multiply(0.5 * fade(turn)));
    d.arc(middle, (r - wide / 2.0, r + wide / 2.0), (start, end), |turn| color.gamma_multiply(fade(turn)));
}

/// The lights in his ring, each as bright as `light` says for its place, 0 to 1.
fn lights(d: &mut Drawing, (m, size): (Pos2, f32), color: Color32, light: impl Fn(f32) -> f32) {
    let way = 1.0 / CELLS as f32;
    for n in 0..CELLS {
        let (from, to) = ((n as f32 + 0.1) * way, (n as f32 + 0.9) * way);
        // Never quite dark: one sees that they are there.
        let strength = 0.1 + 0.9 * light((n as f32 + 0.5) * way).clamp(0.0, 1.0);
        let hot = color.lerp_to_gamma(Color32::WHITE, 0.25 * strength.powi(3));
        d.arc(m, (size * CELL.0, size * CELL.1), (from, to), |_| shine(hot, strength));
        // It shines on the metal and on him.
        if strength > 0.2 {
            d.halo(m, size * 0.86, size * 0.42, (from - way * 0.6, to + way * 0.6), |_| shine(color, 0.3 * strength));
        }
    }
}

/// How bright a light on its way round is at `turn`: its head is at `head`, its tail as long as `long`.
fn tail(turn: f32, head: f32, long: f32) -> f32 {
    (1.0 - (head - turn).rem_euclid(1.0) / long).max(0.0).powf(1.5)
}

/// How far apart two places on the ring are, 0 to 0.5.
fn apart(a: f32, b: f32) -> f32 {
    let far = (a - b).rem_euclid(1.0);
    far.min(1.0 - far)
}

/// The picture at `t` seconds: he, hanging in a ring, whose lights tell the state.
pub fn draw(mood: Mood, t: f32, orb: egui::Rect, pixels_per_point: f32) -> Drawing {
    let mut drawing = Drawing::new(pixels_per_point);
    let d = &mut drawing;
    // Within the place there is a little room for the light around it.
    let (m, size) = (orb.center(), orb.width() / 2.0 * 0.99);
    let (at, color) = ((m, size), mood.color());
    let wave = |speed: f32| 0.5 + 0.5 * (t * speed).sin();
    let white = |strength: f32| Color32::WHITE.gamma_multiply(strength);
    // Himself, after so many turns.
    let him = |d: &mut Drawing, turn: f32, strength: f32| d.model((m, size * MODEL, turn), white(strength), &[WHOLE]);
    let rows = |from: f32, to: f32| [vec2(-1.0, from), vec2(1.0, from), vec2(-1.0, to), vec2(1.0, to)];
    let frame = |d: &mut Drawing, color: Color32| d.model_ring(m, size * FRAME, color);
    if !matches!(mood, Mood::Offline | Mood::Limit | Mood::Retrying) {
        frame(d, white(0.9));
    }
    match mood {
        Mood::Offline => {
            let dark = Color32::from_rgb(62, 72, 92);
            frame(d, dark);
            d.model((m, size * MODEL, 0.12), dark, &[WHOLE]);
            lights(d, at, color, |_| 0.0);
        }
        // He turns a little each time the light goes round.
        Mood::Idle => {
            let round = (t % REST) / ROUND;
            let way = round.min(1.0);
            him(d, ((t / REST).floor() + way * way * (3.0 - 2.0 * way)) / 6.0, 0.85);
            lights(d, at, color, |turn| {
                let behind = round - turn;
                0.22 + if (0.0..TAIL).contains(&behind) { 0.78 * (1.0 - behind / TAIL) } else { 0.0 }
            });
        }
        // At rest, with one light that always goes round.
        Mood::Background => {
            him(d, t / 20.0, 0.85);
            lights(d, at, color, |turn| 0.22 + 0.78 * tail(turn, t * 0.2, 0.16));
        }
        // Three lights chase each other.
        Mood::Waiting => {
            him(d, t / 9.0, 0.6 + 0.4 * wave(3.0));
            lights(d, at, color, |turn| tail((turn * 3.0).fract(), t * 1.5, 0.7));
        }
        // He turns fast, and five pieces of light around him.
        Mood::Thinking => {
            him(d, t / 3.5, 0.8 + 0.2 * wave(4.0));
            lights(d, at, color, |turn| {
                let place = (turn * 5.0 - t * 0.7).rem_euclid(1.0);
                0.08 + 0.92 * (((0.31 - (place - 0.31).abs()) * 6.0).clamp(0.0, 1.0))
            });
        }
        // The wave of a voice, the same on both sides.
        Mood::Writing => {
            him(d, t / 9.0, 0.7 + 0.3 * wave(7.0));
            let loud = 0.3 + 0.7 * ((t * 5.3).sin() * (t * 3.1 + 1.0).sin()).abs();
            lights(d, at, color, |turn| {
                // From the left and the right, up and down.
                let far = 2.0 * apart(turn, 0.25).min(apart(turn, 0.75));
                let ripple = 0.75 + 0.25 * (far * 40.0 - t * 9.0).sin();
                ((loud * 0.5 - far) * 9.0 + 0.5).clamp(0.05, 1.0) * ripple
            });
        }
        // A radar.
        Mood::Reading => {
            him(d, t / 14.0, 0.75);
            let head = t * 0.45;
            lights(d, at, color, |turn| tail(turn, head, 0.4));
            d.arc(m, (size * 0.12, size * 0.76), (head - 0.25, head), |turn| {
                shine(color, 0.32 * tail(turn, head, 0.25))
            });
        }
        // A line of light goes down and makes him anew.
        Mood::Editing => {
            let line = (t * 0.55).fract() * 2.3 - 1.15;
            let cut = (line / MODEL).clamp(-1.0, 1.0);
            let him = (m, size * MODEL, t / 14.0);
            d.model(him, Color32::WHITE, &[(rows(-1.0, cut), egui::Vec2::ZERO)]);
            d.model(him, Color32::from_rgb(40, 60, 90), &[(rows(cut, 1.0), egui::Vec2::ZERO)]);
            lights(d, at, color, |turn| {
                let y = -(turn * std::f32::consts::TAU).cos() * 0.88;
                if y > line { 0.05 } else { 0.35 + 0.65 * (1.0 - (line - y) / 0.35).max(0.0) }
            });
            let half = (0.78_f32.powi(2) - line * line).max(0.0).sqrt();
            if half > 0.05 {
                let ends = (m + vec2(-half, line) * size, m + vec2(half, line) * size);
                d.line_halo(ends, size * 0.3, color.gamma_multiply(0.45));
                let thin = shine(color.lerp_to_gamma(Color32::WHITE, 0.4), 0.9);
                d.line(ends, size * 0.03, (thin, thin));
            }
        }
        // Waves of light go from him into the ring.
        Mood::Running => {
            him(d, t / 5.0, 1.0);
            let beat = (t * 1.3).fract();
            let r = 0.2 + 0.68 * (beat / 0.6);
            if r < 0.86 {
                d.halo(m, size * r, size * 0.24, (0.0, 1.0), |_| shine(color, 0.5 * (r / 0.86)));
            }
            let lit = if beat < 0.55 { (1.0 - beat / 0.35).max(0.0) * 0.4 } else { 1.0 - 0.6 * (beat - 0.55) / 0.45 };
            lights(d, at, color, |_| 0.12 + 0.88 * lit);
        }
        // Four at work, each with its own light.
        Mood::Agents => {
            him(d, t / 9.0, 0.7 + 0.3 * wave(3.0));
            lights(d, at, color, |turn| (1.4 - apart((turn * 4.0 - t * 0.64).fract(), 0.0) * 9.0).clamp(0.05, 1.0));
            for n in 0..4 {
                let there = on_circle(m, size * 0.88, n as f32 / 4.0 + t * 0.16);
                d.glow(there, size * 0.36, color, 0.5);
                d.glow(there, size * 0.12, Color32::WHITE, 0.8);
            }
        }
        // A gear.
        Mood::Working => {
            him(d, t / 7.0, 0.9);
            lights(d, at, color, |turn| {
                let place = (turn * 12.0 - t * 1.2).rem_euclid(1.0);
                0.08 + 0.85 * ((0.25 - (place - 0.5).abs()) * 6.0 + 0.5).clamp(0.0, 1.0)
            });
        }
        // Everything goes in, from the top to the bottom, and he gets smaller.
        Mood::Compacting => {
            let beat = (t * 0.9).fract();
            d.model((m, size * MODEL * (0.8 + 0.2 * (1.0 - beat).powi(2)), t / 3.0), Color32::WHITE, &[WHOLE]);
            lights(d, at, color, |turn| {
                let far = 2.0 * apart(turn, 0.5);
                ((1.0 - beat - far) * 7.0 + 0.5).clamp(0.05, 1.0)
            });
            let r = 0.8 * (1.0 - beat);
            if r > 0.15 {
                d.halo(m, size * r, size * 0.2, (0.0, 1.0), |_| shine(color, 0.4 * r));
            }
        }
        // A bad picture: other pieces are missing or out of place each time.
        Mood::Retrying => {
            let step = (t * 6.0) as u32;
            let noise = |n: u32| ((n * 73 + step * 28_300).wrapping_mul(2_654_435_769) >> 12) % 100;
            let red = Color32::from_rgb(255, 105, 85);
            frame(d, red);
            let mut pieces: Vec<Piece> = Vec::new();
            for n in 0..10 {
                let off = match noise(n + 40) {
                    0..10 => continue,
                    10..25 => -0.12,
                    25..40 => 0.12,
                    _ => 0.0,
                };
                pieces.push((rows(n as f32 / 5.0 - 1.0, (n as f32 + 1.0) / 5.0 - 1.0), vec2(off, 0.0)));
            }
            d.model((m, size * MODEL, t / 9.0), red, &pieces);
            lights(d, at, color, |turn| match noise((turn * CELLS as f32) as u32 / 2) {
                0..45 => 0.0,
                45..80 => 0.45,
                _ => 1.0,
            });
        }
        // An eye that looks at the owner, blinks, and glances at the question. He is what is in it.
        Mood::Asking => {
            let (open, side) = look(t);
            let across = |from: f32, to: f32| (0..=48).map(move |n| from + (to - from) * n as f32 / 48.0);
            // It reaches from one side of the ring to the other.
            let lids = |dx: f32| WIDE * lid(dx / WIDE, open);
            let side = side * 0.75;
            // Only what is between the lids.
            let high = |x: f32| (lids((side + x * PUPIL).clamp(-WIDE, WIDE)) / PUPIL).min(1.0);
            let slices: Vec<Piece> = across(-1.0, 1.0)
                .take(48)
                .map(|x| {
                    let (to, a) = ((x + 2.0 / 48.0).min(1.0), high(x));
                    let b = high(to);
                    ([vec2(x, -a), vec2(to, -b), vec2(x, a), vec2(to, b)], egui::Vec2::ZERO)
                })
                .collect();
            d.model((m + vec2(side * size, 0.0), size * PUPIL, t / 9.0), Color32::WHITE, &slices);
            let hot = color.lerp_to_gamma(Color32::WHITE, 0.3);
            for sign in [-1.0, 1.0] {
                let line = |dx: f32| m + vec2(dx, sign * lids(dx)) * size;
                let lid: Vec<Pos2> = across(-WIDE, WIDE).map(line).collect();
                d.curve(&lid, size * 0.16, shine(color, 0.25));
                d.curve(&lid, size * 0.045, hot);
            }
            // The ring calls too.
            lights(d, at, color, |_| 0.35 + 0.65 * wave(4.2));
        }
        // A clock.
        Mood::Limit => {
            frame(d, white(0.6));
            him(d, 0.12, 0.45);
            let now = (t / 12.0).fract();
            lights(d, at, color, |turn| if turn < now { 0.55 + 0.45 * tail(turn, now, 0.08) } else { 0.0 });
        }
    }
    drawing
}

fn sheet() -> egui::Id {
    egui::Id::unique("the sheet of Jarvis")
}

/// From now on he is drawn with this: `SHEET`, its colours as light (without a strength of their own).
pub fn wear(ctx: &egui::Context, texture: TextureHandle) {
    ctx.data_mut(|d| d.insert_temp(sheet(), texture));
}

/// `--demo`: every state for some seconds, and which one of them it is. `None`: it is over.
pub fn demo(since: Duration) -> Option<(Mood, usize)> {
    let n = (since.as_secs() / 4) as usize;
    Mood::ALL.get(n).map(|mood| (*mood, n + 1))
}

/// When the picture changes next. `None`: never by itself.
pub fn pause(mood: Mood, t: f32) -> Option<Duration> {
    let seconds = match mood {
        Mood::Offline => return None,
        Mood::Idle if t % REST > ROUND * (1.0 + TAIL) => REST - t % REST,
        _ => 1.0 / RATE,
    };
    Some(Duration::from_secs_f32(seconds.max(0.01)))
}

/// The orb, and beside it the state and `more`: how long already, or what about. `light`: how bright, 0 to 1.
/// Gives the place of the orb.
pub fn show(ui: &mut Ui, mood: Mood, more: &str, light: f32) -> egui::Rect {
    // `t` starts again after some hours, before its steps get coarse.
    let t = ui.input(|i| i.time % 7200.0) as f32;
    // At rest behind other windows it need not move at all.
    let focused = ui.input(|i| i.focused);
    if let Some(pause) = pause(mood, t).filter(|_| mood != Mood::Idle || focused) {
        // Half as often there, for whatever is in front.
        ui.ctx().request_repaint_after(if focused { pause } else { pause * 2 });
    }
    let all = ui.available_rect_before_wrap();
    ui.expand_to_include_rect(all);
    let orb = egui::Rect::from_min_size(pos2(all.left(), all.center().y - SIZE / 2.0), egui::Vec2::splat(SIZE));
    if light > 0.0 {
        let draw = if theme::night() {
            crate::face::draw
        } else if theme::flat() {
            crate::flat::draw
        } else {
            draw
        };
        let Drawing { mut mesh, mut model, .. } = draw(mood, t, orb, ui.ctx().pixels_per_point());
        for v in mesh.vertices.iter_mut().chain(&mut model.vertices) {
            v.color = v.color.gamma_multiply(light);
        }
        if !model.is_empty() {
            match ui.data(|d| d.get_temp::<TextureHandle>(sheet())) {
                Some(texture) => model.texture_id = texture.id(),
                // Not loaded yet.
                None => {
                    let mut d = Drawing::new(ui.ctx().pixels_per_point());
                    core(&mut d, orb.center(), orb.width() / 2.0, 0.85 * light, theme::eye());
                    model = d.mesh;
                }
            }
            ui.painter().add(model);
        }
        ui.painter().add(mesh);
    }
    words(ui, mood, more, light, orb, all);
    orb
}

/// The state and `more`, beside the picture `orb`.
pub fn words(ui: &mut Ui, mood: Mood, more: &str, light: f32, orb: egui::Rect, all: egui::Rect) {
    let beside = orb.right() + 12.0;
    let text = egui::Rect::from_min_max(egui::pos2(beside, all.center().y - 26.0), all.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(text), |ui| {
        ui.multiply_opacity(light);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.set_max_width((all.right() - beside).max(20.0));
        // Smaller where the longest word has no room: it would break inside.
        let font = egui::TextStyle::Body.resolve(ui.style());
        let wide = |word: &str| ui.painter().layout_no_wrap(word.into(), font.clone(), mood.color()).size().x;
        let longest = mood.name().split(' ').map(wide).fold(1.0, f32::max);
        let size = font.size * (ui.available_width() / longest * 0.98).clamp(0.6, 1.0);
        ui.label(RichText::new(mood.name()).color(mood.color()).size(size));
        if !more.is_empty() {
            ui.add(egui::Label::new(RichText::new(more).small().color(theme::dim())).truncate()).on_hover_text(more);
        }
    });
}
