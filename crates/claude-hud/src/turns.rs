//! One test or big build at a time on this PC: projects take turns. A check, off at first: `docs/CHECKS.md`.
//! Before Claude runs a command, this looks whether it starts a test or a build. If another project is at one, the command is refused,
//! the project gets a place in the queue, and Claude lets the app wait in the background (`--wait-turn`), which ends when it is its turn.
//! Whatever goes wrong here lets Claude go on.

use crate::{
    app::name_of,
    settings::{Store, full_name},
    window,
};
use claude_link::{Program, clock};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::LazyLock,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Seconds that a started test may take until its programs are seen.
const START: u64 = 180;
/// So long a free turn is kept for the one who waited, and a refused one has to be waiting.
const KEPT: u64 = 300;
/// Without a test for so long, the next one gets the turn: there are gaps between tests.
const QUIET: u64 = 45;
/// A waiting one that is not heard of for so long is gone.
const GONE: u64 = 30;
/// Open for longer, with nobody at the PC for `AWAY`: forgotten, and nobody waits for it.
const LONGEST: u64 = 4 * 3600;
const AWAY: u64 = 3600;
/// A program without a path of a project belongs to the project that started something so shortly before.
const SOON: u64 = 600;
/// Not seen for so long, a run is over. Nobody looked for so long: its end is not known.
const OVER: u64 = 30;
const UNSEEN: u64 = 120;
/// Claude Code ends a command in the background after 2 hours at the latest.
const WAIT: Duration = Duration::from_secs(110 * 60);
/// What the waiting command is called in the list of background jobs.
pub const WAITING: &str = "Waiting for the turn";
const OTHER: &str = "a program that is no project's";

fn regex(text: &str) -> Regex {
    Regex::new(&format!("(?i){text}")).expect("our own")
}

macro_rules! patterns {
    ($($name:ident = $text:expr;)*) => { $(static $name: LazyLock<Regex> = LazyLock::new(|| regex($text));)* };
}

patterns! {
    ENGINE = r"\b(UnrealEditor|UE4Editor)(-Cmd)?(\.exe)?\b";
    PLAYS = r"(^|[^\w])-(game|server)\b|Automation RunTest|RunTests";
    BUILDER = r"(UnrealBuildTool|AutomationTool)\.(exe|dll)|(^|[^\w-])(Build|RunUAT)\.bat";
    // Those are quick.
    PROJECT_FILES = r"-projectfiles";
    KIND = r"-mode=(\w+)";
    TARGET = r"\bWin64\b|BuildCookRun";
    HEAVY = r#"-run=["']?(Cook|CompileAllBlueprints|ResavePackages|DerivedDataCache|WorldPartition)|-Commandlet\.ps1.*CompileAllBlueprints"#;
    COMMANDLET = r"-run=";
    PACKAGED = r"-Win(64|dows)-(Shipping|Test|DebugGame)(-Cmd)?\.exe$";
    SHELL = r"^(pwsh|powershell|cmd|python|bash)(\.exe)?$";
    TYPED = r"(^|\s)-(c|Command|EncodedCommand)\s";
    ONLY_LISTS = r"\s-(ListUnchanged|List|WhatIf|Help)\b";
    ASKS = r"Get-(Process|CimInstance|Content|ChildItem)|Select-String|Test-Path";
    RUNS = r#"^\s*(\$?\w+\s*=\s*)?[({]*\s*(&|\.\s|pwsh|powershell|cmd|start\b|bash|sh\b|\./|\.\\|python|py\b|Start-Process|nohup|timeout|env\b|["']?[A-Za-z]:|["']?/[a-z]/|["']?\$\w+[\\/])"#;
    DIRECT = r#"&|Start-Process|^\s*["']?(/[a-z]/|[A-Z]:)"#;
    CALLED = r#"(&|Start-Process)\s+(-FilePath\s+)?["']?\$(\w+)"#;
    SCRIPT = r#"[^\s"'`;|&<>()]+\.(ps1|bat|cmd|sh|py|exe)\b"#;
    QUOTED = r#"["']([^"'\n]+\.(ps1|bat|cmd|sh|py|exe))["']"#;
    PARTS = r"\n|;|&&|\|\|?|[{}]";
    SET = r#"(?:^|[;\n&({])\s*(?:export\s+)?\$?(\w+)\s*=\s*["']?([^"'\n;]+)"#;
    USED = r"\$\{?(\w+)\}?";
    GOES = r#"^\s*(cd|Set-Location|pushd)\s+["']?([^"']+?)["']?\s*$"#;
    HERE_DOC = r#"<<-?\s*['"]?(\w+)['"]?"#;
    COMMENT = r"^\s*(#|::|rem\b)";
    BLOCK = r"(?s)<#.*?#>";
    CALLS = r"Start-Process|subprocess|(?m:^\s*&)";
    LEAD = r"^\s*(\$?\w+\s*=\s*)?[&.({\s]*";
}

