//! The TODOs of a project, kept by one command (`--todo`) in `docs/TODO-ITEMS.md`, so that Claude never reads or writes the whole
//! file. Each item has a code, its dates, why it is not done and where to look. Older lists are emptied into it an entry at a
//! time: `docs/CHECKS.md`.

use crate::settings::Store;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    hash::{BuildHasher, Hash, Hasher, RandomState},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const STALE: u64 = 3;
pub const CLEAN: u64 = 1;
pub const FILE: &str = "TODO-ITEMS.md";
const HEAD: &str = "<!-- Kept by Claude HUD: change it with its --todo command. Last numbers:";
const BY_HAND: &str = "## Written by hand";

/// The line of an item whose work is parked on a branch.
pub const PARKED: &str = "Parked on branch";

#[derive(Debug, Default, Clone, PartialEq)]
struct Item {
    /// `SND-4`.
    code: String,
    kind: String,
    title: String,
    added: String,
    checked: String,
    /// Why it can't be finished now (owner, 2027-01-02). Older files call it "Waiting on".
    blocked: String,
    /// Where the work on it is parked (AC-AutoPilot).
    branch: String,
    done_when: String,
    why: String,
    refs: Vec<String>,
}

#[derive(Debug, Default)]
struct List {
    /// The name of each area, by the letters of its codes.
    areas: BTreeMap<String, String>,
    /// The highest number each has used: none is used twice.
    last: BTreeMap<String, u32>,
    items: Vec<Item>,
    /// Lines that are not of this form stay.
    loose: Vec<String>,
}

fn area_of(code: &str) -> &str {
    code.split_once('-').map_or(code, |c| c.0)
}

/// Days since 1970 of `2026-12-30`.
fn day(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let y = if m <= 2 { y - 1 } else { y };
    let (era, of_era) = (y.div_euclid(400), y.rem_euclid(400));
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}

fn today() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    claude_link::clock::local(now).map_or_else(String::new, |t| format!("{:04}-{:02}-{:02}", t.year, t.month, t.day))
}

/// One of them by chance: while a question is open, another chat or project gets to ask about something else.
fn any_of<T>(mut all: Vec<T>) -> Option<T> {
    let chance = RandomState::new().build_hasher().finish();
    let at = usize::try_from(chance % all.len().max(1) as u64).unwrap_or(0);
    (!all.is_empty()).then(|| all.swap_remove(at))
}

fn stale(item: &Item, now: &str, after: u64) -> bool {
    let age = day(now).zip(day(&item.checked)).map_or(0, |(now, then)| now - then);
    after > 0 && age >= i64::try_from(after).unwrap_or(i64::MAX)
}

impl List {
    fn read(text: &str) -> List {
        let mut list = List::default();
        // The field that further, indented lines belong to.
        let mut field = "";
        let mut by_hand = false;
        for line in text.lines() {
            if let Some(numbers) = line.strip_prefix(HEAD) {
                for one in numbers.trim_end_matches("-->").split(',') {
                    if let Some((area, n)) = one.trim().split_once(' ') {
                        list.last.insert(area.into(), n.parse().unwrap_or(0));
                    }
                }
            } else if line == BY_HAND {
                by_hand = true;
            } else if by_hand {
                list.loose.push(line.into());
            } else if let Some(head) = line.strip_prefix("### ") {
                let mut parts = head.splitn(3, " · ");
                let mut next = || parts.next().unwrap_or_default().trim().to_owned();
                list.items.push(Item { code: next(), kind: next(), title: next(), ..Item::default() });
                field = "";
            } else if let Some(area) = line.strip_prefix("## ") {
                if let Some((name, code)) = area.strip_suffix(')').and_then(|a| a.rsplit_once(" (")) {
                    list.areas.insert(code.into(), name.into());
                }
                field = "";
            } else if let Some(item) = list.items.last_mut() {
                let named = line.strip_prefix("- ").and_then(|l| l.split_once(':'));
                match named {
                    Some(("Added", v)) => (item.added, field) = (v.trim().into(), ""),
                    Some(("Last checked", v)) => (item.checked, field) = (v.trim().into(), ""),
                    Some(("Blocked" | "Waiting on", v)) => (item.blocked, field) = (v.trim().into(), ""),
                    Some((PARKED, v)) => (item.branch, field) = (v.split('`').nth(1).unwrap_or_default().into(), ""),
                    Some(("Done when", v)) => (item.done_when, field) = (v.trim().into(), "done"),
                    Some(("Why not done", v)) => (item.why, field) = (v.trim().into(), "why"),
                    Some(("References", _)) => field = "refs",
                    _ if line.trim().is_empty() => {}
                    _ => match (field, line.strip_prefix("  ")) {
                        ("refs", Some(more)) => item.refs.push(more.trim_start_matches("- ").into()),
                        ("done", Some(more)) => item.done_when = format!("{}\n{more}", item.done_when),
                        ("why", Some(more)) => item.why = format!("{}\n{more}", item.why),
                        _ => list.loose.push(line.into()),
                    },
                }
            }
        }
        list
    }

