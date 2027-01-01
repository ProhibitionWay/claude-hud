//! The small list above the mascot: which project tests or builds, and who waits for it (`turns.rs`).

use crate::{
    live::{Live, RANKS, Times},
    theme,
    turns::{OTHER, Queue, Row},
};
use claude_link::clock as time_of_day;
use eframe::egui::{self, Align, Layout, RichText, Sense, Ui};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// So often the queue is looked at.
pub const EVERY: Duration = Duration::from_secs(5);
const LINE: f32 = 17.0;
const MARGIN: f32 = 6.0;

/// What the owner does with it.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// This project goes before that one, or behind all.
    Put(String, Option<String>),
    Rank(String, i64),
    /// This project starts now. If a test has to be stopped for it, that of the second one; it is next.
    Start(String, Option<String>),
}

/// The height it needs. `None`: nobody is there, or there is no room for it.
pub fn height(queue: &Queue, room: f32) -> Option<f32> {
    let rows = queue.at_work.len() + queue.waiting.len();
    let height = (rows.max(1) + 1) as f32 * LINE + 2.0 * MARGIN;
    (!queue.live.hidden && (rows > 0 || queue.live.empty) && height <= room).then_some(height)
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

/// The time of one that is at work or waits.
fn time(r: &Row, at_work: bool, times: Times, now: u64) -> String {
    let so_far = r.since.map(|s| now.saturating_sub(s));
    let so_far_text = so_far.map(clock).unwrap_or_default();
    let day = |at: u64| time_of_day::local(at).map(time_of_day::shown).unwrap_or_default();
    // At least so long, if something before it has no estimate.
    let least = |s: u64, more: bool| if more { format!("{}+", about(s)) } else { about(s) };
    match (times, at_work, r.usual) {
        (Times::Off, false, _) => String::new(),
        (Times::Task, true, Some(usual)) => format!("{so_far_text} of {}", about(usual)),
        (Times::Task, false, usual) => usual.map_or_else(|| "no data".into(), about),
        (Times::Finish, true, Some(_)) if !r.more => about(r.left),
        (Times::Start, true, _) => r.since.map(day).unwrap_or_default(),
        (Times::AllWaits, ..) => clock(r.waited),
        (Times::Hardware, ..) => clock(r.held),
        (_, true, _) | (Times::Waited, ..) => so_far_text,
        (Times::Wait | Times::Finish, false, _) if r.next => "now".into(),
        (Times::Start, false, _) if r.next => "now".into(),
        (Times::Wait, false, _) => least(r.left, r.more),
        (Times::Finish, false, usual) => least(r.left + usual.unwrap_or(0), r.more || usual.is_none()),
        (Times::Start, false, _) => format!("{}{}", day(now + r.left), if r.more { "+" } else { "" }),
    }
}

/// Before which one it goes, if it is let go there. `at`: the pointer, in lines from the first that can be moved.
fn target(rows: &[&Row], at: f32) -> Option<String> {
    rows.get(at.round().max(0.0) as usize).map(|r| r.project.clone())
}

/// `here`: this project, as `window::plain` writes it.
pub fn show(ui: &mut Ui, queue: &Queue, here: &str) -> Option<Act> {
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
    let times = queue.live.times;
    let (_, _, title, meant) = times.told();
    let most = match queue.live.at_once() {
        1 => "One project".to_owned(),
        n => format!("Up to {n} projects"),
    };
    let hint = format!(
        "{most} at a time tests or builds on this PC, and this is the place of this project.\n{meant}.\n\
         Queue order: {}. Other choices: Settings, LIVE QUEUE",
        queue.live.order.told().1
    );
    let rect = ui.allocate_exact_size(egui::vec2(ui.available_width(), LINE), Sense::hover());
    let name = RichText::new(format!("Live Queue{mine}")).small().strong().color(theme::accent());
    line(ui, rect.0, name, RichText::new(title).small().color(theme::accent()), |_| ());
    rect.1.on_hover_text(hint);
    if queue.at_work.is_empty() && queue.waiting.is_empty() {
        ui.label(RichText::new("Nothing running").small().color(theme::dim()));
    }
    for r in &queue.at_work {
        let rect = ui.allocate_exact_size(egui::vec2(ui.available_width(), LINE), Sense::hover());
        let time = RichText::new(time(r, true, times, now)).small().color(theme::good());
        line(ui, rect.0, name_of(r, "▶", theme::good(), r.project == here), time, |_| ());
        rect.1.on_hover_text(more(queue, r, now, true));
    }
    let movable: Vec<&Row> = queue.waiting.iter().filter(|r| !r.next).collect();
    let mut act = None;
    let mut first = None;
    for (i, r) in queue.waiting.iter().enumerate() {
        let size = egui::vec2(ui.available_width(), LINE);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let time = RichText::new(time(r, false, times, now)).small().color(theme::dim());
        let name = name_of(r, &format!("{}.", i + 1), theme::dim(), r.project == here);
        let Some(at) = movable.iter().position(|m| m.project == r.project) else {
            line(ui, rect, name, time, |_| ());
            ui.interact(rect, ui.scope_id().with(("next", &r.project)), Sense::hover())
                .on_hover_text(more(queue, r, now, false));
            continue;
        };
        let top = *first.get_or_insert(rect.top());
        let before = |to: usize| Some(Act::Put(r.project.clone(), movable.get(to).map(|m| m.project.clone())));
        let row = ui.interact(rect, ui.scope_id().with(("waits", &r.project)), Sense::click_and_drag());
        let last = movable.len() - 1;
        line(ui, rect, name, time, |ui| {
            // From the right.
            for (sign, about, can, to) in [("▼", "down", at < last, at + 2), ("▲", "up", at > 0, at.saturating_sub(1))]
            {
                let button = egui::Button::new(RichText::new(sign).small().color(theme::accent())).frame(false);
                let r2 = ui.add_enabled(can, button.min_size(egui::vec2(12.0, LINE)));
                let label = format!("Move {} {about}", r.name);
                r2.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can, &label));
                if r2.on_hover_text(label).clicked() {
                    act = before(to);
                }
            }
        });
        let pointer = row.interact_pointer_pos().map(|p| (p.y - top) / LINE);
        if let Some(p) = pointer.filter(|_| row.dragged()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let y = top + p.round().clamp(0.0, movable.len() as f32) * LINE;
            ui.painter().hline(rect.x_range(), y, egui::Stroke::new(2.0, theme::warn()));
        }
        if let Some(p) = pointer.filter(|_| row.drag_stopped()) {
            act = Some(Act::Put(r.project.clone(), target(&movable, p)));
        }
        row.context_menu(|ui| {
            for (name, can, about, instead) in now_or_why(queue, r) {
                let button = ui.add_enabled(can, egui::Button::new(name));
                if button.on_hover_text(&about).on_disabled_hover_text(about).clicked() {
                    act = Some(Act::Start(r.project.clone(), instead));
                    ui.close();
                }
            }
            ui.separator();
            for (name, can, to) in [
                ("Move to the front", at > 0, 0),
                ("Move up", at > 0, at.saturating_sub(1)),
                ("Move down", at < last, at + 2),
                ("Move to the end", at < last, movable.len()),
            ] {
                if ui.add_enabled(can, egui::Button::new(name)).clicked() {
                    act = before(to);
                    ui.close();
                }
            }
            ui.separator();
            let rank = queue.live.ranks.get(&r.project).copied().unwrap_or(0);
            for (n, name) in RANKS {
                if ui.radio(rank == n, format!("{name} priority")).clicked() {
                    act = Some(Act::Rank(r.project.clone(), n));
                    ui.close();
                }
            }
        });
        if !row.dragged() {
            row.on_hover_text(more(queue, r, now, false));
        }
    }
    // One that goes before itself or before the one behind it stays.
    act.filter(|a| match a {
        Act::Put(p, to) => {
            let at = movable.iter().position(|m| m.project == *p);
            to.as_ref() != Some(p) && at.is_some_and(|at| movable.get(at + 1).map(|m| &m.project) != to.as_ref())
        }
        Act::Rank(..) | Act::Start(..) => true,
    })
}