/// What the owner names besides the known ones: scripts, programs or the beginning of a command. With a minus before it: never counts.
#[derive(Debug, Clone, Default)]
pub struct Also {
    yes: Vec<Vec<String>>,
    no: Vec<Vec<String>>,
}

impl Also {
    pub fn read(text: &str) -> Also {
        let mut all = Also::default();
        for one in text.to_lowercase().split([',', '\n']) {
            let (to, one) = match one.trim().strip_prefix('-') {
                Some(one) => (&mut all.no, one),
                None => (&mut all.yes, one),
            };
            let words: Vec<String> = one.split_whitespace().map(|w| stem(w).to_owned()).collect();
            if !words.is_empty() {
                to.push(words);
            }
        }
        all
    }

    fn has(list: &[Vec<String>], name: &str, rest: &str) -> bool {
        let name = stem(name).to_lowercase();
        let rest = rest.to_lowercase();
        let rest: Vec<&str> = rest.split_whitespace().collect();
        list.iter().any(|words| {
            like(&words[0], &name) && rest.len() >= words.len() - 1 && words[1..].iter().zip(&rest).all(|(a, b)| a == b)
        })
    }

    /// `rest`: what stands behind the name.
    fn counts(&self, name: &str, rest: &str) -> bool {
        Also::has(&self.yes, name, rest)
    }

    fn never(&self, name: &str) -> bool {
        Also::has(&self.no, name, "")
    }

    fn names(&self, name: &str) -> bool {
        let name = stem(name).to_lowercase();
        self.yes.iter().any(|words| like(&words[0], &name))
    }
}

/// The name of a file without its folder and ending.
fn stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let end = [".exe", ".ps1", ".bat", ".cmd", ".sh", ".py"];
    end.iter().find_map(|e| name.to_lowercase().ends_with(e).then(|| &name[..name.len() - e.len()])).unwrap_or(name)
}

/// `*` stands for anything.
fn like(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = name.strip_prefix(parts.next().unwrap_or_default()) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for p in parts {
        let Some(at) = rest.find(p) else { return false };
        rest = &rest[at + p.len()..];
    }
    rest.ends_with(last)
}

/// Without here-documents and here-strings: their text is not run.
fn without_texts(command: &str) -> String {
    let mut out = Vec::new();
    let mut until: Option<String> = None;
    for line in command.lines() {
        if let Some(end) = &until {
            let start = line.trim_start();
            if end.len() == 2 && start.starts_with(end.as_str()) {
                out.push(start[2..].to_owned());
                until = None;
            } else if start.trim_end() == end {
                until = None;
            }
            continue;
        }
        let bare = line.trim_end();
        if bare.ends_with("@'") || bare.ends_with("@\"") {
            until = Some(format!("{}@", &bare[bare.len() - 1..]));
            out.push(bare[..bare.len() - 2].to_owned());
            continue;
        }
        let doc = HERE_DOC.captures(line).filter(|_| !line.contains("<<<"));
        out.push(doc.as_ref().map_or_else(|| line.to_owned(), |d| line.replace(&d[0], "")));
        until = doc.map(|d| d[1].to_owned());
    }
    out.join("\n")
}

fn variables(text: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    for m in SET.captures_iter(text) {
        found.entry(m[1].to_lowercase()).or_insert_with(|| m[2].trim().to_owned());
    }
    found
}

