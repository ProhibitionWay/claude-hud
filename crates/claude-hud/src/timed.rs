//! Messages that the app sends at a set time, or once Claude is idle. Claude knows nothing of them before, so waiting costs no tokens.
//! This file knows the times, the list and how it is saved; `App::keep_time` in `app.rs` sends.

use crate::{gauges, settings::Store, theme};
use claude_link::{
    clock::{self, Local},
    gone,
};
use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Ui};
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Later than this, in seconds, a message is no longer sent by itself: the app was closed or the computer slept, and what it
/// says may no longer be right.
pub const LATE: u64 = 15 * 60;
const DAY: u64 = 86_400;
/// No further ahead.
const FARTHEST: u64 = 366 * DAY;
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Timed {
    pub id: u64,
    /// Seconds since 1970. For one that waits until Claude is idle: when it was written.
    pub at: u64,
    /// Sent once nothing goes on in its conversation (`Chat::free_for_message`), whenever that is.
    pub idle: bool,
    pub text: String,
    /// Base64.
    pub pictures: Vec<String>,
    /// The conversation it is for. `None`: nothing was said in it yet, so it has no id.
    pub to: Option<String>,
    /// What that one is called.
    pub title: String,
    /// The number of that conversation while it is open.
    pub here: Option<u64>,
    /// Why it was not sent. Then it waits for the owner.
    pub problem: Option<String>,
    /// It came through Secure Chat: whether the request was ours, and its number.
    pub of: Option<(bool, u64)>,
    /// What the list says in place of the text, which begins with words of the app then.
    pub about: String,
    /// When it has had its day, if it came through Secure Chat: all of that goes then, sent or not.
    pub ends: Option<u64>,
}

impl Timed {
    pub fn is_over(&self, now: u64) -> bool {
        self.of.is_some() && self.ends.unwrap_or(self.at + DAY) <= now
    }
}

#[cfg(test)]
thread_local! {
    /// So many seconds later it is for this test.
    pub static LATER: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    #[cfg(test)]
    let now = now + LATER.get();
    now
}

fn file(store: &Store, project: &Path) -> Option<PathBuf> {
    store.beside(project, "timed")
}

/// What waits in this project.
pub fn read(store: &Store, project: &Path) -> Vec<Timed> {
    file(store, project).map(|f| read_file(&f).1).unwrap_or_default()
}

/// And the folder of the project, as it stands there.
fn read_file(file: &Path) -> (PathBuf, Vec<Timed>) {
    let v: Value = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let one = |(id, m): (usize, &Value)| {
        let pictures = m["pictures"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned));
        Some(Timed {
            id: id as u64,
            at: m["at"].as_u64()?,
            idle: m["idle"] == true,
            text: m["text"].as_str()?.to_owned(),
            pictures: pictures.collect(),
            to: m["to"].as_str().map(str::to_owned),
            title: m["title"].as_str().unwrap_or_default().to_owned(),
            problem: m["problem"].as_str().map(str::to_owned),
            of: m["of"][0].as_bool().zip(m["of"][1].as_u64()),
            about: m["about"].as_str().unwrap_or_default().to_owned(),
            ends: m["ends"].as_u64(),
            ..Timed::default()
        })
    };
    let all = v["messages"].as_array().into_iter().flatten().enumerate().filter_map(one).collect();
    (v["folder"].as_str().unwrap_or_default().into(), all)
}

pub fn write(store: &Store, project: &Path, all: &[Timed]) -> io::Result<()> {
    let Some(file) = file(store, project) else { return Ok(()) };
    write_file(&file, project, all)
}