/// How it can be started at once: the name of the button, whether it can be clicked, what it does or why not, and who is stopped for it.
fn now_or_why(queue: &Queue, r: &Row) -> Vec<(String, bool, String, Option<String>)> {
    // A packaged build runs alone too.
    let all = queue.at_work.iter().chain(&queue.waiting).filter(|r| !r.guess);
    let live = &queue.live.with_tasks(all.filter_map(|r| Some((r.project.as_str(), r.kind?))));
    let start = || "Start now!".to_owned();
    if !r.waits {
        return vec![(
            start(),
            false,
            "Its Claude does not wait for the turn yet, so it would not notice".into(),
            None,
        )];
    }
    let running: Vec<&Row> = queue.at_work.iter().filter(|a| a.project != r.project).collect();
    if live.room(&r.project, running.iter().map(|a| a.project.as_str())) {
        return vec![(start(), true, format!("{} gets the turn at once, nothing is stopped", r.name), None)];
    }
    let others: Vec<&Row> = running.iter().copied().filter(|a| a.project != OTHER).collect();
    if others.len() < running.len() && !live.room(&r.project, [OTHER]) {
        let about =
            "A program runs that belongs to none of the projects. It is not stopped from here: close it yourself";
        return vec![(start(), false, about.into(), None)];
    }
    let about = |names: &str| {
        format!(
            "Stops the test of {names} at once, also a game that is open for you, and {} starts.\n{names} is next after that and starts its \
             test again from the beginning",
            r.name
        )
    };
    // Whether it is enough to stop one of them.
    let enough =
        |a: &Row| live.room(&r.project, running.iter().map(|b| b.project.as_str()).filter(|b| *b != a.project));
    if others.len() > 1 && others.iter().all(|a| enough(a)) {
        let one =
            |a: &&Row| (format!("Start now, instead of {}", a.name), true, about(&a.name), Some(a.project.clone()));
        return others.iter().map(one).collect();
    }
    let names: Vec<&str> = others.iter().map(|a| a.name.as_str()).collect();
    vec![(start(), true, about(&names.join(" and ")), None)]
}

