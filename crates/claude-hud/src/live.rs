//! What the owner chose for the Live Queue: what is shown, and who comes first. In `queue.json`, for all projects: `docs/CHECKS.md`.

use crate::settings;
use eframe::egui::{self, RichText, TextEdit, Ui};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What the column with the times says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Times {
    #[default]
    Task,
    Wait,
    Finish,
    Start,
    Waited,
    Off,
}

impl Times {
    pub const ALL: [Times; 6] = [Times::Task, Times::Wait, Times::Finish, Times::Start, Times::Waited, Times::Off];

    /// Its key, what the settings call it, the title of the column, and what it means.
    pub fn told(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Times::Task => {
                ("task", "Time of the task", "Est. time", "What the task usually takes, from its earlier runs")
            }
            Times::Wait => {
                ("wait", "Wait until its turn", "Est. wait", "How long until it is its turn: all that is before it")
            }
            Times::Finish => ("finish", "Time until it is done", "Est. done in", "Its wait and its task together"),
            Times::Start => ("start", "Time of day it starts", "Est. start", "When it is likely to be its turn"),
            Times::Waited => ("waited", "Waited so far", "Waited", "How long it has been in the queue. No estimate"),
            Times::Off => ("off", "None", "", "Only the order, and how long what runs has been running"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    pub hidden: bool,
    /// Shown also when nobody is there.
    pub empty: bool,
    pub times: Times,
    pub play_first: bool,
    /// Compiles take no turn: they wait for nobody, nobody waits for them, and they are not shown.
    pub free_builds: bool,
    /// A Claude that waits for its turn is sent to other open work.
    pub work: bool,
    /// More names of Play-Tests, as in "Tests and builds".
    pub plays: String,
    /// In minutes. 0: no limit.
    pub longest: u64,
    /// How many minutes a test may take, as Claude is told. 0: no limit. Then those of projects that differ.
    pub test: u64,
    pub tests: BTreeMap<String, u64>,
    /// 1 comes before the others, -1 after them. By `window::plain`.
    pub ranks: BTreeMap<String, i64>,
}

/// The names of the ranks.
pub const RANKS: [(i64, &str); 3] = [(1, "High"), (0, "Normal"), (-1, "Low")];

impl Live {
    pub fn read(v: &Value) -> Live {
        let ranks = v["ranks"].as_object().into_iter().flatten();
        let tests = v["tests"].as_object().into_iter().flatten();
        Live {
            hidden: v["hidden"] == true,
            empty: v["empty"] == true,
            times: Times::ALL.into_iter().find(|t| v["times"] == t.told().0).unwrap_or_default(),
            play_first: v["play_first"] == true,
            free_builds: v["free_builds"] == true,
            work: v["work"] == true,
            plays: v["plays"].as_str().unwrap_or_default().to_owned(),
            longest: v["longest"].as_u64().unwrap_or(0),
            test: v["test"].as_u64().unwrap_or(0),
            tests: tests.filter_map(|(p, t)| Some((p.clone(), t.as_u64()?))).collect(),
            ranks: ranks.filter_map(|(p, r)| Some((p.clone(), r.as_i64()?))).collect(),
        }
    }

    pub fn written(&self) -> Value {
        json!({"hidden": self.hidden, "empty": self.empty, "times": self.times.told().0, "play_first": self.play_first,
            "free_builds": self.free_builds, "work": self.work,
            "plays": self.plays, "longest": self.longest, "test": self.test, "tests": self.tests, "ranks": self.ranks})
    }

    pub fn give(&mut self, project: &str, rank: i64) {
        self.ranks.remove(project);
        if rank != 0 {
            self.ranks.insert(project.to_owned(), rank);
        }
    }

    /// In minutes. 0: no limit.
    pub fn limit(&self, project: &str) -> u64 {
        self.tests.get(project).copied().unwrap_or(self.test)
    }

    /// As for all: then it follows that.
    fn limits(&mut self, project: &str, minutes: u64) {
        self.tests.remove(project);
        if minutes != self.test {
            self.tests.insert(project.to_owned(), minutes);
        }
    }

    /// Whether the order may be another one with these.
    pub fn orders_as(&self, other: &Live) -> bool {
        let order = |l: &Live| (l.play_first, l.free_builds, l.plays.clone(), l.ranks.clone());
        order(self) == order(other)
    }
}

/// The part of the settings page. `projects`: those that ever took a turn, with their names.
pub fn show(ui: &mut Ui, live: &mut Live, projects: &[(String, String)]) {
    let text = "Who tests or builds, and who waits, above the figure at the lower left. In the list itself, move a waiting project \
                with its arrows, by dragging it, or with a right click.";
    ui.label(RichText::new(text).small().color(crate::theme::dim()));
    egui::Grid::new("live queue").num_columns(2).min_col_width(115.0).spacing([24.0, 8.0]).show(ui, |ui| {
        let mut switch = |name: &str, about: &str, on: &mut bool| {
            let both = [true, false].map(|on| (on.to_string(), settings::on_off(on).to_owned(), String::new()));
            choose(ui, name, about, on, &both, |on| on.to_string());
        };
        let mut shown = !live.hidden;
        switch("Show Live Queue", "Hidden, the projects take turns all the same", &mut shown);
        live.hidden = !shown;
        switch("Show when empty", "The area stays when nothing runs or waits, so nothing moves", &mut live.empty);
        let about = "A game opened for you to try goes ahead of waiting Auto-Tests and Compiles";
        switch("Play-Tests go first", about, &mut live.play_first);
        let about = "Compiles start at once, also beside a test or another build, and are not in the list. A script that builds and \
                     then tests still takes its turn. Unreal itself allows one build at a time for each installed engine: a second one \
                     waits with -WaitMutex, else it fails";
        switch("Leave out Compiles", about, &mut live.free_builds);
        let about = "A Claude that waits for its turn takes other open work that needs no test or build. It reads the notes that Claudes of the \
                     same project share, and leaves alone what another one works on. With Auto-Run it is sent on once per wait if it \
                     stops. This costs tokens; waiting costs none";
        switch("Work while waiting", about, &mut live.work);
        let all = Times::ALL.map(|t| (t.told().0.to_owned(), t.told().1.to_owned(), t.told().3.to_owned()));
        choose(ui, "Times", "What the times beside the projects say", &mut live.times, &all, |t| t.told().0.to_owned());
        let name = |n: u64| if n == 0 { "No limit".to_owned() } else { format!("{n} min") };
        let steps = [0, 10, 20, 30, 45, 60, 90, 120].map(|n| (n.to_string(), name(n), String::new()));
        let about = "After so long a project can't start its next task while others wait. What runs is never stopped";
        choose(ui, "Longest turn", about, &mut live.longest, &steps, |n| n.to_string());
        let about = "Claude is told that a test may take so many minutes, and to break longer ones into parts. One that usually takes longer \
                     is held back once, with that request. Nothing that runs is cut off. For Auto-Tests, not for Play-Tests or Compiles";
        minutes(ui, "Longest test", about, &mut live.test);
        let label = ui.label("Also Play-Tests");
        let field = TextEdit::singleline(&mut live.plays).hint_text("Known by their names").desired_width(260.0);
        let about = "Scripts that open a game for you to try, with commas between, such as Start-Demo.ps1, Show*. \
                     Names with \"manual\", \"playtest\", or that begin with \"watch\" or \"play\", are known";
        ui.add(field).labelled_by(label.id).on_hover_text(about);
        ui.end_row();
        let ranks = RANKS.map(|(n, name)| (n.to_string(), name.to_owned(), String::new()));
        for (project, name) in projects {
            let mut rank = live.ranks.get(project).copied().unwrap_or(0);
            let about = format!("{project}\nHigh goes ahead of the others that wait. It never stops what runs");
            choose(ui, &format!("Priority of {name}"), &about, &mut rank, &ranks, |r| r.to_string());
            live.give(project, rank);
            let mut limit = live.limit(project);
            let about = format!("{project}\nAs under \"Longest test\" until you change it here");
            minutes(ui, &format!("Longest test of {name}"), &about, &mut limit);
            live.limits(project, limit);
        }
    });
}

/// One line with a number to type or to drag.
fn minutes(ui: &mut Ui, name: &str, about: &str, value: &mut u64) {
    let label = ui.label(name).on_hover_text(about);
    let number = egui::DragValue::new(value).range(0..=600).speed(0.2).update_while_editing(false);
    let shown = number
        .custom_formatter(|n, _| if n < 1.0 { "No limit".into() } else { format!("{n:.0} min") })
        .custom_parser(|t| {
            let digits: String = t.trim().chars().take_while(char::is_ascii_digit).collect();
            if digits.is_empty() {
                t.trim().to_lowercase().starts_with("no").then_some(0.0)
            } else {
                digits.parse().ok()
            }
        });
    ui.add(shown).labelled_by(label.id).on_hover_text("Click to type the minutes, or drag. 0: no limit");
    ui.end_row();
}

/// One line with a dropdown, for what always has a value.
fn choose<T: Known>(
    ui: &mut Ui,
    name: &str,
    about: &str,
    value: &mut T,
    all: &[(String, String, String)],
    key: impl Fn(&T) -> String,
) {
    let now = key(value);
    let shown = all.iter().find(|o| o.0 == now).map_or(now.as_str(), |o| &o.1).to_owned();
    ui.label(name).on_hover_text(about);
    let mut chosen = now.clone();
    let r = egui::ComboBox::from_id_salt(name).width(260.0).selected_text(shown).show_ui(ui, |ui| {
        for (key, shown, about) in all {
            let r = ui.selectable_value(&mut chosen, key.clone(), shown);
            if !about.is_empty() {
                r.on_hover_text(about);
            }
        }
    });
    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
    ui.end_row();
    if chosen != now
        && let Some(new) = T::of(&chosen)
    {
        *value = new;
    }
}

trait Known: Sized {
    fn of(key: &str) -> Option<Self>;
}

macro_rules! known {
    ($($t:ty),*) => { $(impl Known for $t { fn of(key: &str) -> Option<Self> { key.parse().ok() } })* };
}
known!(bool, u64, i64);

impl Known for Times {
    fn of(key: &str) -> Option<Times> {
        Times::ALL.into_iter().find(|t| t.told().0 == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_chosen_is_kept() {
        assert_eq!(Live::read(&json!(null)), Live::default());
        for times in Times::ALL {
            let mut live = Live {
                hidden: true,
                empty: true,
                times,
                play_first: true,
                free_builds: true,
                work: true,
                longest: 30,
                ..Live::default()
            };
            live.plays = "Show*".into();
            live.give("a", 1);
            live.give("b", -1);
            live.give("b", 0);
            live.test = 10;
            live.limits("a", 20);
            live.limits("b", 10);
            assert_eq!((live.limit("a"), live.limit("b"), live.tests.len()), (20, 10, 1));
            assert_eq!(Live::read(&live.written()), live);
            assert_eq!(live.ranks.len(), 1);
        }
    }
}