fn write_file(file: &Path, project: &Path, all: &[Timed]) -> io::Result<()> {
    // Nothing of Secure Chat may be left on the disk.
    let secure = read_file(file).1.iter().any(|m| m.of.is_some());
    if all.is_empty() {
        return match if secure { gone::wipe(file) } else { std::fs::remove_file(file) } {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let one = |m: &Timed| {
        // One with a time is judged by that time at the next start.
        let problem = m.problem.as_ref().filter(|_| m.idle);
        json!({"at": m.at, "idle": m.idle, "text": m.text, "pictures": m.pictures, "to": m.to, "title": m.title, "problem": problem,
            "of": m.of, "about": m.about, "ends": m.ends})
    };
    let all: Vec<Value> = all.iter().map(one).collect();
    let all = json!({"folder": project.to_string_lossy(), "messages": all});
    if secure { gone::replace(file, format!("{all:#}").as_bytes()) } else { Store::write(Some(file.into()), &all) }
}

/// What came through Secure Chat goes when it has had its day, in all projects, open or not.
pub fn fade(store: &Store, now: u64) {
    let Some(folder) = store.0.as_ref().map(|d| d.join("timed")) else { return };
    for one in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|one| one.path()) {
        // Left by a crash.
        if let Some(file) = one.to_str().and_then(|f| f.strip_suffix(".json.new").or(f.strip_suffix(".json.old"))) {
            gone::mend(Path::new(&format!("{file}.json")));
        }
        let (project, mut all) = read_file(&one);
        let was = all.len();
        all.retain(|m| !m.is_over(now));
        if was != all.len() {
            // Not now: then with the next look.
            let _ = write_file(&one, &project, &all);
        }
    }
}

/// The project was closed: what waited there until Claude is idle may no longer be right, so the owner decides.
pub fn missed(store: &Store, project: &Path) -> io::Result<()> {
    let mut all = read(store, project);
    let waited: Vec<_> = all.iter_mut().filter(|m| m.idle && m.problem.is_none()).collect();
    if waited.is_empty() {
        return Ok(());
    }
    for m in waited {
        m.problem = Some("The app or the project was closed before Claude was idle".into());
    }
    write(store, project, &all)
}

/// Those with a time by that, then those that wait until Claude is idle, in the order the owner gave them.
pub fn sort(all: &mut [Timed]) {
    all.sort_by_key(|m| (m.idle, if m.idle { 0 } else { m.at }));
}

/// Whether that one can move up, and down, among those that wait until Claude is idle.
pub fn can_shift(all: &[Timed], id: u64) -> (bool, bool) {
    let queue: Vec<u64> = all.iter().filter(|m| queued(m)).map(|m| m.id).collect();
    queue.iter().position(|one| *one == id).map_or((false, false), |at| (at > 0, at + 1 < queue.len()))
}

/// Whether it waits until Claude is idle and can change places with others that do.
fn queued(m: &Timed) -> bool {
    m.idle && m.problem.is_none()
}

/// One that waits until Claude is idle changes places with the one before it, or behind it.
pub fn shift(all: &mut [Timed], id: u64, up: bool) {
    let places: Vec<usize> = (0..all.len()).filter(|i| queued(&all[*i])).collect();
    let Some(at) = places.iter().position(|i| all[*i].id == id) else { return };
    let to = if up { at.checked_sub(1) } else { Some(at + 1) };
    if let Some(to) = to.and_then(|to| places.get(to)) {
        all.swap(places[at], *to);
    }
}

/// When the next one of a project that does not run is to be sent. It has to run to know whether its Claude is idle.
pub fn next(store: &Store, project: &Path, now: u64) -> Option<u64> {
    let all = read(store, project);
    all.iter()
        .filter(|m| m.problem.is_none())
        .map(|m| if m.idle { now } else { m.at })
        .filter(|at| at + LATE >= now)
        .min()
}

/// What the owner wrote as a time: `45m`, `1h 30m`, `14:30`, `2:30 pm`, `tomorrow 9:00`, `friday 9am`, `2027-01-31 09:00`.
pub fn when(text: &str, now: u64) -> Option<u64> {
    let text = text.trim().to_lowercase();
    let words = text.strip_prefix("in ").unwrap_or(&text).trim();
    let at = match span(words) {
        Some(seconds) => now.checked_add(seconds)?,
        None => clock_time(words, now)?,
    };
    (at > now && at - now <= FARTHEST).then_some(at)
}

/// `90`, `90 min`, `1h30m`, `2 days`: in seconds.
fn span(text: &str) -> Option<u64> {
    let mut rest = text.trim();
    if let Ok(minutes) = rest.parse::<u64>() {
        return minutes.checked_mul(60);
    }
    let mut all = 0_u64;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let number: u64 = rest[..digits].parse().ok()?;
        rest = rest[digits..].trim_start();
        let end = rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len());
        let unit = match &rest[..end] {
            "m" | "min" | "mins" | "minute" | "minutes" => 60,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
            "d" | "day" | "days" => DAY,
            _ => return None,
        };
        all = all.checked_add(number.checked_mul(unit)?)?;
        rest = rest[end..].trim_start();
    }
    Some(all)
}

