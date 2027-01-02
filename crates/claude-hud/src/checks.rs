//! Checks of what Claude does, on in every project unless it is switched off there: the design check, the cause check, the rules
//! from repeated mistakes, the size of the note files, and that test programs are closed. `docs/CHECKS.md`.
//! Claude asks the app before and after its steps (hooks given with `initialize`), so nobody's own hooks or files are touched. The
//! process that holds Claude answers, so it works without a window too. Whatever goes wrong here lets Claude go on.

use crate::{
    attach, autorun,
    settings::{self, Store},
    theme, tidy, turns,
};
use eframe::egui::{self, RichText, TextEdit, Ui};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// What was chosen. `None`: not chosen here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Checks {
    pub design: Option<bool>,
    pub cause: Option<bool>,
    pub mistakes: Option<bool>,
    pub sizes: Option<bool>,
    pub close: Option<bool>,
    /// One test or big build at a time on this PC. The only one that is off at first.
    pub turns: Option<bool>,
    /// TODOs kept by `--todo` (`tidy.rs`), on at first: after how many days one is stale, and how many old ones Claude cleans
    /// after each finished task.
    pub todos: Option<bool>,
    pub todos_stale: Option<u64>,
    pub todos_clean: Option<u64>,
    /// Scripts and programs that count as a test besides the known ones, with commas between.
    pub turns_also: String,
    /// Folders or files with the design documents, with commas between. Empty: found by their names.
    pub docs: String,
    /// A note file larger than this is told, in KB.
    pub largest: Option<u64>,
}

pub const LARGEST: u64 = 10;

impl Checks {
    pub fn read(v: &Value) -> Checks {
        let on = |key: &str| v[key].as_bool();
        Checks {
            design: on("design"),
            cause: on("cause"),
            mistakes: on("mistakes"),
            sizes: on("sizes"),
            close: on("close"),
            turns: on("turns"),
            todos: on("todos"),
            todos_stale: v["todos_stale"].as_u64(),
            todos_clean: v["todos_clean"].as_u64().map(|n| n.min(20)),
            turns_also: v["turns_also"].as_str().unwrap_or_default().to_owned(),
            docs: v["docs"].as_str().unwrap_or_default().to_owned(),
            largest: v["largest"].as_u64().filter(|n| *n > 0),
        }
    }

    pub fn written(&self) -> Value {
        json!({"design": self.design, "cause": self.cause, "mistakes": self.mistakes, "sizes": self.sizes, "close": self.close,
            "todos": self.todos, "todos_stale": self.todos_stale, "todos_clean": self.todos_clean,
            "turns": self.turns, "turns_also": self.turns_also, "docs": self.docs, "largest": self.largest})
    }

    pub fn over(&self, defaults: &Checks) -> Checks {
        Checks {
            design: self.design.or(defaults.design),
            cause: self.cause.or(defaults.cause),
            mistakes: self.mistakes.or(defaults.mistakes),
            sizes: self.sizes.or(defaults.sizes),
            close: self.close.or(defaults.close),
            turns: self.turns.or(defaults.turns),
            todos: self.todos.or(defaults.todos),
            todos_stale: self.todos_stale.or(defaults.todos_stale),
            todos_clean: self.todos_clean.or(defaults.todos_clean),
            // Each belongs to its place: what a project names is a program of that project.
            turns_also: self.turns_also.clone(),
            docs: if self.docs.trim().is_empty() { defaults.docs.clone() } else { self.docs.clone() },
            largest: self.largest.or(defaults.largest),
        }
    }
}

/// Of these at most so many in a row, then it is let through: a check must never hold up the work for good.
const MOST_CAUSES: u8 = 2;
const MOST_DESIGNS: u8 = 4;
/// A mistake in so many conversations wants a rule. A new rule only watches, until so many conversations went without a false alarm.
const REPEATED: usize = 3;
const TRIAL: usize = 5;
/// The tools a rule can be for: Claude asks before these.
const RULED: [&str; 4] = ["Bash", "PowerShell", "Edit", "Write"];

const CODE: &str = "c|cc|cpp|cxx|cs|css|gd|glsl|go|h|hlsl|hpp|html|java|js|jsx|kt|lua|php|ps1|py|rb|rs|scss|sh|sql|svelte|swift|ts|tsx|ush|usf|vue";
/// The files in which Claude hands in a design check and a rule, in its temporary folder. The names also have the conversation in
/// them: all share that folder, and Claude can't write over a file it has not read.
const DESIGN_FILE: (&str, &str) = ("design-check", ".md");
const RULE_FILE: (&str, &str) = ("mistake-rule", ".json");

fn named(file: (&str, &str), session: &str) -> String {
    format!("{}-{}{}", file.0, session.chars().take(8).collect::<String>(), file.1)
}

fn is_named(name: &str, file: (&str, &str)) -> bool {
    name.starts_with(file.0) && name.ends_with(file.1)
}

/// So often Claude is sent back for a TODO it has not tidied.
const TIDY_BACK: u64 = 2;
const CAUSE_RULE: &str = "[Cause check] The user wants every cause proven from the code. Whenever you tell them why something happens (also as a \
    guess, also in an AskUserQuestion prompt): first open the code that decides it, then add one line: Code: `file.rs:123` `the code on \
    that line`. The app compares it with the file. A log or a note shows what happened, not why. If the cause really is not in code, \
    write: No code: <what proves it>. If you have not found it yet, say \"I don't know the cause yet\" and go and read.";
const CLOSE_RULE: &str = "[Close test programs] When you opened a program to test (game, editor, server, client) and no longer need it, close \
    it, at the latest before you end your turn: it takes memory from the user. Leave it open only while a test of yours still uses it, or \
    the user was asked for a manual test in it and has not finished; then say that it is open and why. Save first what is not saved. Close \
    only what you started yourself, by its process id, never a program of the user or of another Claude. Not sure whose it is: leave it \
    and ask.";
const TURNS_RULE: &str = "[Taking turns] On this PC only one project at a time runs a test, a game opened for the user to try, or a big build. \
    The app holds back a command of yours that starts one while another project is at it, and says how to wait. It can't recognise \
    each one: before you start another kind, run this in the background, with the description \"Waiting for the turn\", and start it once \
    that has ended. The last word says what for: `play` for a game the user is to try, `test` or `compile`. ";
const DESIGN_FORM: &str = "## Design check
Covers: <the files or folders you are going to change, with commas between>
User's view: <what the user of the result sees or does differently>
Design rules: `path/of/document.md:12` \"the words that count here, exactly as they stand there\" (one line for each; none fits: \
\"No rule: <where you looked>\")
Existing code: `file.rs:45` `the code on that line` that this builds on (or \"New: <why nothing is there yet>\")
Generic choice avoided: <what one would usually build, and why this project wants something else>
Open questions: none (else ask the user first)";

fn design_rule(docs: &[String], session: &str) -> String {
    let some: Vec<&str> = docs.iter().take(12).map(String::as_str).collect();
    let more = if docs.len() > 12 { format!(" and {} more", docs.len() - 12) } else { String::new() };
    format!(
        "[Design check] Before you first change code in an area of this project, read what its design documents say about it ({}{more}). \
         Then write a file {} into your temporary folder, not into the project:\n{DESIGN_FORM}\nThe app compares the quotes \
         with the files. One check covers all that its line \"Covers\" names. The user can write \"skip design check\".",
        some.join(", "),
        named(DESIGN_FILE, session)
    )
}

fn re(pattern: &str) -> Regex {
    Regex::new(&format!("(?i){pattern}")).expect("a fixed pattern")
}

/// Always a cause: "likely" does not excuse it.
static STRONG: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"\b((the|its|root|real|actual|likely|probable|main|same|only|one|a) cause\b|cause of\b|caus(ed|ing) (by|the|it|this|that)\b|\bcauses (the|it|this|that)\b|the reason (is|it|the|for|why)|the culprit|to blame\b|the bug is|the problem is|the problem:)",
    )
});
/// Only if the user asked for a cause.
static WEAK: LazyLock<Regex> =
    LazyLock::new(|| re(r"\b(because|that'?s why|which is why|comes? from|came from|due to)\b"));
