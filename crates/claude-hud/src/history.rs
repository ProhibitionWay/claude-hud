//! Reads the sessions Claude saved in `~/.claude/projects`. Read only.

use crate::chat::{self, Chat, Item};
use claude_link::{Block, Event, keep::Keep};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::SystemTime,
};

pub struct Saved {
    pub id: String,
    pub title: String,
    pub file: PathBuf,
    pub changed: SystemTime,
    /// Another window has it open; two at once would mix up the file.
    pub open_elsewhere: bool,
}

#[cfg(test)]
thread_local! {
    /// In place of the folder of the real Claude, for what this thread asks.
    pub static ELSEWHERE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn claude_dir() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = ELSEWHERE.with_borrow(Clone::clone) {
        return Some(dir);
    }
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| Some(std::env::home_dir()?.join(".claude")))
}

/// Claude's folder name for a project: everything but letters and digits becomes `-`.
fn folder_name(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Where Claude saved this session. `None`: nothing was said in it yet, so it can't be resumed.
pub fn file_of(cwd: &Path, id: &str) -> Option<PathBuf> {
    let file = claude_dir()?.join("projects").join(folder_name(cwd)).join(format!("{id}.jsonl"));
    file.is_file().then_some(file)
}

/// Where Claude saves the steps of a helper agent, as long as it did.
pub fn steps_of(cwd: &Path, id: &str, agent: &str) -> Option<PathBuf> {
    let session = claude_dir()?.join("projects").join(folder_name(cwd)).join(id);
    let file = session.join("subagents").join(format!("agent-{agent}.jsonl"));
    file.is_file().then_some(file)
}

/// The session a running Claude has open now, and what it does: `busy`, `idle`, or `shell` if only a command still runs.
pub fn running(pid: u32) -> Option<(String, String)> {
    let file = claude_dir()?.join("sessions").join(format!("{pid}.json"));
    let v: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    Some((v["sessionId"].as_str()?.to_owned(), v["status"].as_str().unwrap_or_default().to_owned()))
}

/// Whether a Claude that runs now has this session open.
pub fn is_open(id: &str) -> bool {
    claude_dir().is_some_and(|d| open_ids(&d.join("sessions")).iter().any(|open| open == id))
}

/// Sessions of one project, newest first.
pub fn sessions(cwd: &Path) -> Vec<Saved> {
    let Some(claude) = claude_dir() else { return Vec::new() };
    let open = open_ids(&claude.join("sessions"));
    let mut found = saved(jsonl(&claude.join("projects").join(folder_name(cwd))), &open);
    found.sort_by_key(|s| std::cmp::Reverse(s.changed));
    found
}

fn saved(files: Files, open: &[String]) -> Vec<Saved> {
    let one = |(file, changed): (PathBuf, SystemTime)| {
        let id = file.file_stem()?.to_str()?.to_owned();
        let title = title(&file)?;
        Some(Saved { open_elsewhere: open.contains(&id), id, title, file, changed })
    };
    files.into_iter().filter_map(one).collect()
}

/// Sessions of all projects with their folders, newest first.
pub fn all_sessions() -> Vec<(PathBuf, Saved)> {
    let Some(claude) = claude_dir() else { return Vec::new() };
    let open = open_ids(&claude.join("sessions"));
    let mut found: Vec<(PathBuf, Saved)> = folders(&claude.join("projects"))
        .into_iter()
        .flat_map(|(_, cwd, files)| saved(files, &open).into_iter().map(move |s| (cwd.clone(), s)))
        .collect();
    found.sort_by_key(|s| std::cmp::Reverse(s.1.changed));
    found
}

/// Not made by a program for a short time: such folders lie in the temp folder, or are called `.tmp4LCUXl` elsewhere.
///
/// Windows may name the temp folder in its short form (`C:\Users\OWNER~1\...`), so the real folders are compared too.
pub fn is_project(folder: &Path, temp: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    named_as_project(folder, temp) && named_as_project(&real(folder), &real(temp))
}

fn named_as_project(folder: &Path, temp: &Path) -> bool {
    let parts = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    let folder = parts(folder);
    !folder.starts_with(&parts(temp)) && !folder.iter().any(|part| part.starts_with(".tmp"))
}

/// Folders Claude was used in and that still exist, last used first. Temp folders are left out.
pub fn projects() -> Vec<PathBuf> {
    let Some(dir) = claude_dir().map(|d| d.join("projects")) else { return Vec::new() };
    let mut found: Vec<(SystemTime, PathBuf)> = folders(&dir).into_iter().map(|f| (f.0, f.1)).collect();
    found.sort_by(|a, b| b.cmp(a));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|f| f.1).collect()
}