fn clock_time(text: &str, now: u64) -> Option<u64> {
    let (day, time) = match text.split_once(' ') {
        Some((day, time)) if !matches!(time.trim(), "am" | "pm") => (day, time.trim()),
        _ => ("", text),
    };
    let (hour, minute) = hour(time.strip_prefix("at ").unwrap_or(time).trim())?;
    let today = clock::local(now)?;
    // From noon to noon the date is right, also where a day has 23 or 25 hours.
    let noon = clock::at(Local { hour: 12, minute: 0, ..today })?;
    let on = |days: u64| {
        let date = clock::local(noon + days * DAY)?;
        clock::at(Local { hour, minute, ..date })
    };
    match day {
        "" | "at" => on(0).filter(|at| *at > now).or_else(|| on(1)),
        "today" => on(0),
        "tomorrow" => on(1),
        _ => {
            if let Some(n) = DAYS.iter().position(|d| day.len() >= 3 && d.to_lowercase().starts_with(day)) {
                let days = (n as u64 + 7 - u64::from(today.weekday)) % 7;
                return on(days).filter(|at| *at > now).or_else(|| on(days + 7));
            }
            let date: Vec<u16> = day.split('-').map(|n| n.parse().ok()).collect::<Option<_>>()?;
            let [year, month, day] = date[..] else { return None };
            clock::at(Local { year, month, day, hour, minute, weekday: 0 })
        }
    }
}

/// `14:30`, `2:30 pm`, `9am`
fn hour(text: &str) -> Option<(u16, u16)> {
    let half = ["am", "pm"].into_iter().find(|h| text.ends_with(h));
    let digits = half.map_or(text, |h| text.trim_end_matches(h)).trim();
    let (hour, minute) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse().ok()?, m.parse().ok()?),
        None if half.is_some() => (digits.parse().ok()?, 0),
        _ => return None,
    };
    let hour: u16 = match half {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some("am") => hour % 12,
        Some(_) => hour % 12 + 12,
        None => hour,
    };
    (hour < 24 && minute < 60).then_some((hour, minute))
}

/// The day, if it is not today: `tomorrow `, `Friday `, `2027-01-31 `.
fn day(at: Local, then: u64, now: u64) -> String {
    let date = |l: Local| (l.year, l.month, l.day);
    let today = clock::local(now);
    let noon = today.and_then(|l| clock::at(Local { hour: 12, minute: 0, ..l }));
    let is_in = |days: u64| noon.and_then(|n| clock::local(n + days * DAY)).is_some_and(|l| date(l) == date(at));
    match () {
        () if is_in(0) => String::new(),
        () if is_in(1) => "tomorrow ".into(),
        () if then > now && (2..7).any(is_in) => format!("{} ", DAYS[usize::from(at.weekday) % 7]),
        () => format!("{}-{:02}-{:02} ", at.year, at.month, at.day),
    }
}

/// For the owner, in the form they have set in Windows.
pub fn shown(at: u64, now: u64) -> String {
    clock::local(at).map_or_else(String::new, |l| day(l, at, now) + &clock::shown(l))
}

/// As `when` reads it.
pub fn written(at: u64, now: u64) -> String {
    clock::local(at)
        .map_or_else(String::new, |l| format!("{}{:02}:{:02}", day(l, at, now).to_lowercase(), l.hour, l.minute))
}

fn left(at: u64, now: u64) -> String {
    match at.saturating_sub(now) {
        0 => "as soon as it can be sent".into(),
        1..60 => "in less than a minute".into(),
        // Counted up: "in 15m" right after the owner chose that.
        s => format!("in {}", gauges::span(s.div_ceil(60) * 60)),
    }
}