static ASKS: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(\bwhy\b|\bcaus(e|es|ed|ing)\b|how come|what('?s| is) (wrong|happening|going on)|what happened|find out)")
});
static NOT_KNOWN: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"(cause\b.{0,30}\b(not|never|isn'?t|hasn'?t|wasn'?t)\b.{0,12}\b(known|read|found|looked|traced|clear)|(don'?t|do not|didn'?t) (yet )?know\b|no idea|haven'?t (yet )?(looked|found|read|checked)|unknown cause|to (see|check|find out|test) (if|whether|what|which)|same cause\b)",
    )
});
/// Why Claude does something, not why the program does.
static PLAN: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"\b(I'?m|I am|I'?d|I'?ll|I (will|would|recommend|ran|left|kept|picked|chose)|you (can|could|should)|please|needs? to|still needs?|should)\b",
    )
});
static LINE_OF_CODE: LazyLock<Regex> = LazyLock::new(|| {
    re(&format!(
        r"`?([\w./\\:\- ]*?)(\w[\w.\-]*\.(?:{CODE}|bat|ini|json|toml|yml|yaml))(?::|`?,? lines? )(\d+)(?:-\d+)?`?[ :,]*`([^`\n]{{6,}})`"
    ))
});
static NO_CODE: LazyLock<Regex> = LazyLock::new(|| re(r"\bNo code:\s*\S.{14,}"));
static CODE_FILE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"\.(?:{CODE})$")));
static QUOTE: LazyLock<Regex> =
    LazyLock::new(|| re(r#"`?([^`\n"“]*?\.(?:md|txt))(?::(\d+))?(?:-\d+)?`?[\s:,-]*["“]([^"”\n]{12,})["”]"#));

/// Without spaces and capitals, so that a wrapped line is the same.
fn bare(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

fn slashed(path: &str) -> String {
    path.trim().replace('\\', "/")
}

fn text_of(file: &Path) -> Option<String> {
    Some(String::from_utf8_lossy(&fs::read(file).ok()?).into_owned())
}

/// The sentences, without blocks of code.
fn sentences(text: &str) -> Vec<String> {
    let mut code = false;
    let lines = text.lines().filter(|l| {
        let fence = l.trim_start().starts_with("```");
        code ^= fence;
        !code && !fence
    });
    let mut all = Vec::new();
    for line in lines {
        let mut one = String::new();
        let mut letters = line.chars().peekable();
        while let Some(c) = letters.next() {
            one.push(c);
            if matches!(c, '.' | '!' | '?' | ':') && letters.peek().is_none_or(|n| n.is_whitespace()) {
                all.push(std::mem::take(&mut one));
            }
        }
        all.push(one);
    }
    all.into_iter().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()
}

/// The first sentence that names a cause.
pub fn cause(text: &str, user: &str) -> Option<String> {
    let asked = ASKS.is_match(user);
    sentences(text)
        .into_iter()
        .find(|s| !NOT_KNOWN.is_match(s) && (STRONG.is_match(s) || asked && WEAK.is_match(s) && !PLAN.is_match(s)))
}

/// The files of the project, for a while: a large one takes time to list.
struct Files {
    cwd: PathBuf,
    all: Vec<String>,
    read: Option<Instant>,
    /// How files were before Claude first changed them: a cause it has just put right stands only there.
    before: HashMap<String, String>,
}

impl Files {
    fn at(cwd: &Path) -> Files {
        Files { cwd: cwd.to_owned(), all: Vec::new(), read: None, before: HashMap::new() }
    }

    /// `path`: below the project, in small letters.
    fn changes(&mut self, path: &str) {
        if self.before.len() < 200 && !self.before.contains_key(path) {
            let file = self.cwd.join(path);
            if fs::metadata(&file).is_ok_and(|m| m.len() < 1_000_000) {
                self.before.insert(path.to_owned(), bare(&text_of(&file).unwrap_or_default()));
            }
        }
    }

    fn list(&mut self) -> &[String] {
        if self.read.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.all = attach::files(&self.cwd);
            self.all.retain(|f| !f.ends_with('/'));
            self.read = Some(Instant::now());
        }
        &self.all
    }

    /// By its path or, if that leads nowhere, by its name.
    fn find(&mut self, path: &str) -> Vec<PathBuf> {
        let path = slashed(path);
        let direct = self.cwd.join(&path);
        if direct.is_file() {
            return vec![direct];
        }
        let name = path.rsplit('/').next().unwrap_or(&path).to_lowercase();
        let cwd = self.cwd.clone();
        let same = |f: &&String| f.rsplit('/').next().is_some_and(|n| n.to_lowercase() == name);
        self.list().iter().filter(same).take(20).map(|f| cwd.join(f)).collect()
    }

    fn has_code(&mut self) -> bool {
        self.list().iter().any(|f| CODE_FILE.is_match(f))
    }

    fn docs(&mut self, chosen: &str) -> Vec<String> {
        let chosen: Vec<String> = chosen.split(',').map(|c| slashed(c).to_lowercase()).collect();
        let chosen: Vec<&str> = chosen.iter().map(|c| c.trim_matches(['/', ' '])).filter(|c| !c.is_empty()).collect();
        let is = |f: &&String| {
            let low = f.to_lowercase();
            if !(low.ends_with(".md") || low.ends_with(".txt"))
                || is_named(low.rsplit('/').next().unwrap_or_default(), DESIGN_FILE)
                || low.starts_with(".claude/")
            {
                return false;
            }
            if chosen.is_empty() {
                low.split(['/', '.', '-', '_', ' ']).any(|w| ["design", "designs", "gdd"].contains(&w))
                    || low.contains("gamedesign")
            } else {
                chosen.iter().any(|c| low == *c || low.strip_prefix(c).is_some_and(|rest| rest.starts_with('/')))
            }
        };
        self.list().iter().filter(is).cloned().collect()
    }

    /// `None`: a line of code is named and stands there, or it says why there is none. Else what is wrong.
    fn proof(&mut self, text: &str) -> Option<String> {
        let mut wrong = None;
        for m in LINE_OF_CODE.captures_iter(text) {
            let (name, quote) = (m[2].to_owned(), bare(&m[4]));
            let line: usize = m[3].parse().unwrap_or(0);
            let found = self.find(&format!("{}{name}", m[1].trim()));
            if found.is_empty() {
                wrong.get_or_insert(format!("{name} was not found"));
            }
            for file in found {
                let Some(text) = text_of(&file) else { continue };
                let near: String = text.lines().skip(line.saturating_sub(6)).take(11).collect();
                let path = slashed(&file.strip_prefix(&self.cwd).unwrap_or(&file).to_string_lossy()).to_lowercase();
                if bare(&near).contains(&quote) || self.before.get(&path).is_some_and(|b| b.contains(&quote)) {
                    return None;
                }
                wrong = Some(format!("`{}` is not at {name}:{line}", m[4].chars().take(60).collect::<String>()));
            }
        }
        if NO_CODE.is_match(text) { None } else { Some(wrong.unwrap_or("no line of code is named".into())) }
    }
}

/// The parts of a design check: the label and what follows it.
fn parts(text: &str) -> HashMap<&'static str, String> {
    const LABELS: [&str; 6] =
        ["covers", "user's view", "design rules", "existing code", "generic choice avoided", "open questions"];
    let mut parts: HashMap<&'static str, String> = HashMap::new();
    let mut at = None;
    for line in text.lines() {
        let plain = line.trim_start_matches(['-', '*', '#', ' ']).replace('’', "'");
        let low = plain.to_lowercase();
        let label = LABELS
            .into_iter()
            .find(|l| low.strip_prefix(l).is_some_and(|rest| rest.trim_start_matches(['*', ' ']).starts_with(':')));
        let rest = if let Some(label) = label {
            at = Some(label);
            plain.split_once(':').map_or("", |r| r.1).trim_start_matches(['*', ' ']).to_owned()
        } else {
            line.to_owned()
        };
        if let Some(label) = at {
            let part = parts.entry(label).or_default();
            part.push_str(&rest);
            part.push('\n');
        }
    }
    parts
}

/// The areas a design check covers, or what is wrong with it.
fn design(files: &mut Files, text: &str, docs: &[String]) -> Result<Vec<String>, Vec<String>> {
    let parts = parts(text);
    let part = |label: &str| parts.get(label).map(|p| p.trim().to_owned()).unwrap_or_default();
    let mut wrong = Vec::new();
    let cwd = slashed(&files.cwd.to_string_lossy()).to_lowercase();
    let covers = part("covers").to_lowercase();
    let covers = covers.split([',', '\n']).map(|c| {
        let c = slashed(c.trim_matches(['`', ' ', '-', '*', '\r']));
        c.strip_prefix(&cwd).unwrap_or(&c).trim_matches(['/', '*', '.', ' ']).to_owned()
    });
    let covers: Vec<String> = covers.filter(|c| !c.is_empty()).collect();
    if covers.is_empty() {
        wrong.push("\"Covers\" names no file or folder below the project".to_owned());
    }
    for label in ["user's view", "generic choice avoided"] {
        if part(label).chars().count() < 12 {
            wrong.push(format!("\"{label}\" is missing"));
        }
    }
    let rules = part("design rules");
    let mut quotes = 0;
    for q in QUOTE.captures_iter(&rules) {
        quotes += 1;
        let path = slashed(&q[1]).trim_start_matches(['-', '*', ' ']).to_lowercase();
        let ours = docs.iter().find(|d| {
            d.to_lowercase() == path
                || d.to_lowercase().ends_with(&format!("/{path}"))
                || path.ends_with(&format!("/{}", d.to_lowercase()))
        });
        let Some(doc) = ours else {
            wrong.push(format!("{} is no design document of this project", &q[1]));
            continue;
        };
        if !text_of(&files.cwd.join(doc)).is_some_and(|t| bare(&t).contains(&bare(&q[3]))) {
            wrong.push(format!("these words are not in {doc}: \"{}\"", q[3].chars().take(60).collect::<String>()));
        }
    }
    let none = rules.to_lowercase().split_once("no rule:").is_some_and(|r| r.1.trim().chars().count() >= 12);
    if quotes == 0 && !none {
        wrong.push("\"Design rules\" quotes no design document".into());
    }
    let code = part("existing code");
    let new = code.to_lowercase().split_once("new:").is_some_and(|r| r.1.trim().chars().count() >= 8);
    if !new && let Some(w) = files.proof(&code) {
        wrong.push(format!("\"Existing code\": {w}"));
    }
    if !part("open questions").to_lowercase().trim_start_matches(['*', '`', ' ']).starts_with("none") {
        wrong.push(
            "there are open questions: ask the user first (AskUserQuestion), then hand it in with \"none\"".into(),
        );
    }
    if wrong.is_empty() { Ok(covers) } else { Err(wrong) }
}

/// Whether `covers` names this file, a folder around it, or its name.
fn covered(covers: &[String], file: &str) -> bool {
    let file = file.to_lowercase();
    covers.iter().any(|c| {
        file == *c
            || file.strip_prefix(c.as_str()).is_some_and(|r| r.starts_with('/'))
            || file.ends_with(&format!("/{c}"))
    })
}

/// A short name for what went wrong, the same for the same mistake. `None`: nothing one could learn from, such as a failed test.
pub fn mistake(tool: &str, error: &str) -> Option<String> {
    static NOISE: LazyLock<Regex> = LazyLock::new(|| {
        re(r"^(Exit code|Run \d|Result:|===|---|\s*$)|\b(PASS|FAIL|passed|failed|Expected)\b|error\[E\d|: error C\d")
    });
    static WORTH: LazyLock<Regex> = LazyLock::new(|| {
        re(
            r"^\s*(abort|fatal|error|usage|bash|/usr/bin/bash|sed|grep|awk|cat|ls|cp|mv|git|cargo|npm|python|pwsh|hg|unzip|Traceback|\w+Error|\w+Exception|<tool_use_error>|File has|ParserError)\b|<tool_use_error>|not recognized|not found|No such file|cannot find|unexpected",
        )
    });
    static PATH: LazyLock<Regex> = LazyLock::new(|| re(r#"(?:[a-z]:)?[\\/][^\s"':]*[\\/][^\s"':]*"#));
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| re(r#""[^"]*"|'[^']*'|`[^`]*`"#));
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"\d+"));
    let line = error.lines().take(40).find(|l| !NOISE.is_match(l) && WORTH.is_match(l))?;
    let line = line.replace("<tool_use_error>", "").replace("</tool_use_error>", "");
    let line = NUMBER.replace_all(&QUOTED.replace_all(&PATH.replace_all(&line, "<path>"), "<x>"), "N").into_owned();
    let short: String = line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect();
    Some(format!("{tool}: {short}"))
}

/// Made by Claude after a repeated mistake, and tested by the app.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// As [`mistake`] names it.
    pub mistake: String,
    pub tool: String,
    /// All of these are in the call, and none of `not`.
    pub has: Vec<String>,
    pub not: Vec<String>,
    /// What Claude is told.
    pub message: String,
    /// "trial": only watches. "on": refuses. "failed": was wrong once and does nothing any more.
    pub state: String,
    /// The conversations since it is there.
    seen: Vec<String>,
}

impl Rule {
    fn read(v: &Value) -> Option<Rule> {
        let text = |key: &str| v[key].as_str().map(str::to_owned);
        let list = |key: &str| {
            let all = v[key].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_owned));
            all.filter(|t| !t.trim().is_empty()).collect::<Vec<_>>()
        };
        Some(Rule {
            mistake: text("mistake")?,
            tool: text("tool")?,
            has: list("has"),
            not: list("not"),
            message: text("message")?,
            state: text("state").unwrap_or("trial".into()),
            seen: list("seen"),
        })
    }

    fn written(&self) -> Value {
        json!({"mistake": self.mistake, "tool": self.tool, "has": self.has, "not": self.not, "message": self.message,
            "state": self.state, "seen": self.seen})
    }

    fn fits(&self, tool: &str, call: &str) -> bool {
        let call = call.to_lowercase();
        let in_it = |t: &String| call.contains(&t.to_lowercase());
        self.tool == tool && !self.has.is_empty() && self.has.iter().all(in_it) && !self.not.iter().any(in_it)
    }
}

