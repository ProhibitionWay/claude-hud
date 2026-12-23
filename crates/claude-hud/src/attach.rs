//! What goes with a message: `@files`, which Claude reads itself, and pictures.

use claude_media::Attachment;
use eframe::egui;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, VecDeque},
    ops::Range,
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Enough for a big project; a whole disk must not fill the memory.
const MOST: usize = 50_000;

/// One line of the menu above the message field.
pub struct Pick {
    pub line: String,
    /// Replaces this part (bytes) of the message.
    pub put: String,
    pub over: Range<usize>,
}

pub struct Picture {
    pub name: String,
    pub about: String,
    pub preview: egui::TextureHandle,
    /// The picture itself, base64.
    pub data: String,
    media_type: &'static str,
}

impl Picture {
    pub fn new(ctx: &egui::Context, name: String, a: Attachment) -> Picture {
        let preview = egui::ColorImage::from_rgba_unmultiplied(a.preview.0, &a.preview.1);
        Picture {
            about: format!("{name}, sent as {}x{}", a.size.0, a.size.1),
            preview: ctx.load_texture(&name, preview, egui::TextureOptions::LINEAR),
            data: a.base64,
            media_type: a.media_type,
            name,
        }
    }

    /// One that was sent before.
    pub fn again(ctx: &egui::Context, data: String) -> Option<Picture> {
        // How each format begins, in base64.
        let kinds = [("iVBOR", "image/png"), ("/9j/", "image/jpeg"), ("R0lG", "image/gif"), ("UklG", "image/webp")];
        let media_type = kinds.iter().find(|k| data.starts_with(k.0))?.1;
        let (size, rgba) = claude_media::preview(&data, 160).ok()?;
        let preview = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
        let name = "Earlier picture".to_owned();
        let preview = ctx.load_texture(&name, preview, egui::TextureOptions::LINEAR);
        Some(Picture { about: name.clone(), name, preview, data, media_type })
    }

    fn block(&self) -> Value {
        claude_link::request::image_block(self.media_type, &self.data)
    }
}

/// The message as Claude takes it. `shells`: commands the owner ran before it. They come last, so that the
/// conversation gets its title from what the owner wrote.
pub fn content(text: &str, pictures: &[Picture], shells: &[String]) -> Value {
    if pictures.is_empty() && shells.is_empty() {
        return json!(text);
    }
    let block = |text: &str| json!({"type": "text", "text": text});
    let text = (!text.is_empty()).then(|| block(text));
    pictures.iter().map(Picture::block).chain(text).chain(shells.iter().map(|s| block(s))).collect()
}

/// How a file is mentioned.
pub fn written(path: &str) -> String {
    if path.contains(char::is_whitespace) { format!("@\"{path}\"") } else { format!("@{path}") }
}

/// The `@file` being typed at the cursor (in characters): where it stands (in bytes) and what to look for.
pub fn mention(text: &str, cursor: Option<usize>) -> Option<(Range<usize>, String)> {
    let cursor = cursor.and_then(|c| text.char_indices().nth(c)).map_or(text.len(), |c| c.0);
    let (before, after) = text.split_at(cursor);
    before.rmatch_indices('@').find_map(|(at, _)| {
        if before[..at].ends_with(|c: char| !c.is_whitespace() && c != '(') {
            return None; // an e-mail address
        }
        let typed = &before[at + 1..];
        let (typed, end) = match typed.strip_prefix('"') {
            Some(quoted) => (quoted, cursor),
            None => (typed, cursor + after.find(char::is_whitespace).unwrap_or(after.len())),
        };
        let quoted = before[at + 1..].starts_with('"');
        let over = |c: char| if quoted { c == '"' || c == '\n' } else { c.is_whitespace() };
        (!typed.contains(over)).then(|| (at..end, typed.replace('\\', "/")))
    })
}

/// Agents that fit, as they are mentioned (`agent-Explore`), and what they do.
pub fn agents(info: &Value, query: &str) -> Vec<(String, String)> {
    let query = query.to_lowercase();
    let all = info["agents"].as_array().into_iter().flatten().filter_map(|a| {
        let about = a["description"].as_str().unwrap_or_default().lines().next().unwrap_or_default();
        Some((format!("agent-{}", a["name"].as_str()?), about.to_owned()))
    });
    all.filter(|a| a.0.to_lowercase().contains(&query)).collect()
}

/// The best ones first: the name counts more than the folders, near more than deep.
pub fn matching(files: &[String], query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    let mut found: Vec<_> = files
        .iter()
        .filter_map(|f| {
            let path = f.to_lowercase();
            let whole = path.trim_end_matches('/');
            let name = whole.rsplit('/').next().unwrap_or(whole);
            let rank = match () {
                () if path == query || whole == query => 0,
                () if name.starts_with(&query) => 1,
                () if name.contains(&query) => 2,
                () if path.contains(&query) => 3,
                () => return None,
            };
            Some((rank, whole.matches('/').count(), f.len(), f))
        })
        .collect();
    found.sort();
    found.into_iter().take(30).map(|f| f.3.clone()).collect()
}

/// Files and folders (these end in `/`) of a project, without what git ignores.
pub fn files(cwd: &Path) -> Vec<String> {
    let files = git(cwd).unwrap_or_else(|| walk(cwd));
    let mut folders = BTreeSet::new();
    for f in &files {
        // Longest first: once one is known, so are those around it.
        for (at, _) in f.rmatch_indices('/') {
            if !folders.insert(f[..=at].to_owned()) {
                break;
            }
        }
    }
    folders.into_iter().chain(files).collect()
}

fn git(cwd: &Path) -> Option<Vec<String>> {
    let out = Command::new("git")
        .args(["-c", "core.fsmonitor=false", "ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .current_dir(cwd)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let list = String::from_utf8_lossy(&out.stdout);
    let list = list.split('\0').filter(|f| !f.is_empty()).take(MOST).map(str::to_owned);
    out.status.success().then(|| list.collect())
}

/// Near files first, so a huge folder still gives the useful ones.
fn walk(cwd: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = VecDeque::from([(cwd.to_owned(), String::new())]);
    let mut seen = 0;
    while let Some((dir, prefix)) = folders.pop_front() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MOST {
                return files;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            // Links are neither: they could lead in a circle.
            match entry.file_type() {
                Ok(t) if t.is_file() => files.push(format!("{prefix}{name}")),
                Ok(t) if t.is_dir() && !name.starts_with('.') && name != "node_modules" => {
                    folders.push_back((entry.path(), format!("{prefix}{name}/")));
                }
                _ => {}
            }
        }
    }
    files
}