/// The same at once on the screen, before the file is written and read again.
pub fn apply(queue: &mut Queue, act: &Act) {
    let (project, before) = match act {
        Act::Put(project, before) => (project, before.clone()),
        Act::Start(project, _) => (project, queue.waiting.first().map(|r| r.project.clone())),
        Act::Rank(..) => return,
    };
    let first = matches!(act, Act::Start(..));
    let Some(at) = queue.waiting.iter().position(|r| r.project == *project) else { return };
    let mut row = queue.waiting.remove(at);
    row.next |= first;
    let to = before.as_ref().and_then(|b| queue.waiting.iter().position(|r| r.project == *b));
    queue.waiting.insert(if first { 0 } else { to.unwrap_or(queue.waiting.len()) }, row);
}

/// With the new rank of the project, if there is one.
pub fn ranked(live: &Live, act: &Act) -> Option<Live> {
    let Act::Rank(project, rank) = act else { return None };
    let mut live = live.clone();
    live.give(project, *rank);
    Some(live)
}

fn name_of(r: &Row, sign: &str, color: egui::Color32, here: bool) -> RichText {
    let kind = r.kind.map(|k| format!("  {}{}", k.name(), if r.guess { "?" } else { "" })).unwrap_or_default();
    let name = RichText::new(format!("{sign} {}{kind}", r.name)).small();
    if here { name.strong().color(theme::accent()) } else { name.color(color) }
}