/// The time and how long that is.
pub fn told(at: u64, now: u64) -> String {
    format!("{} · {}", shown(at, now), left(at, now))
}

pub enum Click {
    Now(u64),
    Edit(u64),
    Delete(u64),
    /// Whether up, so that it goes out earlier.
    Move(u64, bool),
}

/// What waits for its time, a line each. `here`: the conversation on screen.
pub fn list(ui: &mut Ui, all: &[Timed], here: u64) -> Option<Click> {
    if all.is_empty() {
        return None;
    }
    let (mut click, now) = (None, now());
    let queue: Vec<u64> = all.iter().filter(|m| queued(m)).map(|m| m.id).collect();
    ScrollArea::vertical().id_salt("timed").max_height(120.0).show(ui, |ui| {
        for m in all {
            ui.push_id(("timed", m.id), |ui| {
                let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                    let about = match m.of {
                        Some((false, _)) => "Claude does not get it. In Secure Chat you can then tell the sender",
                        Some((true, _)) => "Claude does not get it. In Secure Chat you can give it again",
                        None => "It is not sent",
                    };
                    if ui.small_button("Delete").on_hover_text(about).clicked() {
                        click = Some(Click::Delete(m.id));
                    }
                    let about = "Back into the message field, to change the text or the time";
                    // What both owners agreed on and a locked Claude has read stays as it is.
                    if m.of.is_none() && ui.small_button("Edit").on_hover_text(about).clicked() {
                        click = Some(Click::Edit(m.id));
                    }
                    if ui.small_button("Send now").on_hover_text("Does not wait for the time").clicked() {
                        click = Some(Click::Now(m.id));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        if let Some(at) = queue.iter().position(|id| *id == m.id).filter(|_| queue.len() > 1) {
                            click = arrows(ui, m, at, queue.len()).or(click.take());
                        }
                        line(ui, m, here, now);
                    });
                });
            });
        }
    });
    click
}

/// `at`: its place among the `of` messages that wait until Claude is idle.
fn arrows(ui: &mut Ui, m: &Timed, at: usize, of: usize) -> Option<Click> {
    let mut click = None;
    ui.spacing_mut().item_spacing.x = 2.0;
    for (sign, up, can, about) in [("▲", true, at > 0, "Goes out earlier"), ("▼", false, at + 1 < of, "Goes out later")]
    {
        let button = egui::Button::new(RichText::new(sign).small().color(theme::accent())).frame(false);
        let r = ui.add_enabled(can, button.min_size(egui::vec2(16.0, ui.spacing().interact_size.y)));
        let label = format!("Move message {} {}", at + 1, if up { "up" } else { "down" });
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can, &label));
        if r.on_hover_text(about).clicked() {
            click = Some(Click::Move(m.id, up));
        }
    }
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing.x = 8.0;
    click
}

fn line(ui: &mut Ui, m: &Timed, here: u64, now: u64) {
    // In a narrow window the message itself needs the room.
    let idle = if ui.available_width() < 240.0 { "Idle" } else { "When Claude is idle" };
    let (time, color) = match &m.problem {
        Some(_) => (format!("Not sent · {}", shown(m.at, now)), theme::warn()),
        None if m.idle => (idle.into(), theme::accent()),
        None => (told(m.at, now), theme::accent()),
    };
    let r = ui.label(RichText::new(time).small().color(color));
    if let Some(why) = &m.problem {
        r.on_hover_text(why);
    } else if m.idle {
        r.on_hover_text("Sent when Claude is idle, the topmost one first");
    }
    let elsewhere = (m.here != Some(here)).then(|| match m.title.as_str() {
        "" => "a new conversation".to_owned(),
        title => format!("“{title}”"),
    });
    let mut text = match m.of {
        Some((false, _)) => format!("Request from Secure Chat: {}", m.about),
        Some((true, _)) => format!("Answer from Secure Chat: {}", m.about),
        None => m.text.lines().next().unwrap_or_default().to_owned(),
    };
    match m.pictures.len() {
        0 => {}
        1 => text += " (1 picture)",
        n => text += &format!(" ({n} pictures)"),
    }
    if let Some(to) = &elsewhere {
        text += &format!("  → {to}");
    }
    let mut about = m.text.clone();
    about.extend(elsewhere.map(|to| format!("\n\nFor {to}")));
    about.extend(m.problem.iter().map(|why| format!("\n\n{why}")));
    ui.add(egui::Label::new(RichText::new(text.trim()).color(theme::dim())).truncate()).on_hover_text(about);
}

