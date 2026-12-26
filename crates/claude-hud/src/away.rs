//! What happened while the owner was away: a few lines above the message field when they are back. It comes from the
//! conversation itself, so nothing is asked of Claude.

use crate::{
    autorun,
    chat::{self, Chat, Item, Tool},
    theme,
};
use eframe::egui::{self, RichText, Ui};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

/// Shorter than this is no absence, and with fewer steps there is nothing to sum up.
const AWAY: Duration = Duration::from_secs(600);
const STEPS: usize = 3;
/// So many commits are named.
const NAMED: usize = 4;

/// When the owner last did something here, and what they had before them then.
pub struct Seen {
    pub at: Instant,
    generation: u64,
    items: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub about: &'static str,
    pub text: String,
    /// All of it, under the mouse.
    more: String,
}

impl Seen {
    /// So many items came before the others, or went from there.
    pub fn moved(&mut self, by: isize) {
        self.items = self.items.saturating_add_signed(by);
    }

    pub fn now(generation: u64, chat: &Chat) -> Seen {
        Seen { at: Instant::now(), generation, items: chat.items.len() }
    }

    /// What to tell somebody who is back now.
    pub fn since(&self, generation: u64, chat: &Chat) -> Option<Vec<Line>> {
        let gone = self.at.elapsed();
        if gone < AWAY {
            return None;
        }
        // Another one took over in the meantime: all of it is new.
        let from = if self.generation == generation { self.items.min(chat.items.len()) } else { 0 };
        tell(chat, &chat.items[from..], gone)
    }
}

fn tell(chat: &Chat, new: &[Item], gone: Duration) -> Option<Vec<Line>> {
    let tools: Vec<&Tool> = new.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None }).collect();
    if tools.len() < STEPS {
        return None;
    }
    let good = |t: &&&Tool| t.result.as_ref().is_some_and(|r| !r.is_error);
    let bad = |t: &&&Tool| t.result.as_ref().is_some_and(|r| r.is_error);
    let changes = |t: &&&Tool| ["Write", "Edit", "MultiEdit", "NotebookEdit"].contains(&t.name.as_str());
    let path = |t: &&Tool| ["file_path", "notebook_path"].iter().find_map(|k| t.input[*k].as_str().map(str::to_owned));
    let files: BTreeSet<String> = tools.iter().filter(good).filter(changes).filter_map(path).collect();
    let commits: Vec<String> =
        tools.iter().filter(good).filter_map(|t| commit(t.input["command"].as_str().unwrap_or_default())).collect();
    let failed: Vec<String> =
        tools.iter().filter(bad).map(|t| format!("{}  {}", t.name, chat::summary(&t.input))).collect();
    let errors: Vec<String> = new
        .iter()
        .filter_map(|i| if let Item::Note { text, error: true } = i { Some(text.clone()) } else { None })
        .collect();

    let mut lines = Vec::new();
    let mut add = |about, text: String, more: String| lines.push(Line { about, text, more });
    let mut done = vec![count(tools.len(), "step")];
    if !files.is_empty() {
        done.push(format!("{} changed", count(files.len(), "file")));
    }
    if !commits.is_empty() {
        done.push(count(commits.len(), "commit"));
    }
    add("Done", done.join(", "), files.into_iter().collect::<Vec<_>>().join("\n"));
    if !commits.is_empty() {
        let first = commits.len().saturating_sub(NAMED);
        let named: Vec<&str> = commits[first..].iter().map(String::as_str).filter(|c| !c.is_empty()).collect();
        if !named.is_empty() {
            add("Commits", named.join("  ·  "), commits.join("\n"));
        }
    }
    if !failed.is_empty() || !errors.is_empty() {
        let mut parts = Vec::new();
        if !failed.is_empty() {
            parts.push(format!("{} failed on the way", count(failed.len(), "step")));
        }
        parts.extend(errors.last().map(|e| e.lines().next().unwrap_or_default().to_owned()));
        add("Failed", parts.join("  ·  "), failed.into_iter().chain(errors).collect::<Vec<_>>().join("\n"));
    }
    let saved = chat.auto.saved();
    let mut open = Vec::new();
    match () {
        () if chat.ended => open.push("Claude has ended".to_owned()),
        () if !chat.asks.is_empty() => open.push("Claude asks you something".into()),
        () if chat.needs_owner() => open.push("Claude waits for a word from you".into()),
        () if chat.busy => open.push("Claude is still at work".into()),
        () if chat.auto.stands() => open.push("Auto-Run stands still".into()),
        () if !chat.tasks.is_empty() => open.push("something still runs in the background".into()),
        () => {}
    }
    if !saved.is_empty() {
        open.push(format!("{} for later", count(saved.len(), "question")));
    }
    if !open.is_empty() {
        add("Open", open.join(", "), saved.join("\n"));
    }
    let said = new.iter().rev().find_map(|i| if let Item::Text(t) = i { Some(t.trim()) } else { None });
    if let Some(said) = said.filter(|t| !t.is_empty()) {
        // Not what is meant for the app.
        let own = |l: &&str| !l.trim().is_empty() && !l.contains("ASK LATER:") && !l.contains("AUTO-RUN ");
        let line = said.lines().find(own).unwrap_or_default().trim_start_matches(['#', '*', ' ']).replace("**", "");
        add("Last", line, said.chars().take(1500).collect());
    }
    lines.insert(0, Line { about: "Away", text: autorun::time(gone), more: String::new() });
    Some(lines)
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// The first line of its message if this command commits. Empty: the message is not in it.
pub fn commit(command: &str) -> Option<String> {
    let at = ["git commit", "hg commit"].iter().find_map(|c| command.find(c))?;
    let rest = &command[at..];
    let rest = rest.split_once("-m ").or_else(|| rest.split_once("m \""));
    let Some((_, message)) = rest else { return Some(String::new()) };
    // A here-document begins on the next line.
    let begins = ["$(cat <<", "@'", "@\""].iter().any(|h| message.trim_start_matches('"').starts_with(h));
    let message = if begins { message.split_once('\n').map_or("", |m| m.1) } else { message };
    let message = message.trim_start();
    let end = message.chars().next().filter(|c| !begins && ['"', '\''].contains(c));
    let message = end.map_or(message, |c| message[1..].split(c).next().unwrap_or_default());
    Some(message.lines().next().unwrap_or_default().trim().to_owned())
}

/// Returns whether the owner has read it.
pub fn show(ui: &mut Ui, lines: &[Line]) -> bool {
    let mut read = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new("While you were away").color(theme::accent()));
        read = ui.button("OK").clicked();
    });
    egui::Grid::new("away").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        for line in lines {
            ui.label(RichText::new(line.about).color(theme::dim()));
            let r = ui.add(egui::Label::new(&line.text).truncate());
            if !line.more.is_empty() {
                r.on_hover_text(&line.more);
            }
            ui.end_row();
        }
    });
    read
}
