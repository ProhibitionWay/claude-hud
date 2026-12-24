//! The start: a ring of characters powers up. Short, any key or click ends it, and it can be switched off.
//! With Jarvis in the side panel the ring then goes down into his place (`land`). In "Claude terminal" it is Clawd: `clawd.rs`.

use crate::{clawd, theme};
use eframe::egui::{self, Color32, FontId, Galley, Pos2, Rect, TextFormat, Ui, text::LayoutJob};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

pub const LENGTH: Duration = Duration::from_millis(2125);
/// The way of the ring into the place of Jarvis.
pub const LANDING: Duration = Duration::from_millis(900);
const COLUMNS: usize = 66;
const ROWS: usize = 31;
const NAME: &str = "C L A U D E   H U D";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Light {
    Off,
    On,
    /// Just switched on.
    New,
}

/// From the middle to the right and down; 1 is the edge. A line is twice as high as a character is wide; `show` sees to that.
fn place(x: usize, y: usize) -> (f32, f32) {
    ((x as f32 - (COLUMNS - 1) as f32 / 2.0) / 30.5, (y as f32 - (ROWS - 1) as f32 / 2.0) / 15.0)
}

/// Part of the eye, the same as that of Jarvis.
pub fn eye(x: usize, y: usize) -> bool {
    let (dx, dy) = place(x, y);
    dx.hypot(dy) < 0.27
}

/// The picture at `t` (0 to 1).
pub fn frame(t: f32) -> Vec<Vec<(char, Light)>> {
    // How long ago it was switched on, as a light.
    let since = |at: f32| match t - at {
        d if d < 0.0 => Light::Off,
        d if d < 0.07 => Light::New,
        _ => Light::On,
    };
    let cell = |x: usize, y: usize| {
        let (dx, dy) = place(x, y);
        let r = dx.hypot(dy);
        // From the top, clockwise, 0 to 1.
        let turn = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
        let part = turn * 10.0;
        match r {
            0.90..1.01 => ('#', since(turn * 0.35)),
            0.58..0.80 if (0.14..0.86).contains(&part.fract()) => ('=', since(0.25 + part.floor() * 0.03)),
            0.38..0.47 => ('o', since(0.5 + (1.0 - turn) * 0.18)),
            // The core grows from the middle.
            0.0..0.27 => (if r < 0.1 { '@' } else { 'o' }, since(0.62 + r)),
            _ => (' ', Light::Off),
        }
    };
    let mut rows: Vec<Vec<_>> = (0..ROWS).map(|y| (0..COLUMNS).map(|x| cell(x, y)).collect()).collect();
    let side = (COLUMNS - NAME.len()) / 2;
    let letters = NAME.chars().enumerate().map(|(n, c)| match since(0.6 + n as f32 * 0.01) {
        Light::Off => (' ', Light::Off),
        light => (c, light),
    });
    rows.push(Vec::new());
    rows.push(std::iter::repeat_n((' ', Light::Off), side).chain(letters).collect());
    rows
}

/// The picture at `t` in the middle of `room`, and where it goes. `ring` and `name`: how bright they are.
fn picture(ui: &Ui, room: Rect, t: f32, ring: f32, name: f32) -> (Pos2, Arc<Galley>) {
    let size = (room.height() / 42.0).min(room.width() / 40.0).clamp(5.0, 16.0);
    let font = FontId::monospace(size);
    // Measured, for the ring to be round in any font.
    let line = ui.painter().layout_no_wrap("#".repeat(COLUMNS), font.clone(), theme::accent());
    let wide = line.size().x / COLUMNS as f32;
    // Lines are whole pixels high, so the rest goes between the characters.
    let pixel = ui.ctx().pixels_per_point();
    let line = (2.0 * wide * pixel).ceil() / pixel;
    let mut job = LayoutJob::default();
    let format = |light, eye, strength| {
        let color = match light {
            Light::Off => theme::dim().gamma_multiply(0.35),
            Light::On if eye => theme::eye(),
            Light::On => theme::accent(),
            Light::New => Color32::WHITE,
        };
        let format = TextFormat::simple(font.clone(), color.gamma_multiply(strength));
        TextFormat { line_height: Some(line), extra_letter_spacing: line / 2.0 - wide, ..format }
    };
    for (y, row) in frame(t / 0.88).into_iter().enumerate() {
        let strength = if y < ROWS { ring } else { name };
        let row: Vec<_> = row.into_iter().enumerate().map(|(x, c)| (c.0, c.1, eye(x, y))).collect();
        for run in row.chunk_by(|a, b| (a.1, a.2) == (b.1, b.2)) {
            job.append(&run.iter().map(|c| c.0).collect::<String>(), 0.0, format(run[0].1, run[0].2, strength));
        }
        job.append("\n", 0.0, format(Light::Off, false, strength));
    }
    let picture = ui.painter().layout_job(job);
    (room.center() - picture.size() / 2.0, picture)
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
        let (place, picture) = picture(ui, ui.max_rect(), t, if stays { 1.0 } else { fade }, fade);
        ui.painter().galley(place, picture, theme::accent());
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
    ((t - 0.65) / 0.35).clamp(0.0, 1.0)
}