fn fill(path: &str, known: &HashMap<String, String>) -> String {
    let mut path = path.to_owned();
    for _ in 0..3 {
        let value = |m: &regex::Captures| known.get(&m[1].to_lowercase()).cloned().unwrap_or_else(|| m[0].to_owned());
        path = USED.replace_all(&path, value).into_owned();
    }
    path
}

/// `/c/x` as Git Bash writes it, and what is below `folder`.
fn full(path: &str, folder: &Path) -> PathBuf {
    let path = path.replace('\\', "/");
    let b = path.as_bytes();
    if b.len() > 2 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b'/' {
        return PathBuf::from(format!("{}:{}", b[1] as char, &path[2..]));
    }
    folder.join(path)
}

/// If its folder is not known, as with a variable that is worked out: the file of that name in this folder or one above it.
fn near(path: &str, folder: &Path) -> PathBuf {
    let direct = full(path, folder);
    if direct.is_file() {
        return direct;
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let found = folder.ancestors().take(4).map(|f| f.join(name)).find(|f| f.is_file());
    found.unwrap_or(direct)
}

/// Only what it runs: without its comments.
fn code_of(file: &Path) -> Option<String> {
    let small = fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() < 400_000);
    let text = String::from_utf8_lossy(&fs::read(file).ok().filter(|_| small)?).into_owned();
    let text = BLOCK.replace_all(&text, "");
    Some(text.lines().filter(|l| !COMMENT.is_match(l)).collect::<Vec<_>>().join("\n"))
}

fn quick(line: &str) -> bool {
    PROJECT_FILES.is_match(line) || KIND.captures(line).is_some_and(|k| !k[1].eq_ignore_ascii_case("build"))
}

fn script_starts(file: &Path, also: &Also, depth: u8, seen: &mut HashSet<PathBuf>) -> bool {
    let name = file.to_string_lossy();
    if depth > 3 || also.never(&name) || !seen.insert(file.to_owned()) {
        return false;
    }
    if also.counts(&name, "") {
        return true;
    }
    if name.to_lowercase().ends_with(".exe") {
        return false;
    }
    let Some(text) = code_of(file) else { return false };
    let low = name.to_lowercase();
    if low.ends_with(".py") && !text.contains("subprocess") {
        return false;
    }
    let batch = low.ends_with(".bat") || low.ends_with(".cmd");
    if ENGINE.is_match(&text) && PLAYS.is_match(&text) && (batch || CALLS.is_match(&text)) {
        return true;
    }
    if BUILDER.is_match(&text) && text.lines().any(|l| TARGET.is_match(l) && !quick(l)) {
        return true;
    }
    let folder = file.parent().unwrap_or(file).to_owned();
    let mut known = variables(&text);
    known.insert("psscriptroot".into(), folder.to_string_lossy().into_owned());
    let text = text.replace("%~dp0", &format!("{}/", folder.display()));
    // A program that is only named there may be one it looks for or stops.
    let runs = |path: &str| !path.to_lowercase().ends_with(".exe");
    let all = text.lines().flat_map(|l| SCRIPT.find_iter(l).map(move |m| (l, m.as_str())));
    let paths = all.filter(|(line, path)| runs(path) || CALLS.is_match(line));
    let paths: Vec<_> = paths.map(|(_, path)| near(&fill(path, &known), &folder)).collect();
    paths.iter().any(|p| script_starts(p, also, depth + 1, seen))
}

