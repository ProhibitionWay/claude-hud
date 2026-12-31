//! The settings of a project on the phone. The PC sends them with their names and what can be chosen, so the app only draws them
//! and a new one needs no new app. What gives Claude more power stays at the PC: admin rights, permission rules, MCP servers.

use super::*;
use crate::{checks::LARGEST, settings::on_off, tidy};

const LONGEST: usize = 60;
const STALE_DAYS: [u64; 6] = [3, 7, 14, 30, 60, 90];
const PER_TASK: [u64; 5] = [0, 1, 2, 3, 5];
const STEPS: [u64; 11] = [100, 150, 200, 250, 300, 400, 500, 600, 700, 800, 1000];
/// Checks, each with what it does. The last is what counts if nobody has chosen.
type Check = (&'static str, &'static str, &'static str, bool);
const CHECKS: [Check; 7] = [
    ("design", "Design check", "Before Claude changes code, it shows what your design documents say about it", true),
    ("cause", "Cause check", "When Claude says why something happens, it shows the line of code that proves it", true),
    ("mistakes", "Mistake rules", "A mistake made in several conversations becomes a rule that stops it", true),
    ("close", "Close test programs", "Claude closes what it opened for a test once it no longer needs it", true),
    (
        "turns",
        "One test at a time",
        "Only one project at a time runs a test, a game opened for you, or a big build",
        false,
    ),
    ("todos", "Tidy TODOs", "Claude keeps TODOs in one tidy list, asks before adding and cleans old ones", false),
    (
        "sizes",
        "Large note files",
        "Tells you when a file that Claude always reads, such as CLAUDE.md, gets too large, and Claude is told to shorten it",
        true,
    ),
];

fn check<'a>(all: &'a mut checks::Checks, id: &str) -> Option<&'a mut Option<bool>> {
    Some(match id {
        "design" => &mut all.design,
        "cause" => &mut all.cause,
        "mistakes" => &mut all.mistakes,
        "close" => &mut all.close,
        "turns" => &mut all.turns,
        "sizes" => &mut all.sizes,
        "todos" => &mut all.todos,
        _ => return None,
    })
}

fn minutes(n: u64) -> String {
    if n == 0 { on_off(false).into() } else { format!("After {n} min") }
}

/// One setting. An empty value: as the app has it for all projects.
fn row(id: &str, name: &str, about: &str, value: String, choices: Vec<(String, String)>) -> Value {
    let choices: Vec<Value> = choices.iter().map(|(value, name)| json!({"value": value, "name": name})).collect();
    json!({"id": id, "name": name, "about": about, "value": value, "choices": choices})
}

fn switch(id: &str, name: &str, about: &str, on: bool) -> Value {
    let both = [true, false].map(|on| (on.to_string(), on_off(on).to_owned()));
    row(id, name, about, on.to_string(), both.into())
}

fn word<T: ToString>(chosen: Option<T>) -> String {
    chosen.map(|c| c.to_string()).unwrap_or_default()
}

