//! What the owner chose for the Live Queue: what is shown, and who comes first. In `queue.json`, for all projects: `docs/CHECKS.md`.

use crate::{settings, turns::Kind};
use eframe::egui::{self, RichText, Ui};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// What the column with the times says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Times {
    #[default]
    Task,
    Wait,
    Finish,
    Start,
    Waited,
    AllWaits,
    Hardware,
    Off,
}

impl Times {
    pub const ALL: [Times; 8] = [
        Times::Task,
        Times::Wait,
        Times::Finish,
        Times::Start,
        Times::Waited,
        Times::AllWaits,
        Times::Hardware,
        Times::Off,
    ];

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
            Times::AllWaits => {
                ("all_waits", "Waited in the past 3 hours", "Waited, 3 h", "All its waits of the past 3 hours together")
            }
            Times::Hardware => (
                "hardware",
                "Hardware time in the past 3 hours",
                "Used, 3 h",
                "How long it was at work in the past 3 hours: tests, Play-Tests and builds",
            ),
            Times::Off => ("off", "None", "", "Only the order, and how long what runs has been running"),
        }
    }
}

/// Who comes first of those that are as important.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Order {
    #[default]
    Line,
    Waited,
    Held,
}

impl Order {
    pub const ALL: [Order; 3] = [Order::Line, Order::Waited, Order::Held];

    /// Its key, what the settings call it, and what it means.
    pub fn told(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Order::Line => ("line", "Place in line", "First come, first served"),
            Order::Waited => (
                "waited",
                "Longest wait first (past 3 hours)",
                "All waits of a project in the past 3 hours are added up. The one that waited longest is next",
            ),
            Order::Held => (
                "held",
                "Least hardware time first (past 3 hours)",
                "The project that was at work for the shortest time in the past 3 hours is next. Tests, Play-Tests and builds count",
            ),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    pub hidden: bool,
    /// Shown also when nobody is there.
    pub empty: bool,
    pub times: Times,
    pub order: Order,
    pub play_first: bool,
    /// Normal builds take a turn too. Else they wait for nobody, nobody waits for them, and they are not shown.
    pub builds: bool,
    /// The same for packaged builds, which take a turn unless this is on.
    pub free_packages: bool,
    /// A packaged build may run beside others. Else it runs alone, whatever is chosen for its project.
    pub light_packages: bool,
    /// A Play-Test runs alone, whatever is chosen for its project.
    pub heavy_play: bool,
    /// A Claude that waits for its turn is sent to other open work.
    pub work: bool,
    /// So many projects test at the same time. 0 is 1 too.
    pub same: u64,
    /// Those that test alone, by `window::plain`.
    pub heavy: BTreeSet<String>,
    /// Those whose Claude says it for each test as it queues, by `window::plain`.
    pub chooses: BTreeSet<String>,
    /// In minutes. 0: no limit.
    pub longest: u64,
    /// How many minutes a test may take, as Claude is told. 0: no limit.
    pub test: u64,
    /// After so many minutes without the mouse or the keyboard nobody is there to play. 0: that is not looked at.
    pub away: u64,
    /// Nobody is there now, by `away`. Not kept.
    pub absent: bool,
    /// 1 comes before the others, -1 after them. By `window::plain`.
    pub ranks: BTreeMap<String, i64>,
}

/// The names of the ranks.
pub const RANKS: [(i64, &str); 3] = [(1, "High"), (0, "Normal"), (-1, "Low")];

impl Live {
    pub fn read(v: &Value) -> Live {
        let ranks = v["ranks"].as_object().into_iter().flatten();
        let heavy = v["heavy"].as_array().into_iter().flatten();
        let chooses = v["chooses"].as_array().into_iter().flatten();
        Live {
            hidden: v["hidden"] == true,
            empty: v["empty"] == true,
            times: Times::ALL.into_iter().find(|t| v["times"] == t.told().0).unwrap_or_default(),
            order: Order::ALL.into_iter().find(|o| v["order"] == o.told().0).unwrap_or_default(),
            play_first: v["play_first"] == true,
            builds: v["free_builds"] == false,
            free_packages: v["free_packages"] == true,
            light_packages: v["light_packages"] == true,
            heavy_play: v["heavy_play"] == true,
            work: v["work"] == true,
            same: v["same"].as_u64().unwrap_or(0),
            heavy: heavy.filter_map(|p| p.as_str().map(str::to_owned)).collect(),
            chooses: chooses.filter_map(|p| p.as_str().map(str::to_owned)).collect(),
            longest: v["longest"].as_u64().unwrap_or(0),
            test: v["test"].as_u64().unwrap_or(0),
            away: v["away"].as_u64().unwrap_or(0),
            absent: false,
            ranks: ranks.filter_map(|(p, r)| Some((p.clone(), r.as_i64()?))).collect(),
        }
    }