/// Where a character of the ring is, `t` from 0 to 1, and how far it has come, 0 to 1. `from` is its place in the ring, `to` that
/// in the small one around `hole`. `near`: 0 for the character nearest to the hole, 1 for the farthest.
fn drawn_in(from: Pos2, to: Pos2, hole: Pos2, near: f32, t: f32) -> (Pos2, f32) {
    const LAST: f32 = 0.45;
    let s = ((t - near * LAST) / (1.0 - LAST)).clamp(0.0, 1.0);
    // Slow at first, then ever faster.
    let s = s * s * s;
    // It comes in with a turn, as water does.
    let to = hole + egui::emath::Rot2::from_angle((1.0 - s) * 2.5) * (to - hole);
    (from + (to - from) * s, s)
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
    let (corner, ring) = picture(ui, all - frame.total_margin(), 1.0, 1.0, 0.0);
    let big = ring.rows.first().and_then(|r| r.glyphs.first()).map_or(8.0, |g| g.font_height);
    let size = ring.job.sections[0].format.font_id.size;
    // The middle of each character, and whether it is part of the eye.
    let cells = ring.rows.iter().take(ROWS).enumerate().flat_map(|(y, row)| {
        row.glyphs.iter().enumerate().filter(|(_, g)| g.chr != ' ').map(move |(x, g)| {
            let middle = egui::vec2(g.advance_width / 2.0, -big * 0.3);
            (corner + row.pos.to_vec2() + g.pos.to_vec2() + middle, g.chr, eye(x, y), self::place(x, y))
        })
    });
    let cells: Vec<_> = cells.collect();
    let hole = place.map(|p| p.center());
    let far = |p: Pos2| hole.map_or(0.0, |h| h.distance(p));
    let (nearest, farthest) =
        cells.iter().map(|c| far(c.0)).fold((f32::MAX, 1.0_f32), |(a, b), d| (a.min(d), b.max(d)));
    // Few sizes and one colour, so that each character is laid out only once.
    let mut known: HashMap<(char, u32), (Arc<Galley>, egui::Vec2)> = HashMap::new();
    for (from, c, eye, (dx, dy)) in cells {
        let (at, light, small) = match place {
            Some(p) => {
                let to = p.center() + egui::vec2(dx, dy) * p.width() / 2.0;
                let near = (far(from) - nearest) / (farthest - nearest).max(1.0);
                let (at, s) = drawn_in(from, to, p.center(), near, t);
                (at, ((1.0 - s) / 0.2).min(1.0), size + (5.0_f32.min(size) - size) * s)
            }
            None => (from, 1.0 - (t / 0.5).min(1.0), size),
        };
        if light <= 0.0 {
            continue;
        }
        let small = if small > size - 0.5 { size } else { small.round() };
        let (galley, middle) = known.entry((c, small.to_bits())).or_insert_with(|| {
            let galley = paint.layout_no_wrap(c.into(), FontId::monospace(small), Color32::PLACEHOLDER);
            let glyph = galley.rows.first().and_then(|r| r.glyphs.first().map(|g| (r.pos.to_vec2(), *g)));
            let middle = glyph.map_or(egui::Vec2::ZERO, |(row, g)| {
                row + g.pos.to_vec2() + egui::vec2(g.advance_width / 2.0, -g.font_height * 0.3)
            });
            (galley, middle)
        });
        let color = if eye { theme::eye() } else { theme::accent() };
        paint.galley(at - *middle, galley.clone(), color.gamma_multiply(light));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
