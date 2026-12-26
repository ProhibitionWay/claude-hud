//! Search: in the conversation on screen, in the project, or in everything Claude has saved. Nothing is written or sent.

use crate::{
    chat::Item,
    history::{self, Hit},
    theme,
};
use eframe::egui::{self, Key, Modifiers, RichText, ScrollArea, Sense, TextStyle, Ui, vec2};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Typing pauses this long before the saved conversations are searched.
const PAUSE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Chat,
    Project,
    All,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Chat, Scope::Project, Scope::All];

    pub fn name(self) -> &'static str {
        match self {
            Scope::Chat => "This chat",
            Scope::Project => "This project",
            Scope::All => "All projects",
        }
    }
}

/// Stops the search when it is dropped.
struct Search {
    id: u64,
    stop: Arc<AtomicBool>,
    text: String,
    scope: Scope,
    done: bool,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the app has to do.
#[derive(Debug, PartialEq)]
pub enum Do {
    Close,
    /// Look through the saved conversations.
    Look,
    /// Show or hide the list of chats in the side panel.
    List,
    /// Load what is not in memory of this conversation.
    Earlier,
}

#[derive(Default)]
pub struct Find {
    pub text: String,
    pub scope: Scope,
    want_focus: bool,
    focused: bool,
    typed: Option<Instant>,
    /// What `hits` was made of: the text, the conversation and its length.
    made: Option<(String, u64, usize)>,
    /// The items with the text, once for each time it is there, and how far down in the item.
    hits: Vec<(usize, f32)>,
    at: usize,
    /// The conversation has to go to the hit.
    jump: bool,
    /// Opened from the list: goes to its last hit as soon as it is loaded.
    opened: bool,
    /// This conversation is open in another program.
    refused: Option<String>,
    search: Option<Search>,
    found: Vec<Hit>,
    last_id: u64,
}

/// What is searched in an item.
fn text(item: &Item) -> &str {
    match item {
        Item::User { text, .. } | Item::Text(text) => text,
        Item::Shell(s) => &s.command,
        _ => "",
    }
}

impl Find {
    pub fn open(&mut self) {
        self.want_focus = true;
    }

    /// The conversation that is now loading came from the list.
    pub fn go_in(&mut self, text: String) {
        *self = Find { text, opened: true, last_id: self.last_id, ..Find::default() };
    }

    /// Looks again if anything has changed.
    pub fn read(&mut self, items: &[Item], generation: u64) {
        let now = (self.text.trim().to_lowercase(), generation, items.len());
        if self.made.as_ref() == Some(&now) {
            return;
        }
        let typed = self.made.as_ref().is_none_or(|m| m.0 != now.0);
        self.hits.clear();
        if !now.0.is_empty() {
            for (i, item) in items.iter().enumerate() {
                let all = text(item).to_lowercase();
                let part = |at: usize| at as f32 / all.len().max(1) as f32;
                self.hits.extend(all.match_indices(&now.0).map(|(at, _)| (i, part(at))));
            }
        }
        // The newest is what one looks for most.
        if typed || self.opened && !self.hits.is_empty() {
            self.at = self.hits.len().saturating_sub(1);
            self.jump = !self.hits.is_empty();
            // While it still loads there is nothing to go to.
            self.opened &= self.hits.is_empty();
        }
        self.at = self.at.min(self.hits.len().saturating_sub(1));
        self.made = Some(now);
    }

    /// More of the conversation is there: goes to the newest hit again.
    pub fn again(&mut self) {
        self.made = None;
    }

    pub fn step(&mut self, by: i32) {
        if !self.hits.is_empty() {
            self.at = (self.at as i32 + by).rem_euclid(self.hits.len() as i32) as usize;
            self.jump = true;
        }
    }

    /// The item with the hit that is shown, and how far down in it.
    pub fn current(&self) -> Option<(usize, f32)> {
        self.hits.get(self.at).copied().filter(|_| self.scope == Scope::Chat)
    }

    pub fn take_jump(&mut self) -> Option<(usize, f32)> {
        std::mem::take(&mut self.jump).then(|| self.current()).flatten()
    }

