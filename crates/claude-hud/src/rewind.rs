//! Going back to an earlier message, and the list of work in the background: what they show. `app.rs` acts on it.

use crate::{chat::Task, theme};
use eframe::egui::{self, RichText, ScrollArea, Ui};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// The owner thinks about going back to before this message.
pub struct Rewind {
    /// Its place in the chat.
    pub index: usize,
    pub uuid: String,
    pub text: String,
    /// Request that asks which files would change, then the one that puts them back.
    pub request: Option<String>,
    pub files: Files,
    /// The files are being put back; the conversation follows if this is set.
    pub then_talk: bool,
}

#[derive(Debug, PartialEq)]
pub enum Files {
    Asking,
    /// Paths, lines added and removed by going back.
    Change(Vec<String>, u64, u64),
    /// Why there is nothing to put back.
    None(String),
    PuttingBack,
}

impl Files {
    /// Claude's answer to the dry run.
    pub fn read(answer: &Result<Value, String>) -> Files {
        let v = match answer {
            Ok(v) => v,
            Err(e) => return Files::None(format!("Files can't be put back: {e}")),
        };
        if v["canRewind"] == false {
            let why = v["error"].as_str().unwrap_or("Claude kept no copy");
            return Files::None(format!("Files can't be put back: {why}"));
        }
        let paths: Vec<String> =
            v["filesChanged"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_owned)).collect();
        if paths.is_empty() {
            return Files::None("Claude's editing tools changed no files since then.".into());
        }
        Files::Change(paths, v["insertions"].as_u64().unwrap_or(0), v["deletions"].as_u64().unwrap_or(0))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Both,
    Talk,
    Files,
    Cancel,
}

pub fn panel(ui: &mut Ui, r: &Rewind, tasks: usize) -> Option<Choice> {
    let mut choice = None;
    egui::Frame::new()
        .fill(theme::card())
        .stroke(egui::Stroke::new(1.0, theme::warn()))
        .corner_radius(3)
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Go back to before this message?").heading().color(theme::warn()));
            let first = r.text.lines().next().unwrap_or_default();
            ui.add(egui::Label::new(RichText::new(first).color(theme::dim())).truncate());
            match &r.files {
                Files::Asking => drop(ui.label("Looking which files changed…")),
                Files::PuttingBack => drop(ui.label("Putting the files back…")),
                Files::None(why) => drop(ui.label(why)),
                Files::Change(paths, plus, minus) => {
                    ui.label(format!("Files that would change (+{plus} -{minus} lines):"));
                    ScrollArea::vertical().id_salt("rewind files").max_height(110.0).show(ui, |ui| {
                        for p in paths {
                            ui.add(egui::Label::new(RichText::new(p).small()).truncate()).on_hover_text(p);
                        }
                    });
                    let about = "Changes made by commands, or by hand to other files, stay as they are.";
                    ui.label(RichText::new(about).small().color(theme::dim()));
                }
            }
            if tasks > 0 {
                ui.label(
                    RichText::new("Going back in the conversation ends the work in the background.")
                        .color(theme::warn()),
                );
            }
            if r.files == Files::PuttingBack {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                let mut button = |text: &str, about: &str, what| {
                    if ui.button(text).on_hover_text(about).clicked() {
                        choice = Some(what);
                    }
                };
                let changes = matches!(r.files, Files::Change(..));
                if changes {
                    button(
                        "Conversation and files",
                        "Claude forgets what came after, and the files go back",
                        Choice::Both,
                    );
                }
                button("Conversation only", "Claude forgets what came after, the files stay as they are", Choice::Talk);
                if changes {
                    button("Files only", "The files go back, Claude still knows what was said", Choice::Files);
                }
                button("Cancel", "Esc", Choice::Cancel);
            });
        });
    if r.files != Files::PuttingBack && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        choice = Some(Choice::Cancel);
    }
    choice
}

/// Work in the background, one row each. Gives the id of the one to stop.
/// What was clicked in the list of what runs in the background, with the id of the task.
pub enum Click {
    Stop(String),
    Show(String),
}

pub fn tasks(ui: &mut Ui, tasks: &[Task]) -> Option<Click> {
    let mut stop = None;
    if tasks.is_empty() {
        return stop;
    }
    let title = RichText::new(format!("{} in the background", tasks.len())).color(theme::dim());
    egui::CollapsingHeader::new(title).id_salt("tasks").default_open(true).show(ui, |ui| {
        ScrollArea::vertical().id_salt("task rows").max_height(110.0).show(ui, |ui| {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            for t in tasks {
                ui.horizontal(|ui| {
                    let name = format!("Stop {}", t.about);
                    let r = ui.add_enabled(!t.stopping, egui::Button::new("Stop").small()).on_hover_text(&t.kind);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !t.stopping, &name));
                    if r.clicked() {
                        stop = Some(Click::Stop(t.id.clone()));
                    }
                    if let Some(start) = t.started {
                        let s = now.saturating_sub(start) / 1000;
                        ui.label(RichText::new(format!("{}:{:02}", s / 60, s % 60)).monospace().color(theme::dim()));
                    }
                    let r = ui.add(egui::Button::new(&t.about).frame(false).truncate());
                    if r.on_hover_text(format!("{}\nClick to see what it does", t.about)).clicked() {
                        stop = Some(Click::Show(t.id.clone()));
                    }
                });
            }
        });
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    stop
}