    fn written(&self, now: &str, after: u64) -> String {
        let last: Vec<String> = self.last.iter().map(|(a, n)| format!("{a} {n}")).collect();
        let mut text = format!("# TODOs\n{HEAD} {} -->\n\n## Contents\n", last.join(", "));
        text += &format!("As of {now}. Stale: not checked for {after} days.\n\n");
        let of = |area: &str| self.items.iter().filter(|i| area_of(&i.code) == area).collect::<Vec<_>>();
        for (area, name) in &self.areas {
            let items = of(area);
            if items.is_empty() {
                continue;
            }
            let blocked = items.iter().filter(|i| !i.blocked.is_empty()).count();
            let old: Vec<&str> = items.iter().filter(|i| stale(i, now, after)).map(|i| i.code.as_str()).collect();
            text += &format!(
                "- {name} ({area}): {} open, {blocked} blocked, {} stale {}\n",
                items.len(),
                old.len(),
                old.join(" ")
            );
        }
        let indented = |v: &str| v.trim().replace('\n', "\n  ");
        for (area, name) in &self.areas {
            let items = of(area);
            if items.is_empty() {
                continue;
            }
            text += &format!("\n## {name} ({area})\n");
            for i in items {
                text += &format!(
                    "\n### {} · {} · {}\n- Added: {}\n- Last checked: {}\n",
                    i.code, i.kind, i.title, i.added, i.checked
                );
                if !i.blocked.is_empty() {
                    text += &format!("- Blocked: {}\n", i.blocked);
                }
                // The item itself says how the work is taken up again: whoever reads it needs nothing else.
                if !i.branch.is_empty() {
                    text += &format!(
                        "- {PARKED}: `{}`. Once the user has answered: switch to it, finish the work (not only the answer), \
                         merge it into the main line, push as the project's rules say, then `done {}`.\n",
                        i.branch, i.code
                    );
                }
                text += &format!(
                    "- Done when: {}\n- Why not done: {}\n- References:\n",
                    indented(&i.done_when),
                    indented(&i.why)
                );
                for r in &i.refs {
                    text += &format!("  - {r}\n");
                }
            }
        }
        if !self.loose.is_empty() {
            text += &format!("\n{BY_HAND}\n{}\n", self.loose.join("\n"));
        }
        text
    }

    /// The letters for an area: the ones it has, else new ones.
    fn letters(&mut self, name: &str) -> String {
        if let Some((code, _)) = self.areas.iter().find(|a| a.1.eq_ignore_ascii_case(name)) {
            return code.clone();
        }
        let plain: String = name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
        let plain = if plain.is_empty() { "GEN".to_owned() } else { plain };
        let taken = |code: &str| self.areas.contains_key(code) || self.last.contains_key(code);
        let short = (3..=plain.len().max(3)).map(|n| plain.chars().take(n).collect::<String>()).find(|c| !taken(c));
        let code = short.or_else(|| (2..).map(|n| format!("{plain}{n}")).find(|c| !taken(c))).unwrap_or_default();
        self.areas.insert(code.clone(), name.to_owned());
        code
    }

    fn categories(&self) -> String {
        let all: Vec<&str> = self.areas.values().map(String::as_str).collect();
        if all.is_empty() { "none yet".into() } else { all.join(", ") }
    }

    fn line(&self, i: &Item, now: &str, after: u64) -> String {
        let mut mark = String::new();
        if !i.blocked.is_empty() {
            mark = format!(" (blocked: {})", i.blocked);
        }
        if stale(i, now, after) {
            mark += " (stale)";
        }
        format!("{} {} {}{mark}", i.code, i.kind, i.title)
    }
}

fn shown(i: &Item) -> String {
    let mut list = List { items: vec![i.clone()], ..List::default() };
    list.areas.insert(area_of(&i.code).into(), "Item".into());
    let all = list.written("", 0);
    all[all.find("### ").unwrap_or(0)..].to_owned()
}

