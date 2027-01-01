//! The start: Jarvis powers up (`hologram::start`), or a ring of light when he is flat. Short, any key or click ends it, and it can be switched off.
//! With Jarvis in the side panel it then goes down into his place (`land`). In "Claude terminal" it is Clawd: `clawd.rs`,
//! in "Night City" a face: `face.rs`.

use crate::{clawd, face, jarvis, theme, vector::Drawing};
use claude_looks::hologram;
use eframe::egui::{self, Align2, Color32, FontId, Mesh, Pos2, Rect, Ui, vec2};
use std::time::{Duration, Instant};

pub const LENGTH: Duration = Duration::from_millis(2125);
/// The way of the ring into the place of Jarvis.
pub const LANDING: Duration = Duration::from_millis(900);
/// The part of that way after which Jarvis lights up in his place.
const THERE: f32 = 0.65;
const NAME: &str = "CLAUDE HUD";

/// The colour of a part that was switched on so long ago (a part of the whole start): white at first, then its own.
fn lit(since: f32, color: Color32) -> Color32 {
    match since {
        s if s < 0.0 => theme::dim().gamma_multiply(0.22),
        s => Color32::WHITE.lerp_to_gamma(color, ((s - 0.02) / 0.06).clamp(0.0, 1.0)),
    }
}

/// The ring at `t` (0 to 1), around `middle` and with this radius.
pub fn ring(t: f32, middle: Pos2, size: f32, pixels_per_point: f32) -> Drawing {
    let mut drawing = Drawing::new(pixels_per_point);
    let d = &mut drawing;
    let part = |from: f32, to: f32| (size * from, size * to);
    let color = theme::accent();
    // The outer one, clockwise from the top, with marks as on a dial.
    d.arc(middle, part(0.955, 1.0), (0.0, 1.0), |turn| lit(t - turn * 0.35, color));
    for n in 0..120 {
        let turn = n as f32 / 120.0;
        let (long, strong) = if n % 10 == 0 { (0.05, 0.9) } else { (0.022, 0.45) };
        let turns = (turn - 0.0007, turn + 0.0007);
        d.arc(middle, part(0.93 - long, 0.93), turns, |_| lit(t - turn * 0.35, color).gamma_multiply(strong));
    }
    // Ten pieces, one after the other.
    for n in 0..10 {
        let turns = ((n as f32 + 0.1) / 10.0, (n as f32 + 0.9) / 10.0);
        let light = lit(t - 0.25 - n as f32 * 0.03, color);
        d.arc(middle, part(0.62, 0.8), turns, |_| light.gamma_multiply(0.3));
        d.arc(middle, part(0.785, 0.8), turns, |_| light);
        d.arc(middle, part(0.62, 0.635), turns, |_| light.gamma_multiply(0.7));
    }
    // The inner one, the other way round.
    d.arc(middle, part(0.41, 0.45), (0.0, 1.0), |turn| lit(t - 0.5 - (1.0 - turn) * 0.18, color));
    // The core grows from the middle.
    let grown = ((t - 0.62) / 0.27).clamp(0.0, 1.0);
    if grown > 0.0 {
        // It overshoots a little and comes back.
        let size = size * (grown + 0.25 * (grown * std::f32::consts::PI).sin());
        jarvis::core(d, middle, size, 0.9, lit(t - 0.68, theme::eye()));
    } else {
        d.ring(middle, size * 0.27, size * 0.008, lit(-1.0, color));
    }
    drawing
}

/// What powers up in this look, at `t` (0 to 1, and more once it is all there). `home`: in how many seconds Jarvis lights up in
/// his place, so that he is there as he comes.
fn picture(t: f32, home: f32, middle: Pos2, size: f32, pixels_per_point: f32) -> Drawing {
    if theme::night() {
        face::start(t, middle, size, pixels_per_point)
    } else if theme::flat() {
        ring(t, middle, size, pixels_per_point)
    } else {
        hologram::start(t, home, (middle, size), pixels_per_point)
    }
}

/// The middle of the ring in `room`, and its radius.
fn place(room: Rect) -> (Pos2, f32) {
    let size = (room.height() * 0.36).min(room.width() * 0.42).clamp(40.0, 290.0);
    (room.center() - vec2(0.0, size * 0.1), size)
}