/// Saved sessions and when they were changed.
type Files = Vec<(PathBuf, SystemTime)>;

/// When each project was last used, its folder, and the files of its sessions.
fn folders(dir: &Path) -> Vec<(SystemTime, PathBuf, Files)> {
    let temp = std::env::temp_dir();
    let one = |d: fs::DirEntry| {
        let files = jsonl(&d.path());
        let (file, changed) = files.iter().max_by_key(|f| f.1)?;
        let cwd = PathBuf::from(first(file, |v| v["cwd"].as_str().map(str::to_owned))?);
        (is_project(&cwd, &temp) && cwd.is_dir()).then_some((*changed, cwd, files))
    };
    fs::read_dir(dir).into_iter().flatten().flatten().filter_map(one).collect()
}

/// All of it.
#[cfg(test)]
pub fn load(file: &Path) -> std::io::Result<Chat> {
    load_until(file, u64::MAX, None, Keep::ALL)
}

/// As it was when the file had this size, without what is older than `keep`. `leaf`: the owner had gone back to this line then.
pub fn load_until(file: &Path, bytes: u64, leaf: Option<&str>, keep: Keep) -> std::io::Result<Chat> {
    let mut chat = Chat::default();
    let (mut links, mut size) = (links(file)?, 0);
    let mut end = usize::MAX;
    each_line(file, |n, line| {
        size += line.len() as u64;
        if size > bytes {
            end = end.min(n);
        }
    })?;
    links.retain(|l| l.line < end);
    let dropped = dropped(&links, leaf);
    each_line(file, |n, line| {
        if n < end && !dropped.contains(&n) {
            chat.apply_saved(line);
            // At once, so that a long one never is in memory as a whole.
            if line.contains("compact_boundary") && chat.too_long(keep) {
                chat.trim(keep);
            }
        }
    })?;
    // They ended with the process that had them.
    chat.timers.clear();
    Ok(chat)
}

/// What was said before the part that is in memory, which has `shown` compactions: `more` compactions of it, 0: all. With it
/// whether there is still more before that.
pub fn before_that(file: &Path, leaf: Option<&str>, shown: usize, more: usize) -> std::io::Result<(Vec<Item>, bool)> {
    let text = if more == 0 { 0 } else { shown + more };
    let mut chat = load_until(file, u64::MAX, leaf, Keep { text, pictures: 0 })?;
    let at = chat.compactions();
    chat.items.truncate(at.len().checked_sub(shown).and_then(|n| at.get(n)).copied().unwrap_or_default());
    Ok((chat.items, chat.earlier))
}

/// The pictures of these items: by the id of the tool, and by the id and the text of a message.
pub fn pictures(file: &Path, wanted: &HashSet<String>) -> std::io::Result<HashMap<String, Vec<String>>> {
    let mut found: HashMap<String, Vec<String>> = HashMap::new();
    let mut put = |name: &str, data: Vec<String>| {
        if wanted.contains(name) && !data.is_empty() {
            found.insert(name.to_owned(), data);
        }
    };
    let images = |blocks: &[Value]| blocks.iter().filter_map(chat::image).map(str::to_owned).collect::<Vec<_>>();
    each_line(file, |_, line| {
        if !line.contains("\"image\"") {
            return;
        }
        let v: Value = serde_json::from_str(line).unwrap_or_default();
        // One that was sent while Claude was at work.
        let queued = &v["attachment"];
        if let Some(blocks) = queued["prompt"].as_array() {
            return put(queued["source_uuid"].as_str().unwrap_or_default(), images(blocks));
        }
        let Event::User { blocks, uuid, .. } = Event::parse(line) else { return };
        let content = v["message"]["content"].as_array().map(Vec::as_slice).unwrap_or_default();
        let sent = images(content);
        for b in &blocks {
            match b {
                Block::ToolResult(r) => {
                    put(&r.tool_use_id, images(r.content.as_array().map(Vec::as_slice).unwrap_or_default()));
                }
                Block::Text(text) => put(text, sent.clone()),
                _ => {}
            }
        }
        put(uuid.as_deref().unwrap_or_default(), sent);
    })?;
    Ok(found)
}