    #[cfg(test)]
    pub fn count(&self) -> (usize, usize) {
        (self.at, self.hits.len())
    }

    #[cfg(test)]
    pub fn found(&self) -> &[Hit] {
        &self.found
    }

    pub fn refuse(&mut self, id: &str) {
        self.refused = Some(id.to_owned());
    }

    /// It could not be opened, because another program has it.
    pub fn refused(&self, id: &str) -> bool {
        self.refused.as_deref() == Some(id)
    }

    #[cfg(test)]
    pub fn is_done(&self) -> bool {
        self.search.as_ref().is_some_and(|s| s.done)
    }

    /// Starts a search; what an earlier one still finds is not wanted any more. Returns its number and its brake.
    pub fn start(&mut self) -> (u64, Arc<AtomicBool>) {
        self.last_id += 1;
        self.typed = None;
        self.found.clear();
        let stop = Arc::new(AtomicBool::new(false));
        let text = self.text.trim().to_owned();
        self.search = Some(Search { id: self.last_id, stop: stop.clone(), text, scope: self.scope, done: false });
        (self.last_id, stop)
    }

    /// `None`: all are looked through.
    pub fn take(&mut self, id: u64, hit: Option<Hit>) {
        let Some(search) = self.search.as_mut().filter(|s| s.id == id) else { return };
        match hit {
            Some(hit) => {
                let at = self.found.partition_point(|h| h.changed >= hit.changed);
                self.found.insert(at, hit);
            }
            None => search.done = true,
        }
    }