/// Where the time is chosen, while it is.
#[derive(Default)]
pub struct Choosing {
    pub time: String,
    /// Why it can't be set.
    pub problem: Option<String>,
    /// The field gets the focus on the next frame.
    pub focus: bool,
    /// No time: once Claude is idle.
    pub idle: bool,
}

pub enum Chosen {
    Set,
    Cancel,
}

pub fn choose(ui: &mut Ui, c: &mut Choosing) -> Option<Chosen> {
    let mut chosen = None;
    crate::view::card(theme::accent().gamma_multiply(0.5)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Send at");
            let field = egui::TextEdit::singleline(&mut c.time).desired_width(140.0).hint_text("14:30 or 45m");
            let r = ui.add(field).labelled_by(label.id);
            if std::mem::take(&mut c.focus) {
                r.request_focus();
            }
            if r.changed() {
                c.problem = None;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                chosen = Some(Chosen::Set);
            }
            for (name, time) in [("15 min", "15m"), ("30 min", "30m"), ("1 h", "1h"), ("2 h", "2h"), ("5 h", "5h")] {
                if ui.small_button(name).clicked() {
                    (c.time, c.problem) = (time.into(), None);
                }
            }
            let about = "Sends it once Claude has finished everything: nothing it works on or runs in the background, no question to you, no message \
                         that waits, no timer of its own, for 10 seconds. If several wait, one at a time";
            if ui.button("When idle").on_hover_text(about).clicked() {
                c.idle = true;
                chosen = Some(Chosen::Set);
            }
            if ui.button(RichText::new("Set timer").color(theme::accent())).clicked() {
                chosen = Some(Chosen::Set);
            }
            if ui.button("Cancel").on_hover_text("Esc").clicked() {
                chosen = Some(Chosen::Cancel);
            }
        });
        let now = now();
        let (text, color) = match (&c.problem, when(&c.time, now)) {
            (Some(why), _) => (why.clone(), theme::warn()),
            (_, Some(at)) => {
                (format!("{}. The app has to be open then, with this project", told(at, now)), theme::dim())
            }
            _ if c.time.trim().is_empty() => {
                ("The message below, at a time: 14:30, 2:30 pm, tomorrow 9:00, friday 9am, 1h 30m. Or once Claude is idle".into(), theme::dim())
            }
            _ => (NO_TIME.into(), theme::warn()),
        };
        ui.label(RichText::new(text).small().color(color));
    });
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        chosen = Some(Chosen::Cancel);
    }
    chosen
}

pub const NO_TIME: &str = "No time to come. Write 14:30, 2:30 pm, tomorrow 9:00, friday 9am or 1h 30m";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_through_secure_chat_goes_from_every_list_and_the_rest_stays() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store(Some(dir.path().into()));
        let (one, two) = (Path::new("C:/one"), Path::new("C:/two"));
        let own = Timed { at: 100, idle: true, text: "my own".into(), ..Timed::default() };
        let task = Timed { text: "a task".into(), of: Some((false, 1)), ends: Some(5000), ..own.clone() };
        write(&store, one, &[own.clone(), task.clone()]).unwrap();
        write(&store, two, std::slice::from_ref(&task)).unwrap();
        fade(&store, 4999);
        assert_eq!((read(&store, one).len(), read(&store, two).len()), (2, 1));
        fade(&store, 5000);
        assert_eq!(read(&store, one), std::slice::from_ref(&own));
        let names = std::fs::read_dir(dir.path().join("timed")).unwrap().map(|e| e.unwrap().path());
        let names: Vec<_> = names.collect();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(!std::fs::read_to_string(&names[0]).unwrap().contains("a task"));
        assert!(!own.is_over(u64::MAX), "what the owner wrote waits as long as it likes");
        // From before there was a time.
        assert!(Timed { ends: None, ..task }.is_over(100 + DAY));
    }
}
