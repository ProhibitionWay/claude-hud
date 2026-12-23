//! Reads the sessions Claude saved in `~/.claude/projects`. Read only.

use crate::chat::Chat;
use serde_json::Value;
use std::{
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

/// The session a running Claude has open now, and whether it is working.
pub fn running(pid: u32) -> Option<(String, bool)> {
    let file = claude_dir()?.join("sessions").join(format!("{pid}.json"));
    let v: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    Some((v["sessionId"].as_str()?.to_owned(), v["status"] == "busy"))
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
            (cwd.is_dir() && !cwd.starts_with(&temp)).then_some((changed, cwd))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.dedup_by(|a, b| a.1 == b.1);
    found.into_iter().map(|f| f.1).collect()
}

pub fn load(file: &Path) -> std::io::Result<Chat> {
    let mut chat = Chat::default();
    let mut from = BufReader::new(File::open(file)?);
    let mut line = Vec::new();
    while from.read_until(b'\n', &mut line)? > 0 {
        chat.apply_saved(&String::from_utf8_lossy(&line));
        line.clear();
    }
    Ok(chat)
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
                .or_else(|| blocks().find_map(|b| b["text"].as_str()))
                .or_else(|| blocks().any(|b| b["type"] == "image").then_some("Picture"))?;
            let plain = v["type"] == "user" && v["isMeta"] != true && !text.trim_start().starts_with('<');
            plain.then(|| text.trim().lines().next().unwrap_or_default().chars().take(80).collect())
        })
    };
    named().or_else(said)
}
