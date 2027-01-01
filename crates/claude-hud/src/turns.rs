//! One test or big build at a time on this PC: projects take turns. A check, off at first: `docs/CHECKS.md`.
//! Before Claude runs a command, this looks whether it starts a test or a build. If another project is at one, the command is refused,
//! the project gets a place in the queue, and Claude lets the app wait in the background (`--wait-turn`), which ends when it is its turn.
//! Whatever goes wrong here lets Claude go on.

use crate::{
    app::name_of,
    live::{Live, Order},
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
/// Of 90 pauses between two tests 27% were shorter than this, 37% shorter than 45 seconds: longer holds up the others for little.
const QUIET: u64 = 15;
/// So far back the times count that an order can go by.
const SPAN: u64 = 3 * 60 * 60;
/// So often a waiting one looks.
const LOOKS: Duration = Duration::from_secs(5);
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
/// The same if the owner wants other work done until then ("Work while waiting"). Auto-Run knows it by this.
pub const MEANWHILE: &str = "Waiting for the turn, other work meanwhile";
/// The limit for a test is told again after so long: a conversation forgets.
const TOLD: u64 = 2 * 3600;
/// So long before a Play-Test is to be closed because nobody is there, the owner is asked on the screen.
const STILL: u64 = 60;
/// So long after it was told to close a Play-Test, a conversation may still be at it.
const CLOSES: u64 = 180;
type Within = (Option<String>, Option<String>, Option<String>);
/// The tool that opens a program on the hidden desktop: a test can be started with it too.
pub const OPENS: &str = "mcp__hud__window_open";
pub const OTHER: &str = "a program that is no project's";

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
    // The whole game made ready to hand out, not only built.
    PACKAGES = r"\bBuildCookRun\b";
    // Gauntlet, the tests of Unreal that the same tool runs.
    GAUNTLET = r"\bRunUnreal\b";
    COOKS = r#"-run=["']?Cook"#;
    PACKAGED = r"-Win(64|dows)-(Shipping|Test|DebugGame)(-Cmd)?\.exe$";
    SHELL = r"^(pwsh|powershell|cmd|python|bash)(\.exe)?$";
    TYPED = r"(^|\s)-(c|Command|EncodedCommand)\s";
    ONLY_LISTS = r"\s-(ListUnchanged|List|WhatIf|Help)\b";
    ASKS = r"Get-(Process|CimInstance|Content|ChildItem)|Select-String|Test-Path";
    RUNS = r#"^\s*(\$?\w+\s*=\s*)?[({]*\s*(&|\.\s|pwsh|powershell|cmd|start\b|bash|sh\b|\./|\.\\|python|py\b|Start-Process|nohup|timeout|env\b|["']?[A-Za-z]:|["']?/[a-z]/|["']?\$\w+[\\/])"#;
    DIRECT = r#"&|Start-Process|^\s*["']?(/[a-z]/|[A-Z]:)"#;
    CALLED = r#"(&|Start-Process)\s+(-FilePath\s+)?["']?\$(\w+)"#;
    // `pwsh -File $f`, `& $f`: what is run stands in a variable. Not `python - $f`, that only reads it.
    HELD = r#"(?:-File(?:Path)?|&|^\s*\.|\b(?:pwsh|powershell|bash|sh|python|py|cmd|start)(?:\.exe)?)(?:\s+[-/]\w+(?:\s+(?:Bypass|Unrestricted|RemoteSigned|Hidden))?)*\s*["']?\$\{?(\w+)\}?["']?(?:[\s)]|$)"#;
    JOINED = r#"\$?(\w+)\s*=\s*\(?\s*Join-Path\s+["']?([^"'\s]+)["']?\s+["']?([^"'\n;)]+)"#;
    FROM_SYSTEM = r"\$\{?env:(\w+)\}?";
    SCRIPT = r#"[^\s"'`;|&<>()]+\.(ps1|bat|cmd|sh|py|exe)\b"#;
    QUOTED = r#"["']([^"'\n]+\.(ps1|bat|cmd|sh|py|exe))["']"#;
    PARTS = r"\n|;|&&|\|\|?|[{}]";
    SET = r#"(?:^|[;\n&({])\s*(?:export\s+)?\$?(\w+)\s*=\s*["']?([^"'\n;]+)"#;
    USED = r"\$\{?(\w+)\}?";
    GOES = r#"^\s*(cd|Set-Location|pushd)\s+["']?([^"']+?)["']?\s*$"#;
    HERE_DOC = r#"<<-?\s*['"]?(\w+)['"]?"#;
    COMMENT = r"^\s*(#|::|rem\b)";
    // It only says something.
    SAYS = r"^\s*@?(echo|Write-Host)\b[^&|;]*$";
    BLOCK = r"(?s)<#.*?#>";
    CALLS = r"Start-Process|subprocess|(?m:^\s*&)";
    AUTOMATIC = r"Automation|RunTests|-ExecCmds|-unattended|-nullrhi";
    PLAY_NAME = r"manual|play-?test|^watch|^play([^e]|$)";
    // Made on the way to a program, or tools that a project brings along.
    BESIDE = r"^build[_-]script|\\(\.?venv|site-packages|node_modules)\\";
    // What `cargo test` runs.
    TESTS = r"\\target\\.*\\(deps|build)\\";
    TOOL = r"^(cargo|rustc|dotnet|node|npm|python|py|pytest|go|java|ctest)$";
    // Not `ResavePackages`.
    PACKAGE_NAME = r"packag(e|ing)([^s]|$)|cook";
    COMPILE_NAME = r"build|compile|publish|package";
    // `R=C:/Game` before a command, and `$r = "C:/Game"`: only a text.
    SETS = r#"^\s*(\w+=("[^"]*"|'[^']*'|[^\s"'&(]*)(\s+|$))+|^\s*\$\w+\s*=\s*("[^"]*"|'[^']*')\s*$"#;
    // What is looked for is not run: `grep "a|Game"`.
    SEARCH = r#"\b(e?grep|rg|findstr|sed|awk)\b([^\n;|"']*("[^"\n]*"|'[^'\n]*'))+"#;
    COMPILE_WORD = r"^(build|compile|publish|package)$";
    LEAD = r"^\s*(\$?\w+\s*=\s*)?[&.({\s]*";
}