/// The script or program that makes this command a test or a build.
fn starts(command: &str, folder: &Path, also: &Also) -> Option<String> {
    let command = without_texts(command);
    let known = variables(&command);
    let holds = |pattern: &Regex, name: &str| known.get(name).is_some_and(|v| pattern.is_match(v));
    let mut folder = folder.to_owned();
    for part in PARTS.split(&command) {
        if let Some(to) = GOES.captures(part) {
            folder = full(&fill(&to[2], &known), &folder);
            continue;
        }
        if ONLY_LISTS.is_match(part) || ASKS.is_match(part) {
            continue;
        }
        let bare = LEAD.replace(part, "");
        let (name, rest) = bare.trim().split_once(char::is_whitespace).unwrap_or((bare.trim(), ""));
        let name = name.trim_matches(['"', '\'']);
        if !name.is_empty() && also.counts(name, rest) {
            return Some(stem(name).to_owned());
        }
        if !RUNS.is_match(part) {
            continue;
        }
        let direct = DIRECT.is_match(part);
        let called = CALLED.captures(part).map(|c| c[3].to_lowercase()).unwrap_or_default();
        if BUILDER.is_match(part) && direct || holds(&BUILDER, &called) {
            if quick(part) {
                continue;
            }
            return Some("build".into());
        }
        if HEAVY.is_match(part) {
            return Some("UnrealEditor".into());
        }
        // Only the first one is run, the others are given to it.
        let found = SCRIPT.find(part);
        let quoted = QUOTED.captures(part).and_then(|c| c.get(1));
        // In quotes a path can have spaces, but a whole command stands there too: `pwsh -Command '& ./build.ps1'`.
        let quoted = quoted.filter(|q| found.is_none_or(|f| q.start() <= f.start()));
        let quoted = quoted.filter(|q| full(&fill(q.as_str(), &known), &folder).is_file());
        if let Some(first) = quoted.or(found) {
            let path = fill(first.as_str(), &known);
            if script_starts(&near(&path, &folder), also, 0, &mut HashSet::new()) {
                return Some(path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned());
            }
        }
        if (holds(&ENGINE, &called) || ENGINE.is_match(part) && direct) && PLAYS.is_match(&command) {
            return Some("UnrealEditor".into());
        }
    }
    None
}

/// What is at work, and since when. 0: not seen yet, only started.
#[derive(Debug, Clone, Default, PartialEq)]
struct Work {
    what: String,
    since: u64,
}

impl fmt::Display for Work {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match clock::local(self.since).filter(|_| self.since > 0).map(clock::shown) {
            Some(since) => write!(f, "{}, since {since}", self.what),
            None => f.write_str(&self.what),
        }
    }
}

/// Who is at work, and with what.
type Busy = BTreeMap<String, Work>;

fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Whether that folder is named in there, and not only one that begins like it.
fn names_folder(line: &str, folder: &str) -> bool {
    let after = |at: usize| line[at + folder.len()..].chars().next();
    line.match_indices(folder).any(|(at, _)| after(at).is_none_or(|c| !(c.is_alphanumeric() || "-_".contains(c))))
}

