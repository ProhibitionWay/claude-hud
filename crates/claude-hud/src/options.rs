//! Options Claude takes only when it starts, chosen in the command panel and kept per project. And new worktrees: Claude's own
//! `--worktree` would make another one at each start, so here one is made once and opened as a project.

use crate::{commands::tiles, theme};
use eframe::egui::{
    self, Button, PopupCloseBehavior, RichText, Ui,
    containers::menu::{MenuButton, MenuConfig},
};
use serde_json::{Value, json};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The app gives these itself, or could not talk to Claude with them.
const OURS: [&str; 25] = [
    "-p",
    "--print",
    "--input-format",
    "--output-format",
    "--permission-prompt-tool",
    "--permission-prompts",
    "--settings",
    "-r",
    "--resume",
    "-c",
    "--continue",
    "--session-id",
    "--fork-session",
    "--from-pr",
    "--no-session-persistence",
    "--bg",
    "--background",
    "--cloud",
    "--teleport",
    "--desktop",
    "-w",
    "--worktree",
    "--tmux",
    "-h",
    "-v",
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    pub folders: Vec<String>,
    pub chrome: Option<bool>,
    pub fallback: Option<String>,
    pub agent: Option<String>,
    /// As typed.
    pub other: String,
}

impl Options {
    pub fn read(v: &Value) -> Options {
        let text = |key: &str| v[key].as_str().map(str::to_owned);
        let folders = v["folders"].as_array().into_iter().flatten();
        Options {
            folders: folders.filter_map(|f| f.as_str().map(str::to_owned)).collect(),
            chrome: v["chrome"].as_bool(),
            fallback: text("fallback"),
            agent: text("agent"),
            other: text("other").unwrap_or_default(),
        }
    }

    pub fn written(&self) -> Value {
        json!({"folders": self.folders, "chrome": self.chrome, "fallback": self.fallback, "agent": self.agent,
            "other": self.other})
    }

    pub fn args(&self) -> Vec<String> {
        let mut args: Vec<String> = Vec::new();
        for f in &self.folders {
            args.extend(["--add-dir".into(), f.clone()]);
        }
        if let Some(on) = self.chrome {
            args.push(if on { "--chrome" } else { "--no-chrome" }.into());
        }
        for (flag, value) in [("--fallback-model", &self.fallback), ("--agent", &self.agent)] {
            if let Some(v) = value {
                args.extend([flag.into(), v.clone()]);
            }
        }
        args.extend(typed(&self.other).0);
        args
    }
}

/// The words of a typed line that go to Claude, and those that don't.
pub fn typed(line: &str) -> (Vec<String>, Vec<String>) {
    let (mut words, mut quoted, mut word) = (Vec::new(), false, None::<String>);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            c if c.is_whitespace() && !quoted => words.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    let (mut good, mut refused) = (Vec::new(), Vec::new());
    // What stands before the first option would be a message.
    let mut takes = false;
    for w in words {
        if w.starts_with('-') {
            let name = w.split('=').next().unwrap_or_default();
            takes = !w.trim_start_matches('-').is_empty() && !OURS.contains(&name);
        }
        if takes { good.push(w) } else { refused.push(w) }
    }
    (good, refused)
}

/// What is being typed. It counts with Enter: each change starts Claude again.
#[derive(Default)]
pub struct Draft {
    other: Option<String>,
    worktree: String,
}

#[derive(Debug, PartialEq)]
pub enum Click {
    Set(Options),
    /// Ask for one more folder.
    Folder,
    Worktree(String),
}

const ALL: [(&str, &str); 6] = [
    ("--add-dir", "More folders Claude may work in"),
    ("--chrome", "Claude in Chrome: lets Claude use your browser"),
    ("--fallback-model", "The model to use while yours is busy or not available"),
    ("--agent", "The agent that leads the conversation"),
    ("--worktree", "A copy of the project on a branch of its own, opened as a tab. Without what is not committed"),
    ("Other options", "Any other option of claude, as you would type it in a terminal"),
];

pub fn fits(wanted: &str) -> bool {
    ALL.iter().any(|o| fit(o, wanted))
}

fn fit((name, about): &(&str, &str), wanted: &str) -> bool {
    [name, about].iter().any(|t| t.to_lowercase().contains(wanted)) || "start options".contains(wanted)
}