    /// The row above the conversation. `list`: the side panel lists the chats.
    /// `earlier`: a part of the conversation is not in memory.
    pub fn bar(&mut self, ui: &mut Ui, list: bool, earlier: bool) -> Option<Do> {
        let mut what = None;
        // Before the message field, where Escape stops Claude.
        if self.focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            return Some(Do::Close);
        }
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.text).hint_text("Search").desired_width(260.0);
            let r = ui.add(field.return_key(None));
            if std::mem::take(&mut self.want_focus) {
                r.request_focus();
            }
            self.focused = r.has_focus();
            if r.changed() {
                self.typed = Some(Instant::now());
            }
            for scope in Scope::ALL {
                if ui.selectable_label(self.scope == scope, scope.name()).clicked() && self.scope != scope {
                    self.scope = scope;
                    self.typed = Some(Instant::now());
                    self.want_focus = true;
                }
            }
            let key = |m| ui.input_mut(|i| i.consume_key(m, Key::Enter));
            let back = self.focused && key(Modifiers::SHIFT);
            let on = self.focused && key(Modifiers::NONE);
            if self.scope == Scope::Chat {
                let count = match (self.text.trim().is_empty(), self.hits.len()) {
                    (true, _) => String::new(),
                    (_, 0) => "Not in this chat".into(),
                    (_, n) => format!("{} of {n}", self.at + 1),
                };
                let any = !self.hits.is_empty();
                let up = ui.add_enabled(any, egui::Button::new("⏶")).on_hover_text("Earlier (Enter)");
                up.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, any, "Earlier"));
                let down = ui.add_enabled(any, egui::Button::new("⏷")).on_hover_text("Later (Shift+Enter)");
                down.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, any, "Later"));
                ui.label(RichText::new(count).color(theme::dim()));
                if earlier && !self.text.trim().is_empty() {
                    let about = "The older part of this conversation is not in memory. A click loads all of it and searches there too";
                    if ui.button("Earlier messages too").on_hover_text(about).clicked() {
                        what = Some(Do::Earlier);
                    }
                }
                // Else the next Escape would not close the search but stop Claude.
                self.want_focus |= up.clicked() || down.clicked();
                if up.clicked() || on {
                    self.step(-1);
                } else if down.clicked() || back {
                    self.step(1);
                }
            } else {
                let text = self.text.trim();
                let new = self.search.as_ref().is_none_or(|s| s.text != text || s.scope != self.scope);
                // One letter is everywhere.
                let enough = text.chars().count() > 1;
                if new && enough {
                    let waits = self.typed.map_or(Duration::ZERO, |t| PAUSE.saturating_sub(t.elapsed()));
                    if waits.is_zero() || on {
                        what = Some(Do::Look);
                    } else {
                        ui.ctx().request_repaint_after(waits);
                    }
                } else if new {
                    self.search = None;
                    self.found.clear();
                }
                match &self.search {
                    Some(s) if !s.done => {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label(RichText::new(format!("{} so far", self.found.len())).color(theme::dim()));
                    }
                    Some(_) => {
                        let text = match self.found.len() {
                            0 => "Nothing found".into(),
                            1 => "1 chat".into(),
                            n => format!("{n} chats"),
                        };
                        ui.label(RichText::new(text).color(theme::dim()));
                    }
                    None => {}
                }
            }
            ui.separator();
            let r = ui.add(egui::Button::new("Chat list").selected(list));
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, list, "Chat list"));
            let about = if list {
                "Hide the chats of this project in the side panel"
            } else {
                "Show the chats of this project in the side panel"
            };
            if r.on_hover_text(about).clicked() {
                what = Some(Do::List);
                self.want_focus = true;
            }
            let x = ui.button("✖").on_hover_text("Close (Esc)");
            x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close the search"));
            if x.clicked() {
                what = Some(Do::Close);
            }
        });
        what
    }

    /// The chats that were found, the newest first. Returns the one that was clicked.
    pub fn list(&self, ui: &mut Ui) -> Option<Hit> {
        let mut click = None;
        let line = ui.text_style_height(&TextStyle::Body);
        let area = ScrollArea::vertical().id_salt("found").auto_shrink(false);
        area.show_rows(ui, 2.0 * line + 14.0, self.found.len(), |ui, rows| {
            for hit in &self.found[rows] {
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0 * line + 14.0), Sense::click());
                let project = history::short_name(&hit.cwd);
                let name =
                    if self.scope == Scope::All { format!("{project}: {}", hit.title) } else { hit.title.clone() };
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                if r.hovered() {
                    ui.painter().rect_filled(rect, 3.0, ui.visuals().widgets.hovered.bg_fill);
                }
                let place = egui::Rect::from_min_max(rect.min + vec2(8.0, 5.0), rect.max - vec2(8.0, 5.0));
                let mut own = ui.new_child(egui::UiBuilder::new().max_rect(place));
                own.spacing_mut().item_spacing.y = 4.0;
                let age = crate::app::ago(hit.changed);
                let times = if hit.count == 1 { String::new() } else { format!("  ·  {} times", hit.count) };
                let mut job = egui::text::LayoutJob::default();
                let font = TextStyle::Body.resolve(own.style());
                let mut add = |t: &str, color| job.append(t, 0.0, egui::TextFormat::simple(font.clone(), color));
                add(&name, theme::text());
                add(&format!("  ·  {age}{times}"), theme::dim());
                if self.refused.as_ref() == Some(&hit.id) {
                    add("  ·  open in another window", theme::warn());
                }
                own.add(egui::Label::new(job).truncate().selectable(false));
                let mut job = egui::text::LayoutJob::default();
                let mut add = |t: &str, color| job.append(t, 0.0, egui::TextFormat::simple(font.clone(), color));
                add(&hit.before, theme::dim());
                add(&hit.hit, theme::warn());
                add(&hit.after, theme::dim());
                own.add(egui::Label::new(job).truncate().selectable(false));
                if r.on_hover_text(hit.cwd.display().to_string()).clicked() {
                    click = Some(hit.clone());
                }
            }
        });
        click
    }
}

/// Looks through the saved conversations of one project, or of all, on several threads. `each` gets them as they come.
pub fn look(text: &str, project: Option<&Path>, stop: &AtomicBool, each: impl Fn(Hit) + Sync) {
    let files = history::files(project);
    let next = std::sync::atomic::AtomicUsize::new(0);
    // Enough for the disk, and the work of Claude and its builds goes on beside it.
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 4).clamp(1, 6));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some((file, changed)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Some(hit) = history::search(file, *changed, text, project, stop) {
                        each(hit);
                    }
                }
            });
        }
    });
}