    pub fn written(&self) -> Value {
        json!({"hidden": self.hidden, "empty": self.empty, "times": self.times.told().0, "order": self.order.told().0, "play_first": self.play_first,
            "free_builds": !self.builds, "free_packages": self.free_packages, "light_packages": self.light_packages, "heavy_play": self.heavy_play, "work": self.work,
            "same": self.same, "heavy": self.heavy, "chooses": self.chooses, "longest": self.longest, "test": self.test, "away": self.away, "ranks": self.ranks})
    }

    pub fn give(&mut self, project: &str, rank: i64) {
        self.ranks.remove(project);
        if rank != 0 {
            self.ranks.insert(project.to_owned(), rank);
        }
    }

    pub fn at_once(&self) -> usize {
        self.same.max(1) as usize
    }

    /// Whether this one has to say if a test of it runs alone. With one at a time it makes no difference.
    pub fn asks(&self, project: &str) -> bool {
        self.at_once() > 1 && self.chooses.contains(project)
    }

    /// Whether nobody is there to play after so many seconds without the mouse or the keyboard.
    pub fn gone(&self, untouched: u64) -> bool {
        self.away > 0 && untouched >= self.away * 60
    }

    /// It needs the owner, who is not there: it does not start, and holds up nobody.
    pub fn held(&self, kind: Kind) -> bool {
        self.absent && kind == Kind::Play
    }

    /// Takes no turn.
    pub fn free(&self, kind: Kind) -> bool {
        match kind {
            Kind::Compile => !self.builds,
            Kind::Package => self.free_packages,
            Kind::Auto | Kind::Play => false,
        }
    }

    /// It runs alone, whatever project it is of.
    pub fn alone(&self, kind: Kind) -> bool {
        match kind {
            Kind::Package => !self.light_packages && !self.free_packages,
            Kind::Play => self.heavy_play,
            Kind::Auto | Kind::Compile => false,
        }
    }

    /// With the projects as Resource Heavy whose task is, for as long as it is.
    pub fn with_tasks<'a>(&self, tasks: impl IntoIterator<Item = (&'a str, Kind)>) -> Live {
        let mut live = self.clone();
        live.heavy.extend(tasks.into_iter().filter(|t| self.alone(t.1)).map(|t| t.0.to_owned()));
        live
    }

    /// Whether this one may test beside the others that are at it.
    pub fn room<'a>(&self, project: &str, others: impl IntoIterator<Item = &'a str>) -> bool {
        let others: BTreeSet<&str> = others.into_iter().filter(|o| *o != project).collect();
        let alone = |p: &str| self.heavy.contains(p);
        others.is_empty() || !alone(project) && !others.iter().any(|o| alone(o)) && others.len() < self.at_once()
    }

    /// Whether the order may be another one with these.
    pub fn orders_as(&self, other: &Live) -> bool {
        let order = |l: &Live| (l.order, l.play_first, l.builds, l.free_packages, l.ranks.clone());
        order(self) == order(other)
    }
}