/// An item for the side panel.
pub struct Listed {
    pub area: String,
    pub title: String,
    /// All of it, for the mouse over it.
    pub whole: String,
    /// Of its heading, from 1.
    pub line: usize,
    /// Not checked for too long.
    pub expired: bool,
    /// Why it can't be finished now; empty: nothing is in the way.
    pub blocked: String,
}

/// The items of a project, as `--todo` keeps them. `after`: days without a check until one is expired.
pub fn listed(project: &Path, after: u64) -> Vec<Listed> {
    let now = today();
    let text = std::fs::read_to_string(project.join("docs").join(FILE)).unwrap_or_default();
    let list = List::read(&text);
    let listed = |i: &Item| {
        let head = format!("### {} · ", i.code);
        Listed {
            area: list.areas.get(area_of(&i.code)).cloned().unwrap_or_default(),
            title: format!("{} {}", i.code, i.title),
            whole: shown(i),
            line: text.lines().position(|l| l.starts_with(&head)).map_or(1, |n| n + 1),
            expired: stale(i, &now, after),
            blocked: i.blocked.clone(),
        }
    };
    list.items.iter().map(listed).collect()
}

/// The item with this code: `None`, it is gone; else whether it was checked today.
pub fn stands(project: &Path, code: &str) -> Option<bool> {
    let text = std::fs::read_to_string(project.join("docs").join(FILE)).unwrap_or_default();
    let now = today();
    List::read(&text).items.iter().find(|i| i.code == code).map(|i| i.checked == now)
}

/// What stands in the JSON over what is there.
fn take(item: &mut Item, v: &Value) {
    let line = |v: &str| v.split_whitespace().collect::<Vec<_>>().join(" ");
    let set = |to: &mut String, key: &str, one_line: bool| {
        if let Some(v) = v[key].as_str() {
            *to = if one_line { line(v) } else { v.trim().to_owned() };
        }
    };
    set(&mut item.kind, "type", true);
    set(&mut item.title, "title", true);
    set(&mut item.blocked, "waiting", true);
    set(&mut item.blocked, "blocked", true);
    set(&mut item.branch, "branch", true);
    set(&mut item.done_when, "done_when", false);
    set(&mut item.why, "why", false);
    if let Some(refs) = v["refs"].as_array() {
        item.refs = refs.iter().filter_map(Value::as_str).map(line).collect();
    }
}

/// The open TODOs that stand written in notes files, not kept by `--todo`: unticked boxes anywhere, the entries of the old lists,
/// and bullets below a heading that says to do. `files`: of the project, relative. Each as (file, its first line).
pub fn written_by_hand(project: &Path, files: &[String]) -> Vec<(String, String)> {
    let old = old_lists(project);
    let mut all = Vec::new();
    for file in files {
        let low = file.to_lowercase().replace('\\', "/");
        let kept = low.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(FILE));
        if !low.ends_with(".md") || kept || low.starts_with(".claude/") || low.split('/').any(|p| p == "archive") {
            continue;
        }
        let path = project.join(file);
        if !path.metadata().is_ok_and(|m| m.len() < 1_000_000) {
            continue;
        }
        let listed = old.contains(&path);
        let (mut under, mut code) = (None, false);
        for line in std::fs::read_to_string(&path).unwrap_or_default().lines() {
            if line.trim_start().starts_with("```") {
                code = !code;
            }
            if code {
                continue;
            }
            let level = line.len() - line.trim_start_matches('#').len();
            if level > 0 {
                if under.is_some_and(|u| level <= u) {
                    under = None;
                }
                if under.is_none() && says_to_do(line) {
                    under = Some(level);
                }
                continue;
            }
            let inner = line.trim_start();
            let Some(said) = inner.strip_prefix("- ").or_else(|| inner.strip_prefix("* ")) else { continue };
            let ticked = said.to_lowercase().starts_with("[x]");
            let at_margin = inner.len() == line.len();
            if said.starts_with("[ ]") || !ticked && at_margin && (listed || under.is_some()) {
                all.push((file.clone(), said.trim_start_matches("[ ]").trim().to_owned()));
            }
        }
    }
    all
}

fn says_to_do(heading: &str) -> bool {
    let low = heading.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let pair = |a, b| words.windows(2).any(|w| w == [a, b]);
    words.iter().any(|w| ["todo", "todos"].contains(w))
        || pair("to", "do")
        || pair("is", "left")
        || pair("still", "open")
}