fn each_line(file: &Path, mut each: impl FnMut(usize, &str)) -> std::io::Result<()> {
    let mut from = BufReader::new(File::open(file)?);
    let mut line = Vec::new();
    for n in 0.. {
        if from.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        each(n, &String::from_utf8_lossy(&line));
        line.clear();
    }
    Ok(())
}

/// How one line of a saved session hangs together with the others.
struct Link {
    line: usize,
    uuid: String,
    parent: Option<String>,
    /// From the user or Claude, in the main conversation.
    talk: bool,
    /// Something the user said, not a tool result.
    said: bool,
}

fn links(file: &Path) -> std::io::Result<Vec<Link>> {
    let mut links: Vec<Link> = Vec::new();
    each_line(file, |line, text| {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        let Some(uuid) = v["uuid"].as_str().map(str::to_owned) else { return };
        let id = |key: &str| v[key].as_str().map(str::to_owned);
        let talk = (v["type"] == "user" || v["type"] == "assistant") && v["isSidechain"] != true;
        let content = &v["message"]["content"];
        let result = content.as_array().is_some_and(|c| c.iter().any(|b| b["type"] == "tool_result"));
        let mut parent = id("parentUuid");
        if parent.is_none() && v["subtype"] == "compact_boundary" {
            // The conversation goes on after it, though the chain starts anew. The line it names can be missing.
            let known = id("logicalParentUuid").filter(|p| links.iter().any(|l| l.uuid == *p));
            parent = known.or_else(|| links.iter().rfind(|l| l.talk).map(|l| l.uuid.clone()));
        }
        links.push(Link { line, uuid, parent, talk, said: talk && v["type"] == "user" && !result });
    })?;
    Ok(links)
}

/// Lines of branches that a rewind left behind. The live branch is the chain back from the last thing said. Many lines
/// beside it still belong to it (results of parallel tool calls), so only what follows a message off the chain is dropped.
fn dropped(links: &[Link], leaf: Option<&str>) -> HashSet<usize> {
    let by: HashMap<&str, &Link> = links.iter().map(|l| (l.uuid.as_str(), l)).collect();
    let up = |l: &Link| l.parent.as_deref().and_then(|p| by.get(p).copied());
    let mut live = HashSet::new();
    let mut at = leaf.and_then(|id| by.get(id).copied()).or_else(|| links.iter().rfind(|l| l.talk));
    while let Some(l) = at
        && live.insert(l.uuid.as_str())
    {
        at = up(l);
    }
    if live.is_empty() {
        return HashSet::new();
    }
    // Parents come first in the file.
    let mut gone: HashSet<&str> = HashSet::new();
    let mut lines = HashSet::new();
    for l in links.iter().filter(|l| !live.contains(l.uuid.as_str())) {
        if l.said || l.parent.as_deref().is_some_and(|p| gone.contains(p)) {
            gone.insert(&l.uuid);
            lines.insert(l.line);
        }
    }
    lines
}

/// The line before this message, where a rewind goes to. `Ok(None)`: it is the first message.
pub fn before(file: &Path, uuid: &str) -> Result<Option<String>, String> {
    let links = links(file).map_err(|e| e.to_string())?;
    let find = |id: &str| links.iter().find(|l| l.uuid == id);
    let parent = find(uuid).ok_or("the message is not in the saved conversation")?.parent.clone();
    let mut at = parent.as_deref().and_then(find);
    for _ in 0..links.len() {
        match at {
            Some(l) if l.talk => return Ok(parent),
            Some(l) => at = l.parent.as_deref().and_then(find),
            None => break,
        }
    }
    Ok(None)
}

/// A saved conversation with the text that was searched for.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub cwd: PathBuf,
    pub id: String,
    pub file: PathBuf,
    pub title: String,
    pub changed: SystemTime,
    /// So many messages have it.
    pub count: usize,
    /// Around the last place.
    pub before: String,
    pub hit: String,
    pub after: String,
}

/// The name of the project for a list.
pub fn short_name(cwd: &Path) -> String {
    cwd.file_name().unwrap_or(cwd.as_os_str()).to_string_lossy().into_owned()
}