/// The name under the ring, letter by letter.
fn name(ui: &Ui, (middle, size): (Pos2, f32), t: f32, strength: f32) {
    let font = FontId::proportional((size * 0.1).clamp(12.0, 28.0));
    let wide = font.size * 1.15;
    let first = middle + vec2(-wide * (NAME.len() - 1) as f32 / 2.0, size * 1.22);
    for (n, c) in NAME.chars().enumerate() {
        let since = t - 0.6 - n as f32 * 0.02;
        if since >= 0.0 && c != ' ' {
            let color = lit(since, theme::accent()).gamma_multiply(strength * (since / 0.03).min(1.0));
            ui.painter().text(first + vec2(wide * n as f32, 0.0), Align2::CENTER_CENTER, c, font.clone(), color);
        }
    }
}

/// Its own time ends a little earlier, so that the whole ring stands for a moment.
fn show_ring(ui: &Ui, room: Rect, t: f32, strength: f32, name_strength: f32) {
    let (middle, size) = place(room);
    let home = (1.0 - t) * LENGTH.as_secs_f32() + THERE * LANDING.as_secs_f32();
    let t = t / 0.88;
    let mut mesh = picture(t, home, middle, size, ui.ctx().pixels_per_point()).mesh;
    for v in &mut mesh.vertices {
        v.color = v.color.gamma_multiply(strength);
    }
    ui.painter().add(mesh);
    name(ui, (middle, size), t, name_strength);
}

/// `false`: it is over. `stays`: the ring does not fade at the end, as `land` goes on with it.
pub fn show(ui: &mut Ui, since: Instant, stays: bool) -> bool {
    let t = since.elapsed().as_secs_f32() / LENGTH.as_secs_f32();
    if t >= 1.0 || skipped(ui) {
        return false;
    }
    egui::CentralPanel::default().show(ui, |ui| {
        if theme::terminal() {
            return clawd::start(ui, t, stays);
        }
        let fade = ((1.0 - t) / 0.12).min(1.0);
        show_ring(ui, ui.max_rect(), t, if stays { 1.0 } else { fade }, fade);
    });
    ui.ctx().request_repaint();
    true
}

/// A key or a click: whoever is at the computer wants to go on.
pub fn skipped(ui: &Ui) -> bool {
    ui.input(|i| {
        i.pointer.any_pressed()
            || i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::Paste(_))
            })
    })
}

/// How bright Jarvis is in his place while the ring lands there: he lights up with the last of it.
pub fn arrived(t: f32) -> f32 {
    ((t - THERE) / (1.0 - THERE)).clamp(0.0, 1.0)
}

/// Where a point of the ring is, `t` from 0 to 1, and how far it has come, 0 to 1. `from` is its place in the ring, `to` that
/// in the small one around `hole`. `near`: 0 for the point nearest to the hole, 1 for the farthest.
fn drawn_in(from: Pos2, to: Pos2, hole: Pos2, near: f32, t: f32) -> (Pos2, f32) {
    const LAST: f32 = 0.45;
    let s = ((t - near * LAST) / (1.0 - LAST)).clamp(0.0, 1.0);
    // Slow at first, then ever faster.
    let s = s * s * s;
    // It comes in with a turn, as water does.
    let to = hole + egui::emath::Rot2::from_angle((1.0 - s) * 2.5) * (to - hole);
    (from + (to - from) * s, s)
}

/// The whole ring, `t` from 0 to 1 on its way to its place.
pub fn on_the_way((middle, size): (Pos2, f32), place: Option<Rect>, t: f32, pixels_per_point: f32) -> Mesh {
    if theme::night()
        && let Some(place) = place
    {
        let mut mesh = face::start(1.0, middle, size, pixels_per_point).mesh;
        face::on_the_way(&mut mesh, (middle, size), place, t);
        return mesh;
    }
    // All of it is there, and a ring stays as it is.
    let (whole, home) =
        if theme::night() || theme::flat() { (1.0, 0.0) } else { (2.0, (THERE - t) * LANDING.as_secs_f32()) };
    let mut mesh = picture(whole, home, middle, size, pixels_per_point).mesh;
    let hole = place.map(|p| p.center());
    let far = |p: Pos2| hole.map_or(0.0, |h| h.distance(p));
    let (nearest, farthest) =
        mesh.vertices.iter().map(|v| far(v.pos)).fold((f32::MAX, 1.0_f32), |(a, b), d| (a.min(d), b.max(d)));
    // Each point goes its own way, so that the ring is drawn out like water.
    for v in &mut mesh.vertices {
        let light = match place {
            Some(p) => {
                let to = p.center() + (v.pos - middle) / size * p.width() / 2.0;
                let near = (far(v.pos) - nearest) / (farthest - nearest).max(1.0);
                let (at, s) = drawn_in(v.pos, to, p.center(), near, t);
                v.pos = at;
                ((1.0 - s) / 0.2).min(1.0)
            }
            None => 1.0 - (t / 0.5).min(1.0),
        };
        v.color = v.color.gamma_multiply(light);
    }
    mesh
}