/// What it is for the owner. In this order the most telling one counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Compile,
    #[default]
    Auto,
    Play,
    Package,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Compile, Kind::Auto, Kind::Play, Kind::Package];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Compile => "Compile",
            Kind::Auto => "Auto-Test",
            Kind::Play => "Play-Test",
            Kind::Package => "Package",
        }
    }

    fn read(v: &Value) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| v["kind"] == k.name())
    }

    /// How the waiting command says it.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Compile => "compile",
            Kind::Auto => "test",
            Kind::Play => "play",
            Kind::Package => "package",
        }
    }

    /// By the name of a script or program alone.
    fn named(name: &str) -> Kind {
        let name = stem(name);
        match () {
            () if PLAY_NAME.is_match(name) => Kind::Play,
            () if PACKAGE_NAME.is_match(name) => Kind::Package,
            () if COMPILE_NAME.is_match(name) => Kind::Compile,
            () => Kind::Auto,
        }
    }

    /// Kept with it, or from before that was kept.
    fn of(v: &Value) -> Kind {
        Kind::read(v).unwrap_or_else(|| Kind::named(v["what"].as_str().unwrap_or_default()))
    }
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

    /// Named by itself, not as the beginning of a command such as `cargo test`.
    fn names_alone(&self, name: &str) -> bool {
        let name = stem(name).to_lowercase();
        self.yes.iter().any(|words| words.len() == 1 && like(&words[0], &name))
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
    for m in JOINED.captures_iter(text) {
        found.entry(m[1].to_lowercase()).or_insert_with(|| format!("{}/{}", &m[2], m[3].trim()));
    }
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
    let system = |m: &regex::Captures| std::env::var(&m[1]).unwrap_or_else(|_| m[0].to_owned());
    FROM_SYSTEM.replace_all(&path, system).into_owned()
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

/// What Unreal's tool for builds is to do.
fn builder_kind(line: &str) -> Kind {
    match () {
        () if PACKAGES.is_match(line) => Kind::Package,
        () if GAUNTLET.is_match(line) => Kind::Auto,
        () => Kind::Compile,
    }
}

/// Only what it runs: without its comments and what it only says.
fn code_of(file: &Path) -> Option<String> {
    let small = fs::metadata(file).is_ok_and(|m| m.is_file() && m.len() < 400_000);
    let text = String::from_utf8_lossy(&fs::read(file).ok().filter(|_| small)?).into_owned();
    let text = BLOCK.replace_all(&text, "");
    Some(text.lines().filter(|l| !COMMENT.is_match(l) && !SAYS.is_match(l)).collect::<Vec<_>>().join("\n"))
}

fn quick(line: &str) -> bool {
    PROJECT_FILES.is_match(line) || KIND.captures(line).is_some_and(|k| !k[1].eq_ignore_ascii_case("build"))
}

fn script_starts(file: &Path, also: &Also, depth: u8, seen: &mut HashSet<PathBuf>) -> Option<Kind> {
    let name = file.to_string_lossy();
    if depth > 3 || also.never(&name) || !seen.insert(file.to_owned()) {
        return None;
    }
    let named = also.counts(&name, "");
    if name.to_lowercase().ends_with(".exe") {
        return named.then(|| Kind::named(&name));
    }
    let found = script_holds(file, &name, also, depth, seen);
    found.or_else(|| named.then(|| Kind::named(&name)))
}

fn script_holds(file: &Path, name: &str, also: &Also, depth: u8, seen: &mut HashSet<PathBuf>) -> Option<Kind> {
    let text = code_of(file)?;
    let low = name.to_lowercase();
    if low.ends_with(".py") && !text.contains("subprocess") {
        return None;
    }
    let by_tool = if BUILDER.is_match(&text) { builder_kind(&text) } else { Kind::Compile };
    if by_tool != Kind::Compile {
        return Some(by_tool);
    }
    let batch = low.ends_with(".bat") || low.ends_with(".cmd");
    if ENGINE.is_match(&text) && PLAYS.is_match(&text) && (batch || CALLS.is_match(&text)) {
        return Some(Kind::Auto);
    }
    // A batch file runs a program by its bare name, also behind another one: `python ask.py && Game.exe`.
    let bare = |l: &str| counted_line(l.trim_start_matches([' ', '\t', '@', '(']), also);
    if batch && let Some(kind) = PARTS.split(&text).filter_map(bare).max() {
        return Some(kind);
    }
    let builds = BUILDER.is_match(&text) && text.lines().any(|l| TARGET.is_match(l) && !quick(l));
    let folder = file.parent().unwrap_or(file).to_owned();
    let mut known = variables(&text);
    known.insert("psscriptroot".into(), folder.to_string_lossy().into_owned());
    let text = text.replace("%~dp0", &format!("{}/", folder.display()));
    // A program that is only named there may be one it looks for or stops.
    let runs = |path: &str| !path.to_lowercase().ends_with(".exe");
    let all = text.lines().flat_map(|l| SCRIPT.find_iter(l).map(move |m| (l, m.as_str())));
    let paths = all.filter(|(line, path)| runs(path) || CALLS.is_match(line));
    let paths: Vec<_> = paths.map(|(_, path)| near(&fill(path, &known), &folder)).collect();
    // One that builds and then tests is a test.
    let inside = paths.iter().filter_map(|p| script_starts(p, also, depth + 1, seen)).max();
    inside.max(builds.then_some(Kind::Compile))
}

/// The name of what a command runs, and what stands behind it.
fn name_and_rest(bare: &str) -> (&str, &str) {
    let bare = bare.trim();
    let quoted = bare.strip_prefix('"').and_then(|b| b.split_once('"'));
    let (name, rest) = quoted.or_else(|| bare.split_once(char::is_whitespace)).unwrap_or((bare, ""));
    (name.trim_matches(['"', '\'']), rest)
}

fn counted_line(line: &str, also: &Also) -> Option<Kind> {
    let (name, rest) = name_and_rest(line);
    // `cargo build`: the word behind it tells more.
    let kind = || Kind::named(rest.split_whitespace().next().filter(|w| COMPILE_WORD.is_match(w)).unwrap_or(name));
    (!name.is_empty() && also.counts(name, rest)).then(kind)
}

/// What a tool is about to run, as a command, and in which folder. `given`: what the hook is told.
pub fn given(given: &Value, project: &Path) -> Option<(String, PathBuf)> {
    let input = &given["tool_input"];
    let folder = given["cwd"].as_str().map_or_else(|| project.to_owned(), PathBuf::from);
    if given["tool_name"] != OPENS {
        return Some((input["command"].as_str()?.to_owned(), folder));
    }
    let folder = input["folder"].as_str().map_or(folder, PathBuf::from);
    let args: Vec<&str> = input["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let quoted = |one: &str| if one.contains(' ') { format!("\"{one}\"") } else { one.to_owned() };
    let line = |all: &[&str]| all.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" ");
    let program = input["program"].as_str()?;
    if !SHELL.is_match(program.rsplit(['/', '\\']).next().unwrap_or(program)) {
        return Some((format!("& {} {}", quoted(program), line(&args)), folder));
    }
    // A shell with a script, or with a command as text: that is what runs.
    let script =
        |a: &&str| SCRIPT.find(a).is_some_and(|m| m.start() == 0 && m.end() == a.len()) || full(a, &folder).is_file();
    let command = match args.iter().position(script) {
        Some(at) => format!("& {}", line(&args[at..])),
        None => args.iter().skip_while(|a| a.starts_with(['/', '-'])).copied().collect::<Vec<_>>().join(" "),
    };
    Some((command, folder))
}

/// The script or program that makes this command a test or a build.
fn starts(command: &str, folder: &Path, also: &Also) -> Option<(String, Kind)> {
    let command = SEARCH.replace_all(&without_texts(command), "$1").into_owned();
    let known = variables(&command);
    let holds = |pattern: &Regex, name: &str| known.get(name).is_some_and(|v| pattern.is_match(v));
    let mut folder = folder.to_owned();
    // `Build.bat ...; ./RunTests.ps1`: the most telling one, or the test would start as a build does.
    let mut best: Option<(String, Kind)> = None;
    let mut take = |what: String, kind: Kind| {
        if best.as_ref().is_none_or(|b| kind > b.1) {
            best = Some((what, kind));
        }
    };
    for part in PARTS.split(&command) {
        if let Some(to) = GOES.captures(part) {
            folder = full(&fill(&to[2], &known), &folder);
            continue;
        }
        if ONLY_LISTS.is_match(part) || ASKS.is_match(part) {
            continue;
        }
        let part = &*SETS.replace(part, "");
        let bare = LEAD.replace(part, "");
        if let Some(kind) = counted_line(&bare, also) {
            take(stem(name_and_rest(&bare).0).to_owned(), kind);
            continue;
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
            // What it is told may stand in a variable.
            take("build".into(), builder_kind(&command));
            continue;
        }
        if HEAVY.is_match(part) {
            take("UnrealEditor".into(), if COOKS.is_match(part) { Kind::Package } else { Kind::Compile });
            continue;
        }
        // Only the first one is run, the others are given to it.
        let found = SCRIPT.find(part);
        let quoted = QUOTED.captures(part).and_then(|c| c.get(1));
        // In quotes a path can have spaces, but a whole command stands there too: `pwsh -Command '& ./build.ps1'`.
        let quoted = quoted.filter(|q| found.is_none_or(|f| q.start() <= f.start()));
        let quoted = quoted.filter(|q| full(&fill(q.as_str(), &known), &folder).is_file());
        let first = quoted.or(found);
        let held = HELD.captures(part).and_then(|c| c.get(1)).filter(|h| first.is_none_or(|f| h.start() < f.start()));
        let held = held.and_then(|h| known.get(&h.as_str().to_lowercase())).map(|v| fill(v, &known));
        let held = held.filter(|v| SCRIPT.find_iter(v).last().is_some_and(|m| m.end() == v.len()));
        if let Some(path) = held.or_else(|| first.map(|f| fill(f.as_str(), &known)))
            && let Some(kind) = script_starts(&near(&path, &folder), also, 0, &mut HashSet::new())
        {
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned();
            let kind = if PLAY_NAME.is_match(stem(&name)) { Kind::Play } else { kind };
            take(name, kind);
            continue;
        }
        if (holds(&ENGINE, &called) || ENGINE.is_match(part) && direct) && PLAYS.is_match(&command) {
            let kind = if AUTOMATIC.is_match(&command) { Kind::Auto } else { Kind::Play };
            take("UnrealEditor".into(), kind);
        }
    }
    best
}

/// What is at work, and since when. 0: not seen yet, only started.
#[derive(Debug, Clone, Default, PartialEq)]
struct Work {
    what: String,
    since: u64,
    kind: Kind,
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

/// The projects that have a test or a build running. Those that take no turn are left out.
fn busy(state: &Value, programs: &[Program], now: u64, untouched: u64, live: &Live) -> Busy {
    let all = owned(state, programs, now, untouched);
    by_project(all.into_iter().filter(|o| !live.free(o.1.kind)).map(|o| (o.0, o.1)))
}

/// Packaging also builds: it is told by the one that packages. Beside a test a build says less.
fn by_project(all: impl IntoIterator<Item = (String, Work)>) -> Busy {
    let weight = |kind: Kind| match kind {
        Kind::Compile => 0,
        Kind::Auto | Kind::Play => 1,
        Kind::Package => 2,
    };
    let mut found = Busy::new();
    for (whose, work) in all {
        if found.get(&whose).is_none_or(|w| weight(work.kind) > weight(w.kind)) {
            found.insert(whose, work);
        }
    }
    found
}

/// The programs of tests and builds: whose each is, and its id.
fn owned(state: &Value, programs: &[Program], now: u64, untouched: u64) -> Vec<(String, Work, u32)> {
    let mut found = Vec::new();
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
        // A program that nothing tells more about was opened to be tried, but nobody plays with a tool.
        let mut kind = if AUTOMATIC.is_match(&p.line) || TOOL.is_match(&what) { Kind::Auto } else { Kind::Play };
        let mut whose = None;
        // What stands behind the program itself.
        let line = p.line.trim_start();
        let rest = match line.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').map_or("", |r| r.1),
            None => line.split_once(char::is_whitespace).map_or("", |r| r.1),
        };
        let shell = SHELL.is_match(&p.name);
        let folder = owner(&p.line);
        // Many projects have a `cargo test`: without a folder in it, it is that of the project whose folder it runs in. If that is
        // not known, that of one that has just started something.
        let within = p.folder.as_deref().map(owner);
        let started = |project: &str| {
            let mut all = state["history"].as_array().into_iter().flatten();
            all.any(|h| h[0] == project && h[1].as_u64().is_some_and(|at| at <= p.born + 2 && p.born <= at + SOON))
        };
        let fits = |project: &String| within.as_ref().map_or_else(|| started(project), |w| w.as_ref() == Some(project));
        let own = projects.iter().filter(|a| a.1.counts(&p.name, rest) && !a.1.never(&p.name));
        let own: Vec<_> = own.filter(|a| folder.is_some() || a.1.names_alone(&p.name) || fits(a.0)).collect();
        let counts = if ENGINE.is_match(&p.name) {
            HEAVY.is_match(&p.line) || PLAYS.is_match(&p.line) && !COMMANDLET.is_match(&p.line)
        } else if BUILDER.is_match(&p.name) || p.name.eq_ignore_ascii_case("dotnet.exe") && BUILDER.is_match(&p.line) {
            // The idle helpers of MSBuild are `dotnet` too.
            (what, kind) = ("build".into(), builder_kind(&p.line));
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
                kind = Kind::of(v);
            }
            whose.is_some()
        } else {
            // Games that are only played have such names too: it has to be in the folder of a project.
            let packaged = folder.is_some() && PACKAGED.is_match(&p.name) && !all.never(&p.name);
            !own.is_empty() || all.counts(&p.name, rest) || packaged
        };
        if !counts {
            // Not known by any name, but from the folder of a project that got the turn, and started since.
            match opened(state, p).filter(|_| !all.never(&p.name)) {
                Some((project, _)) if projects.iter().any(|a| *a.0 == project && a.1.never(&p.name)) => continue,
                Some((project, kind)) => found.push((project, Work { what, since: p.born, kind }, p.pid)),
                None => {}
            }
            continue;
        }
        if HEAVY.is_match(&p.line) {
            kind = if COOKS.is_match(&p.line) { Kind::Package } else { Kind::Compile };
        }
        // By its path, or else the one project that names it, or else who started something just before.
        let only = || if own.len() == 1 { Some(own[0].0.clone()) } else { None };
        let before = || {
            let all = state["history"].as_array().into_iter().flatten();
            let near = all.filter(|h| h[1].as_u64().is_some_and(|at| at <= p.born + 2 && p.born <= at + SOON));
            near.max_by_key(|h| h[1].as_u64()).and_then(|h| h[0].as_str().map(str::to_owned))
        };
        let whose = whose.or(folder).or_else(only).or(within.flatten()).or_else(before).unwrap_or_else(|| OTHER.into());
        // Its start was not recognised, but its project had said what it waits for.
        if kind == Kind::Play && !own.is_empty() {
            kind = turn_for(state, &whose, p).unwrap_or(kind);
        }
        found.push((whose, Work { what, since: p.born, kind }, p.pid));
    }
    found
}