/// The saved conversations of a project, or of all, the newest first.
pub fn files(project: Option<&Path>) -> Vec<(PathBuf, SystemTime)> {
    let Some(all) = claude_dir().map(|d| d.join("projects")) else { return Vec::new() };
    let mut files = match project {
        Some(cwd) => jsonl(&all.join(folder_name(cwd))),
        None => fs::read_dir(all).into_iter().flatten().flatten().flat_map(|d| jsonl(&d.path())).collect(),
    };
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    files
}

/// Whether what was said in this conversation has the text; small and capital letters are the same.
pub fn search(file: &Path, changed: SystemTime, text: &str, project: Option<&Path>, stop: &AtomicBool) -> Option<Hit> {
    let wanted = text.to_lowercase();
    // Reading a line as JSON takes long. So first a part of the text that looks the same there.
    let part = wanted.split(['"', '\\', '\n', '\t']).max_by_key(|p| p.len())?;
    let mut from = BufReader::with_capacity(1 << 20, File::open(file).ok()?);
    let (mut line, mut count, mut last) = (Vec::new(), 0, None);
    while !stop.load(Ordering::Relaxed) {
        line.clear();
        if from.read_until(b'\n', &mut line).ok()? == 0 {
            break;
        }
        let said = has(&line, b"\"type\":\"user\"") || has(&line, b"\"type\":\"assistant\"");
        if !said || !has_text(&line, part) {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
        for said in said_in(&v) {
            // Letters may take other room in lower case, so places are counted in letters.
            let lower: Vec<char> = said.chars().map(lower).collect();
            let wanted: Vec<char> = wanted.chars().collect();
            if let Some(at) = lower.windows(wanted.len()).rposition(|w| w == wanted) {
                count += 1;
                last = Some((said.to_owned(), at, wanted.len()));
            }
        }
    }
    let (said, at, len) = last?;
    let cwd = match project {
        Some(cwd) => cwd.to_owned(),
        None => PathBuf::from(first(file, |v| v["cwd"].as_str().map(str::to_owned))?),
    };
    // One whose folder is gone can't be opened.
    if project.is_none() && !cwd.is_dir() {
        return None;
    }
    let letters: Vec<char> = said.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let cut = |from: usize, to: usize| letters[from..to.min(letters.len())].iter().collect::<String>();
    let start = at.saturating_sub(40);
    let before = format!("{}{}", if start > 0 { "…" } else { "" }, cut(start, at));
    Some(Hit {
        cwd,
        id: file.file_stem()?.to_str()?.to_owned(),
        file: file.to_owned(),
        title: title(file)?,
        changed,
        count,
        before,
        hit: cut(at, at + len),
        after: cut(at + len, at + len + 200),
    })
}

/// One letter for one letter.
pub fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn has(line: &[u8], part: &[u8]) -> bool {
    let Some((first, rest)) = part.split_first() else { return true };
    let mut at = 0;
    while let Some(next) = line[at..].iter().position(|b| b == first) {
        at += next + 1;
        if line[at..].starts_with(rest) {
            return true;
        }
    }
    false
}

/// `part` is in lower case.
fn has_text(line: &[u8], part: &str) -> bool {
    if part.is_ascii() {
        let part = part.as_bytes();
        let Some(first) = part.first() else { return true };
        let both = [*first, first.to_ascii_uppercase()];
        let mut at = 0;
        while let Some(next) = line[at..].iter().position(|b| both.contains(b)) {
            at += next;
            if line.len() - at >= part.len() && line[at..at + part.len()].eq_ignore_ascii_case(part) {
                return true;
            }
            at += 1;
        }
        return false;
    }
    String::from_utf8_lossy(line).to_lowercase().contains(part)
}

/// What the owner or Claude said in this line, in the main conversation.
fn said_in(v: &Value) -> Vec<&str> {
    let talk = (v["type"] == "user" || v["type"] == "assistant")
        && v["isSidechain"] != true
        && v["isMeta"] != true
        && v["isCompactSummary"] != true;
    if !talk {
        return Vec::new();
    }
    let content = &v["message"]["content"];
    let blocks = content.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str());
    let all = content.as_str().into_iter().chain(blocks);
    all.filter(|t| !t.trim_start().starts_with('<')).collect()
}