impl App {
    /// `look`: the page was just opened.
    pub(super) fn phone_settings(&self, look: bool) -> Value {
        if look {
            self.read_known();
        }
        let (mine, all) = (&self.mine, &self.start.defaults);
        let none = |name: String| (String::new(), format!("App default: {name}"));
        let assets = "Claude gets tools for pictures, videos, 3D models, sounds and music, as far as the PC can. It starts again for \
                      this as soon as it is idle.";
        let not_yet = " It does nothing yet: first set it up on the PC, under Global settings, Asset generation.";
        let assets = if self.start.studio.is_some() { assets.to_owned() } else { format!("{assets}{not_yet}") };
        let mut project = vec![
            switch("assets", "Let Claude make assets", &assets, mine.assets),
            json!({"id": "name", "name": "Name", "about": "On its tab. Empty: the name of its folder", "text": mine.name.clone().unwrap_or_default(),
                "hint": name_of(&self.start.cwd)}),
        ];
        if mine.name.is_some() {
            project.push(switch("titled", "Folder name before it", "", mine.titled));
        }
        let limit = none(autorun::short(all.limit.unwrap_or(autorun::LIMIT)));
        let limits = std::iter::once(limit).chain(STEPS.map(|k| ((k * 1000).to_string(), format!("{k}k"))));
        let times = std::iter::once(none(minutes(all.check.unwrap_or(autorun::CHECK))))
            .chain([0, 10, 15, 20, 30, 60].map(|n| (n.to_string(), minutes(n))));
        let work = vec![
            row(
                "limit",
                "Context limit",
                "How full a conversation gets before Claude compacts it by itself, in tokens",
                word(mine.limit),
                limits.collect(),
            ),
            row(
                "check",
                "Check background jobs",
                "When nothing was heard for so long, Claude looks whether something hangs. Not in the auto mode \"Off\"",
                word(mine.check),
                times.collect(),
            ),
        ];
        let (mut own, mut preset) = (mine.checks.clone(), all.checks.clone());
        let mut checks: Vec<Value> = CHECKS
            .iter()
            .map(|(id, name, about, first)| {
                let of = |all: &mut checks::Checks| check(all, id).and_then(|c| *c);
                let both = [true, false].map(|on| (on.to_string(), on_off(on).to_owned()));
                let none = none(on_off(of(&mut preset).unwrap_or(*first)).into());
                row(id, name, about, word(of(&mut own)), std::iter::once(none).chain(both).collect())
            })
            .collect();
        let size = none(format!("{} KB", all.checks.largest.unwrap_or(LARGEST)));
        let sizes = std::iter::once(size).chain([5, 10, 15, 20, 30, 50].map(|n| (n.to_string(), format!("{n} KB"))));
        checks.push(row("largest", "Too large from", "", word(mine.checks.largest), sizes.collect()));
        // The TODO settings stay together.
        if let Some(at) = checks.iter().position(|r| r["id"] == "todos") {
            let todos = checks.remove(at);
            checks.push(todos);
        }
        let days = none(format!("{} days", all.checks.todos_stale.unwrap_or(tidy::STALE)));
        let days = std::iter::once(days).chain(STALE_DAYS.map(|n| (n.to_string(), format!("{n} days"))));
        checks.push(row("todos_stale", "TODO is stale after", "", word(mine.checks.todos_stale), days.collect()));
        let many = none(format!("{}", all.checks.todos_clean.unwrap_or(tidy::CLEAN)));
        let many = std::iter::once(many).chain(PER_TASK.map(|n| (n.to_string(), n.to_string())));
        checks.push(row("todos_clean", "Old TODOs per task", "", word(mine.checks.todos_clean), many.collect()));
        let now = self.wants();
        let skills: Vec<Value> = self
            .skills
            .iter()
            .map(|s| switch(&format!("skill:{}", s.name), &s.name, &cut(&s.about).0, now.on(s)))
            .collect();
        json!({"reading": self.skills.is_empty(), "groups": [
            {"title": "PROJECT", "rows": project},
            {"title": "CONTEXT AND JOBS", "rows": work},
            {"title": "CHECKS", "rows": checks},
            {"title": "SKILLS", "about": "What Claude sees, it can use by itself, and that costs tokens in each conversation.", "rows": skills},
            {"title": "ONLY ON THE PC", "about": "Admin rights, permission rules and MCP servers.", "rows": []},
        ]})
    }

    /// Changes one of them, and answers with all.
    pub(super) fn phone_sets(&mut self, id: &str, value: &str) -> Result<Value, String> {
        const NONE: &str = "There is no such choice";
        let on = || value.parse::<bool>().map_err(|_| NONE.to_owned());
        let maybe = || if value.is_empty() { Ok(None) } else { on().map(Some) };
        let number = |all: &[u64]| match value.parse::<u64>() {
            _ if value.is_empty() => Ok(None),
            Ok(n) if all.contains(&n) => Ok(Some(n)),
            _ => Err(NONE.to_owned()),
        };
        let mut mine = self.mine.clone();
        match id {
            "assets" => mine.assets = on()?,
            "name" => {
                let name: String = value.chars().filter(|c| !c.is_control()).take(LONGEST).collect();
                mine.name = Some(name.trim().to_owned()).filter(|n| !n.is_empty() && *n != name_of(&self.start.cwd));
                mine.titled &= mine.name.is_some();
            }
            "titled" => mine.titled = on()? && mine.name.is_some(),
            "limit" => mine.limit = number(&STEPS.map(|k| k * 1000))?,
            "check" => mine.check = number(&[0, 10, 15, 20, 30, 60])?,
            "todos_stale" => mine.checks.todos_stale = number(&STALE_DAYS)?,
            "todos_clean" => mine.checks.todos_clean = number(&PER_TASK)?,
            "largest" => mine.checks.largest = number(&[5, 10, 15, 20, 30, 50])?,
            _ => match (id.strip_prefix("skill:"), check(&mut mine.checks, id)) {
                (Some(name), _) => {
                    let skill =
                        self.skills.iter().find(|s| s.name == name).ok_or("This skill is not there any more")?;
                    let on = on()?;
                    // What is as it would be anyway is not a choice, so it goes on following the default.
                    if on == self.start.defaults.on(skill) {
                        mine.skills.remove(name);
                    } else {
                        mine.skills.insert(name.to_owned(), on);
                    }
                }
                (None, Some(check)) => *check = maybe()?,
                (None, None) => return Err(format!("{PC}: this setting")),
            },
        }
        if mine != self.mine {
            self.choose(mine);
        }
        Ok(self.phone_settings(false))
    }
}