/// The projects that have a test or a build running.
fn busy(state: &Value, programs: &[Program], now: u64, untouched: u64) -> Busy {
    let mut found = Busy::new();
    let empty = serde_json::Map::new();
    let read = |v: &Value| Also::read(v.as_str().unwrap_or_default());
    let projects = state["projects"].as_object().unwrap_or(&empty).iter().map(|(p, v)| (p, read(&v["also"])));
    let projects: Vec<(&String, Also)> = projects.collect();
    let all = read(&state["also"]);
    let owner = |line: &str| {
        let line = line.replace('/', "\\").to_lowercase();
        projects.iter().filter(|p| names_folder(&line, p.0)).max_by_key(|p| p.0.len()).map(|p| p.0.clone())
    };
    for p in programs {
        if now.saturating_sub(p.born) > LONGEST && untouched > AWAY {
            continue;
        }
        let mut what = stem(&p.name).to_owned();
        let mut whose = None;
        // What stands behind the program itself.
        let line = p.line.trim_start();
        let rest = match line.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').map_or("", |r| r.1),
            None => line.split_once(char::is_whitespace).map_or("", |r| r.1),
        };
        let shell = SHELL.is_match(&p.name);
        let folder = owner(&p.line);
        let own: Vec<_> = projects.iter().filter(|a| a.1.counts(&p.name, rest) && !a.1.never(&p.name)).collect();
        let counts = if ENGINE.is_match(&p.name) {
            HEAVY.is_match(&p.line) || PLAYS.is_match(&p.line) && !COMMANDLET.is_match(&p.line)
        } else if BUILDER.is_match(&p.name) || p.name.eq_ignore_ascii_case("dotnet.exe") && BUILDER.is_match(&p.line) {
            // The idle helpers of MSBuild are `dotnet` too.
            what = "build".into();
            !quick(&p.line)
        } else if shell && own.is_empty() {
            // Between two tests of a script. The shell of Claude itself quotes the whole command: it has to be given as a file.
            let started = state["started"].as_object().unwrap_or(&empty).iter().find(|(project, v)| {
                let script = v["what"].as_str().unwrap_or_default();
                let runs =
                    SCRIPT.find(rest).is_some_and(|m| m.as_str().to_lowercase().ends_with(&script.to_lowercase()));
                script.contains('.') && runs && !TYPED.is_match(rest) && folder.as_ref() == Some(*project)
            });
            if let Some((project, v)) = started {
                (whose, what) = (Some(project.clone()), v["what"].as_str().unwrap_or_default().to_owned());
            }
            whose.is_some()
        } else {
            // Games that are only played have such names too: it has to be in the folder of a project.
            let packaged = folder.is_some() && PACKAGED.is_match(&p.name) && !all.never(&p.name);
            !own.is_empty() || all.counts(&p.name, rest) || packaged
        };
        if !counts {
            continue;
        }
        // By its path, or else the one project that names it, or else who started something just before.
        let only = || if own.len() == 1 { Some(own[0].0.clone()) } else { None };
        let before = || {
            let all = state["history"].as_array().into_iter().flatten();
            let near = all.filter(|h| h[1].as_u64().is_some_and(|at| at <= p.born + 2 && p.born <= at + SOON));
            near.max_by_key(|h| h[1].as_u64()).and_then(|h| h[0].as_str().map(str::to_owned))
        };
        let whose = whose.or(folder).or_else(only).or_else(before).unwrap_or_else(|| OTHER.into());
        found.entry(whose).or_insert(Work { what, since: p.born });
    }
    found
}

/// What runs now, of all that could count.
fn running(state: &Value) -> Busy {
    let projects = state["projects"].as_object().into_iter().flatten();
    let also = projects.map(|p| &p.1["also"]).chain([&state["also"]]);
    let also: Vec<Also> = also.map(|a| Also::read(a.as_str().unwrap_or_default())).collect();
    let counts = |name: &str| {
        ENGINE.is_match(name)
            || BUILDER.is_match(name)
            || SHELL.is_match(name)
            || PACKAGED.is_match(name)
            || name.eq_ignore_ascii_case("dotnet.exe")
            || also.iter().any(|a| a.names(name))
    };
    // The tests must not depend on what this PC does right now.
    let programs = if cfg!(test) { Vec::new() } else { claude_link::programs(counts) };
    busy(state, &programs, seconds(), clock::untouched().as_secs())
}

/// Keeps how long the runs take. A run is what a project started last, or a program nobody told of; it ends when nothing of it is seen.
fn measure(state: &mut Value, busy: &Busy, now: u64) {
    let mut runs = state["runs"].as_object().cloned().unwrap_or_default();
    let mut took = state["took"].as_array().cloned().unwrap_or_default();
    // Only with somebody looking all the time its end is known.
    let mut end = |project: &str, run: &Value| {
        let (began, seen) = (run["began"].as_u64().unwrap_or(0), run["seen"].as_u64().unwrap_or(0));
        if run["over"] != true && seen > began && now < seen + UNSEEN {
            took.push(json!([project, run["what"], seen - began]));
        }
    };
    let begun = |what: &str, began: u64| json!({"what": what, "began": began, "seen": 0});
    for (project, v) in state["started"].as_object().into_iter().flatten() {
        let (at, what) = (v["at"].as_u64().unwrap_or(0), v["what"].as_str().unwrap_or_default());
        if !what.is_empty()
            && runs.get(project).is_none_or(|r| r["began"].as_u64().unwrap_or(0) < at)
            && let Some(old) = runs.insert(project.clone(), begun(what, at))
        {
            end(project, &old);
        }
    }
    for (project, work) in busy.iter().filter(|b| b.1.since > 0) {
        let run = runs.entry(project.clone()).or_insert_with(|| begun(&work.what, work.since));
        if run["over"] == true {
            *run = begun(&work.what, work.since);
        }
        run["seen"] = now.into();
    }
    runs.retain(|project, run| {
        let seen = run["seen"].as_u64().unwrap_or(0).max(run["began"].as_u64().unwrap_or(0));
        let wait = if run["seen"] == 0 { START } else { OVER };
        if run["over"] != true && now >= seen + wait {
            end(project, run);
            run["over"] = true.into();
        }
        // As long as its start is remembered, or it would begin once more.
        run["over"] != true || state["started"][project].is_object()
    });
    let over = took.len().saturating_sub(600);
    took.drain(..over);
    (state["runs"], state["took"]) = (runs.into(), took.into());
}