pub fn show(ui: &mut Ui, info: &Value, now: &Options, draft: &mut Draft, wanted: &str) -> Option<Click> {
    let mut click = None;
    let about = "For every chat in this project. An open one starts again with them once Claude is idle, and goes on.";
    ui.label(RichText::new(about).small().color(theme::dim()));
    let shown: Vec<_> = ALL.iter().filter(|o| fit(o, wanted)).collect();
    tiles(ui, &shown, |ui, (name, about)| {
        let set = match *name {
            "--add-dir" => !now.folders.is_empty(),
            "--chrome" => now.chrome.is_some(),
            "--fallback-model" => now.fallback.is_some(),
            "--agent" => now.agent.is_some(),
            "--worktree" => false,
            _ => !now.other.is_empty(),
        };
        let button = Button::new(*name).selected(set).truncate().min_size(egui::vec2(0.0, 26.0));
        let stays = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let (r, _) = MenuButton::from_button(button).config(stays).ui(ui, |ui| {
            let new = menu(ui, name, info, now, draft);
            if new.is_some() {
                click = new;
                ui.close();
            }
        });
        r.on_hover_text(*about);
    });
    click
}

fn menu(ui: &mut Ui, name: &str, info: &Value, now: &Options, draft: &mut Draft) -> Option<Click> {
    let mut new = now.clone();
    let enter = |ui: &Ui, r: &egui::Response| r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    match name {
        "--add-dir" => {
            new.folders.retain(|f| !ui.button(format!("Remove {f}")).clicked());
            if ui.button("Add a folder…").clicked() {
                return Some(Click::Folder);
            }
        }
        "--chrome" => {
            for (value, text) in [(None, "As Claude is set up"), (Some(true), "On"), (Some(false), "Off")] {
                ui.selectable_value(&mut new.chrome, value, text);
            }
        }
        "--fallback-model" => {
            ui.selectable_value(&mut new.fallback, None, "None");
            for m in info["models"].as_array().into_iter().flatten() {
                if let Some(id) = m["value"].as_str().filter(|id| *id != "default") {
                    let title = m["displayName"].as_str().unwrap_or(id);
                    ui.selectable_value(&mut new.fallback, Some(id.to_owned()), title);
                }
            }
        }
        "--agent" => {
            ui.selectable_value(&mut new.agent, None, "None");
            for a in info["agents"].as_array().into_iter().flatten() {
                if let Some(name) = a["name"].as_str().or(a.as_str()) {
                    ui.selectable_value(&mut new.agent, Some(name.to_owned()), name);
                }
            }
        }
        "--worktree" => {
            let label = ui.label("Name of the worktree and its branch");
            let r = ui.text_edit_singleline(&mut draft.worktree).labelled_by(label.id);
            let named = !clean(&draft.worktree).is_empty();
            let go = ui.add_enabled(named, Button::new("Open in a new tab")).clicked();
            if go || named && enter(ui, &r) {
                return Some(Click::Worktree(std::mem::take(&mut draft.worktree)));
            }
        }
        _ => {
            let text = draft.other.get_or_insert_with(|| now.other.clone());
            let label = ui.label("Options, as in a terminal");
            let field = egui::TextEdit::singleline(text).hint_text("--append-system-prompt \"Be brief\"");
            let r = ui.add(field).labelled_by(label.id);
            let refused = typed(text).1;
            if !refused.is_empty() {
                let text = format!("Not passed on, the app can't work with it: {}", refused.join(" "));
                ui.label(RichText::new(text).small().color(theme::warn()));
            }
            if ui.button("Use them").clicked() || enter(ui, &r) {
                new.other = text.trim().to_owned();
                draft.other = None;
            }
        }
    }
    (new != *now).then_some(Click::Set(new))
}

/// A name that is fine for a folder and a branch.
fn clean(name: &str) -> String {
    let name: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '-' }).collect();
    name.trim_matches('-').to_owned()
}

/// Makes the worktree where Claude makes its own, or finds the one of that name.
pub fn worktree(cwd: &Path, name: &str) -> Result<PathBuf, String> {
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).current_dir(cwd).creation_flags(CREATE_NO_WINDOW).output();
        let out = out.map_err(|e| format!("Git did not start: {e}"))?;
        let text = |t: &[u8]| String::from_utf8_lossy(t).trim().to_owned();
        if out.status.success() { Ok(text(&out.stdout)) } else { Err(text(&out.stderr)) }
    };
    let name = clean(name);
    // The first one is the project itself, also when asked from a worktree.
    let list = git(&["worktree", "list", "--porcelain"])?;
    let main = list.lines().next().and_then(|l| l.strip_prefix("worktree ")).ok_or("Git names no folder")?;
    let folder: PathBuf = Path::new(main).join(".claude").join("worktrees").join(&name).components().collect();
    let known = list.lines().filter_map(|l| l.strip_prefix("worktree "));
    if known.map(Path::new).any(|p| p.components().eq(folder.components())) && folder.is_dir() {
        return Ok(folder);
    }
    git(&["worktree", "add", "-b", &format!("worktree-{name}"), &folder.to_string_lossy()])?;
    Ok(folder)
}