/// The lists from before: `TODOs.md` and names like it, at the top, in `docs` and in `docs/TODOs`.
fn old_lists(project: &Path) -> Vec<PathBuf> {
    let docs = project.join("docs");
    let inner = docs.join("TODOs");
    let mut all = Vec::new();
    for dir in [project.to_path_buf(), docs, inner.clone()] {
        let mut here: Vec<PathBuf> =
            std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).collect();
        here.sort();
        all.extend(here.into_iter().filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            let Some(stem) = name.strip_suffix(".md") else { return false };
            let named = stem.ends_with("todo") || stem.ends_with("todos");
            p.is_file() && (named || (dir == inner && stem != "readme"))
        }));
    }
    all
}

struct Entry {
    file: PathBuf,
    /// The first line, counted from 0, and how many there are.
    from: usize,
    lines: usize,
    text: String,
    key: String,
}

/// The entries of a list: each bullet at the margin that is not ticked, with what is indented below it.
fn entries(file: &Path) -> Vec<Entry> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let bullet = |l: &str| l.starts_with("- ") || l.starts_with("* ");
    let mut all = Vec::new();
    for (from, first) in lines.iter().enumerate() {
        if !bullet(first) || first[2..].to_lowercase().starts_with("[x]") {
            continue;
        }
        let more = lines[from + 1..].iter().take_while(|l| l.starts_with([' ', '\t'])).count();
        let text = lines[from..=from + more].join("\n");
        let mut hash = std::hash::DefaultHasher::new();
        text.hash(&mut hash);
        let key = format!("{:08x}", hash.finish() as u32);
        all.push(Entry { file: file.into(), from, lines: more + 1, text, key });
    }
    all
}

fn drop_entry(entry: &Entry) -> std::io::Result<()> {
    let text = std::fs::read_to_string(&entry.file)?;
    let all = text.split_inclusive('\n').enumerate();
    let left: String = all.filter(|(n, _)| *n < entry.from || *n >= entry.from + entry.lines).map(|l| l.1).collect();
    std::fs::write(&entry.file, left)
}

/// One Claude at a time writes. A lock that is left over counts for nothing after some seconds.
struct Lock(PathBuf);