/// How long this usually takes: the middle one of the last runs, of this project or else of any.
fn usual(state: &Value, project: &str, what: &str) -> Option<u64> {
    let all = || state["took"].as_array().into_iter().flatten().rev().filter(|t| t[1] == what && !what.is_empty());
    let middle = |mut times: Vec<u64>| {
        times.sort_unstable();
        times.get(times.len() / 2).copied()
    };
    let own = middle(all().filter(|t| t[0] == project).take(15).filter_map(|t| t[2].as_u64()).collect());
    own.or_else(|| middle(all().take(15).filter_map(|t| t[2].as_u64()).collect()))
}

/// Forgets what is over, and counts what has just been started.
fn tidy(state: &mut Value, busy: &mut Busy, now: u64) {
    for key in ["started", "projects"] {
        if !state[key].is_object() {
            state[key] = json!({});
        }
    }
    for key in ["queue", "history"] {
        if !state[key].is_array() {
            state[key] = json!([]);
        }
    }
    measure(state, busy, now);
    if let Some(started) = state["started"].as_object_mut() {
        started.retain(|project, v| {
            let fresh = now < v["at"].as_u64().unwrap_or(0) + START;
            if fresh {
                busy.entry(project.clone()).or_insert_with(|| Work { what: "just started".into(), since: 0 });
            }
            fresh || busy.contains_key(project)
        });
    }
    if let Some(queue) = state["queue"].as_array_mut() {
        let most = |q: &Value| if q["waits"] == true { GONE } else { KEPT };
        queue.retain(|q| now < q["seen"].as_u64().unwrap_or(0) + most(q));
    }
    if state["kept"]["until"].as_u64().is_none_or(|until| now > until) {
        state["kept"] = Value::Null;
    }
}

fn shown(state: &Value, project: &str) -> String {
    state["projects"][project]["shown"].as_str().unwrap_or(project).to_owned()
}

/// The project wants to start something. `None`: it may. Else who is in the way.
fn ask(state: &mut Value, project: &str, what: &str, now: u64, mut busy: Busy) -> Option<String> {
    tidy(state, &mut busy, now);
    let others: Vec<_> = busy.iter().filter(|b| b.0 != project).collect();
    let kept = state["kept"]["project"].as_str().map(str::to_owned);
    let queue = state["queue"].as_array_mut()?;
    let ahead = queue.iter().find(|q| q["project"] != project).and_then(|q| q["project"].as_str()).map(str::to_owned);
    let mine = kept.as_deref() == Some(project) || busy.contains_key(project);
    if mine || others.is_empty() && kept.is_none() && ahead.is_none() {
        queue.retain(|q| q["project"] != project);
        state["started"][project] = json!({"at": now, "what": what});
        if kept.as_deref() == Some(project) {
            state["kept"] = Value::Null;
        }
        if let Some(history) = state["history"].as_array_mut() {
            history.push(json!([project, now]));
            let over = history.len().saturating_sub(50);
            history.drain(..over);
        }
        return None;
    }
    match queue.iter_mut().find(|q| q["project"] == project) {
        Some(q) if !what.is_empty() => q["what"] = what.into(),
        Some(_) => {}
        None => queue.push(json!({"project": project, "what": what, "asked": now, "seen": now, "waits": false})),
    }
    if others.is_empty() {
        let next = kept.or(ahead).unwrap_or_default();
        return Some(format!("it is the turn of {}, which waited longer", shown(state, &next)));
    }
    let all: Vec<String> = others.iter().map(|(p, w)| format!("{} is at work ({w})", shown(state, p))).collect();
    Some(all.join("; "))
}