/// What a rule looks at.
fn call_of(input: &Value) -> String {
    input["command"].as_str().map_or_else(|| input.to_string(), str::to_owned)
}

/// What is kept for a project: mistakes, rules, and which sizes were told.
#[derive(Clone)]
pub struct Kept {
    file: Option<PathBuf>,
    v: Value,
}

impl Kept {
    pub fn of(store: &Store, project: &Path) -> Kept {
        let file = store.beside(project, "checks");
        let v = file.as_ref().and_then(|f| serde_json::from_slice(&fs::read(f).ok()?).ok());
        Kept { file, v: v.filter(Value::is_object).unwrap_or_else(|| json!({})) }
    }

    fn save(&self) {
        let _ = Store::write(self.file.clone(), &self.v);
    }

    pub fn rules(&self) -> Vec<Rule> {
        self.v["rules"].as_array().into_iter().flatten().filter_map(Rule::read).collect()
    }

    fn set_rules(&mut self, rules: &[Rule]) {
        self.v["rules"] = rules.iter().map(Rule::written).collect();
        self.save();
    }

    /// The owner does not want it. Claude is not asked for another one.
    pub fn remove(&mut self, mistake: &str) {
        let mut rules = self.rules();
        rules.retain(|r| r.mistake != mistake);
        self.v["ignored"][mistake] = "removed by the user".into();
        self.set_rules(&rules);
    }

    /// Counts it. True: it came up in enough conversations and has no rule.
    fn happened(&mut self, mistake: &str, session: &str) -> bool {
        let one = &mut self.v["mistakes"][mistake];
        let mut seen: Vec<Value> = one["sessions"].as_array().cloned().unwrap_or_default();
        if !seen.iter().any(|s| s == session) && seen.len() < 12 {
            seen.push(session.into());
        }
        let many = seen.len();
        *one = json!({"sessions": seen, "last": seconds()});
        if let Some(all) = self.v["mistakes"].as_object_mut().filter(|a| a.len() > 300) {
            let mut old: Vec<(u64, String)> =
                all.iter().map(|(k, m)| (m["last"].as_u64().unwrap_or(0), k.clone())).collect();
            old.sort();
            for (_, key) in old.into_iter().take(100) {
                all.remove(&key);
            }
        }
        self.save();
        many >= REPEATED && self.v["ignored"][mistake].is_null() && !self.rules().iter().any(|r| r.mistake == mistake)
    }
}

fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// How the calls of the last conversations went: the tool, the call, and its error.
fn history(transcript: &Path) -> Vec<(String, String, Option<String>)> {
    const MOST: u64 = 150_000_000;
    let mut files: Vec<(SystemTime, u64, PathBuf)> = transcript
        .parent()
        .and_then(|d| fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|f| f.metadata().ok().map(|m| (m.modified().unwrap_or(UNIX_EPOCH), m.len(), f.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    let (mut all, mut size) = (Vec::new(), 0);
    for (_, bytes, file) in files.into_iter().take(30) {
        size += bytes;
        if size > MOST {
            break;
        }
        let mut open: HashMap<String, (String, String)> = HashMap::new();
        for line in text_of(&file).unwrap_or_default().lines().filter(|l| l.contains("\"tool_")) {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            for b in v["message"]["content"].as_array().into_iter().flatten() {
                if b["type"] == "tool_use" {
                    let (id, name) = (b["id"].as_str().unwrap_or_default(), b["name"].as_str().unwrap_or_default());
                    open.insert(id.into(), (name.into(), call_of(&b["input"])));
                } else if let Some((tool, call)) = b["tool_use_id"].as_str().and_then(|id| open.remove(id)) {
                    let text = b["content"]
                        .as_str()
                        .map_or_else(|| b["content"][0]["text"].as_str().unwrap_or_default().into(), str::to_owned);
                    all.push((tool, call, (b["is_error"] == true).then_some(text)));
                }
            }
        }
    }
    all
}

/// The rule Claude handed in, or what is wrong with it.
fn rule(text: &str, past: &[(String, String, Option<String>)]) -> Result<Rule, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("it is no JSON: {e}"))?;
    let mut r = Rule::read(&v).ok_or("\"mistake\", \"tool\" and \"message\" are needed")?;
    (r.state, r.seen) = ("trial".into(), Vec::new());
    if r.has.iter().map(|h| h.trim().len()).sum::<usize>() < 4 {
        return Err("\"has\" is too short to tell the mistake from good work".into());
    }
    if r.message.chars().count() < 20 {
        return Err("\"message\" has to say what to do instead".into());
    }
    let (bad, good) = (v["bad"].as_str().unwrap_or_default(), v["good"].as_str().unwrap_or_default());
    if !r.fits(&r.tool, bad) {
        return Err("it does not fit its own example \"bad\"".into());
    }
    if good.is_empty() || r.fits(&r.tool, good) {
        return Err("it has to leave its example \"good\" alone".into());
    }
    let fit = || past.iter().filter(|(tool, call, _)| r.fits(tool, call));
    if let Some((_, call, _)) = fit().find(|c| c.2.is_none()) {
        return Err(format!(
            "it would have refused this call, which went well: {}",
            call.chars().take(200).collect::<String>()
        ));
    }
    if !fit().any(|(tool, _, e)| e.as_ref().is_some_and(|e| mistake(tool, e).as_ref() == Some(&r.mistake))) {
        return Err("it fits none of the calls that really failed this way".into());
    }
    Ok(r)
}

/// The checks of one Claude process.
struct Judge {
    store: Store,
    project: PathBuf,
    files: Files,
    /// The user's last message.
    user: String,
    causes: u8,
    designs: u8,
    /// Mistakes that Claude was asked to make a rule for in this conversation.
    asked: HashSet<String>,
    /// Calls that a rule on trial would have refused.
    watched: HashMap<String, String>,
}

/// For `claude_link::judge_with`. `about`: where the app keeps its settings, and the project.
pub fn judge(about: &Value) -> claude_link::Judge {
    let path = |key: &str| about[key].as_str().map(PathBuf::from);
    let project = path("project").unwrap_or_default();
    let files = Files::at(&project);
    let mut judge = Judge {
        store: Store(path("home")),
        project,
        files,
        user: String::new(),
        causes: 0,
        designs: 0,
        asked: HashSet::new(),
        watched: HashMap::new(),
    };
    Box::new(move |input| judge.hook(input).unwrap_or_else(|| json!({})))
}

/// What is given to `initialize`.
pub fn about(store: &Store, project: &Path) -> Value {
    store.0.as_ref().map_or(Value::Null, |home| json!({"home": home, "project": project, "app": crate::fresh::app()}))
}

/// Whether a conversation is to hear `wording`: not yet, or it has changed since, by an update or a setting (owner, 2026-12-31).
/// Marks it as heard. `old`: also for one that was told before wordings were kept.
fn news_to(s: &mut Value, key: &str, wording: &str, old: bool) -> bool {
    // FNV-1a: the same in every version of the app.
    let print =
        wording.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let news = if s[key] == true { old } else { s[key] != print };
    s[key] = print.into();
    news
}

fn deny(why: &str) -> Option<Value> {
    Some(
        json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": why}}),
    )
}

fn tell(event: &str, text: &str) -> Option<Value> {
    Some(json!({"hookSpecificOutput": {"hookEventName": event, "additionalContext": text}}))
}

impl Judge {
    /// What to tell Claude. `None`: nothing, it goes on.
    fn hook(&mut self, input: &Value) -> Option<Value> {
        let defaults = self.store.defaults().unwrap_or_default();
        // Read each time: a switch counts at once, also for a conversation at work.
        let checks = self.store.project(&self.project).over(&defaults).checks;
        let session = input["session_id"].as_str().unwrap_or_default();
        match input["hook_event_name"].as_str()? {
            crate::todos::WORDS => Some(crate::todos::endings()),
            "UserPromptSubmit" => self.prompt(input["prompt"].as_str().unwrap_or_default(), session, &checks),
            claude_link::SAID => {
                let content = &input["content"];
                let blocks = content.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str());
                content.as_str().into_iter().chain(blocks).for_each(|text| self.heard(text));
                None
            }
            "PreCompact" => {
                let mut s = self.session(session);
                s["told"] = false.into();
                s["told_close"] = false.into();
                s["told_turns"] = false.into();
                s["told_global"] = false.into();
                s["told_todos"] = false.into();
                s["told_large"] = false.into();
                self.keep(session, &s);
                None
            }
            "PreToolUse" => self.before(input, session, &checks),
            "PostToolUse" => {
                let id = input["tool_use_id"].as_str()?;
                let name = self.watched.remove(id)?;
                self.change(&name, |r| r.state = "failed".into());
                self.log("FALSE ALARM", session, &name);
                None
            }
            "PostToolUseFailure" if checks.mistakes != Some(false) && input["is_interrupt"] != true => {
                self.watched.remove(input["tool_use_id"].as_str().unwrap_or_default());
                let tool = input["tool_name"].as_str()?;
                if !RULED.contains(&tool) {
                    return None;
                }
                let name = mistake(tool, input["error"].as_str()?)?;
                if !self.kept().happened(&name, session) || !self.asked.insert(name.clone()) {
                    return None;
                }
                self.log("REPEATED", session, &name);
                tell(
                    "PostToolUseFailure",
                    &format!(
                        "[Mistake rules] This mistake came up in at least {REPEATED} conversations of this project: \"{name}\". Go on with your \
                     work first. Then, before you end your turn, make a rule so that it does not come back: write a file {} into \
                     your temporary folder, not into the project: {{\"mistake\": \"{}\", \"tool\": \"{tool}\", \"has\": [\"parts that are in \
                     each such call\"], \"not\": [\"parts that make it a good call\"], \"message\": \"what to do instead\", \"bad\": \"a call \
                     that fails\", \"good\": \"the same done right\"}}. The app tests it on the calls of the last conversations. If no part of the \
                     call can tell it from good work, write only {{\"mistake\": \"...\", \"ignore\": \"why\"}}.",
                        named(RULE_FILE, session),
                        name.replace('"', "\\\"")
                    ),
                )
            }
            "Stop" => {
                let cause = (checks.cause != Some(false))
                    .then(|| input["last_assistant_message"].as_str())
                    .flatten()
                    .and_then(|text| self.caused(text, session));
                let mut why: Vec<String> = cause.into_iter().chain(self.moved_by_hand(session, &checks)).collect();
                let reply = input["last_assistant_message"].as_str().unwrap_or_default();
                why.extend(self.tidy_left(session, &checks, reply));
                why.extend(self.clean_due(session, &checks));
                (!why.is_empty()).then(|| json!({"decision": "block", "reason": why.join("\n\n")}))
            }
            _ => None,
        }
    }

    /// Whether this task changed or ran something, and how often it took an old TODO.
    fn worked(&self, tool: &str, command: &str, session: &str) {
        if !["Edit", "Write", "MultiEdit", "NotebookEdit", "Bash", "PowerShell"].contains(&tool) {
            return;
        }
        let mut s = self.session(session);
        let before = s.clone();
        s["worked"] = true.into();
        if command.contains("--todo") {
            let words: Vec<&str> = command.split_whitespace().collect();
            let looked = words.windows(2).filter(|w| ["checked", "block", "unblock"].contains(&w[0])).map(|w| w[1]);
            let mut all = s["tidy_checked"].as_array().cloned().unwrap_or_default();
            all.extend(looked.map(Value::from));
            s["tidy_checked"] = all.into();
            let words: Vec<&str> = command.split_whitespace().collect();
            if words.contains(&"next") {
                s["cleaned"] = (s["cleaned"].as_u64().unwrap_or(0) + 1).into();
            }
            // An old TODO settled: the owner answered about it, which is no task of its own (owner, 2026-12-31).
            let code = |w: &str| {
                w.split_once('-').is_some_and(|(a, n)| {
                    !a.is_empty() && a.chars().all(|c| c.is_ascii_uppercase()) && n.parse::<u32>().is_ok()
                })
            };
            if words.contains(&"old-done")
                || words.windows(2).any(|w| ["done", "checked", "unblock"].contains(&w[0]) && code(w[1]))
            {
                s["answered"] = true.into();
            }
        }
        if s != before {
            self.keep(session, &s);
        }
    }

    /// Telling Claude to clean old TODOs after its task was not enough (owner, 2026-12-31): it is sent back with the next one.
    fn clean_due(&mut self, session: &str, checks: &Checks) -> Option<String> {
        let mut s = self.session(session);
        let many = checks.todos_clean.unwrap_or(tidy::CLEAN);
        let done = s["cleaned"].as_u64().unwrap_or(0);
        // AC-AutoPilot keeps working: the question about an old TODO would stop it.
        let choices = self.store.project(&self.project).over(&self.store.defaults().unwrap_or_default());
        if checks.todos == Some(false)
            || choices.auto == Some(crate::autorun::Mode::Pilot)
            || s["worked"] != true
            || s["due_sent_back"] == true
            || done >= many
            || (done == 0 && s["answered"] == true)
        {
            return None;
        }
        let home = self.store.0.clone()?;
        let next = tidy::command(home, &self.project, &["next".to_owned()], "");
        if next == "Nothing to clean." || next.starts_with("Not done:") {
            return None;
        }
        s["due_sent_back"] = true.into();
        self.keep(session, &s);
        self.log("TODO DUE", session, "not cleaned after a task");
        Some(format!(
            "[TODOs] Before you end: {} old TODO(s) are due after each finished task, and {done} were taken. Do this one now, and \
             ask where and how it says to ask; do not repeat your answer. Still at work on the task, or waiting for something: finish that \
             first.\n\n{next}\n\n{}",
            many,
            tidy::rule(&self.store, &self.project, many)
        ))
    }

    fn hand_written(&mut self) -> Vec<(String, String)> {
        // Anew: a file may have been made just now.
        self.files.read = None;
        let files = self.files.list().to_vec();
        tidy::written_by_hand(&self.project, &files)
    }

    /// The old lists that a "Tidy" or "Do" message names, each as [file, how many of its entries are named, how many it has now].
    fn old_named(&mut self, message: &str) -> Value {
        let starts = |all: [&str; 2]| all.iter().any(|a| message.starts_with(a));
        let single = starts(["Bring this TODO up to date:", "Resolve the TODO:"]);
        if !single && !starts(["Bring this group of TODOs up to date:", "Resolve the TODO group:"]) {
            return Value::Null;
        }
        let mut named: Vec<(String, usize)> = Vec::new();
        if single {
            let at = message.lines().nth(1).and_then(|l| l.split_once(", about line"));
            named.extend(at.map(|(file, _)| (plain_name(file), 1)));
        } else {
            let mut file = None;
            for line in message.lines().skip(1).take_while(|l| !l.is_empty()) {
                if let Some(name) = line.strip_suffix(", about line:") {
                    file = Some(named.len());
                    named.push((plain_name(name), 0));
                } else if let Some(file) = file.filter(|_| line.starts_with("- ")) {
                    named[file].1 += 1;
                }
            }
        }
        let now = self.hand_written();
        let due: Vec<Value> = named
            .into_iter()
            .filter_map(|(file, items)| {
                let entries = now.iter().filter(|e| plain_name(&e.0) == file).count();
                (entries > 0).then(|| json!([file, items.min(entries), entries]))
            })
            .collect();
        if due.is_empty() { Value::Null } else { due.into() }
    }

    /// The items that a "Tidy" or "Qidy" message names: ["code", code] for one that `--todo` keeps, else
    /// ["line", file, what stands there, how often it stands in the file].
    fn tidy_named(&self, message: &str) -> Value {
        let head = message.lines().skip(1).take_while(|l| !l.is_empty());
        let mut named: Vec<(String, usize, String)> = Vec::new();
        if message.starts_with("Bring this TODO up to date:") {
            let title = message.lines().next().and_then(|l| l.split_once(": ")).map(|l| l.1);
            let at = message.lines().nth(1).and_then(|l| l.split_once(", about line "));
            if let (Some(title), Some((file, rest))) = (title, at) {
                let line = rest.split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0);
                named.push((file.into(), line, title.into()));
            }
        } else {
            let mut file = String::new();
            for line in head {
                if let Some(name) = line.strip_suffix(", about line:") {
                    file = name.into();
                } else if let Some((n, title)) = line.strip_prefix("- ").and_then(|l| l.split_once(": ")) {
                    named.extend(n.parse().ok().map(|n| (file.clone(), n, title.into())));
                }
            }
        }
        let items = named.into_iter().filter_map(|(file, line, title)| {
            let name = plain_name(&file);
            if name.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(tidy::FILE)) {
                return Some(json!(["code", title.split_whitespace().next()?]));
            }
            // Of a newer copy of the repository: not ours to change.
            let text = fs::read_to_string(self.project.join(&file)).ok()?;
            let there = text.lines().nth(line.checked_sub(1)?)?.trim();
            let often = text.lines().filter(|l| l.trim() == there).count();
            (!there.is_empty()).then(|| json!(["line", file, there, often]))
        });
        items.collect::<Vec<_>>().into()
    }

    /// Asking Claude to tidy was not enough: old entries were rewritten where they stood (owner, 2026-12-31), and items stayed as they
    /// were (owner, 2027-01-01: "a way to force Claude"). It is sent back, at most [`TIDY_BACK`] times. `reply`: how its turn ends.
    fn tidy_left(&mut self, session: &str, checks: &Checks, reply: &str) -> Option<String> {
        let mut s = self.session(session);
        let due = s["tidy_due"].as_array().cloned().unwrap_or_default();
        let items = s["tidy_items"].as_array().cloned().unwrap_or_default();
        // Not done yet: a "Do" goes over several turns.
        let waits = reply.lines().rev().find(|l| !l.trim().is_empty()).is_some_and(|l| l.contains("AUTO-RUN WAITING"));
        if checks.todos == Some(false) || waits || due.is_empty() && items.is_empty() {
            return None;
        }
        let now = if due.is_empty() { Vec::new() } else { self.hand_written() };
        let mut left: Vec<String> = due
            .iter()
            .filter_map(|d| {
                let (file, named, before) = (d[0].as_str()?, d[1].as_u64()?, d[2].as_u64()?);
                let entries = now.iter().filter(|e| plain_name(&e.0) == file).count() as u64;
                let stand = named.saturating_sub(before.saturating_sub(entries));
                (stand > 0).then(|| format!("- {file}: {stand} of the {named} named entries still stand there"))
            })
            .collect();
        let looked = s["tidy_checked"].as_array().cloned().unwrap_or_default();
        left.extend(items.iter().filter_map(|i| {
            if i[0] == "code" {
                let code = i[1].as_str()?;
                let checked = tidy::stands(&self.project, code)?;
                let now = checked && looked.iter().any(|l| l == code);
                return (!now).then(|| format!("- {code}: neither removed (`done`) nor `checked`"));
            }
            let (file, there) = (i[1].as_str()?, i[2].as_str()?);
            // Counted above.
            if due.iter().any(|d| d[0] == plain_name(file).as_str()) {
                return None;
            }
            let text = fs::read_to_string(self.project.join(file)).unwrap_or_default();
            let often = text.lines().filter(|l| l.trim() == there).count() as u64;
            let start: String = there.chars().take(100).collect();
            (often >= i[3].as_u64()?).then(|| format!("- {file}: still there: {start}"))
        }));
        let back = s["tidy_back"].as_u64().unwrap_or(0);
        if left.is_empty() || back >= TIDY_BACK {
            if !left.is_empty() {
                self.log("TODO LEFT", session, &left.join(" "));
            }
            (s["tidy_due"], s["tidy_items"]) = (Value::Null, Value::Null);
            self.keep(session, &s);
            return None;
        }
        s["tidy_back"] = (back + 1).into();
        self.keep(session, &s);
        self.log("TODO NOT TIDIED", session, &left.join(" "));
        Some(format!(
            "[TODOs] Not tidied yet:\n{}\nDo it now: remove each one, or keep it as the TODO it is (`checked CODE`), or for one in a \
             notes file `add` it (first `areas`, ask the user the category) and take its lines out. Only what the user told you to \
             leave, or another Claude works on, may stay: then say which in one line.",
            left.join("\n")
        ))
    }

    /// TODOs that this reply put into notes files: once for each message Claude is sent back to keep them the right way.
    fn moved_by_hand(&mut self, session: &str, checks: &Checks) -> Option<String> {
        let mut s = self.session(session);
        if checks.todos == Some(false) || s["todos_sent_back"] == true {
            return None;
        }
        let mut before: Vec<String> =
            s["todos_seen"].as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
        let now = self.hand_written();
        let count = before.len();
        let new: Vec<_> = now
            .iter()
            .filter(|f| before.iter().position(|b| *b == f.1).map(|i| before.swap_remove(i)).is_none())
            .collect();
        // Reworded ones are not more than there were.
        let more = now.len().saturating_sub(count).min(new.len());
        s["todos_owed"] = (more > 0).into();
        s["todos_sent_back"] = (more > 0).into();
        self.keep(session, &s);
        if more == 0 {
            return None;
        }
        let shown: Vec<String> = new
            .iter()
            .take(20)
            .map(|(file, text)| format!("- {file}: {}", text.chars().take(120).collect::<String>()))
            .collect();
        self.log("TODO BY HAND", session, &shown.join(" "));
        Some(format!(
            "[TODOs] {more} new TODO(s) stand written in notes files. This project keeps them only with the TODO command:\n{}\n\
             Add each with `add`, with all its fields (first `areas`, and let the user choose the category with AskUserQuestion), \
             then take it out of the file. No answer yet: leave them and say so. Did not write them yourself (a pull, another \
             Claude): change nothing and say so.\n{}",
            shown.join("\n"),
            tidy::rule(&self.store, &self.project, 0)
        ))
    }

    fn kept(&self) -> Kept {
        Kept::of(&self.store, &self.project)
    }

    fn change(&self, mistake: &str, to: impl Fn(&mut Rule)) {
        let mut kept = self.kept();
        let mut rules = kept.rules();
        rules.iter_mut().filter(|r| r.mistake == mistake).for_each(to);
        kept.set_rules(&rules);
    }

    fn session_file(&self, id: &str) -> Option<PathBuf> {
        let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        let home = self.store.0.as_ref().filter(|_| plain)?;
        Some(home.join("checks").join("sessions").join(format!("{id}.json")))
    }

    /// What outlives the process: a conversation that is left ends and is loaded again.
    fn session(&self, id: &str) -> Value {
        let v = self.session_file(id).and_then(|f| serde_json::from_slice::<Value>(&fs::read(f).ok()?).ok());
        v.filter(Value::is_object).unwrap_or_else(|| json!({}))
    }

    fn keep(&self, id: &str, v: &Value) {
        let _ = Store::write(self.session_file(id), v);
    }

    fn log(&self, what: &str, session: &str, about: &str) {
        let Some(home) = &self.store.0 else { return };
        let file = home.join("checks").join("log.txt");
        if fs::metadata(&file).is_ok_and(|m| m.len() > 1_000_000) {
            let _ = fs::rename(&file, file.with_extension("old.txt"));
        }
        let _ = fs::create_dir_all(home.join("checks"));
        let about: String = about.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(220).collect();
        let id: String = session.chars().take(8).collect();
        if let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).open(file) {
            let _ = writeln!(f, "{} | {what} | {id} | {about}", seconds());
        }
    }

    /// What the app or Claude Code says is no word of the user.
    fn heard(&mut self, text: &str) {
        if !text.starts_with(autorun::TAG) && !text.trim_start().starts_with('<') {
            text.clone_into(&mut self.user);
            (self.causes, self.designs) = (0, 0);
        }
    }

    fn prompt(&mut self, text: &str, session: &str, checks: &Checks) -> Option<Value> {
        // From the phone it comes only this way.
        self.heard(text);
        let mut s = self.session(session);
        let before = s.clone();
        if self.user.to_lowercase().contains("skip design check") {
            s["skip"] = true.into();
        }
        if checks.mistakes != Some(false) {
            self.on_trial(session);
        }
        // What stands written now is older than this message. Kept while some are still to be moved.
        if checks.todos != Some(false) && s["todos_owed"] != true && self.files.has_code() {
            s["todos_seen"] = self.hand_written().into_iter().map(|f| f.1).collect::<Vec<_>>().into();
        }
        s["todos_sent_back"] = false.into();
        if checks.todos != Some(false) && self.files.has_code() {
            let due = self.old_named(text);
            // A word of the app does not end the task, nor answers to what Claude asked about it.
            let app = [autorun::TAG, "[Claude HUD]", autorun::ANSWERS].iter().any(|a| text.starts_with(a))
                || text.trim_start().starts_with('<');
            if !due.is_null() || !app {
                // The count starts with a message that names entries, not with any word of the owner.
                if !due.is_null() {
                    s["tidy_back"] = 0.into();
                }
                s["tidy_due"] = due;
            }
        }
        // Kept also through a word of the owner: it ends when the items are dealt with, or with the next "Tidy".
        if checks.todos != Some(false) && crate::todos::tidies(text) {
            (s["tidy_items"], s["tidy_checked"], s["tidy_back"]) = (self.tidy_named(text), Value::Null, 0.into());
        }
        // A message of the owner, not one of the app, starts a task: an old TODO is due again after it.
        if !text.starts_with(autorun::TAG) && !text.trim_start().starts_with('<') && !text.starts_with("[Claude HUD]") {
            (s["worked"], s["cleaned"], s["due_sent_back"]) = (false.into(), 0.into(), false.into());
            s["answered"] = false.into();
        }
        let mut news = Vec::new();
        let wording = format!("{CAUSE_RULE}{}", design_rule(&[], ""));
        if news_to(&mut s, "told", &wording, false) && self.files.has_code() {
            if checks.cause != Some(false) {
                news.push(CAUSE_RULE.to_owned());
            }
            let docs = self.files.docs(&checks.docs);
            if checks.design != Some(false) && !docs.is_empty() && s["skip"] != true {
                news.push(design_rule(&docs, session));
            }
        }
        // Apart from the others: conversations from before it was there hear of it too.
        if checks.close != Some(false) && self.files.has_code() && news_to(&mut s, "told_close", CLOSE_RULE, false) {
            news.push(CLOSE_RULE.to_owned());
        }
        if checks.turns == Some(true) && self.files.has_code() {
            let most = self.store.live().at_once();
            let several = format!("at most {most} projects at a time run");
            let rule = if most > 1 {
                TURNS_RULE.replace("only one project at a time runs", &several)
            } else {
                TURNS_RULE.into()
            };
            let asks = self.store.live().asks(&crate::window::plain(&self.project));
            let choose = if asks { format!("\n{}", turns::CHOOSE) } else { String::new() };
            let told = format!("{rule}{}{choose}", turns::command(&self.store, &self.project, "Bash", "test"));
            if news_to(&mut s, "told_turns", &told, false) {
                news.push(told);
            }
        }
        if checks.todos != Some(false) && self.files.has_code() {
            // Nothing old or expired: Claude is not told to clean (owner, 2027-01-02).
            let due = tidy::due(&self.project, checks.todos_stale.unwrap_or(tidy::STALE));
            let many = if due { checks.todos_clean.unwrap_or(tidy::CLEAN) } else { 0 };
            let rule = tidy::rule(&self.store, &self.project, many);
            let again = !s["told_todos"].is_null() && s["told_todos"] != false;
            if news_to(&mut s, "told_todos", &rule, true) {
                news.push(if again {
                    format!("This replaces what you were told about TODOs before. {rule}")
                } else {
                    rule
                });
            }
        }
        if s["told_large"] != true
            && let Some(rule) = large_rule(&self.project, checks)
        {
            s["told_large"] = true.into();
            news.push(rule);
        }
        // Only when the owner speaks of it: else it costs nothing.
        let lower = text.to_lowercase();
        if ["global chat", "public chat"].iter().any(|w| lower.contains(w)) && s["told_global"] != true {
            s["told_global"] = true.into();
            news.push(format!("About Global Chat of Claude HUD, for when the user asks: {}", crate::global::ABOUT.join(" ")));
        }
        if s != before {
            self.keep(session, &s);
        }
        if news.is_empty() { None } else { tell("UserPromptSubmit", &news.join("\n\n")) }
    }

    /// A rule that raised no false alarm in enough conversations counts from now on.
    fn on_trial(&self, session: &str) {
        let mut kept = self.kept();
        let mut rules = kept.rules();
        let mut changed = false;
        for r in rules.iter_mut().filter(|r| r.state == "trial" && !r.seen.iter().any(|s| s == session)) {
            if r.seen.len() >= TRIAL {
                r.state = "on".into();
                self.log("RULE ON", session, &r.mistake);
            } else {
                r.seen.push(session.to_owned());
            }
            changed = true;
        }
        if changed {
            kept.set_rules(&rules);
        }
    }

    fn before(&mut self, input: &Value, session: &str, checks: &Checks) -> Option<Value> {
        let (tool, given) = (input["tool_name"].as_str()?, &input["tool_input"]);
        self.worked(tool, given["command"].as_str().unwrap_or_default(), session);
        if tool == "AskUserQuestion" {
            if checks.cause == Some(false) {
                return None;
            }
            let mut text = String::new();
            for q in given["questions"].as_array().into_iter().flatten() {
                text += &format!("{}\n", q["question"].as_str().unwrap_or_default());
                for o in q["options"].as_array().into_iter().flatten() {
                    text += &format!("{}\n", o["description"].as_str().unwrap_or_default());
                }
            }
            return self.caused(&text, session).and_then(|why| deny(&why));
        }
        let path = given["file_path"].as_str().or(given["notebook_path"].as_str()).map(slashed);
        let name = path.as_deref().and_then(|p| p.rsplit('/').next()).unwrap_or_default().to_lowercase();
        let root = format!("{}/", slashed(&self.project.to_string_lossy()).trim_end_matches('/').to_lowercase());
        let inside = path.as_deref().and_then(|p| {
            let low = p.to_lowercase();
            if Path::new(p).is_absolute() { low.strip_prefix(&root).map(str::to_owned) } else { Some(low) }
        });
        let here = inside.is_some();
        if tool == "Write" && !here && is_named(&name, RULE_FILE) && checks.mistakes != Some(false) {
            return self.handed_in(input, session);
        }
        if checks.mistakes != Some(false) {
            let call = call_of(given);
            for r in self.kept().rules().iter().filter(|r| r.fits(tool, &call)) {
                if r.state == "on" {
                    self.log("REFUSED", session, &r.mistake);
                    return deny(&format!(
                        "[Mistake rules] {} (This has failed in several conversations: {})",
                        r.message, r.mistake
                    ));
                }
                if r.state == "trial"
                    && let Some(id) = input["tool_use_id"].as_str()
                {
                    self.watched.insert(id.to_owned(), r.mistake.clone());
                }
            }
        }
        if checks.turns == Some(true) && ["Bash", "PowerShell", turns::OPENS].contains(&tool) {
            return self.takes_turn(input, tool, session, checks);
        }
        if let Some(inside) = inside.as_ref().filter(|_| ["Edit", "Write", "MultiEdit"].contains(&tool)) {
            self.files.changes(inside);
        }
        if checks.design == Some(false) || !["Edit", "Write", "MultiEdit", "NotebookEdit"].contains(&tool) {
            return None;
        }
        let mut s = self.session(session);
        if s["skip"] == true {
            return None;
        }
        if !here && is_named(&name, DESIGN_FILE) {
            let docs = self.files.docs(&checks.docs);
            if tool != "Write" || docs.is_empty() {
                return None;
            }
            return match design(&mut self.files, given["content"].as_str().unwrap_or_default(), &docs) {
                Ok(new) => {
                    self.log("DESIGN", session, &new.join(", "));
                    let mut covers = covers_of(&s);
                    covers.extend(new);
                    s["covers"] = covers.into();
                    self.keep(session, &s);
                    self.designs = 0;
                    None
                }
                Err(wrong) if self.designs < MOST_DESIGNS => {
                    self.designs += 1;
                    self.log("DESIGN WRONG", session, &wrong.join("; "));
                    deny(&format!(
                        "[Design check] Not yet: {}. Correct that and write the file again.",
                        wrong.join("; ")
                    ))
                }
                Err(_) => None,
            };
        }
        // Only code of this project.
        let inside = inside?;
        if !CODE_FILE.is_match(&inside) || covered(&covers_of(&s), &inside) {
            return None;
        }
        let docs = self.files.docs(&checks.docs);
        if docs.is_empty() {
            return None;
        }
        if self.designs >= MOST_DESIGNS {
            self.log("DESIGN let through", session, &inside);
            return None;
        }
        self.designs += 1;
        self.log("DESIGN missing", session, &inside);
        let form = if self.designs == 1 { format!(" It looks like this:\n{DESIGN_FORM}") } else { String::new() };
        deny(&format!(
            "[Design check] No design check covers {inside} yet. Read what the design documents say about it, write {} into your \
             temporary folder (Write, not in the project), then change the code.{form}",
            named(DESIGN_FILE, session)
        ))
    }

    /// A command that starts a test or a build, while another project is at one, has to wait.
    fn takes_turn(&self, input: &Value, tool: &str, session: &str, checks: &Checks) -> Option<Value> {
        let (command, folder) = turns::given(input, &self.project)?;
        let all = self.store.defaults().unwrap_or_default().checks.turns_also;
        let note = turns::stopped(&self.store, &self.project, tool, session);
        if note.is_some() {
            self.log("TURN stopped", session, "the owner let another project go first");
        }
        let start =
            turns::before(&self.store, &self.project, &command, &folder, (&checks.turns_also, &all), Some(session));
        match start.as_ref().map(|s| (&s.what, &s.wait, &s.long)) {
            Some((what, ..)) if start.as_ref().is_some_and(|s| s.away.is_some()) => {
                self.log("TURN put off", session, &format!("{what}: nobody is there to play"));
            }
            Some((what, Some(why), _)) => self.log("TURN waits", session, &format!("{what}: {why}")),
            Some((what, None, Some(_))) => self.log("TURN too long", session, what),
            Some((what, None, None)) => self.log("TURN", session, what),
            None => {}
        }
        let answer = start.and_then(|s| turns::answer(&self.store, &self.project, tool, &s));
        let (held, text) = turns::joined(note, answer)?;
        if held { deny(&text) } else { tell("PreToolUse", &text) }
    }

    /// Claude's file with a rule.
    fn handed_in(&mut self, input: &Value, session: &str) -> Option<Value> {
        let text = input["tool_input"]["content"].as_str().unwrap_or_default();
        let v: Value = serde_json::from_str(text).unwrap_or_default();
        if let (Some(name), Some(why)) = (v["mistake"].as_str(), v["ignore"].as_str()) {
            let mut kept = self.kept();
            kept.v["ignored"][name] = why.into();
            kept.save();
            self.log("IGNORED", session, name);
            return None;
        }
        let past = history(Path::new(input["transcript_path"].as_str().unwrap_or_default()));
        match rule(text, &past) {
            Ok(new) => {
                self.log("RULE on trial", session, &new.mistake);
                let mut kept = self.kept();
                let mut rules = kept.rules();
                rules.retain(|r| r.mistake != new.mistake);
                rules.push(new);
                kept.set_rules(&rules);
                None
            }
            Err(wrong) => {
                self.log("RULE wrong", session, &wrong);
                deny(&format!(
                    "[Mistake rules] The rule was not taken: {wrong}. Correct it, or write {{\"mistake\": \"...\", \"ignore\": \"why\"}}."
                ))
            }
        }
    }

    /// What Claude is told if it names a cause without its line of code.
    fn caused(&mut self, text: &str, session: &str) -> Option<String> {
        let cause = cause(text, &self.user)?;
        if !self.files.has_code() {
            return None;
        }
        let Some(wrong) = self.files.proof(text) else {
            self.log("CAUSE proven", session, &cause);
            return None;
        };
        if self.causes >= MOST_CAUSES {
            self.log("CAUSE let through", session, &cause);
            return None;
        }
        self.causes += 1;
        self.log("CAUSE", session, &format!("{wrong}: {cause}"));
        Some(format!(
            "[Cause check] You name a cause (\"{}\"), but {wrong}. Open the code that decides it now and check whether the cause is true. Then \
             answer again, short: the cause, corrected if needed, and Code: `file.rs:123` `the code on that line`. Not in code: \"No code: \
             <what proves it>\". Not found: say you don't know the cause yet. If the first answer was wrong, say so. A closing AUTO-RUN \
             line goes at the end again.",
            cause.chars().take(160).collect::<String>()
        ))
    }
}

