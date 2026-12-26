//! The small list above the mascot: which project tests or builds, and who waits for it (`turns.rs`).

use crate::{
    theme,
    turns::{Queue, Row},
};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// So often the queue is looked at.
pub const EVERY: Duration = Duration::from_secs(5);
const LINE: f32 = 17.0;
const MARGIN: f32 = 6.0;

/// The height it needs. `None`: nobody is there, or there is no room for it.
pub fn height(queue: &Queue, room: f32) -> Option<f32> {
    let rows = queue.at_work.len() + queue.waiting.len();
    let height = (rows + 1) as f32 * LINE + 2.0 * MARGIN;
    (rows > 0 && height <= room).then_some(height)
}

/// A running clock.
fn clock(s: u64) -> String {
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// An estimate: no more exact than it is.
fn about(s: u64) -> String {
    match s {
        0..90 => format!("~{} s", s.max(5).div_ceil(5) * 5),
        90..5400 => format!("~{} min", (s + 30) / 60),
        _ => format!("~{:.1} h", s as f64 / 3600.0),
    }
}

fn place(n: usize) -> String {
    let end = match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

/// `here`: this project, as `window::plain` writes it.
pub fn show(ui: &mut Ui, queue: &Queue, here: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    if !queue.at_work.is_empty() {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(MARGIN);
    let waits = queue.waiting.iter().position(|r| r.project == here);
    let mine = match waits {
        Some(i) if queue.waiting[i].next => " · next".into(),
        Some(i) => format!(" · {}", place(i + 1)),
        None if queue.at_work.iter().any(|r| r.project == here) => " · at work".into(),
        None => String::new(),
    };
    let title = RichText::new(format!("Live Queue{mine}")).small().strong().color(theme::accent());
    let time = RichText::new("Est. time").small().color(theme::accent());
    let hint = "One project at a time tests or builds on this PC, and this is the place of this project.\n\
                 Est. time: what each task usually takes, from its earlier runs. At work: the time so far, of that";
    line(ui, title, time, hint);
    for r in &queue.at_work {
        let time = r.since.map(|s| clock(now.saturating_sub(s))).unwrap_or_default();
        let time = match r.usual {
            Some(usual) => format!("{time} of {}", about(usual)),
            None => time,
        };
        let more = match r.usual {
            Some(_) => "At work for so long, and what it usually takes",
            None => "At work for so long. What it usually takes is known after its first run",
        };
        row(ui, "▶", r, &time, more, theme::good(), r.project == here);
    }
    for (i, r) in queue.waiting.iter().enumerate() {
        let time = r.usual.map_or_else(|| "no estimate yet".into(), about);
        let mut more = match r.usual {
            Some(_) => "What it usually takes, from its earlier runs".to_owned(),
            None => "What it usually takes is known after its first run".to_owned(),
        };
        if r.next {
            more = format!("Its turn: it may start now. {more}");
        } else if let Some(since) = r.since {
            more = format!("Waits for {}. {more}", clock(now.saturating_sub(since)));
        }
        row(ui, &format!("{}.", i + 1), r, &time, &more, theme::dim(), r.project == here);
    }
}

fn row(ui: &mut Ui, sign: &str, r: &Row, time: &str, more: &str, color: egui::Color32, here: bool) {
    let what = if r.what.is_empty() { "a test or build" } else { r.what.as_str() };
    let mut name = RichText::new(format!("{sign} {}", r.name)).small();
    name = if here { name.strong().color(theme::accent()) } else { name.color(color) };
    let time = RichText::new(time).small().color(color);
    line(ui, name, time, &format!("{}: {what}\n{more}", r.name));
}

fn line(ui: &mut Ui, left: RichText, right: RichText, about: &str) {
    let size = egui::vec2(ui.available_width(), LINE);
    let r = ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
        ui.label(right);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(left).truncate()));
    });
    r.response.on_hover_text(about);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_short() {
        assert_eq!([5, 65, 3725].map(clock), ["0:05", "1:05", "1:02:05"]);
        assert_eq!([0, 41, 100, 720, 9000].map(about), ["~5 s", "~45 s", "~2 min", "~12 min", "~2.5 h"]);
        assert_eq!([1, 2, 3, 4, 11, 22].map(place), ["1st", "2nd", "3rd", "4th", "11th", "22nd"]);
    }

    #[test]
    fn it_takes_no_room_it_does_not_have() {
        let mut queue = Queue::default();
        assert_eq!(height(&queue, 500.0), None);
        queue.waiting = vec![Row::default(); 4];
        assert!(height(&queue, 500.0).is_some_and(|h| h < 110.0));
        assert_eq!(height(&queue, 60.0), None);
    }
}
