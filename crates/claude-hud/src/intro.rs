//! The start: a ring of characters powers up. Short, any key or click ends it, and it can be switched off.

use crate::theme;
use eframe::egui::{self, Color32, FontId, TextFormat, Ui, text::LayoutJob};
use std::time::{Duration, Instant};

pub const LENGTH: Duration = Duration::from_millis(2125);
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

/// `false`: it is over.
pub fn show(ui: &mut Ui, since: Instant) -> bool {
    let t = since.elapsed().as_secs_f32() / LENGTH.as_secs_f32();
    let skip = ui.input(|i| {
        i.pointer.any_pressed()
            || i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::Paste(_))
            })
    });
    if t >= 1.0 || skip {
        return false;
    }
    egui::CentralPanel::default().show(ui, |ui| {
        // Fades at the end.
        let strength = ((1.0 - t) / 0.12).min(1.0);
        let size = (ui.available_height() / 42.0).min(ui.available_width() / 40.0).clamp(5.0, 16.0);
        let font = FontId::monospace(size);
        // Measured, for the ring to be round in any font.
        let line = ui.painter().layout_no_wrap("#".repeat(COLUMNS), font.clone(), theme::accent());
        let wide = line.size().x / COLUMNS as f32;
        // Lines are whole pixels high, so the rest goes between the characters.
        let pixel = ui.ctx().pixels_per_point();
        let line = (2.0 * wide * pixel).ceil() / pixel;
        let mut job = LayoutJob::default();
        let format = |light, eye| {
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
            let row: Vec<_> = row.into_iter().enumerate().map(|(x, c)| (c.0, c.1, eye(x, y))).collect();
            for run in row.chunk_by(|a, b| (a.1, a.2) == (b.1, b.2)) {
                job.append(&run.iter().map(|c| c.0).collect::<String>(), 0.0, format(run[0].1, run[0].2));
            }
            job.append("\n", 0.0, format(Light::Off, false));
        }
        let picture = ui.painter().layout_job(job);
        let place = ui.max_rect().center() - picture.size() / 2.0;
        ui.painter().galley(place, picture, theme::accent());
    });
    ui.ctx().request_repaint();
    true
}