fn covers_of(session: &Value) -> Vec<String> {
    session["covers"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_owned)).collect()
}

/// The note files that go into every conversation of a project, with their size. Rules for certain paths load only with those.
pub fn notes(project: &Path) -> Vec<(PathBuf, u64)> {
    let mut all =
        vec![project.join("CLAUDE.md"), project.join("CLAUDE.local.md"), project.join(".claude").join("CLAUDE.md")];
    all.extend(std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".claude").join("CLAUDE.md")));
    let mut folders = vec![project.join(".claude").join("rules")];
    while let Some(dir) = folders.pop() {
        for f in fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()) {
            if f.is_dir() {
                folders.push(f);
            } else if f.extension().is_some_and(|e| e == "md") {
                let head = text_of(&f).unwrap_or_default();
                let only = head
                    .strip_prefix("---")
                    .and_then(|h| h.split_once("\n---"))
                    .is_some_and(|h| h.0.lines().any(|l| l.starts_with("paths:")));
                if !only {
                    all.push(f);
                }
            }
        }
    }
    let size = |f: PathBuf| fs::metadata(&f).ok().filter(fs::Metadata::is_file).map(|m| (f, m.len()));
    all.into_iter().filter_map(size).collect()
}

/// Those that are too large.
fn too_large(project: &Path, checks: &Checks) -> Vec<(PathBuf, u64)> {
    let most = checks.largest.unwrap_or(LARGEST) * 1024;
    let mut all = notes(project);
    all.retain(|n| n.1 > most);
    all
}

