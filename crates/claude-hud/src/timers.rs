//! Timers that Claude set itself (`CronCreate`, `ScheduleWakeup`). They live in Claude's process and it tells nobody when they
//! ring, so this reads what its tools answered and counts on from there. Asking Claude would cost tokens.

use crate::{theme, timed};
use claude_link::clock::{self, Local};
use eframe::egui::{self, RichText, ScrollArea, Ui};
use serde_json::Value;
use std::time::Duration;

/// `ScheduleWakeup` has no id, and there is only one at a time.
const WAKEUP: &str = "wakeup";

#[derive(Debug, Clone, PartialEq)]
pub struct Timer {
    pub id: String,
    /// Seconds since 1970. `None`: it repeats, but we can't tell when.
    pub at: Option<u64>,
    /// When it repeats, as Claude wrote it: `13,43 * * * *`.
    pub cron: Option<String>,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Timers(Vec<Timer>);

impl Timers {
    /// A tool of Claude has answered. `told`: the answer as data. Unknown forms change nothing.
    pub fn answered(&mut self, tool: &str, input: &Value, told: &Value) {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        match tool {
            "CronCreate" => {
                let Some(id) = told["id"].as_str() else { return };
                let cron = (told["recurring"] == true).then(|| text(&input["cron"]));
                self.put(id, seconds(&told["nextFireAt"]), cron, text(&input["prompt"]));
            }
            "CronDelete" => self.0.retain(|t| Some(t.id.as_str()) != input["id"].as_str()),
            "CronList" => {
                let Some(jobs) = told["jobs"].as_array() else { return };
                self.0.retain(|t| t.id == WAKEUP);
                for j in jobs {
                    let Some(id) = j["id"].as_str() else { continue };
                    let cron = (j["recurring"] == true).then(|| text(&j["cron"]));
                    self.put(id, seconds(&j["nextFireAt"]), cron, text(&j["prompt"]));
                }
            }
            "ScheduleWakeup" if told["stopped"] == true => self.0.retain(|t| t.id != WAKEUP),
            "ScheduleWakeup" => {
                let why = if input["reason"].is_string() { &input["reason"] } else { &input["prompt"] };
                self.put(WAKEUP, seconds(&told["scheduledFor"]), None, text(why));
            }
            _ => {}
        }
    }

    fn put(&mut self, id: &str, at: Option<u64>, cron: Option<String>, text: String) {
        if at.is_none() && cron.is_none() {
            return;
        }
        self.0.retain(|t| t.id != id);
        self.0.push(Timer { id: id.to_owned(), at, cron, text });
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether one is still to ring. One that rang is taken out only where it is shown.
    pub fn to_come(&self, now: u64) -> bool {
        self.0.iter().any(|t| t.cron.is_some() || t.at.is_none_or(|at| at > now))
    }

    /// The next one first. One that rang is gone, or has its next time.
    pub fn at(&mut self, now: u64) -> &[Timer] {
        self.0.retain_mut(|t| {
            let Some(at) = t.at.filter(|at| *at <= now) else { return true };
            t.at = t.cron.as_deref().and_then(|cron| following(cron, at, now));
            t.cron.is_some()
        });
        self.0.sort_by_key(|t| t.at.unwrap_or(u64::MAX));
        &self.0
    }
}

/// Claude counts in milliseconds, with a fraction.
fn seconds(v: &Value) -> Option<u64> {
    v.as_f64().map(|ms| (ms / 1000.0) as u64).filter(|s| *s > 0)
}

/// When a repeating timer that rang at `at` rings after `now`. Claude lets each one ring somewhat late, always by the same time.
fn following(cron: &str, at: u64, now: u64) -> Option<u64> {
    const DAY: u64 = 86_400;
    let cron = Cron::read(cron)?;
    let planned = cron.before(at)?;
    let late = at - planned;
    cron.after(now.saturating_sub(late).max(planned), 366 * DAY).map(|next| next + late)
}

/// Minute, hour, day, month and weekday.
struct Cron([Vec<bool>; 5], bool);

impl Cron {
    fn read(text: &str) -> Option<Cron> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = parts[..] else { return None };
        let mut weekdays = field(weekday, 0, 7)?;
        weekdays[0] |= weekdays[7]; // both are Sunday
        // With a day and a weekday, one of them is enough.
        let either = !day.starts_with('*') && !weekday.starts_with('*');
        Some(Cron(
            [field(minute, 0, 59)?, field(hour, 0, 23)?, field(day, 1, 31)?, field(month, 1, 12)?, weekdays],
            either,
        ))
    }

    fn day(&self, l: Local) -> bool {
        let (day, weekday) = (self.0[2][usize::from(l.day)], self.0[4][usize::from(l.weekday)]);
        self.0[3][usize::from(l.month)] && if self.1 { day || weekday } else { day && weekday }
    }

    /// The first minute after `from`, no further away than `most` seconds.
    fn after(&self, from: u64, most: u64) -> Option<u64> {
        let mut at = (from / 60 + 1) * 60;
        while at <= from.saturating_add(most) {
            let l = clock::local(at)?;
            if !self.day(l) || !self.0[1][usize::from(l.hour)] {
                at += 60 * (60 - u64::from(l.minute).min(59));
            } else if self.0[0][usize::from(l.minute)] {
                return Some(at);
            } else {
                at += 60;
            }
        }
        None
    }

    /// The last minute it was planned for. Claude is at most half an hour late.
    fn before(&self, at: u64) -> Option<u64> {
        let minute = at / 60 * 60;
        (0..=31).map(|n| minute.saturating_sub(n * 60)).find(|m| self.after(m.saturating_sub(60), 60) == Some(*m))
    }
}

/// `*`, `5`, `1-5`, `*/10` and lists of them: which numbers count.
fn field(text: &str, low: usize, high: usize) -> Option<Vec<bool>> {
    let mut on = vec![false; high + 1];
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (from, to) = match range.split_once('-') {
            _ if range == "*" => (low, high),
            Some((from, to)) => (from.parse().ok()?, to.parse().ok()?),
            None => {
                let one = range.parse().ok()?;
                (one, if part.contains('/') { high } else { one })
            }
        };
        if from < low || to > high || from > to {
            return None;
        }
        (from..=to).step_by(step).for_each(|n| on[n] = true);
    }
    Some(on)
}

/// A line for each, above the message field.
pub fn list(ui: &mut Ui, timers: &mut Timers) {
    let now = timed::now();
    let all = timers.at(now);
    let Some(first) = all.first() else { return };
    // The minutes count down, and one that rings goes.
    let left = first.at.map_or(60, |at| at.saturating_sub(now).clamp(1, 60));
    ui.ctx().request_repaint_after(Duration::from_secs(left));
    ScrollArea::vertical().id_salt("timers").max_height(80.0).show(ui, |ui| {
        for t in all {
            ui.horizontal(|ui| {
                let time = t.at.map_or_else(|| "repeats".into(), |at| timed::told(at, now));
                ui.label(RichText::new(format!("Claude's timer · {time}")).small().color(theme::accent()));
                let line = t.text.lines().next().unwrap_or_default().trim();
                let again = t.cron.as_ref().map(|c| format!("\n\nIt repeats ({c}).")).unwrap_or_default();
                let about = format!("{}{again}\n\nClaude set this itself. To stop it, ask Claude.", t.text);
                ui.add(egui::Label::new(RichText::new(line).color(theme::dim())).truncate()).on_hover_text(about);
            });
        }
    });
}
