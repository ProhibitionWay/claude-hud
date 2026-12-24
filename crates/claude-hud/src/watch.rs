//! A look at what works in the background: the output of a command, the steps of an agent. It only reads the files Claude writes.

use crate::{
    chat::{self, Task},
    history, theme,
};
use eframe::egui::{self, Align2, Key, Modifiers, RichText, ScrollArea, Ui};
use serde_json::Value;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// So often the file is read again, and so much of its end.
const AGAIN: Duration = Duration::from_millis(500);
const END: u64 = 64 * 1024;
/// The steps of an agent carry whole files, so more of it is needed.
const END_OF_STEPS: u64 = 1024 * 1024;

pub struct Watch {
    pub id: String,
    about: String,
    agent: bool,
    file: Option<PathBuf>,
    size: u64,
    pub text: String,
    read: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum Click {
    Close,
    Stop,
}

impl Watch {
    pub fn new(task: &Task) -> Watch {
        let agent = task.kind.contains("agent");
        let (id, about) = (task.id.clone(), task.about.clone());
        Watch { id, about, agent, file: None, size: 0, text: String::new(), read: None }
    }

    /// Reads the file again, if it is time. `session`: the conversation the work belongs to.
    pub fn read(&mut self, cwd: &Path, session: Option<&str>) {
        if self.read.is_some_and(|t| t.elapsed() < AGAIN) {
            return;
        }
        self.read = Some(Instant::now());
        if self.file.is_none() {
            let Some(session) = session else { return };
            self.file =
                if self.agent { history::steps_of(cwd, session, &self.id) } else { output_of(session, &self.id) };
        }
        let Some(file) = &self.file else { return };
        // Gone once Claude has cleaned up: what was read stays.
        let Ok(size) = file.metadata().map(|m| m.len()) else { return };
        if size != self.size
            && let Ok(text) = end(file, if self.agent { END_OF_STEPS } else { END })
        {
            self.size = size;
            self.text = if self.agent { steps(&text) } else { plain(&text) };
        }
    }

    pub fn show(&mut self, ui: &mut Ui, running: bool, stopping: bool) -> Option<Click> {
        let mut click = None;
        let mut open = true;
        let room = ui.ctx().content_rect().size();
        let size = egui::vec2((room.x * 0.7).min(1100.0), (room.y * 0.6).min(700.0));
        let title = if self.agent { "Helper agent" } else { "Background command" };
        let window = egui::Window::new(title).open(&mut open).collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.set_width(size.x);
            ui.horizontal(|ui| {
                let state = if running { ("Running", theme::accent()) } else { ("Ended", theme::dim()) };
                ui.label(RichText::new(state.0).color(state.1));
                if running && ui.add_enabled(!stopping, egui::Button::new("Stop it")).clicked() {
                    click = Some(Click::Stop);
                }
                if ui.add_enabled(!self.text.is_empty(), egui::Button::new("Copy")).clicked() {
                    ui.ctx().copy_text(self.text.clone());
                }
                ui.add(egui::Label::new(&self.about).truncate()).on_hover_text(&self.about);
            });
            ui.separator();
            let area = ScrollArea::vertical().id_salt(("watch", &self.id)).auto_shrink(false).stick_to_bottom(true);
            area.max_height(size.y).show(ui, |ui| {
                if self.text.is_empty() {
                    ui.label(RichText::new("No output yet").color(theme::dim()));
                } else {
                    ui.add(egui::Label::new(RichText::new(&self.text).monospace()).wrap());
                }
            });
        });
        if running {
            ui.ctx().request_repaint_after(AGAIN);
        }
        let escape = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if !open || escape { Some(Click::Close) } else { click }
    }
}

/// Where Claude writes what a command in the background says: `<temp>/claude/<project>/<session>/tasks/<task>.output`.
fn output_of(session: &str, task: &str) -> Option<PathBuf> {
    let projects = std::env::temp_dir().join("claude").read_dir().ok()?;
    let file = Path::new(session).join("tasks").join(format!("{task}.output"));
    projects.flatten().map(|d| d.path().join(&file)).find(|f| f.is_file())
}

fn end(file: &Path, most: u64) -> std::io::Result<String> {
    let mut f = File::open(file)?;
    let from = f.metadata()?.len().saturating_sub(most);
    f.seek(SeekFrom::Start(from))?;
    let mut all = Vec::new();
    f.take(most).read_to_end(&mut all)?;
    let text = String::from_utf8_lossy(&all);
    // The first line is cut.
    Ok(if from > 0 { text.split_once('\n').map_or("", |t| t.1).to_owned() } else { text.into_owned() })
}

/// Without colours, and of a line that was written over again and again, such as progress, only its last state.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        match c {
            '\u{1b}' => match letters.next() {
                Some('[') => while letters.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
                Some(']') => {
                    // A title or a link: up to the bell or `ESC \`.
                    while let Some(c) = letters.next() {
                        if c == '\u{7}' || c == '\u{1b}' && letters.next_if_eq(&'\\').is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if letters.peek() == Some(&'\n') => {}
            '\r' => out.truncate(out.rfind('\n').map_or(0, |at| at + 1)),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim_end().to_owned()
}

/// What an agent said and used, a line for each step.
pub fn steps(lines: &str) -> String {
    let mut all = Vec::new();
    for v in lines.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if v["type"] != "assistant" {
            continue;
        }
        for b in v["message"]["content"].as_array().into_iter().flatten() {
            match b["type"].as_str() {
                Some("text") => all.extend(b["text"].as_str().map(|t| t.trim().to_owned())),
                Some("tool_use") => {
                    let name = b["name"].as_str().unwrap_or("?");
                    all.push(format!("> {name}  {}", chat::summary(&b["input"])).trim_end().to_owned());
                }
                _ => {}
            }
        }
    }
    all.join("\n")
}