/// What Claude is told while such a file is there: the owner's note alone changed nothing (owner, 2026-12-30).
fn large_rule(project: &Path, checks: &Checks) -> Option<String> {
    if checks.sizes == Some(false) {
        return None;
    }
    let large = too_large(project, checks);
    if large.is_empty() {
        return None;
    }
    let files: Vec<String> =
        large.iter().map(|(f, size)| format!("- {} ({} KB)", f.display(), size.div_ceil(1024))).collect();
    Some(format!(
        "[Notes too large] These files go into every conversation and are over the limit of {} KB:\n{}\nOnce you have \
         finished what the user asked for, shorten them until they are under it, without asking first: move the parts that are \
         not needed in every conversation, word for word, into files that are read only when needed (a document, with one line \
         in the large file that says when to read it, or a rule with `paths:`). Delete nothing and summarise nothing. What \
         stands in a file that is not committed moves only to a file that is not committed either. Keep to what these files \
         say about changing them, and leave one alone that another Claude is changing. Then tell the user in a few lines what \
         moved where, or why a file is still too large.",
        checks.largest.unwrap_or(LARGEST),
        files.join("\n")
    ))
}

/// What to tell the owner at the start of a conversation: only what is new, has grown by a tenth, or was told a week ago.
pub fn sizes(store: &Store, project: &Path, checks: &Checks) -> Option<String> {
    if checks.sizes == Some(false) {
        return None;
    }
    let large = too_large(project, checks);
    if large.is_empty() {
        return None;
    }
    let mut kept = Kept::of(store, project);
    let mut told: Map<String, Value> = kept.v["sizes"].as_object().cloned().unwrap_or_default();
    let new: Vec<_> = large
        .into_iter()
        .filter(|(f, size)| {
            let was = &told.get(&*f.to_string_lossy()).cloned().unwrap_or_default();
            let (bytes, at) = (was["bytes"].as_u64().unwrap_or(0), was["at"].as_u64().unwrap_or(0));
            *size > bytes + bytes / 10 || seconds() > at + 7 * 86_400
        })
        .collect();
    if new.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    for (f, size) in new {
        told.insert(f.to_string_lossy().into_owned(), json!({"bytes": size, "at": seconds()}));
        lines.push(line(project, &f, size));
    }
    kept.v["sizes"] = told.into();
    kept.save();
    Some(format!("{}. Claude is told to shorten it.", lines.join(". ")))
}