/// The project that got the turn and has opened this program since then, from its own folder: a game that nobody named. And what it is.
fn opened(state: &Value, p: &Program) -> Option<(String, Kind)> {
    let file = p.file.as_deref()?.replace('/', "\\").to_lowercase();
    if !may_be_opened(&p.name) || BESIDE.is_match(&file) {
        return None;
    }
    let all = state["opened"].as_object()?.iter();
    let (project, _) = all.filter(|o| names_folder(&file, o.0)).max_by_key(|o| o.0.len())?;
    let kind = turn_for(state, project, p)?;
    Some((project.clone(), if TESTS.is_match(&file) { Kind::Auto } else { kind }))
}

/// What a project got its turn for, if this program was started in it.
fn turn_for(state: &Value, project: &str, p: &Program) -> Option<Kind> {
    let v = &state["opened"][project];
    let (at, until) = (v["at"].as_u64()?, v["until"].as_u64()?);
    (at <= p.born + 2 && p.born <= until).then(|| Kind::of(v))
}

/// Shells and tools run for other things too.
fn may_be_opened(name: &str) -> bool {
    !SHELL.is_match(name) && !TOOL.is_match(stem(name)) && !BESIDE.is_match(name)
}

/// Whether this one said that it waits for a build, and such builds need not wait.
fn free(q: &Value, live: &Live) -> bool {
    q["what"].as_str().is_some_and(|w| !w.is_empty()) && live.free(Kind::of(q))
}

/// Why a test is not started if its Claude is to say whether it runs alone, and has not.
const UNSAID: &str = "it has not said whether this test runs alone";