impl Lock {
    fn take(at: PathBuf) -> Lock {
        for _ in 0..100 {
            if std::fs::OpenOptions::new().write(true).create_new(true).open(&at).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Lock(at)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// An item that nobody can look up is not kept (owner, 2026-12-30). One reference has to be there: a file of the project (a line number
/// may follow), or the user's own words behind "user:".
fn referred(project: &Path, refs: &[String]) -> Result<(), String> {
    let there = |r: &String| match r.strip_prefix("user:") {
        Some(words) => !words.trim().is_empty(),
        None => {
            let line = |c: char| c.is_ascii_digit() || c == ':' || c == '-';
            let path = r.trim_end_matches(line);
            !path.is_empty() && (project.join(r).is_file() || project.join(path).is_file())
        }
    };
    if refs.iter().any(there) {
        return Ok(());
    }
    Err("None of its refs is there: a file of the project (a line number may follow), or \"user: <their words>\". An item \
         with nothing to look up, or that you don't understand, is removed, not kept: `done CODE`, or `old-done KEY` for one of an old list"
        .into())
}

/// The question about an old TODO never comes before the answer the owner waits for (owner, 2026-12-31).
const AFTER: &str = "The answer to what the user asked for comes first: write it, and put the question about the old TODO at the end of \
                     the reply on a line of its own, \"ASK LATER: <the item, what you found, what you recommend> (Options: ...)\". Only where \
                     questions are not collected that way, ask with AskUserQuestion, after the whole answer is written.";

/// A list of TODOs holds work, not rules (owner, 2026-12-31).
const NO_RULES: &str = "A rule is no TODO: an entry that only says how to work, what was decided or where something is, with no work left \
                        in it, does not stay. Real work behind it: ask the user to keep it as a TODO for that work; none: take it out and say so.";

/// `words`: the command and its code. `input`: the JSON of `add` and `checked`.
fn act(
    project: &Path,
    copies: &[PathBuf],
    after: u64,
    now: &str,
    words: &[String],
    input: &str,
) -> Result<String, String> {
    let docs = project.join("docs");
    let file = docs.join(FILE);
    std::fs::create_dir_all(&docs).map_err(|e| e.to_string())?;
    let _lock = Lock::take(docs.join(".todo-lock"));
    let mut list = match std::fs::read_to_string(&file) {
        Ok(text) => List::read(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => List::default(),
        Err(e) => return Err(e.to_string()),
    };
    let verb = words.first().map_or("", String::as_str);
    let arg = words.get(1).map_or("", String::as_str);
    let at = |list: &List| {
        let found = list.items.iter().position(|i| i.code.eq_ignore_ascii_case(arg));
        found.ok_or_else(|| format!("There is no item {arg}"))
    };
    let json = || match input.trim().trim_start_matches('\u{feff}') {
        "" => Ok(Value::Null),
        text => serde_json::from_str(text).map_err(|e| format!("That is no JSON: {e}")),
    };
    let save = |list: &List| std::fs::write(&file, list.written(now, after)).map_err(|e| e.to_string());
    match verb {
        "list" => {
            let wanted = |i: &&Item| {
                let area = area_of(&i.code);
                let name = list.areas.get(area).map_or("", String::as_str);
                arg.is_empty() || area.eq_ignore_ascii_case(arg) || name.eq_ignore_ascii_case(arg)
            };
            let lines: Vec<String> = list.items.iter().filter(wanted).map(|i| list.line(i, now, after)).collect();
            Ok(if lines.is_empty() { "No items.".into() } else { lines.join("\n") })
        }
        "areas" => Ok(list.categories()),
        "show" => Ok(shown(&list.items[at(&list)?])),
        "add" => {
            let v: Value = json()?;
            let mut item = Item { kind: "change".into(), added: now.into(), checked: now.into(), ..Item::default() };
            take(&mut item, &v);
            let area = v["area"].as_str().unwrap_or_default().trim().replace(['\n', '(', ')'], " ");
            let none =
                item.title.is_empty() || item.why.is_empty() || item.done_when.is_empty() || item.refs.is_empty();
            if area.is_empty() || none {
                return Err("An item needs area, title, why, done_when and refs".into());
            }
            referred(project, &item.refs)?;
            // From an older list it may bring the day it was written.
            if let Some(added) = v["added"].as_str().filter(|d| day(d).is_some()) {
                item.added = added.into();
            }
            // The owner picks the category, a new one too.
            if !list.areas.values().any(|a| a.eq_ignore_ascii_case(&area)) && v["new_area"] != true {
                return Err(format!(
                    "There is no category \"{area}\" yet. There are: {}. Ask the user which one, or whether to make a new one; \
                     only then add it with \"new_area\": true",
                    list.categories()
                ));
            }
            let letters = list.letters(&area);
            // A copy of the repository may have given numbers that are not merged over yet.
            for copy in copies {
                let theirs = std::fs::read_to_string(copy.join("docs").join(FILE)).unwrap_or_default();
                for (letters, n) in List::read(&theirs).last {
                    let mine = list.last.entry(letters).or_default();
                    *mine = (*mine).max(n);
                }
            }
            let n = list.last.entry(letters.clone()).or_default();
            *n += 1;
            item.code = format!("{letters}-{n}");
            let said = format!("Added {}", item.code);
            list.items.push(item);
            save(&list).map(|()| said)
        }
        "checked" => {
            let (i, v) = (at(&list)?, json()?);
            take(&mut list.items[i], &v);
            referred(project, &list.items[i].refs)?;
            list.items[i].checked = now.into();
            save(&list).map(|()| format!("{} checked on {now}", list.items[i].code))
        }
        "block" => {
            let (i, v) = (at(&list)?, json()?);
            if !["blocked", "waiting"].iter().any(|k| v[*k].as_str().is_some_and(|r| !r.trim().is_empty())) {
                return Err("Say why it is blocked: {\"blocked\": \"<the reason>\"}".into());
            }
            take(&mut list.items[i], &v);
            referred(project, &list.items[i].refs)?;
            list.items[i].checked = now.into();
            let said = format!("{} is blocked: {}", list.items[i].code, list.items[i].blocked);
            save(&list).map(|()| said)
        }
        "unblock" => {
            let i = at(&list)?;
            if list.items[i].blocked.is_empty() {
                return Err(format!("{} is not blocked", list.items[i].code));
            }
            list.items[i].blocked.clear();
            list.items[i].checked = now.into();
            save(&list).map(|()| format!("{} is not blocked any more", list.items[i].code))
        }
        "done" => {
            let gone = list.items.remove(at(&list)?);
            save(&list).map(|()| format!("Removed {} {}", gone.code, gone.title))
        }
        "next" => {
            // The older lists first: until they are empty, no item of the new one is looked at again.
            if let Some(entry) = any_of(old_lists(project).iter().flat_map(|f| entries(f)).collect()) {
                return Ok(format!(
                    "From an old list, {}:{}. Check whether it is still open. Finished: old-done {key}. You find nothing it refers to, or don't \
                     understand it: old-done {key}, and tell the user. \
                     Still open: first find out whether it still matters (read the code, logs and history it touches, and count what you can), then ask the user to keep or drop it, saying what you found and which you recommend; keep: add it, then old-done {key}; drop: old-done {key}. {NO_RULES} {AFTER}\n\n{}",
                    entry.file.display(),
                    entry.from + 1,
                    entry.text,
                    key = entry.key
                ));
            }
            let old = any_of(list.items.iter().filter(|i| stale(i, now, after)).collect());
            let Some(item) = old else { return Ok("Nothing to clean.".into()) };
            if !item.blocked.is_empty() {
                return Ok(format!(
                    "Blocked, and not checked for a while. Check against what it refers to whether the block still holds. Gone: \
                     unblock {0}, and tell the user. Still blocked: checked {0} (with \"blocked\" if the reason is another one \
                     now), and ask the user nothing. Finished, or what it refers to is gone, or you don't understand it: done {0}, \
                     and tell the user. {NO_RULES} {AFTER}\n\n{1}",
                    item.code,
                    shown(item)
                ));
            }
            Ok(format!(
                "Stale. Check it against what it refers to. Finished, or what it refers to is gone, or you don't \
                 understand it: done {0}, and tell the user. \
                 Still open: first find out whether it still matters (read the code, logs and history it touches, and count what you can), then ask the user to keep or drop it, saying what you found and which you recommend; \
                 keep: checked {0} with what you found; drop: done {0}. {NO_RULES} {AFTER}\n\n{1}",
                item.code,
                shown(item)
            ))
        }
        "old-done" => {
            let found = old_lists(project).iter().flat_map(|f| entries(f)).find(|e| e.key == arg);
            let entry = found.ok_or("That entry is not there any more: ask with next again")?;
            drop_entry(&entry).map_err(|e| e.to_string())?;
            Ok(format!("Removed from {}", entry.file.display()))
        }
        _ => {
            Err("The commands: areas, list [area], show CODE, add, checked CODE, block CODE, unblock CODE, done CODE, next, old-done KEY".into())
        }
    }
}

/// Whether `next` has anything to give: an entry of an old list, or an expired item. A fresh one is never picked.
pub fn due(project: &Path, after: u64) -> bool {
    old_lists(project).iter().any(|f| !entries(f).is_empty()) || listed(project, after).iter().any(|i| i.expired)
}

/// `--todo <folder of the settings> <project> <command> [code]`. What to print.
pub fn command(home: PathBuf, project: &Path, words: &[String], input: &str) -> String {
    let store = Store(Some(home.clone()));
    let checks = store.project(project).checks.over(&store.defaults().unwrap_or_default().checks);
    let adds = words.first().is_some_and(|w| w == "add");
    // One at a time on this PC: two copies must not count from the same number.
    let _turn = adds.then(|| Lock::take(home.join(".todo-add-lock")));
    let copies = if adds { crate::todos::copies(project, &store.folders()) } else { Vec::new() };
    act(project, &copies, checks.todos_stale.unwrap_or(STALE), &today(), words, input)
        .unwrap_or_else(|e| format!("Not done: {e}"))
}

/// How Claude runs the command for a project.
pub fn called(store: &Store, project: &Path) -> String {
    let slashed = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let exe = std::env::current_exe().map(|e| slashed(&e)).unwrap_or_default();
    let home = store.0.as_deref().map(slashed).unwrap_or_default();
    format!("\"{exe}\" --todo \"{home}\" \"{}\"", slashed(project))
}

/// What Claude is told, once in a conversation.
pub fn rule(store: &Store, project: &Path, clean: u64) -> String {
    let tidy = match clean {
        0 => "Clean old ones only when the user asks, with `next`.".to_owned(),
        n => {
            format!(
                "Each time you have finished what the user asked for, run `next` {n} time(s) and do what it says. {AFTER}"
            )
        }
    };
    format!(
        "[TODOs] The user wants the TODOs of this project kept with one command. Don't read or edit the list files for that. In Bash:\n\
         {} <command>\n\
         Commands: `areas`, `list [area]`, `show CODE`, `add`, `checked CODE`, `block CODE`, `unblock CODE`, `done CODE`, `next`, \
         `old-done KEY`. `add`, `checked` and `block` read \
         JSON from standard input (`<<'EOF'`): {{\"area\",\"type\":\"bug|change|ask|check\",\"title\",\"why\",\"done_when\",\
         \"refs\":[],\"blocked\",\"new_area\"}}. `why`: all that stands in the way, `refs`: every file:line, commit and document it needs, so that \
         nobody has to search again: at least one a file that is there, or \"user: <their words>\". An item without, or one you don't \
         understand, is removed. `blocked`: why it can't be finished now, if so; whom or what it waits for is such a reason.\n\
         Blocked TODOs: when you can't finish an item because something is in the way that you can't remove, run `block CODE` with \
         {{\"blocked\": \"<the reason>\"}} right then. Leave a blocked one alone until the block is gone: then `unblock CODE`.\n\
         Never write a TODO into a notes file yourself (no checkbox, no list below a to-do heading), also when the user says to add some: \
         only `add` keeps one, and the app looks when you finish.\n\
         Never add an item without asking the user first, with AskUserQuestion, all at once. The user also picks each \
         item's category (`area`): run `areas` and offer the existing ones and a new one; `new_area`: true only for one they chose. Once one is finished and proven: \
         `done CODE`. {tidy}",
        called(store, project)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(at: &Path, now: &str, words: &str, input: &str) -> String {
        let words: Vec<String> = words.split(' ').map(str::to_owned).collect();
        act(at, &[], 14, now, &words, input).unwrap_or_else(|e| e)
    }

    #[test]
    fn items_keep_their_dates_go_stale_and_old_lists_are_emptied() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::write(at.join("a.rs"), "").unwrap();
        // Nothing to look up: not kept.
        for refs in ["gone.rs:3", "a commit", "user: ", ":1"] {
            let lost = format!(
                r#"{{"area":"Sound","new_area":true,"title":"x","why":"w","done_when":"d","refs":["{refs}"]}}"#
            );
            assert!(run(at, "2026-12-01", "add", &lost).contains("None of its refs"), "{refs}");
        }
        let new = r#"{"area":"Sound","type":"bug","title":"No sound","why":"Not looked at.\nSecond line.",
            "done_when":"A clip plays","refs":["a.rs:1","b.md"]}"#;
        // A category nobody has chosen is not made up.
        let refused = run(at, "2026-12-01", "add", new);
        assert!(refused.contains("no category") && refused.contains("none yet"), "{refused}");
        let first = new.replacen('{', r#"{"new_area":true,"#, 1);
        assert_eq!(run(at, "2026-12-01", "add", &first), "Added SOU-1");
        assert_eq!(run(at, "2026-12-01", "areas", ""), "Sound");
        assert_eq!(run(at, "2026-12-01", "add", new), "Added SOU-2");
        assert!(run(at, "2026-12-01", "add", r#"{"area":"Sound","title":"x"}"#).contains("needs"));
        assert_eq!(run(at, "2026-12-02", "done SOU-2", ""), "Removed SOU-2 No sound");
        // A number is not used twice.
        assert_eq!(run(at, "2026-12-02", "add", new), "Added SOU-3");
        let shown = run(at, "2026-12-02", "show sou-1", "");
        for part in ["Added: 2026-12-01", "Last checked: 2026-12-01", "Not looked at.\n  Second line.", "  - b.md"] {
            assert!(shown.contains(part), "{part} in {shown}");
        }
        assert_eq!(run(at, "2026-12-02", "checked SOU-3", r#"{"waiting":"a friend"}"#), "SOU-3 checked on 2026-12-02");
        assert_eq!(
            run(at, "2027-01-01", "list", ""),
            "SOU-1 bug No sound (stale)\nSOU-3 bug No sound (blocked: a friend) (stale)"
        );
        // A blocked one is looked at again too; here it just was, so the other one is picked.
        run(at, "2027-01-01", "checked SOU-3", "");
        assert!(run(at, "2027-01-01", "next", "").contains("### SOU-1"));
        run(at, "2027-01-01", "checked SOU-1", "");
        let file = std::fs::read_to_string(at.join("docs").join(FILE)).unwrap();
        let there = listed(at, 14);
        assert_eq!((there[0].area.as_str(), there[0].title.as_str()), ("Sound", "SOU-1 No sound"));
        assert!(file.lines().nth(there[0].line - 1).unwrap().starts_with("### SOU-1"));
        assert!(file.contains("- Sound (SOU): 2 open, 1 blocked, 0 stale"), "{file}");
        assert_eq!(List::read(&file).written("2027-01-01", 14), file);
        // Parked work: the item says how to get back to it, and keeps that.
        run(at, "2027-01-01", "checked SOU-1", r#"{"branch":"no-sound"}"#);
        let parked = run(at, "2027-01-01", "show SOU-1", "");
        assert!(parked.contains("- Parked on branch: `no-sound`. Once") && parked.contains("`done SOU-1`"), "{parked}");
        let file = std::fs::read_to_string(at.join("docs").join(FILE)).unwrap();
        assert_eq!(List::read(&file).written("2027-01-01", 14), file);

        let old = at.join("docs").join("TODOs.md");
        std::fs::write(&old, "# Open\r\n- [x] ticked\r\n- first\r\n  more of it\r\n- second\r\n").unwrap();
        std::fs::write(at.join("docs").join("TODO-LIST.md"), "- a design, no list\n").unwrap();
        // Long after: the items are stale again, and still the old list comes first.
        let next = run(at, "2027-03-01", "next", "");
        // One of the two, by chance.
        let first = next.contains("- first\n  more of it");
        assert!((first || next.contains("- second")) && next.contains("A rule is no TODO"), "{next}");
        let key = next.split("old-done ").nth(1).unwrap().split('.').next().unwrap().to_owned();
        assert!(run(at, "2027-01-01", &format!("old-done {key}"), "").starts_with("Removed"));
        let left = if first { "- second\r\n" } else { "- first\r\n  more of it\r\n" };
        assert_eq!(std::fs::read_to_string(&old).unwrap(), format!("# Open\r\n- [x] ticked\r\n{left}"));
    }

    #[test]
    fn a_blocked_item_says_why_and_is_looked_at_again() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        let new = r#"{"area":"Net","new_area":true,"title":"Lines","why":"w","done_when":"d","refs":["user: x"]}"#;
        assert_eq!(run(at, "2026-12-01", "add", new), "Added NET-1");
        for none in ["", r#"{"blocked":"  "}"#] {
            assert!(run(at, "2026-12-01", "block NET-1", none).contains("Say why"), "{none}");
        }
        let why = r#"{"blocked":"the server is down"}"#;
        assert_eq!(run(at, "2026-12-01", "block NET-1", why), "NET-1 is blocked: the server is down");
        assert_eq!(listed(at, 14)[0].blocked, "the server is down");
        assert!(run(at, "2026-12-01", "show NET-1", "").contains("- Blocked: the server is down"));
        assert_eq!(run(at, "2026-12-01", "next", ""), "Nothing to clean.");
        let next = run(at, "2027-01-01", "next", "");
        assert!(next.contains("unblock NET-1") && next.contains("ask the user nothing"), "{next}");
        assert_eq!(run(at, "2027-01-01", "unblock NET-1", ""), "NET-1 is not blocked any more");
        assert_eq!(listed(at, 14)[0].blocked, "");
        assert!(run(at, "2027-01-01", "unblock NET-1", "").contains("is not blocked"));
        // A list from before keeps what it waited for as the reason.
        let file = at.join("docs").join(FILE);
        let old = std::fs::read_to_string(&file).unwrap().replace("- Done when", "- Waiting on: the user\n- Done when");
        std::fs::write(&file, old).unwrap();
        assert_eq!(listed(at, 14)[0].blocked, "the user");
    }

    #[test]
    fn todos_written_into_notes_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let plan = "# Plan\n- a fact\n  - [ ] a box\n- [x] ticked\n### Networking: what is left\n- left one\n```\n- [ ] in code\n\
                    ```\n## Steps\n- a step\n";
        std::fs::write(dir.path().join("PLAN.md"), plan).unwrap();
        std::fs::write(dir.path().join("TODOs.md"), "- listed\n").unwrap();
        let files = ["PLAN.md".to_owned(), "TODOs.md".to_owned()];
        let found: Vec<String> = written_by_hand(dir.path(), &files).into_iter().map(|f| f.1).collect();
        assert_eq!(found, ["a box", "left one", "listed"]);
    }

    #[test]
    fn days_are_counted_over_months_and_years() {
        assert_eq!(day("1970-01-01"), Some(0));
        assert_eq!(day("2027-01-01").unwrap() - day("2026-12-31").unwrap(), 1);
        assert_eq!(day("2028-03-01").unwrap() - day("2028-02-28").unwrap(), 2);
    }
    #[test]
    fn the_item_to_look_at_is_picked_by_chance() {
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..200 {
            seen.insert(any_of(vec![1, 2, 3]).unwrap());
        }
        assert_eq!(seen.len(), 3);
        assert_eq!(any_of(Vec::<u8>::new()), None);
    }
}