/// "CLAUDE.md is large: 11 KB, about 2800 tokens in every conversation"
pub fn line(project: &Path, file: &Path, size: u64) -> String {
    let shown = file.strip_prefix(project).unwrap_or(file).display();
    format!("{shown} is large: {} KB, about {} tokens in every conversation", size.div_ceil(1024), size / 400 * 100)
}

/// What the settings page shows of a project. Read once, when the page is opened.
pub struct Looked {
    project: PathBuf,
    kept: Kept,
    notes: Vec<(PathBuf, u64)>,
    /// The design documents while they are typed.
    docs: Option<String>,
}

impl Looked {
    pub fn at(store: &Store, project: &Path) -> Looked {
        Looked { project: project.to_owned(), kept: Kept::of(store, project), notes: notes(project), docs: None }
    }
}

/// The line of the folded part. `now`: with the defaults.
pub fn title(looked: Option<&Looked>, now: &Checks) -> String {
    let on = [now.design, now.cause, now.mistakes, now.sizes, now.close].iter().filter(|c| **c != Some(false)).count();
    let mut text = match on {
        5 => "CHECKS  ·  all on".to_owned(),
        0 => "CHECKS  ·  off".to_owned(),
        n => format!("CHECKS  ·  {n} of 5 on"),
    };
    if now.turns == Some(true) {
        text += "  ·  takes turns";
    }
    let Some(l) = looked else { return text };
    let most = now.largest.unwrap_or(LARGEST) * 1024;
    let large = l.notes.iter().filter(|n| now.sizes != Some(false) && n.1 > most).count();
    for (n, what) in [(large, "too large"), (l.kept.rules().len(), "from mistakes")] {
        if n > 0 {
            text += &format!("  ·  {n} {what}");
        }
    }
    text
}