/// After `show`: the ring is sucked down into the place of Jarvis, over the main screen. Without a place it only fades.
pub fn land(ui: &Ui, t: f32, place: Option<Rect>) {
    let ctx = ui.ctx();
    let all = ctx.content_rect();
    let frame = egui::Frame::central_panel(ui.style());
    let paint = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("landing")));
    // The main screen comes up behind it.
    paint.rect_filled(all, 0.0, frame.fill.gamma_multiply(1.0 - (t / 0.4).min(1.0)));
    if theme::terminal() {
        return clawd::land(ui, &paint, all - frame.total_margin(), t, place);
    }
    let (middle, size) = self::place(all - frame.total_margin());
    paint.add(on_the_way((middle, size), place, t, ctx.pixels_per_point()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jarvis_is_drawn_into_his_place_in_3d() {
        let (middle, place) =
            (egui::pos2(600.0, 370.0), Rect::from_min_size(egui::pos2(8.0, 500.0), vec2(116.0, 116.0)));
        let seen = |t| {
            let mut all = Rect::NOTHING;
            let mesh = on_the_way((middle, 280.0), Some(place), t, 1.0);
            let light = |c: Color32| c.r().max(c.g()).max(c.b());
            mesh.vertices.iter().filter(|v| light(v.color) > 40).for_each(|v| all.extend_with(v.pos));
            all
        };
        assert!((seen(0.0).center() - middle).length() < 60.0 && seen(0.0).width() > 450.0, "{:?}", seen(0.0));
        let far: Vec<f32> = [0.0, 0.3, 0.5, 0.7, 0.9].map(|t| seen(t).center().distance(place.center())).into();
        assert!(far.is_sorted_by(|a, b| a > b) && far[4] < far[0] / 2.0, "{far:?}");
        assert!(!seen(1.0).is_positive(), "then only the one in the side panel is there");
    }

    #[test]
    fn the_ring_is_drawn_into_its_place() {
        theme::set_flat(true);
        let (middle, place) =
            (egui::pos2(600.0, 370.0), Rect::from_min_size(egui::pos2(8.0, 500.0), vec2(116.0, 116.0)));
        let seen = |t| {
            let mut all = Rect::NOTHING;
            let mesh = on_the_way((middle, 280.0), Some(place), t, 1.0);
            mesh.vertices.iter().filter(|v| v.color.a() > 40).for_each(|v| all.extend_with(v.pos));
            all
        };
        assert!((seen(0.0).center() - middle).length() < 1.0 && (seen(0.0).width() - 560.0).abs() < 2.0);
        let far: Vec<f32> = [0.0, 0.3, 0.5, 0.7, 0.9].map(|t| seen(t).center().distance(place.center())).into();
        assert!(far.is_sorted_by(|a, b| a > b), "{far:?}");
        assert!(far[4] < far[0] / 2.0, "{far:?}");
        assert!(!seen(1.0).is_positive(), "then only Jarvis is there");
    }

    #[test]
    fn the_nearest_goes_first_and_all_arrive() {
        let (hole, from) = (egui::pos2(60.0, 600.0), egui::pos2(600.0, 400.0));
        let to = egui::pos2(80.0, 610.0);
        let at = |near, t| drawn_in(from, to, hole, near, t);
        for near in [0.0, 0.5, 1.0] {
            assert_eq!(at(near, 0.0), (from, 0.0), "starts where the ring was");
            assert!(at(near, 1.0).0.distance(to) < 0.01 && at(near, 1.0).1 == 1.0);
        }
        assert!(at(0.0, 0.5).1 > at(0.5, 0.5).1 && at(0.5, 0.5).1 > at(1.0, 0.5).1);
        assert!(arrived(0.0) == 0.0 && arrived(1.0) == 1.0);
    }
}