/// All that is known of it, for the mouse.
fn more(queue: &Queue, r: &Row, now: u64, at_work: bool) -> String {
    let mut lines = vec![match r.kind {
        Some(kind) => format!("{}: {}", r.name, kind.name()),
        None => r.name.clone(),
    }];
    if queue.live.heavy.contains(&r.project) {
        lines.push("Resource Heavy: it tests alone".into());
    } else if r.alone {
        lines.push("Resource Heavy: its Claude chose that for this test".into());
    } else if queue.live.asks(&r.project) {
        lines.push("Its Claude chose: others may test beside this one".into());
    } else if !r.guess && r.kind.is_some_and(|k| queue.live.alone(k)) {
        let what = if r.kind == Some(crate::turns::Kind::Play) { "Play-Test" } else { "packaged build" };
        lines.push(format!("Resource Heavy: a {what} runs alone"));
    }
    if r.guess {
        lines.push(match r.kind {
            Some(_) => "It did not say what it waits for, so it waits as an Auto-Test. This is what it ran last".into(),
            None => "It did not say what it waits for".into(),
        });
    }
    if r.stopped {
        lines.push("You stopped its test for another one. It is next, and starts again from the beginning".into());
    }
    let time = r.since.map(|s| clock(now.saturating_sub(s)));
    match time {
        _ if r.next => lines.push("Its turn: it may start now".into()),
        Some(time) if at_work => lines.push(format!("At work for {time}")),
        Some(time) => lines.push(format!("In the queue for {time}")),
        None => {}
    }
    lines.push(match r.usual {
        Some(usual) => format!("Usually takes {}, from earlier runs", about(usual)),
        None => "What it usually takes is known after its first run".into(),
    });
    lines.push(format!("In the past 3 hours: waited {}, hardware used {}", clock(r.waited), clock(r.held)));
    if !at_work && !r.next {
        lines.push("Drag it, use the arrows, or right-click to change the order".into());
    }
    lines.join("\n")
}

/// `middle`: what is left of the right text, from the right.
fn line(ui: &mut Ui, rect: egui::Rect, left: RichText, right: RichText, middle: impl FnOnce(&mut Ui)) {
    let layout = Layout::right_to_left(Align::Center);
    let mut own = ui.new_child(egui::UiBuilder::new().id_salt(rect.top() as i32).max_rect(rect).layout(layout));
    own.spacing_mut().item_spacing.x = 4.0;
    // Nothing in it is higher than the line, or the texts would not be in line.
    own.spacing_mut().interact_size.y = 0.0;
    own.spacing_mut().button_padding = egui::Vec2::ZERO;
    // The mouse is for the whole line.
    own.style_mut().interaction.selectable_labels = false;
    own.label(right);
    middle(&mut own);
    own.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(left).truncate()));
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
        queue.live.hidden = true;
        assert_eq!(height(&queue, 500.0), None);
        let empty = Queue { live: Live { empty: true, ..Live::default() }, ..Queue::default() };
        assert!(height(&empty, 500.0).is_some());
    }

    #[test]
    fn the_times_say_what_was_chosen() {
        let now = 1_000_000;
        let run = Row { since: Some(now - 125), usual: Some(720), left: 595, held: 4000, ..Row::default() };
        let wait = Row { since: Some(now - 60), usual: Some(180), left: 640, waited: 90, ..Row::default() };
        let blind = Row { usual: None, more: true, ..wait.clone() };
        let next = Row { next: true, ..wait.clone() };
        let all = |t| [time(&run, true, t, now), time(&wait, false, t, now), time(&blind, false, t, now)];
        assert_eq!(all(Times::Task), ["2:05 of ~12 min", "~3 min", "no data"]);
        assert_eq!(all(Times::Wait), ["2:05", "~11 min", "~11 min+"]);
        assert_eq!(all(Times::Finish), ["~10 min", "~14 min", "~11 min+"]);
        assert_eq!(all(Times::Waited), ["2:05", "1:00", "1:00"]);
        assert_eq!(all(Times::AllWaits), ["0:00", "1:30", "1:30"]);
        assert_eq!(all(Times::Hardware), ["1:06:40", "0:00", "0:00"]);
        assert_eq!(all(Times::Off), ["2:05", "", ""]);
        let at = |s| time_of_day::shown(time_of_day::local(s).unwrap());
        assert_eq!(all(Times::Start), [at(now - 125), at(now + 640), format!("{}+", at(now + 640))]);
        assert_eq!(time(&next, false, Times::Wait, now), "now");
    }
}