/// One look of a waiting project. True: it is its turn now.
fn turn(state: &mut Value, project: &str, now: u64, mut busy: Busy) -> bool {
    tidy(state, &mut busy, now);
    let Some(queue) = state["queue"].as_array_mut() else { return false };
    let at = queue.iter().position(|q| q["project"] == project).unwrap_or_else(|| {
        queue.push(json!({"project": project, "asked": now}));
        queue.len() - 1
    });
    (queue[at]["seen"], queue[at]["waits"]) = (now.into(), true.into());
    if busy.keys().any(|p| p != project) || state["kept"]["project"].as_str().is_some_and(|p| p != project) {
        state["quiet"] = Value::Null;
        return false;
    }
    let quiet = state["quiet"].as_u64().unwrap_or(now);
    state["quiet"] = quiet.into();
    if at > 0 || now < quiet + QUIET {
        return false;
    }
    let what = state["queue"].as_array_mut().map(|q| q.remove(0)["what"].take());
    state["kept"] = json!({"project": project, "until": now + KEPT, "what": what});
    state["quiet"] = Value::Null;
    true
}

/// The queue of all projects, kept in a file. One at a time.
fn with<R>(store: &Store, act: impl FnOnce(&mut Value) -> R) -> io::Result<R> {
    let dir = store.0.as_ref().ok_or(io::ErrorKind::NotFound)?.join("checks");
    fs::create_dir_all(&dir)?;
    // Windows locks only what may be read or written, not what may only be added to.
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("turns.lock"))?;
    let end = Instant::now() + Duration::from_secs(10);
    while let Err(e) = lock.try_lock() {
        if let fs::TryLockError::Error(e) = e {
            return Err(e);
        }
        if Instant::now() > end {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    let file = dir.join("turns.json");
    let read = fs::read(&file).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok());
    let mut state = read.filter(Value::is_object).unwrap_or_else(|| json!({}));
    let was = state.clone();
    let r = act(&mut state);
    if state != was {
        Store::write(Some(file), &state)?;
    }
    Ok(r)
}

/// Remembers the project, so that its programs are known as its own. `also`: what it names itself, then the defaults.
fn knows(state: &mut Value, project: &Path, also: (&str, &str)) -> String {
    let key = window::plain(project);
    if !state["projects"].is_object() {
        state["projects"] = json!({});
    }
    state["projects"][&key] = json!({"shown": project.to_string_lossy().replace('/', "\\"), "also": also.0});
    state["also"] = also.1.into();
    key
}

/// A project in the queue, or at work.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    /// Its folder, as `window::plain` writes it.
    pub project: String,
    pub name: String,
    pub what: String,
    /// At work or waiting since then, in seconds since 1970.
    pub since: Option<u64>,
    /// What it usually takes, in seconds.
    pub usual: Option<u64>,
    /// Nobody is at work, and it was told to start.
    pub next: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Queue {
    pub at_work: Vec<Row>,
    pub waiting: Vec<Row>,
}