fn jsonl(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|f| Some((f.path(), f.metadata().ok()?.modified().ok()?)))
        .collect()
}

/// Skills that were used in a project: by Claude, its helper agents, or typed by the owner.
pub fn skills_used(cwd: &Path) -> HashSet<String> {
    let Some(dir) = claude_dir().map(|d| d.join("projects").join(folder_name(cwd))) else { return HashSet::new() };
    let sessions = fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path().join("subagents"));
    let files: Vec<PathBuf> = sessions.chain([dir.clone()]).flat_map(|d| jsonl(&d)).map(|f| f.0).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let read = || {
        let mut used = HashSet::new();
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            skills_in(file, &mut used);
        }
        used
    };
    // A big project has some gigabytes of them.
    std::thread::scope(|threads| {
        let all: Vec<_> = (0..4).map(|_| threads.spawn(read)).collect();
        all.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    })
}

fn skills_in(file: &Path, used: &mut HashSet<String>) {
    let Ok(file) = File::open(file) else { return };
    let (mut file, mut line) = (BufReader::with_capacity(1 << 20, file), Vec::new());
    while file.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let text = std::str::from_utf8(&line).unwrap_or_default();
        if (text.contains(r#""name":"Skill""#) || text.contains("<command-name>/"))
            && let Ok(v) = serde_json::from_str::<Value>(text)
        {
            let content = &v["message"]["content"];
            let calls = content.as_array().into_iter().flatten();
            let calls = calls.filter(|b| b["type"] == "tool_use" && b["name"] == "Skill");
            used.extend(calls.filter_map(|b| Some(b["input"]["skill"].as_str()?.trim_start_matches('/').to_owned())));
            let typed = content.as_str().filter(|_| v["type"] == "user").unwrap_or_default();
            let typed = typed.split_once("<command-name>/").and_then(|t| t.1.split_once("</command-name>"));
            used.extend(typed.map(|t| t.0.to_owned()));
        }
        line.clear();
    }
}

/// Claude keeps one small file per running session, but a crash leaves it behind: old ones don't count.
fn open_ids(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|f| serde_json::from_slice::<Value>(&fs::read(f.path()).ok()?).ok())
        .filter(|v| v["pid"].as_u64().is_some_and(|pid| claude_link::is_running(pid as u32)))
        .filter_map(|v| v["sessionId"].as_str().map(str::to_owned))
        .collect()
}

/// First hit in the first lines of the file.
fn first<T>(file: &Path, hit: impl Fn(&Value) -> Option<T>) -> Option<T> {
    let mut head = Vec::new();
    File::open(file).ok()?.take(512 * 1024).read_to_end(&mut head).ok()?;
    String::from_utf8_lossy(&head).lines().find_map(|l| hit(&serde_json::from_str(l).ok()?))
}

/// The last title in the file, else the first thing the user said. `None`: nothing was said.
fn title(file: &Path) -> Option<String> {
    let named = || {
        let mut f = File::open(file).ok()?;
        let len = f.metadata().ok()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(256 * 1024))).ok()?;
        let mut tail = Vec::new();
        f.read_to_end(&mut tail).ok()?;
        let tail = String::from_utf8_lossy(&tail);
        let last = |kind: &str, key: &str| {
            tail.lines().rev().filter(|l| l.contains(kind)).find_map(|l| {
                let v: Value = serde_json::from_str(l).ok()?;
                (v["type"] == kind).then(|| v[key].as_str().map(str::to_owned))?
            })
        };
        last("custom-title", "customTitle").or_else(|| last("ai-title", "aiTitle"))
    };
    let said = || {
        first(file, |v| {
            let content = &v["message"]["content"];
            let blocks = || content.as_array().into_iter().flatten();
            // Pictures come before the text.
            let text = content
                .as_str()
                .or_else(|| blocks().filter_map(|b| b["text"].as_str()).find(|t| !t.starts_with("<bash-")))
                .or_else(|| blocks().any(|b| b["type"] == "image").then_some("Picture"))?;
            let plain = v["type"] == "user" && v["isMeta"] != true && !text.trim_start().starts_with('<');
            plain.then(|| text.trim().lines().next().unwrap_or_default().chars().take(80).collect())
        })
    };
    named().or_else(said)
}