/// The part of the settings page. `looked`: only for a project.
pub fn show(ui: &mut Ui, looked: Option<&mut Looked>, checks: &mut Checks, defaults: Option<&Checks>) {
    let none = |value: &str| if defaults.is_some() { format!("App default: {value}") } else { value.to_owned() };
    let both = [true, false].map(|on| (on.to_string(), settings::on_off(on).to_owned(), String::new()));
    let mut looked = looked;
    egui::Grid::new("checks").num_columns(2).min_col_width(115.0).spacing([24.0, 8.0]).show(ui, |ui| {
        let mut switch = |name: &str, about: &str, chosen: &mut Option<bool>, default: Option<bool>, first: bool| {
            let mut on = chosen.map(|on| on.to_string());
            settings::pick(ui, name, about, &mut on, &both, &none(settings::on_off(default.unwrap_or(first))));
            *chosen = on.and_then(|on| on.parse().ok());
        };
        let of = |f: fn(&Checks) -> Option<bool>| defaults.and_then(f);
        let about = "Before Claude first changes code in an area, it has to show what your design documents say about it. \
                     Does nothing in a project without design documents";
        switch("Design check", about, &mut checks.design, of(|d| d.design), true);
        let about = "When Claude tells you why something happens, it has to show the line of code that proves it";
        switch("Cause check", about, &mut checks.cause, of(|d| d.cause), true);
        let about = "A mistake that Claude makes in several conversations becomes a rule that stops it. \
                     A new rule only watches at first";
        switch("Mistake rules", about, &mut checks.mistakes, of(|d| d.mistakes), true);
        let about = "Claude closes a game, editor or server that it opened for a test once it no longer needs it. \
                     One that waits for your own test stays open";
        switch("Close test programs", about, &mut checks.close, of(|d| d.close), true);
        let about = "Only one project at a time runs a test, a game opened for you to try, or a big build. The others do other work, \
                     and Claude is woken when it is their turn. Knows Unreal Engine by itself. Good if several projects at once \
                     are too much for this PC";
        switch("One test at a time", about, &mut checks.turns, of(|d| d.turns), false);
        let about = "Tells you when a file that Claude reads in every conversation, such as CLAUDE.md, gets too large, and \
                     Claude is told to shorten it";
        switch("Large note files", about, &mut checks.sizes, of(|d| d.sizes), true);
        let sizes = [5_u64, 10, 15, 20, 30, 50].map(|n| (n.to_string(), format!("{n} KB"), String::new()));
        let mut most = checks.largest.map(|n| n.to_string());
        let default = defaults.and_then(|d| d.largest).unwrap_or(LARGEST);
        settings::pick(ui, "Too large from", "", &mut most, &sizes, &none(&format!("{default} KB")));
        checks.largest = most.and_then(|n| n.parse().ok());
        if checks.turns.or(defaults.and_then(|d| d.turns)) == Some(true) {
            let label = ui.label("Tests and builds");
            let field = TextEdit::singleline(&mut checks.turns_also).hint_text("Known by themselves").desired_width(260.0);
            let about = "What counts besides Unreal Engine, with commas between: scripts, programs or the beginning of a command, such \
                         as cargo build, run-tests.ps1, MyGame*. With a minus before it: never counts. Programs named in a project's \
                         own settings belong to that project";
            ui.add(field).labelled_by(label.id).on_hover_text(about);
            ui.end_row();
        }
        if let Some(l) = &mut looked {
            let label = ui.label("Design documents");
            let text = l.docs.get_or_insert_with(|| checks.docs.clone());
            let field = TextEdit::singleline(text).hint_text("Found by their names").desired_width(260.0);
            let r = ui.add(field).labelled_by(label.id);
            let about = "Folders or files in the project, with commas between. Empty: all .md and .txt files with \"design\" in \
                         their name or folder";
            if r.on_hover_text(about).lost_focus() {
                checks.docs = text.trim().to_owned();
            }
            ui.end_row();
        }
        // The TODO settings stay together.
        ui.label(RichText::new("TODOs").color(theme::accent()));
        ui.end_row();
        let about = "Claude keeps the TODOs with one command: each with its dates, why it is not done and where to look. It asks \
                     you before it adds one, and cleans up old ones a few at a time";
        let mut on = checks.todos.map(|on| on.to_string());
        let default = defaults.and_then(|d| d.todos).unwrap_or(true);
        settings::pick(ui, "Tidy TODOs", about, &mut on, &both, &none(settings::on_off(default)));
        checks.todos = on.and_then(|on| on.parse().ok());
        if checks.todos.or(defaults.and_then(|d| d.todos)) != Some(false) {
            let mut number = |name: &str, chosen: &mut Option<u64>, default: u64, all: &[u64], unit: &str| {
                let all: Vec<_> = all.iter().map(|n| (n.to_string(), format!("{n} {unit}").trim_end().to_owned(), String::new())).collect();
                let mut now = chosen.map(|n| n.to_string());
                settings::pick(ui, name, "", &mut now, &all, &none(format!("{default} {unit}").trim_end()));
                *chosen = now.and_then(|n| n.parse().ok());
            };
            let default = defaults.and_then(|d| d.todos_stale).unwrap_or(tidy::STALE);
            number("TODO is stale after", &mut checks.todos_stale, default, &[3, 7, 14, 30, 60, 90], "days");
            let default = defaults.and_then(|d| d.todos_clean).unwrap_or(tidy::CLEAN);
            number("Old TODOs per task", &mut checks.todos_clean, default, &[0, 1, 2, 3, 5], "");
        }
    });
    let Some(l) = looked else { return };
    if checks.sizes.or(defaults.and_then(|d| d.sizes)) != Some(false) {
        let most = checks.largest.or(defaults.and_then(|d| d.largest)).unwrap_or(LARGEST);
        for (file, size) in l.notes.iter().filter(|n| n.1 > most * 1024) {
            ui.label(RichText::new(line(&l.project, file, *size)).color(theme::warn()));
        }
    }
    let mut gone = None;
    for r in l.kept.rules() {
        ui.horizontal_wrapped(|ui| {
            let state = match r.state.as_str() {
                "on" => "on",
                "failed" => "off, it was wrong once",
                _ => "still watching",
            };
            if ui.small_button("Remove").on_hover_text("Claude does not make this rule again").clicked() {
                gone = Some(r.mistake.clone());
            }
            ui.label(format!("Mistake rule, {state}: {}", r.message)).on_hover_text(&r.mistake);
        });
    }
    if let Some(mistake) = gone {
        l.kept.remove(&mistake);
    }
}

/// A file of the project, however its path is written.
fn plain_name(file: &str) -> String {
    let file = file.split(" (a newer copy").next().unwrap_or(file);
    file.trim().replace('\\', "/").to_lowercase()
}

#[cfg(test)]
mod tests;