fn queue(state: &mut Value, mut busy: Busy, now: u64) -> Queue {
    tidy(state, &mut busy, now);
    let row = |project: &str, what: &str, since: Option<u64>| Row {
        project: project.to_owned(),
        what: what.to_owned(),
        since,
        usual: usual(state, project, what),
        ..Row::default()
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let at_work = busy.iter().map(|(project, work)| {
        let run = &state["runs"][project];
        let known = run.is_object() && run["over"] != true;
        let what = if known { text(&run["what"]) } else { work.what.clone() };
        let since = if known { run["began"].as_u64() } else { Some(work.since).filter(|s| *s > 0) };
        row(project, &what, since)
    });
    let kept = Some(&state["kept"]).filter(|k| k.is_object());
    let kept = kept.map(|k| Row { next: true, ..row(&text(&k["project"]), &text(&k["what"]), None) });
    let queue = state["queue"].as_array().into_iter().flatten().filter(|q| q["project"] != state["kept"]["project"]);
    let queue = queue.map(|q| row(&text(&q["project"]), &text(&q["what"]), q["asked"].as_u64()));
    // One that asks for its next test while its last one still runs does not wait for anybody.
    let waiting = kept.into_iter().chain(queue).filter(|r| !busy.contains_key(&r.project)).collect();
    Queue { at_work: at_work.collect(), waiting }
}

/// Who is at work and who waits, for the screen. Takes a moment: not while drawing.
pub fn look(store: &Store) -> Queue {
    let found = with(store, |state| {
        let busy = running(state);
        let mut found = queue(state, busy, seconds());
        let folder = |r: &Row| PathBuf::from(shown(state, &r.project));
        let all = || found.at_work.iter().chain(&found.waiting);
        let all_names: Vec<String> = all().map(|r| name_of(&folder(r))).collect();
        let names = all().zip(&all_names).map(|(r, short)| {
            let (choices, folder) = (store.project(&folder(r)), folder(r));
            // Several copies of a project have the same name: the folder above tells them apart.
            let twice = choices.name.is_none() && all_names.iter().filter(|n| *n == short).count() > 1;
            let above = folder.parent().filter(|p| twice && p.file_name().is_some());
            full_name(choices.name.as_deref(), choices.titled, above.map_or_else(|| short.clone(), name_of))
        });
        let names: Vec<String> = names.collect();
        for (row, name) in found.at_work.iter_mut().chain(&mut found.waiting).zip(names) {
            row.name = name;
        }
        found
    });
    found.unwrap_or_default()
}

/// What a command starts and, if it has to wait, why.
pub struct Start {
    pub what: String,
    pub wait: Option<String>,
}

/// Claude is about to run this. `None`: it starts nothing that counts. `also`: of this project, then with the defaults.
pub fn before(store: &Store, project: &Path, command: &str, folder: &Path, also: (&str, &str)) -> Option<Start> {
    let what = starts(command, folder, &Also::read(&format!("{},{}", also.0, also.1)))?;
    let wait = with(store, |state| {
        let key = knows(state, project, also);
        let busy = running(state);
        ask(state, &key, &what, seconds(), busy)
    });
    Some(Start { what, wait: wait.ok().flatten() })
}

/// The command that waits, for the shell Claude has just used.
pub fn command(store: &Store, project: &Path, tool: &str) -> String {
    let slashed = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let exe = std::env::current_exe().map(|e| slashed(&e)).unwrap_or_default();
    let home = store.0.as_deref().map(slashed).unwrap_or_default();
    let line = format!("\"{exe}\" --wait-turn \"{home}\" \"{}\"", slashed(project));
    // PowerShell does not wait for a program with a window, unless it reads what that says.
    if tool == "PowerShell" { format!("& {line} | Out-String") } else { line }
}

/// `--wait-turn`: ends once it is the turn of this project. What to tell Claude.
pub fn wait(home: PathBuf, project: &Path) -> String {
    let store = Store(Some(home));
    let end = Instant::now() + WAIT;
    let go = format!("It is your turn: start the test or build within {} minutes.", KEPT / 60);
    let own = store.project(project).checks.turns_also;
    let all = store.defaults().unwrap_or_default().checks.turns_also;
    let also = (own.as_str(), all.as_str());
    // Nobody is there: no need to wait for a gap.
    let free = with(&store, |state| {
        let key = knows(state, project, also);
        let busy = running(state);
        let free = ask(state, &key, "", seconds(), busy).is_none();
        if free {
            state["kept"] = json!({"project": key, "until": seconds() + KEPT});
        }
        free
    });
    if free.unwrap_or(true) {
        return go;
    }
    while Instant::now() < end {
        thread::sleep(Duration::from_secs(10));
        let mine = with(&store, |state| {
            let key = knows(state, project, also);
            let busy = running(state);
            turn(state, &key, seconds(), busy)
        });
        // A fault must not hold up Claude. Only busy for a moment: on with it.
        if mine.unwrap_or_else(|e| e.kind() != io::ErrorKind::TimedOut && e.kind() != io::ErrorKind::PermissionDenied) {
            return go;
        }
    }
    "Still not your turn. Run this again to keep your place.".into()
}

#[cfg(test)]
mod tests;