/// The part of the settings page. `projects`: those that ever took a turn, with their names.
pub fn show(ui: &mut Ui, live: &mut Live, projects: &[(String, String)]) {
    let text = "Who tests or builds, and who waits, above the figure at the lower left. In the list itself, move a waiting project \
                with its arrows, by dragging it, or with a right click.";
    ui.label(RichText::new(text).small().color(crate::theme::dim()));
    let grid = |ui: &mut Ui, title: &str, lines: &mut dyn FnMut(&mut Ui)| {
        ui.add_space(8.0);
        ui.label(RichText::new(title).strong().color(crate::theme::accent()));
        let grid = egui::Grid::new(("live queue", title)).num_columns(2).min_col_width(115.0).spacing([24.0, 8.0]);
        grid.show(ui, |ui| lines(ui));
    };
    let switch = |ui: &mut Ui, name: &str, about: &str, on: &mut bool| {
        let both = [true, false].map(|on| (on.to_string(), settings::on_off(on).to_owned(), String::new()));
        choose(ui, name, about, on, &both, |on| on.to_string());
    };
    grid(ui, "The list", &mut |ui| {
        let mut shown = !live.hidden;
        switch(ui, "Show Live Queue", "Hidden, the projects take turns all the same", &mut shown);
        live.hidden = !shown;
        switch(ui, "Show when empty", "The area stays when nothing runs or waits, so nothing moves", &mut live.empty);
        let all = Times::ALL.map(|t| (t.told().0.to_owned(), t.told().1.to_owned(), t.told().3.to_owned()));
        choose(ui, "Times", "What the times beside the projects say", &mut live.times, &all, |t| t.told().0.to_owned());
    });
    grid(ui, "Taking turns", &mut |ui| {
        let all = Order::ALL.map(|o| (o.told().0.to_owned(), o.told().1.to_owned(), o.told().2.to_owned()));
        let about = "Who is next of those that wait. Priorities, and Play-Tests if they go first, come before this order. One that you move \
                     by hand keeps its place. The times are noted only since version 0.81.0, so the two orders by time are right \
                     once the app has run for 3 hours";
        choose(ui, "Queue order", about, &mut live.order, &all, |o| o.told().0.to_owned());
        let name = |n: u64| if n == 1 { "1, one after the other".to_owned() } else { n.to_string() };
        let steps = [1, 2, 3, 4, 5, 6].map(|n| (n.to_string(), name(n), String::new()));
        let about = "So many projects may test or build at the same time. More at once need more memory, and slow each other down. A project that \
                     is marked as Resource Heavy below always runs alone";
        let mut same = live.at_once() as u64;
        choose(ui, "Tests at the same time", about, &mut same, &steps, |n| n.to_string());
        live.same = if same == 1 { 0 } else { same };
        let about = "A game opened for you to try goes ahead of waiting Auto-Tests and builds";
        switch(ui, "Play-Tests go first", about, &mut live.play_first);
        let about = "A game opened for you to try runs alone: it starts once nobody else is at it, and nobody starts beside it. The other \
                     tests of the same project are not Resource Heavy by this";
        switch(ui, "Run Play-Tests as Resource Heavy", about, &mut live.heavy_play);
        let about = "A Claude that waits for its turn takes other open work that needs no test or build. It reads the notes that Claudes of the \
                     same project share, and leaves alone what another one works on. With Auto-Run it is sent on once per wait if it \
                     stops. This costs tokens; waiting costs none";
        switch(ui, "Work while waiting", about, &mut live.work);
        let name = |n: u64| if n == 0 { "No limit".to_owned() } else { format!("{n} min") };
        let steps = [0, 10, 20, 30, 45, 60, 90, 120].map(|n| (n.to_string(), name(n), String::new()));
        let about =
            "After so long a project can't start its next task while others wait. What runs is not stopped by this";
        choose(ui, "Longest turn", about, &mut live.longest, &steps, |n| n.to_string());
        let about = "Claude is told that a test may take so many minutes, and to break longer ones into parts. One that usually takes longer \
                     is held back once, with that request. Nothing that runs is cut off. For Auto-Tests, not for Play-Tests or builds";
        minutes(ui, "Longest test", (about, "No limit"), &mut live.test);
        let about = "If nobody has touched the mouse or the keyboard for so many minutes while a Play-Test runs, its Claude is told to close it, \
                     stop and wait, and is told again when you are back. A minute before, a notice asks whether you are still there: a \
                     controller does not count for Windows. Until you are back no Play-Test starts, and one that waits holds up nobody. \
                     Costs the two short messages";
        minutes(ui, "Close a Play-Test without you", (about, "Never"), &mut live.away);
    });
    grid(ui, "Builds", &mut |ui| {
        let about = "Off: a normal build for development (Compile) starts at once, also beside a test or another build, and is not in the \
                     list. A script that builds and then tests still takes its turn. Unreal itself allows one build at a time for each \
                     installed engine: a second one waits with -WaitMutex, else it fails";
        switch(ui, "Normal builds take a turn", about, &mut live.builds);
        let mut takes = !live.free_packages;
        let about = "A packaged build (Package) is the whole game made ready to hand out: BuildCookRun, or a cook. It waits for its turn, and \
                     others wait for it";
        switch(ui, "Packaged builds take a turn", about, &mut takes);
        live.free_packages = !takes;
        if takes {
            let mut heavy = !live.light_packages;
            let about = "A packaged build runs alone: it starts once nobody else is at it, and nobody starts beside it. The tests of the same \
                         project are not Resource Heavy by this";
            switch(ui, "Packaged builds are Resource Heavy", about, &mut heavy);
            live.light_packages = !heavy;
        }
    });
    let ranks = RANKS.map(|(n, name)| (n.to_string(), name.to_owned(), String::new()));
    let yes =
        [(0, "Off"), (1, "On"), (2, "Claude chooses")].map(|(n, name)| (n.to_string(), name.to_owned(), String::new()));
    if projects.is_empty() {
        return;
    }
    ui.add_space(8.0);
    ui.label(RichText::new("Projects").strong().color(crate::theme::accent()));
    egui::Grid::new("live queue projects").num_columns(3).min_col_width(115.0).spacing([24.0, 8.0]).show(ui, |ui| {
        for (title, about) in [
            ("", ""),
            ("Priority", "High goes ahead of the others that wait. It never stops what runs"),
            (
                "Resource Heavy",
                "It tests alone: it starts once nobody else is at it, and nobody starts beside it. Claude chooses: it has to say for \
                 each test, as it queues for it, whether that one runs alone",
            ),
        ] {
            ui.label(RichText::new(title).small().color(crate::theme::dim())).on_hover_text(about);
        }
        ui.end_row();
        for (project, name) in projects {
            ui.label(name).on_hover_text(project);
            let mut rank = live.ranks.get(project).copied().unwrap_or(0);
            pick(ui, &format!("Priority of {name}"), 110.0, &mut rank, &ranks, |r| r.to_string());
            live.give(project, rank);
            let mut heavy: u64 = match () {
                () if live.chooses.contains(project) => 2,
                () => u64::from(live.heavy.contains(project)),
            };
            pick(ui, &format!("{name} is Resource Heavy"), 130.0, &mut heavy, &yes, |n| n.to_string());
            let keep = |set: &mut BTreeSet<String>, wanted: bool| {
                if wanted {
                    set.insert(project.clone())
                } else {
                    set.remove(project)
                };
            };
            keep(&mut live.heavy, heavy == 1);
            keep(&mut live.chooses, heavy == 2);
            ui.end_row();
        }
    });
}

