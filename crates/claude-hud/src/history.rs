//! Reads the sessions Claude saved in `~/.claude/projects`. Read only.

use crate::chat::Chat;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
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

fn claude_dir() -> Option<PathBuf> {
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
    let mut found: Vec<Saved> = jsonl(&claude.join("projects").join(folder_name(cwd)))
        .into_iter()
        .filter_map(|(file, changed)| {
            let id = file.file_stem()?.to_str()?.to_owned();
            let title = title(&file)?;
            Some(Saved { open_elsewhere: open.contains(&id), id, title, file, changed })
        })
        .collect();
    found.sort_by_key(|s| std::cmp::Reverse(s.changed));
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
    let temp = std::env::temp_dir();
    let mut found: Vec<(SystemTime, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|d| {
            let (file, changed) = jsonl(&d.path()).into_iter().max_by_key(|f| f.1)?;
            let cwd = PathBuf::from(first(&file, |v| v["cwd"].as_str().map(str::to_owned))?);
            (is_project(&cwd, &temp) && cwd.is_dir()).then_some((changed, cwd))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|f| f.1).collect()
}

pub fn load(file: &Path) -> std::io::Result<Chat> {
    load_until(file, u64::MAX, None)
}

/// As it was when the file had this size. `leaf`: the owner had gone back to this line then.
pub fn load_until(file: &Path, bytes: u64, leaf: Option<&str>) -> std::io::Result<Chat> {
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
        }
    })?;
    Ok(chat)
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

fn jsonl(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|f| Some((f.path(), f.metadata().ok()?.modified().ok()?)))
        .collect()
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