/// The words for that, as the waiting command takes them.
fn said_alone(word: &str) -> Option<bool> {
    match word {
        "heavy" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

/// What a project that waits has said.
fn queued_word(state: &Value, project: &str) -> Option<bool> {
    let mut all = state["queue"].as_array().into_iter().flatten();
    all.find(|q| q["project"] == project).and_then(|q| q["alone"].as_bool())
}

/// With those that run alone for what they do now, or may start now. `and`: another one, for what it wants, and what was said
/// of that. One that chooses and has said nothing runs alone.
fn heavy_now(state: &Value, busy: &Busy, live: &Live, and: (&str, Kind, Option<bool>)) -> Live {
    let told = state["granted"].as_object().into_iter().flatten().map(|g| (g.0.as_str(), Kind::of(g.1)));
    let mut out = live.with_tasks(busy.iter().map(|b| (b.0.as_str(), b.1.kind)).chain(told).chain([(and.0, and.1)]));
    let last = |p: &str| state["alone"][p] != false;
    let at_it = busy.keys().map(String::as_str).chain(granted(state));
    let chose = at_it.filter(|p| last(p)).chain(Some(and.0).filter(|p| and.2.unwrap_or_else(|| last(p))));
    out.heavy.extend(chose.filter(|p| live.chooses.contains(*p)).map(str::to_owned));
    out
}

/// What a project waits for.
fn waits_for(state: &Value, project: &str) -> Kind {
    let mut all = state["queue"].as_array().into_iter().flatten();
    all.find(|q| q["project"] == project).map(Kind::of).unwrap_or_default()
}

/// What runs now, of all that could count.
fn running(state: &Value, live: &Live) -> Busy {
    busy(state, &candidates(state), seconds(), clock::untouched().as_secs(), live)
}

fn candidates(state: &Value) -> Vec<Program> {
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
    if cfg!(test) {
        return Vec::new();
    }
    let mut all = claude_link::programs(counts);
    // Only of those that somebody names: it is read from the program itself.
    for p in all.iter_mut().filter(|p| also.iter().any(|a| a.names(&p.name))) {
        p.folder = claude_link::folder_of(p.pid);
    }
    // Only while somebody may have opened something: all other programs are asked for their file.
    if state["opened"].as_object().is_some_and(|o| !o.is_empty()) {
        let own = std::env::current_exe().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        all.extend(claude_link::programs(|name| !counts(name) && may_be_opened(name)).into_iter().filter_map(
            |mut p| {
                p.file = claude_link::file_of(p.pid);
                let ours = p.file.as_ref().is_none_or(|f| f.to_lowercase() == own);
                (!ours && opened(state, &p).is_some()).then_some(p)
            },
        ));
    }
    all
}

/// Keeps how long the runs take. A run is what a project started last, or a program nobody told of; it ends when nothing of it is seen.
fn measure(state: &mut Value, busy: &Busy, now: u64) {
    let mut runs = state["runs"].as_object().cloned().unwrap_or_default();
    let mut took = state["took"].as_array().cloned().unwrap_or_default();
    // Only with somebody looking all the time its end is known.
    let mut end = |project: &str, run: &Value| {
        let (began, seen) = (run["began"].as_u64().unwrap_or(0), run["seen"].as_u64().unwrap_or(0));
        if run["over"] != true && seen > began && now < seen + UNSEEN {
            took.push(json!([project, run["what"], seen - began, Kind::of(run).name()]));
        }
    };
    let begun =
        |what: &str, kind: Kind, began: u64| json!({"what": what, "kind": kind.name(), "began": began, "seen": 0});
    for (project, v) in state["started"].as_object().into_iter().flatten() {
        let (at, what) = (v["at"].as_u64().unwrap_or(0), v["what"].as_str().unwrap_or_default());
        if !what.is_empty()
            && runs.get(project).is_none_or(|r| r["began"].as_u64().unwrap_or(0) < at)
            && let Some(old) = runs.insert(project.clone(), begun(what, Kind::of(v), at))
        {
            end(project, &old);
        }
    }
    for (project, work) in busy.iter().filter(|b| b.1.since > 0) {
        let run = runs.entry(project.clone()).or_insert_with(|| begun(&work.what, work.kind, work.since));
        if run["over"] == true {
            *run = begun(&work.what, work.kind, work.since);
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

/// How long this usually takes: the middle one of the last runs, of this project or else of any, or else of its other tasks of that kind.
fn usual(state: &Value, project: &str, what: &str, kind: Kind) -> Option<u64> {
    let of = |t: &Value| {
        Kind::ALL
            .into_iter()
            .find(|k| t[3] == k.name())
            .unwrap_or_else(|| Kind::named(t[1].as_str().unwrap_or_default()))
    };
    let middle = |counts: &dyn Fn(&Value) -> bool| {
        let all = state["took"].as_array().into_iter().flatten().rev().filter(|t| counts(t));
        let mut times: Vec<u64> = all.take(15).filter_map(|t| t[2].as_u64()).collect();
        times.sort_unstable();
        times.get(times.len() / 2).copied()
    };
    let named = |t: &Value| t[1] == what && !what.is_empty();
    let own = middle(&|t| named(t) && t[0] == project).or_else(|| middle(&named));
    own.or_else(|| if what.is_empty() { None } else { middle(&|t| t[0] == project && of(t) == kind) })
}

/// Those that were told to start, and have not yet.
fn granted(state: &Value) -> impl Iterator<Item = &str> {
    state["granted"].as_object().into_iter().flatten().map(|g| g.0.as_str())
}

/// This one may start, for a while. `of`: what, as far as it is known.
fn grant(state: &mut Value, project: &str, of: &Value, now: u64) {
    if !state["granted"].is_object() {
        state["granted"] = json!({});
    }
    state["granted"][project] = json!({"until": now + KEPT, "what": of["what"], "kind": of["kind"]});
    if let Some(alone) = of["alone"].as_bool() {
        set(state, "alone", project, alone.into());
    }
    if !state["opened"].is_object() {
        state["opened"] = json!({});
    }
    // What it opened in its last turn may still run.
    let last = &state["opened"][project];
    let at = last["at"].as_u64().filter(|_| last["until"].as_u64().is_some_and(|u| now <= u)).unwrap_or(now);
    let kind = Kind::of(of);
    if !matches!(kind, Kind::Compile | Kind::Package) {
        state["opened"][project] = json!({"at": at, "until": now + KEPT, "kind": kind.name()});
    }
}

/// Whether there is room for this one beside those at work and those that were told to start.
fn room(state: &Value, busy: &Busy, project: &str, live: &Live) -> bool {
    live.room(project, busy.keys().map(String::as_str).chain(granted(state)))
}

/// Waiting commands from before several could have the turn know only one, under `kept`, and run for up to 2 hours.
fn from_old(state: &mut Value) {
    if let Some(p) = state["kept"]["project"].as_str().map(str::to_owned)
        && state["granted"][&p].is_null()
    {
        if !state["granted"].is_object() {
            state["granted"] = json!({});
        }
        state["granted"][&p] = state["kept"].clone();
    }
}

fn for_old(state: &mut Value) {
    let one = state["granted"].as_object().and_then(|g| g.iter().next());
    let one = one.map(|(p, v)| json!({"project": p, "until": v["until"], "what": v["what"], "kind": v["kind"]}));
    state["kept"] = one.unwrap_or_default();
}

/// Forgets what is over, and counts what has just been started.
fn tidy(state: &mut Value, busy: &mut Busy, now: u64, live: &Live) {
    for key in ["started", "projects", "granted", "turns"] {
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
    let runs = state["runs"].clone();
    if let Some(started) = state["started"].as_object_mut() {
        started.retain(|project, v| {
            let at = v["at"].as_u64().unwrap_or(0);
            let fresh = now < at + START;
            // A short one may be over by now: it was seen, and is not there any more.
            let run = &runs[project];
            let seen = run["seen"].as_u64().is_some_and(|s| s > 0) && run["began"].as_u64().is_some_and(|b| b >= at);
            if fresh && !seen {
                busy.entry(project.clone()).or_insert_with(|| Work {
                    what: "just started".into(),
                    since: 0,
                    kind: Kind::of(v),
                });
            }
            fresh || busy.contains_key(project)
        });
    }
    if let Some(granted) = state["granted"].as_object_mut() {
        granted.retain(|_, g| g["until"].as_u64().is_some_and(|until| now <= until));
    }
    if let Some(opened) = state["opened"].as_object_mut() {
        for (_, v) in opened.iter_mut().filter(|o| busy.contains_key(o.0)) {
            v["until"] = (now + KEPT).into();
        }
        opened.retain(|_, v| v["until"].as_u64().is_some_and(|until| now <= until));
    }
    // It has started what it had the turn for. Else that would be kept for it when its game is closed again soon.
    let used = |project: &String, state: &Value| {
        let began = busy.get(project).map_or(0, |work| work.since);
        state["opened"][project]["at"].as_u64().is_some_and(|at| began > 0 && at <= began + 2)
    };
    let used: Vec<String> = busy.keys().filter(|p| used(p, state)).cloned().collect();
    if let Some(granted) = state["granted"].as_object_mut() {
        granted.retain(|project, _| !used.contains(project));
    }
    let taken: Vec<String> = busy.keys().map(String::as_str).chain(granted(state)).map(str::to_owned).collect();
    let live = &heavy_now(state, busy, live, ("", Kind::Auto, None));
    if let Some(queue) = state["queue"].as_array_mut() {
        // One that was stopped for another one keeps its place until that is done: its Claude has to notice first.
        for q in queue.iter_mut().filter(|q| q["next"] == true && q["waits"] != true) {
            let live = live.with_tasks(q["project"].as_str().map(|p| (p, Kind::of(q))));
            let held = |p: &str| !live.room(p, taken.iter().map(String::as_str));
            if q["project"].as_str().is_some_and(held) && now < q["asked"].as_u64().unwrap_or(0) + TOLD {
                q["seen"] = now.into();
            }
        }
        let most = |q: &Value| if q["waits"] == true { GONE } else { KEPT };
        queue.retain(|q| now < q["seen"].as_u64().unwrap_or(0) + most(q));
    }
    spend(state, busy, now);
    line_up(state, now, live);
}

/// Notes from when to when each project was at work, and waited, for the last 3 hours.
fn spend(state: &mut Value, busy: &Busy, now: u64) {
    let mut spent = state["spent"].as_object().cloned().unwrap_or_default();
    // A gap up to `gap` belongs to it.
    let mut note = |project: &str, what: &str, from: u64, gap: u64| {
        let of = spent.entry(project).or_insert_with(|| json!({}));
        if !of[what].is_array() {
            of[what] = json!([]);
        }
        let Some(all) = of[what].as_array_mut() else { return };
        match all.last_mut() {
            Some(last) if from <= last[1].as_u64().unwrap_or(0) + gap => last[1] = now.into(),
            _ => all.push(json!([from, now])),
        }
    };
    for (project, work) in busy.iter().filter(|b| b.1.since > 0 && b.0 != OTHER) {
        note(project, "held", work.since.min(now), QUIET);
    }
    for q in state["queue"].as_array().into_iter().flatten() {
        let Some(project) = q["project"].as_str().filter(|p| !busy.contains_key(*p)) else { continue };
        // It may have asked while its last test still ran.
        let held = state["spent"][project]["held"].as_array().and_then(|h| h.last()).and_then(|h| h[1].as_u64());
        let from = q["asked"].as_u64().unwrap_or(now).max(held.unwrap_or(0));
        note(project, "waited", from.min(now), 0);
    }
    spent.retain(|_, of| {
        let mut any = false;
        for (_, all) in of.as_object_mut().into_iter().flatten() {
            if let Some(all) = all.as_array_mut() {
                all.retain(|t| t[1].as_u64().is_some_and(|to| to + SPAN > now));
                any |= !all.is_empty();
            }
        }
        any
    });
    state["spent"] = spent.into();
}

/// How many seconds of the last 3 hours a project was at work ("held") or waited ("waited").
fn sum(state: &Value, project: &str, what: &str, now: u64) -> u64 {
    let all = state["spent"][project][what].as_array().into_iter().flatten();
    let time = |t: &Value| {
        let from = t[0].as_u64()?.max(now.saturating_sub(SPAN));
        Some(t[1].as_u64()?.min(now).saturating_sub(from))
    };
    all.filter_map(time).sum()
}

/// What the queue is sorted by, the smallest first.
fn place_of(state: &Value, q: &Value, now: u64, live: &Live) -> (i64, i64, u64) {
    let sum = |what| sum(state, q["project"].as_str().unwrap_or_default(), what, now) as i64;
    let time = match live.order {
        Order::Line => 0,
        Order::Waited => -sum("waited"),
        Order::Held => sum("held"),
    };
    (-rank(q, live), time, q["asked"].as_u64().unwrap_or(0))
}

/// Brings those that wait in the order by time, if the owner chose one. One with `stays` keeps its place among them.
fn line_up(state: &mut Value, now: u64, live: &Live) {
    if live.order == Order::Line {
        return;
    }
    let Some(queue) = state["queue"].as_array().cloned() else { return };
    let mut others: Vec<Value> = queue.iter().filter(|q| q["stays"] != true).cloned().collect();
    others.sort_by_cached_key(|q| place_of(state, q, now, live));
    let mut others = others.into_iter();
    let all = queue.into_iter().map(|q| if q["stays"] == true { q } else { others.next().unwrap_or(q) });
    state["queue"] = all.collect::<Vec<_>>().into();
}

fn shown(state: &Value, project: &str) -> String {
    state["projects"][project]["shown"].as_str().unwrap_or(project).to_owned()
}

/// Who comes first of those that wait: one that was stopped for another one, a Play-Test if the owner wants that, then the projects as they are ranked.
fn rank(q: &Value, live: &Live) -> i64 {
    if q["next"] == true {
        return 1000;
    }
    let play = live.play_first && Kind::of(q) == Kind::Play;
    let project = q["project"].as_str().and_then(|p| live.ranks.get(p)).copied().unwrap_or(0);
    if play { 10 + project } else { project }
}

/// What the owner chose, and whether they are there now.
fn live_now(store: &Store) -> Live {
    let live = store.live();
    Live { absent: live.gone(clock::untouched().as_secs()), ..live }
}

/// The project wants to start something. `None`: it may. Else who is in the way.
fn ask(state: &mut Value, project: &str, what: (&str, Kind), now: u64, mut busy: Busy, live: &Live) -> Option<String> {
    tidy(state, &mut busy, now, live);
    let (what, kind) = what;
    let said = state["said"].as_object_mut().and_then(|s| s.remove(project)).and_then(|v| v.as_bool());
    let word = said.or_else(|| queued_word(state, project));
    let at_it = busy.contains_key(project) || granted(state).any(|p| p == project);
    if live.asks(project) && !live.alone(kind) && word.is_none() && !at_it {
        return Some(UNSAID.into());
    }
    let room = room(state, &busy, project, &heavy_now(state, &busy, live, (project, kind, word)));
    // What runs alone waits for that also if its project is at work already, beside others.
    let fits = room || !(live.alone(kind) || live.asks(project) && word == Some(true));
    if !fits && let Some(granted) = state["granted"].as_object_mut() {
        granted.remove(project);
    }
    let kept = granted(state).any(|p| p == project);
    let next = granted(state).find(|p| *p != project && !busy.contains_key(*p)).map(str::to_owned);
    let goes_on = busy.contains_key(project);
    let since = state["turns"][project].as_u64().filter(|_| goes_on);
    let queue = state["queue"].as_array_mut()?;
    let first = queue.iter().find(|q| !live.held(Kind::of(q)));
    let first = first.and_then(|q| q["project"].as_str()).filter(|p| *p != project).map(str::to_owned);
    let waits = queue.iter().any(|q| q["project"] != project);
    let over = live.longest > 0 && waits && since.is_some_and(|s| now >= s + live.longest * 60);
    if !over && !live.held(kind) && fits && (kept || goes_on || room && first.is_none()) {
        queue.retain(|q| q["project"] != project);
        if let Some(stopped) = state["stopped"].as_object_mut() {
            stopped.remove(project);
        }
        state["started"][project] = json!({"at": now, "what": what, "kind": kind.name()});
        if let Some(word) = word {
            // Beside one of its own that runs alone it stays alone.
            let alone = word || goes_on && state["alone"][project] == true;
            set(state, "alone", project, alone.into());
        }
        if let Some(granted) = state["granted"].as_object_mut() {
            granted.remove(project);
        }
        if let Some(turns) = state["turns"].as_object_mut() {
            turns.retain(|p, _| busy.contains_key(p));
            turns.insert(project.to_owned(), since.unwrap_or(now).into());
        }
        if let Some(history) = state["history"].as_array_mut() {
            history.push(json!([project, now]));
            let over = history.len().saturating_sub(50);
            history.drain(..over);
        }
        return None;
    }
    // For something more important than before it moves up, as a new one would.
    let new = json!({"kind": kind.name(), "project": project});
    let up = |q: &Value| !what.is_empty() && q["project"] == project && rank(&new, live) > rank(q, live);
    if let Some(at) = queue.iter().position(up) {
        let one = queue.remove(at);
        let to = queue.iter().rposition(|q| rank(q, live) >= rank(&new, live)).map_or(0, |i| i + 1);
        queue.insert(to.min(at), one);
    }
    match queue.iter_mut().find(|q| q["project"] == project) {
        Some(q) if !what.is_empty() => (q["what"], q["kind"]) = (what.into(), kind.name().into()),
        Some(_) => {}
        None => {
            let new = json!({"project": project, "what": what, "kind": kind.name(), "asked": now, "seen": now, "waits": false});
            // Behind all that are as important. One that had its time is the last.
            let behind = queue.iter().rposition(|q| over || rank(q, live) >= rank(&new, live));
            queue.insert(behind.map_or(0, |i| i + 1), new);
        }
    }
    if over && let Some(q) = queue.iter_mut().find(|q| q["project"] == project) {
        // Else an order by time could give it the next turn too.
        q["stays"] = true.into();
    }
    if let Some(said) = said
        && let Some(q) = queue.iter_mut().find(|q| q["project"] == project)
    {
        q["alone"] = said.into();
    }
    line_up(state, now, live);
    if live.held(kind) {
        return Some(format!(
            "nobody has touched the mouse or the keyboard for {} minutes, so nobody is there to play",
            live.away
        ));
    }
    if over {
        let long = live.longest;
        return Some(format!(
            "this project has had its {long} minutes and others wait. Its turn ends once all it opened is closed"
        ));
    }
    let others: Vec<_> = busy.iter().filter(|b| b.0 != project).collect();
    let alone = match () {
        () if live.alone(kind) && kind == Kind::Play => "; a Play-Test runs alone, the user wants that",
        () if live.alone(kind) => "; a packaged build runs alone, the user wants that",
        () if live.heavy.contains(project) => "; this project tests alone, the user wants that",
        () => "",
    };
    if room || others.is_empty() {
        let next = next.filter(|_| !room).or(first).unwrap_or_default();
        return Some(format!("it is the turn of {}, which comes first{alone}", shown(state, &next)));
    }
    let all: Vec<String> = others.iter().map(|(p, w)| format!("{} is at work ({w})", shown(state, p))).collect();
    Some(all.join("; ") + alone)
}

/// Takes a build out of the queue if it need not wait any more.
fn let_go(state: &mut Value, project: &str, live: &Live) -> bool {
    let Some(queue) = state["queue"].as_array_mut() else { return false };
    let before = queue.len();
    queue.retain(|q| !(q["project"] == project && free(q, live)));
    queue.len() < before
}

/// One look of a waiting project. True: it is its turn now.
fn turn(state: &mut Value, project: &str, now: u64, mut busy: Busy, live: &Live) -> bool {
    tidy(state, &mut busy, now, live);
    let Some(queue) = state["queue"].as_array_mut() else { return false };
    let at = queue.iter().position(|q| q["project"] == project).unwrap_or_else(|| {
        queue.push(json!({"project": project, "asked": now}));
        queue.len() - 1
    });
    (queue[at]["seen"], queue[at]["waits"]) = (now.into(), true.into());
    // The first one goes first, also if there is room only for one behind it: else one that tests alone would never get its turn.
    // One that needs the owner, who is not there, is passed over and keeps its place.
    let held = live.held(Kind::of(&queue[at]));
    let first = queue.iter().find(|q| !live.held(Kind::of(q)));
    let first = first.and_then(|q| q["project"].as_str()).unwrap_or_default().to_owned();
    // The owner said that it is to start now.
    let chosen = granted(state).any(|p| p == project);
    if held && !chosen {
        return false;
    }
    let next = if chosen { project } else { &first };
    let wanted = (next, waits_for(state, next), queued_word(state, next));
    if !room(state, &busy, next, &heavy_now(state, &busy, live, wanted)) {
        state["quiet"] = Value::Null;
        return false;
    }
    let quiet = state["quiet"].as_u64().unwrap_or(now);
    state["quiet"] = quiet.into();
    // Those that had the turn wait themselves: they start nothing more.
    let waiting =
        |p: &str| state["queue"].as_array().into_iter().flatten().any(|q| q["project"] == p && q["waits"] == true);
    let mut had = state["turns"].as_object().into_iter().flatten().filter(|t| !busy.contains_key(t.0)).peekable();
    let done = had.peek().is_some() && had.all(|t| waiting(t.0));
    if !chosen && (first != project || !done && now < quiet + QUIET) {
        return false;
    }
    let one = state["queue"].as_array_mut().map(|q| q.remove(at)).unwrap_or_default();
    grant(state, project, &one, now);
    if let Some(turns) = state["turns"].as_object_mut() {
        turns.retain(|p, _| busy.contains_key(p));
    }
    state["quiet"] = Value::Null;
    true
}

/// The queue of all projects, kept in a file. One change at a time.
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
    from_old(&mut state);
    let r = act(&mut state);
    for_old(&mut state);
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
    /// `None`: it did not say what it waits for.
    pub kind: Option<Kind>,
    /// At work or waiting since then, in seconds since 1970.
    pub since: Option<u64>,
    /// What it usually takes, in seconds.
    pub usual: Option<u64>,
    /// Seconds until it is its turn, or at work: until it is done.
    pub left: u64,
    /// Not all that is before it has an estimate: it takes longer than that.
    pub more: bool,
    /// Nobody is at work, and it was told to start.
    pub next: bool,
    /// It did not say what it waits for: this is its last task, and it waits as an Auto-Test.
    pub guess: bool,
    /// Its waiting command runs: it will notice that it is its turn.
    pub waits: bool,
    /// It was stopped for another one, and is the next after that.
    pub stopped: bool,
    /// Its Claude chooses, and this test runs alone.
    pub alone: bool,
    /// Seconds of the last 3 hours that it waited, and that it was at work.
    pub waited: u64,
    pub held: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Queue {
    pub at_work: Vec<Row>,
    pub waiting: Vec<Row>,
    pub live: Live,
}

fn queue(state: &mut Value, mut busy: Busy, now: u64, live: &Live) -> Queue {
    tidy(state, &mut busy, now, live);
    let row = |project: &str, v: &Value, since: Option<u64>| {
        let (waits, stopped) = (v["waits"] == true, v["next"] == true);
        // Claude can wait without having tried to start something.
        let guess = v["what"].as_str().unwrap_or_default().is_empty();
        // It waits as an Auto-Test does, so that is what it is called, whatever it ran last.
        let last = || state["took"].as_array()?.iter().rfind(|t| t[0] == project);
        let last = if guess { last().map(|t| json!({"what": t[1], "kind": Kind::Auto.name()})) } else { None };
        let v = last.as_ref().unwrap_or(v);
        let what = v["what"].as_str().unwrap_or_default().to_owned();
        let kind = if what.is_empty() { None } else { Some(Kind::of(v)) };
        let usual = kind.and_then(|k| usual(state, project, &what, k));
        let (waited, held) = (sum(state, project, "waited", now), sum(state, project, "held", now));
        let project = project.to_owned();
        let chose = || v["alone"].as_bool().unwrap_or_else(|| state["alone"][&project] != false);
        let alone = live.asks(&project) && chose();
        Row { project, what, kind, since, usual, guess, waits, stopped, alone, waited, held, ..Row::default() }
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let at_work = busy.iter().map(|(project, work)| {
        let run = &state["runs"][project];
        let known = run.is_object() && run["over"] != true;
        let seen = json!({"what": work.what, "kind": work.kind.name()});
        let since = if known { run["began"].as_u64() } else { Some(work.since).filter(|s| *s > 0) };
        let mut row = row(project, if known { run } else { &seen }, since);
        let left = row.usual.map(|u| u.saturating_sub(now.saturating_sub(since.unwrap_or(now))));
        // Longer than usual already: nobody knows.
        (row.left, row.more) = (left.unwrap_or(0), left.unwrap_or(0) == 0);
        row
    });
    let at_work: Vec<Row> = at_work.collect();
    let told = state["granted"].as_object().into_iter().flatten();
    let told = told.map(|(p, g)| Row { next: true, ..row(p, g, None) });
    let queue = state["queue"].as_array().into_iter().flatten();
    let queue = queue.filter(|q| q["project"].as_str().is_none_or(|p| state["granted"][p].is_null()));
    let queue = queue.map(|q| row(&text(&q["project"]), q, q["asked"].as_u64()));
    // One that asks for its next test while its last one still runs does not wait for anybody.
    let waiting = told.chain(queue).filter(|r| !busy.contains_key(&r.project));
    // When each is likely to end, one after the other in the order of the list.
    let waiting: Vec<Row> = waiting.collect();
    let all = at_work.iter().chain(&waiting).filter(|r| !r.guess);
    let mut alone = live.with_tasks(all.filter_map(|r| Some((r.project.as_str(), r.kind?))));
    alone.heavy.extend(at_work.iter().chain(&waiting).filter(|r| r.alone).map(|r| r.project.clone()));
    let mut ends: Vec<(u64, String)> = at_work.iter().map(|r| (r.left + QUIET, r.project.clone())).collect();
    let mut more = at_work.iter().any(|r| r.more);
    let mut at = 0;
    let waiting = waiting.into_iter().map(|mut r| {
        let mut times: Vec<u64> = ends.iter().map(|e| e.0).filter(|t| *t > at).chain([at]).collect();
        times.sort_unstable();
        let free = |t: &u64| alone.room(&r.project, ends.iter().filter(|e| e.0 > *t).map(|e| e.1.as_str()));
        at = if r.next { at } else { times.into_iter().find(free).unwrap_or(at) };
        (r.left, r.more) = (at, more && at > 0);
        ends.push((at + r.usual.unwrap_or(0) + QUIET, r.project.clone()));
        more |= r.usual.is_none();
        r
    });
    Queue { waiting: waiting.collect(), at_work, live: live.clone() }
}

/// Puts a waiting project before another one, or behind all.
pub fn put(store: &Store, project: &str, before: Option<&str>) {
    let _ = with(store, |state| place(state, project, before));
}

fn place(state: &mut Value, project: &str, before: Option<&str>) {
    let Some(queue) = state["queue"].as_array_mut() else { return };
    let Some(at) = queue.iter().position(|q| q["project"] == project) else { return };
    if before == Some(project) {
        return;
    }
    let mut one = queue.remove(at);
    one["stays"] = true.into();
    let to = before.and_then(|b| queue.iter().position(|q| q["project"] == b)).unwrap_or(queue.len());
    queue.insert(to, one);
}

/// What a test of a project was started from: a shell, but not one that somebody types in.
fn starter(name: &str, line: &str) -> bool {
    let line = line.trim();
    let rest = line.strip_prefix('"').and_then(|l| l.split_once('"')).or_else(|| line.split_once(char::is_whitespace));
    SHELL.is_match(name) && rest.is_some_and(|r| !r.1.trim().is_empty())
}

/// The owner wants this one to start now: makes room for it by ending tests of others, `instead` first. They are next after it.
pub fn start_now(store: &Store, project: &str, instead: Option<&str>) -> io::Result<()> {
    let live = store.live();
    with(store, |state| {
        let (now, programs) = (seconds(), candidates(state));
        let own = owned(state, &programs, now, clock::untouched().as_secs());
        let mut busy = running(state, &live);
        tidy(state, &mut busy, now, &live);
        busy.remove(project);
        let waits = |q: &Value| q["project"] == project && q["waits"] == true;
        if !state["queue"].as_array().is_some_and(|q| q.iter().any(waits)) {
            return;
        }
        let wanted = (project, waits_for(state, project), queued_word(state, project));
        let alone = heavy_now(state, &busy, &live, wanted);
        let Some(out) = in_the_way(state, &busy, project, instead, &alone) else { return };
        busy.retain(|p, _| out.contains(p));
        // A build that takes no turn goes on, unless it is a part of the packaging that is stopped.
        let ends = |whose: &str, work: &Work| {
            busy.get(whose).is_some_and(|b| b.kind == Kind::Package || !live.free(work.kind))
        };
        let own = own.iter().filter(|(whose, work, _)| ends(whose, work));
        let mut pids: Vec<u32> = own.map(|o| o.2).collect();
        // One that has only just been started shows no program yet, only the shell with its script.
        for project in busy.keys() {
            let v = &state["started"][project];
            let (at, what) = (v["at"].as_u64().unwrap_or(0), v["what"].as_str().unwrap_or_default());
            let new =
                |p: &&Program| (at..at + 15).contains(&p.born) && p.line.contains(what) && SHELL.is_match(&p.name);
            pids.extend(programs.iter().filter(|p| what.contains('.') && new(p)).map(|p| p.pid));
        }
        claude_link::end(&pids, starter);
        jump(state, project, &busy, &out, now);
    })
}

/// Who has to stop so that there is room for this one: those that have not started yet, then the one the owner named, then the
/// others from the last started on. `None`: a program of no project is in the way, and that is not ours to end.
fn in_the_way(state: &Value, busy: &Busy, project: &str, instead: Option<&str>, live: &Live) -> Option<Vec<String>> {
    let told = granted(state).filter(|p| *p != project && !busy.contains_key(*p));
    let mut runs: Vec<(&String, &Work)> = busy.iter().filter(|b| b.0 != project && b.0 != OTHER).collect();
    runs.sort_by_key(|(p, w)| (instead != Some(p.as_str()), std::cmp::Reverse(w.since)));
    let mut out: Vec<String> = Vec::new();
    let is_free = |out: &[String]| {
        let all = busy.keys().map(String::as_str).chain(granted(state));
        live.room(project, all.filter(|p| !out.iter().any(|o| o == p)))
    };
    for p in told.chain(runs.into_iter().map(|r| r.0.as_str())) {
        if is_free(&out) {
            break;
        }
        out.push(p.to_owned());
    }
    is_free(&out).then_some(out)
}

/// This one gets the turn. Those in `out` are next, with all of their test before them; those in `busy` were stopped.
fn jump(state: &mut Value, project: &str, busy: &Busy, out: &[String], now: u64) {
    let by = shown(state, project);
    if !state["stopped"].is_object() {
        state["stopped"] = json!({});
    }
    let mut next: Vec<(String, Value)> = Vec::new();
    for p in out {
        let Some(work) = busy.get(p) else {
            // It was told to start, and had not yet.
            next.push((p.clone(), state["granted"][p].clone()));
            continue;
        };
        let run = [&state["started"][p], &state["runs"][p]].into_iter().find(|v| v["what"].is_string());
        let one = run.map(|v| json!({"what": v["what"], "kind": v["kind"]}));
        let one = one.unwrap_or_else(|| json!({"what": work.what, "kind": work.kind.name()}));
        state["stopped"][p] = json!({"at": now, "what": one["what"], "kind": one["kind"], "by": by, "told": []});
        next.push((p.clone(), one));
    }
    // Its run does not tell how long it takes.
    for key in ["started", "runs", "granted", "turns"] {
        if let Some(all) = state[key].as_object_mut() {
            all.retain(|p, _| !out.contains(p));
        }
    }
    let Some(queue) = state["queue"].as_array_mut() else { return };
    for (p, one) in next.into_iter().rev() {
        let old = queue.iter().position(|q| q["project"] == p.as_str()).map(|at| queue.remove(at));
        let waits = old.is_some_and(|o| o["waits"] == true);
        let new = json!({"project": p, "what": one["what"], "kind": one["kind"], "asked": now, "seen": now, "waits": waits, "next": true});
        queue.insert(0, new);
    }
    if let Some(at) = queue.iter().position(|q| q["project"] == project) {
        let one = queue.remove(at);
        queue.insert(0, one.clone());
        grant(state, project, &one, now);
    }
    state["quiet"] = Value::Null;
}

/// What Claude is told once if the owner stopped a test of its project, in each conversation: only it knows whether that was its own.
pub fn stopped(store: &Store, project: &Path, tool: &str, session: &str) -> Option<String> {
    let key = window::plain(project);
    let new = |state: &Value| {
        let v = &state["stopped"][&key];
        let told = v["told"].as_array().is_some_and(|t| t.iter().any(|s| s == session));
        (v["at"].as_u64().is_some_and(|at| seconds() < at + TOLD) && !told).then(|| v.clone())
    };
    // Before every command: without the lock, as there is hardly ever something.
    let text = fs::read(store.0.as_ref()?.join("checks").join("turns.json")).ok()?;
    new(&serde_json::from_slice(&text).ok()?)?;
    let v = with(store, |state| {
        let v = new(state)?;
        state["stopped"][&key]["told"].as_array_mut()?.push(session.into());
        Some(v)
    });
    let v = v.ok()??;
    let at = v["at"].as_u64().and_then(clock::local).map(clock::shown).unwrap_or_default();
    let (what, by) = (v["what"].as_str().unwrap_or_default(), v["by"].as_str().unwrap_or_default());
    let about = if store.live().work { MEANWHILE } else { WAITING };
    Some(format!(
        "[Taking turns] The user stopped a test of this project on purpose ({what}, at {at}), so that {by} can test first. It did not \
         fail: don't look for a fault, and don't use its unfinished results. If this conversation did not start it, leave all this alone. If it \
         did: (1) It was ended by force, so nothing it does at its end was done. Look at once whether it left something changed for the \
         time of the test (code or settings that it puts back, a lock), and put that right. (2) This project is next in line. If you don't \
         wait for the turn already, run this in the background, with the description \"{about}\" and a timeout of 7200000: {}\n(3) When \
         it ends, run the whole test again from the beginning.",
        command(store, project, tool, Kind::of(&v).word())
    ))
}

/// Both texts for Claude in one.
pub fn joined(note: Option<String>, answer: Option<(bool, String)>) -> Option<(bool, String)> {
    match (note, answer) {
        (Some(note), Some((held, text))) => Some((held, format!("{note}\n\n{text}"))),
        (Some(note), None) => Some((false, note)),
        (None, answer) => answer,
    }
}

/// Keeps what was chosen, and brings those that wait in the new order if there is one.
pub fn choose(store: &Store, live: &Live) -> io::Result<()> {
    let same = store.live().orders_as(live);
    store.keep_live(live)?;
    if same { Ok(()) } else { with(store, |state| sort(state, seconds(), live)) }
}

fn sort(state: &mut Value, now: u64, live: &Live) {
    // Those with a waiting command are let go by that one.
    if let Some(queue) = state["queue"].as_array_mut() {
        queue.retain(|q| q["waits"] == true || !free(q, live));
    }
    if let Some(started) = state["started"].as_object_mut() {
        started.retain(|_, v| !free(v, live));
    }
    if let Some(granted) = state["granted"].as_object_mut() {
        granted.retain(|_, g| !free(g, live));
    }
    // Also those that the owner moved.
    let mut queue = state["queue"].as_array().cloned().unwrap_or_default();
    for q in queue.iter_mut().filter_map(Value::as_object_mut) {
        q.remove("stays");
    }
    queue.sort_by_cached_key(|q| place_of(state, q, now, live));
    state["queue"] = queue.into();
}

/// The projects that ever took a turn, and what the owner calls them.
pub fn projects(store: &Store) -> Vec<(String, String)> {
    let file = store.0.as_ref().map(|d| d.join("checks").join("turns.json"));
    let state =
        file.and_then(|f| fs::read(f).ok()).and_then(|t| serde_json::from_slice::<Value>(&t).ok()).unwrap_or_default();
    let keys: Vec<String> = state["projects"].as_object().into_iter().flatten().map(|p| p.0.clone()).collect();
    let mut all: Vec<_> = names(store, &state, &keys).into_iter().zip(keys).map(|(name, key)| (key, name)).collect();
    all.sort_by_key(|p| p.1.to_lowercase());
    all
}

fn names(store: &Store, state: &Value, projects: &[String]) -> Vec<String> {
    let folders: Vec<PathBuf> = projects.iter().map(|p| PathBuf::from(shown(state, p))).collect();
    let short: Vec<String> = folders.iter().map(|f| name_of(f)).collect();
    let name = |(folder, own): (&PathBuf, &String)| {
        let choices = store.project(folder);
        // Several copies of a project have the same name: the folder above tells them apart.
        let twice = choices.name.is_none() && short.iter().filter(|n| *n == own).count() > 1;
        let above = folder.parent().filter(|p| twice && p.file_name().is_some());
        full_name(choices.name.as_deref(), choices.titled, above.map_or_else(|| own.clone(), name_of))
    };
    folders.iter().zip(&short).map(name).collect()
}

/// Who is at work and who waits, for the screen. Takes a moment: not while drawing.
pub fn look(store: &Store) -> Queue {
    let live = live_now(store);
    let found = with(store, |state| {
        let busy = running(state, &live);
        let mut found = queue(state, busy, seconds(), &live);
        // Its waiting command ends at its next look.
        found.waiting.retain(|r| r.guess || !r.kind.is_some_and(|k| live.free(k)));
        let all: Vec<String> = found.at_work.iter().chain(&found.waiting).map(|r| r.project.clone()).collect();
        let names = names(store, state, &all);
        for (row, name) in found.at_work.iter_mut().chain(&mut found.waiting).zip(names) {
            row.name = name;
        }
        found
    });
    Queue { live, ..found.unwrap_or_default() }
}

/// The Play-Tests of projects that run or just start. Takes a moment.
pub fn plays(store: &Store) -> Vec<Row> {
    // Nobody ever took a turn: nothing to ask Windows for.
    if projects(store).is_empty() {
        return Vec::new();
    }
    let mut all = look(store).at_work;
    all.retain(|r| r.kind == Some(Kind::Play) && r.project != OTHER);
    all
}

/// What a command starts and, if it has to wait, why.
pub struct Start {
    pub what: String,
    pub kind: Kind,
    pub wait: Option<String>,
    /// It could start, but usually takes longer than the owner wants: held back once, with this.
    pub long: Option<String>,
    /// A Play-Test, and nobody is there: held back, with this.
    pub away: Option<String>,
    /// What Claude is told besides.
    pub note: Option<String>,
}

/// The owner's limit for a test, as Claude is told.
pub fn limit_rule(minutes: u64) -> String {
    format!(
        "[Test limit] The user wants a single test run of this project to take {minutes} minutes at most. Break a longer one into parts \
         (one area, one map, fewer cases or repeats) and start them one after the other; other projects may get their turn in between. \
         Nothing is cut off, and it is no reason to leave out a test that is needed."
    )
}

/// What the check answers to a command that starts something: whether it is held back, and the words for Claude.
pub fn answer(store: &Store, project: &Path, tool: &str, start: &Start) -> Option<(bool, String)> {
    let note = start.note.as_ref();
    if let Some(away) = &start.away {
        return Some((true, away.clone()));
    }
    if let Some(why) = &start.wait {
        let more = note.map(|n| format!("\n{n}")).unwrap_or_default();
        return Some((true, refusal(store, project, (tool, start.kind), why) + &more));
    }
    start.long.clone().map(|l| (true, l)).or_else(|| Some((false, note?.clone())))
}

/// As `ask`, with the owner's limit for a test: who is in the way, why it is held back once, and what Claude is told besides.
fn asks_within(state: &mut Value, project: &str, what: (&str, Kind), now: u64, busy: Busy, live: &Live) -> Within {
    let limit = live.test;
    if limit == 0 || what.1 != Kind::Auto {
        return (ask(state, project, what, now, busy, live), None, None);
    }
    let usual = usual(state, project, what.0, what.1).filter(|u| *u > limit * 60);
    let lately = |v: &Value| v["limit"] == limit && v["at"].as_u64().is_some_and(|at| now < at + TOLD);
    let told = lately(&state["limits"][project]);
    let held = usual.is_none() || lately(&state["limits"][project]["long"][what.0]);
    let mut then = state.clone();
    let wait = ask(&mut then, project, what, now, busy, live);
    let rule = limit_rule(limit);
    let text = match usual.map(|u| u.div_ceil(60)) {
        Some(usual) if !held => format!(
            "{rule} {} usually takes about {usual} minutes here. Split it and start a part of it. Is this command a short part already, or \
             can it not be split: run it again as it is, it is not held back for this a second time.",
            what.0
        ),
        _ => rule,
    };
    // Held back, it has not started: nothing of that is kept.
    if held || wait.is_some() {
        *state = then;
    }
    if !state["limits"].is_object() {
        state["limits"] = json!({});
    }
    let kept = &mut state["limits"][project];
    if !told {
        let long = kept["long"].take();
        *kept = json!({"at": now, "limit": limit, "long": if long.is_object() { long } else { json!({}) }});
    }
    if !held {
        kept["long"][what.0] = json!({"at": now, "limit": limit});
    }
    match wait {
        Some(wait) => (Some(wait), None, (!held || !told).then_some(text)),
        None if !held => (None, Some(text), None),
        None => (None, None, (!told).then_some(text)),
    }
}

/// Claude is about to run this. `None`: it starts nothing that counts. `also`: of this project, then with the defaults. `session`: its
/// conversation, if it runs in this app, which can tell it when the owner is back.
pub fn before(
    store: &Store,
    project: &Path,
    command: &str,
    folder: &Path,
    also: (&str, &str),
    session: Option<&str>,
) -> Option<Start> {
    let (what, kind) = starts(command, folder, &Also::read(&format!("{},{}", also.0, also.1)))?;
    let live = live_now(store);
    if live.free(kind) {
        return None;
    }
    let asked = with(store, |state| {
        let key = knows(state, project, also);
        let mut kind = kind;
        if let Some(session) = session.filter(|_| kind == Kind::Play) {
            match put_off(state, &key, &what, session, &live) {
                Ok(needs_nobody) if needs_nobody => kind = Kind::Auto,
                Ok(_) => {}
                Err(away) => return (kind, Some(away), Within::default()),
            }
        }
        let busy = running(state, &live);
        (kind, None, asks_within(state, &key, (&what, kind), seconds(), busy, &live))
    });
    let (kind, away, (wait, long, note)) = asked.unwrap_or((kind, None, Within::default()));
    Some(Start { what, kind, wait, long, away, note })
}

fn set(state: &mut Value, list: &str, project: &str, new: Value) {
    if !state[list].is_object() {
        state[list] = json!({});
    }
    state[list][project] = new;
}

/// A conversation wants to start a Play-Test. `Err`: nobody is there, with what it is told. The same command again means that it
/// needs nobody (`Ok(true)`): only Claude knows that, and an automatic test must not wait for the owner all night.
fn put_off(state: &mut Value, project: &str, what: &str, session: &str, live: &Live) -> Result<bool, String> {
    set(state, "player", project, session.into());
    if !live.absent {
        return Ok(false);
    }
    let last = &state["absent"][project];
    if last["alone"] == what || last["refused"] == what {
        set(state, "absent", project, json!({"alone": what}));
        return Ok(true);
    }
    set(state, "absent", project, json!({"refused": what, "what": what, "session": session}));
    Err(format!(
        "[Taking turns] Not started: nobody has touched the mouse or the keyboard for {} minutes, so the user is not there for a Play-Test, and \
         an open game would hold up all other projects. Don't open it another way, don't run the command that waits for the turn, and don't look \
         again and again: Claude HUD tells you here as soon as the user is back. Until then just stop and wait: end your turn with one line about \
         what is to be tried. Only if this is an automatic test that needs nobody at the PC: run exactly the same command again, it is not held \
         back for this a second time.",
        live.away
    ))
}

/// What a conversation is to be told because the owner went away from a Play-Test, or is back.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub project: String,
    /// Empty: not known.
    pub session: String,
    pub text: String,
}

/// The Play-Tests of now, what to tell their conversations, and the projects for which the owner is asked whether they are still there.
#[derive(Debug, Default)]
pub struct Seen {
    pub plays: Vec<Row>,
    pub words: Vec<Word>,
    pub still: Vec<String>,
}

/// One look at the Play-Tests. Takes a moment. `signs`: they are wanted also if nobody is to be told to close one.
pub fn seen(store: &Store, signs: bool) -> Seen {
    let live = store.live();
    if !signs && live.away == 0 {
        return Seen::default();
    }
    let plays = plays(store);
    if live.away == 0 {
        return Seen { plays, ..Seen::default() };
    }
    let untouched = clock::untouched().as_secs();
    let found = with(store, |state| presence(state, &plays, seconds(), untouched, &live));
    let (words, still) = found.unwrap_or_default();
    Seen { plays, words, still }
}

fn presence(state: &mut Value, plays: &[Row], now: u64, untouched: u64, live: &Live) -> (Vec<Word>, Vec<String>) {
    let (mut words, mut still) = (Vec::new(), Vec::new());
    let since = |project: &str| plays.iter().find(|r| r.project == project).and_then(|r| r.since);
    if !live.gone(untouched)
        && let Some(all) = state["absent"].as_object_mut().map(std::mem::take)
    {
        for (project, v) in all.into_iter().filter(|(_, v)| v["session"].is_string()) {
            // It goes on: Claude had a reason. Told only just now, it may still be closing it, and waits for this word.
            let runs = v["since"].as_u64().is_some_and(|s| since(&project) == Some(s));
            if runs && now >= v["told"].as_u64().unwrap_or(0) + CLOSES {
                continue;
            }
            let said = format!(
                "[Claude HUD] The user is back at the PC. The Play-Test that was put off ({}) can be opened again, if it is still needed; it takes \
                 its turn as usual. If it is still open, leave it open. Leave it if this conversation has nothing to do with it.",
                text(&v["what"])
            );
            words.push(Word { session: text(&v["session"]), project, text: said });
        }
    }
    let limit = live.away * 60;
    for r in plays {
        let Some(since) = r.since else { continue };
        // From its start on the owner has the whole time to come.
        let alone = untouched.min(now.saturating_sub(since));
        let known = &state["absent"][&r.project];
        if known["since"] == since || known["alone"] == r.what.as_str() {
            continue;
        }
        if live.gone(alone) {
            let session = text(&state["player"][&r.project]);
            set(state, "absent", &r.project, json!({"since": since, "told": now, "what": r.what, "session": session}));
            let said = format!(
                "[Claude HUD] Nobody has touched the mouse or the keyboard for {} minutes while the Play-Test of this project is open ({}): the user \
                 is not there to play, and it holds up the tests of all other projects. The user wants you to stop it and wait: (1) If this \
                 conversation did not open it, or it is an automatic test that needs nobody, leave it alone and say so in one line. (2) Else save \
                 what has to be saved, close what you opened for it and nothing else, and put back what you changed only for its time. (3) Don't \
                 open it again and don't wait in the queue. End your turn with one line about what is still to be tried. Claude HUD tells you here \
                 as soon as the user is back. Nothing was tried or approved by this silence.",
                live.away, r.what
            );
            words.push(Word { project: r.project.clone(), session, text: said });
        } else if alone >= limit.saturating_sub(STILL.min(limit / 2)) && live.away > 0 {
            still.push(r.project.clone());
        }
    }
    (words, still)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

/// What Claude is told when it has to wait.
pub fn refusal(store: &Store, project: &Path, (tool, kind): (&str, Kind), why: &str) -> String {
    let live = store.live();
    let asks = live.asks(&window::plain(project));
    let waiting = command(store, project, tool, kind.word());
    if why == UNSAID {
        return format!(
            "[Taking turns] Not started: {why}, the user wants you to choose that for each test. Run this in the background, with a \
             timeout of 7200000: {waiting}\n{CHOOSE} It ends at once if it is your turn, and then you start it."
        );
    }
    let choose = if asks { format!(" {CHOOSE}") } else { String::new() };
    let most = match live.at_once() {
        1 => "One test or big build".to_owned(),
        n => format!("Tests or big builds of at most {n} projects"),
    };
    let (about, until) = if live.work {
        (MEANWHILE, format!("Don't just wait for it. {}", crate::autorun::while_waiting()))
    } else {
        (WAITING, "Until then do work that needs neither.".to_owned())
    };
    format!(
        "[Taking turns] {most} at a time on this PC, the user wants that: {why}. This project is in the queue now. Run \
         this in the background, with the description \"{about}\" and a timeout of 7200000: {}\nIt ends when it is your turn, and you are \
         woken: then start it within 5 minutes. The last word says what you wait for: `play` for a game the user is to try, \
         `package` for a packaged build, `test` or `compile`; it decides who comes first, so it has to be right each time you use this command. {until} Don't start the test or build another way, and never close \
         programs of another project.{choose}",
        waiting
    )
}

/// `--turn-hook`: the same for a Claude outside the app, as its own `PreToolUse` hook. `given`: what the hook is told. What it answers.
pub fn hook(home: PathBuf, project: &Path, given: &Value) -> Option<Value> {
    let store = Store(Some(home));
    let defaults = store.defaults().unwrap_or_default().checks;
    let own = store.project(project).checks;
    if own.turns.or(defaults.turns) != Some(true) {
        return None;
    }
    let (line, folder) = self::given(given, project)?;
    let tool = given["tool_name"].as_str().unwrap_or("Bash");
    let note = stopped(&store, project, tool, given["session_id"].as_str().unwrap_or_default());
    let start = before(&store, project, &line, &folder, (&own.turns_also, &defaults.turns_also), None);
    let (held, why) = joined(note, start.and_then(|s| answer(&store, project, tool, &s)))?;
    if !held {
        return Some(json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "additionalContext": why}}));
    }
    Some(
        json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": why}}),
    )
}

/// What a Claude that chooses is told about its waiting command.
pub const CHOOSE: &str = "Put `heavy` or `light` in the place of `heavy-or-light`, each time: `heavy` if this test needs much of the \
                          PC's memory, processor or graphics card, then it runs alone; `light` if others may test beside it.";

/// The command that waits, for the shell Claude has just used.
pub fn command(store: &Store, project: &Path, tool: &str, what: &str) -> String {
    let slashed = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let exe = std::env::current_exe().map(|e| slashed(&e)).unwrap_or_default();
    let home = store.0.as_deref().map(slashed).unwrap_or_default();
    let choose = if store.live().asks(&window::plain(project)) { " heavy-or-light" } else { "" };
    let line = format!("\"{exe}\" --wait-turn \"{home}\" \"{}\" {what}{choose}", slashed(project));
    // PowerShell does not wait for a program with a window, unless it reads what that says.
    if tool == "PowerShell" { format!("& {line} | Out-String") } else { line }
}

/// `--wait-turn`: ends once it is the turn of this project. `what`: play, test, package, compile or a name; empty if it was not said. What to
/// tell Claude. `alone`: `heavy` or `light`, from one that chooses.
pub fn wait(home: PathBuf, project: &Path, what: &str, alone: &str) -> String {
    let store = Store(Some(home));
    let end = Instant::now() + WAIT;
    let go = format!("It is your turn: start the test or build within {} minutes.", KEPT / 60);
    let own = store.project(project).checks.turns_also;
    let all = store.defaults().unwrap_or_default().checks.turns_also;
    let also = (own.as_str(), all.as_str());
    // Nobody is there: no need to wait for a gap.
    let none_there = with(&store, |state| {
        let key = knows(state, project, also);
        let live = live_now(&store);
        let busy = running(state, &live);
        let mut kind = Kind::named(what);
        if kind == Kind::Compile && waits_for(state, &key) == Kind::Package {
            // Claude took the wrong word for it.
            kind = Kind::Package;
        }
        // What it tried to start says more than the word.
        let same = |q: &Value| {
            q["project"] == key.as_str() && !q["what"].as_str().unwrap_or("").is_empty() && Kind::of(q) == kind
        };
        let known = state["queue"].as_array().is_some_and(|q| q.iter().any(same));
        let what = if known { "" } else { what };
        if live.free(kind) {
            // Takes no turn.
            let_go(state, &key, &live);
            return Some(true);
        }
        if let Some(alone) = said_alone(alone) {
            set(state, "said", &key, alone.into());
        }
        let why = ask(state, &key, (what, kind), seconds(), busy, &live);
        if why.as_deref() == Some(UNSAID) {
            return None;
        }
        if why.is_none() {
            grant(state, &key, &json!({"kind": kind.name()}), seconds());
        }
        Some(why.is_none())
    });
    let Ok(none_there) = none_there else { return go };
    let Some(none_there) = none_there else {
        return format!("Not in the queue: {UNSAID}. Run the same command again with it. {CHOOSE}");
    };
    if none_there {
        return go;
    }
    while Instant::now() < end {
        thread::sleep(LOOKS);
        let mine = with(&store, |state| {
            let key = knows(state, project, also);
            // It may have been chosen since.
            let live = live_now(&store);
            if let_go(state, &key, &live) {
                return true;
            }
            let busy = running(state, &live);
            turn(state, &key, seconds(), busy, &live)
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