/// One line with a number to type or to drag.
/// `about`: the text under the mouse, and what stands there for 0.
fn minutes(ui: &mut Ui, name: &str, (about, none): (&str, &'static str), value: &mut u64) {
    let label = ui.label(settings::name(ui, name)).on_hover_text(about);
    let number = egui::DragValue::new(value).range(0..=600).speed(0.2).update_while_editing(false);
    let shown =
        number.custom_formatter(|n, _| if n < 1.0 { none.into() } else { format!("{n:.0} min") }).custom_parser(|t| {
            let digits: String = t.trim().chars().take_while(char::is_ascii_digit).collect();
            if digits.is_empty() {
                t.trim().to_lowercase().starts_with(['n', 'N']).then_some(0.0)
            } else {
                digits.parse().ok()
            }
        });
    ui.add(shown)
        .labelled_by(label.id)
        .on_hover_text(format!("Click to type the minutes, or drag. 0: {}", none.to_lowercase()));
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
    ui.label(settings::name(ui, name)).on_hover_text(about);
    pick(ui, name, 260.0, value, all, key);
    ui.end_row();
}

/// Only the dropdown.
fn pick<T: Known>(
    ui: &mut Ui,
    name: &str,
    width: f32,
    value: &mut T,
    all: &[(String, String, String)],
    key: impl Fn(&T) -> String,
) {
    let now = key(value);
    let shown = all.iter().find(|o| o.0 == now).map_or(now.as_str(), |o| &o.1).to_owned();
    let mut chosen = now.clone();
    let r = egui::ComboBox::from_id_salt(name).width(width).selected_text(shown).show_ui(ui, |ui| {
        for (key, shown, about) in all {
            let r = ui.selectable_value(&mut chosen, key.clone(), shown);
            if !about.is_empty() {
                r.on_hover_text(about);
            }
        }
    });
    r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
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

impl Known for Order {
    fn of(key: &str) -> Option<Order> {
        Order::ALL.into_iter().find(|o| o.told().0 == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heavy_one_tests_alone() {
        let one = Live::default();
        assert!(one.room("a", []) && one.room("a", ["a"]) && !one.room("a", ["b"]));
        let two = Live { same: 2, heavy: ["h".to_owned()].into(), ..Live::default() };
        assert!(two.room("a", ["b"]) && two.room("a", ["b", "b", "a"]) && !two.room("a", ["b", "c"]));
        assert!(!two.room("a", ["h"]) && !two.room("h", ["a"]) && two.room("h", ["h"]));
    }

    #[test]
    fn what_is_chosen_is_kept() {
        assert_eq!(Live::read(&json!(null)), Live::default());
        for times in Times::ALL {
            let mut live = Live {
                hidden: true,
                empty: true,
                times,
                play_first: true,
                builds: true,
                free_packages: true,
                light_packages: true,
                work: true,
                longest: 30,
                ..Live::default()
            };
            (live.same, live.heavy) = (3, ["c".to_owned()].into());
            live.give("a", 1);
            live.give("b", -1);
            live.give("b", 0);
            live.test = 10;
            assert_eq!(Live::read(&live.written()), live);
            assert_eq!(live.ranks.len(), 1);
        }
        for order in Order::ALL {
            let live = Live { order, ..Live::default() };
            assert_eq!(Live::read(&live.written()), live);
            assert_eq!(live.orders_as(&Live::default()), order == Order::Line);
        }
    }
}
