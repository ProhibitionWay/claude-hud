//! The page of Global Chat.

use super::{
    Global,
    store::{self, Id, VOTES},
};
use crate::{theme, view};
use claude_link::clock;
use eframe::egui::{
    self, Color32, FontFamily, Frame, Key, Label, Margin, Panel, PopupCloseBehavior, RichText, ScrollArea, Stroke,
    TextEdit, Ui,
    containers::menu::{MenuButton, MenuConfig},
};

/// Offered for a click. Any other one can be typed.
const QUICK: [&str; 6] = ["👍", "👎", "❤\u{fe0f}", "😂", "😮", "😢"];
const WARNING: &str = "Public chat: never share personal information, addresses, passwords or keys.";
const ABOUT: [&str; 3] = [
    "Encrypted on the way, but with a key built into Claude HUD: anyone with the app can read it, the relay's owner too.",
    "A relay server passes messages from PC to PC and stores none. It sees your internet address; other users don't.",
    "Messages last 24 hours, as encrypted copies on users' PCs. Delete can't unsend what was already read or copied.",
];
/// Messages that are drawn at first, and with each "Show earlier".
const PART: usize = 100;

#[derive(Default)]
pub struct Page {
    pub draft: String,
    /// The message whose text is in the field.
    editing: Option<Id>,
    /// What was in the field before that.
    set_aside: String,
    name: String,
    /// The nickname is being changed.
    naming: bool,
    emoji: String,
    /// "Delete" was clicked once.
    sure: Option<Id>,
    note: Option<&'static str>,
    /// Beyond [`PART`].
    more: usize,
    pub want_focus: bool,
}

enum Click {
    React(Id, String),
    Vote(Id),
    Edit(Id, String),
    Delete(Id),
    Earlier,
}

fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).small().color(theme::dim())
}

/// What others write: with Windows' emoji in their colours.
fn written(text: impl Into<String>) -> RichText {
    RichText::new(text).family(FontFamily::Name(theme::CHAT.into()))
}

/// What one should know before writing: kept short (owner, 2026-12-31).
fn notice(ui: &mut Ui) {
    let frame = Frame::new().stroke(Stroke::new(1.0, theme::warn())).corner_radius(3).inner_margin(Margin::same(6));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(WARNING).small().strong().color(theme::warn()));
        for line in ABOUT {
            ui.add(Label::new(small(line)).wrap());
        }
    });
}

fn clock(at: u64) -> String {
    clock::local(at).map(clock::shown).unwrap_or_default()
}

impl Global {
    pub fn ui(&mut self, ui: &mut Ui) {
        self.on_screen = true;
        if ui.input(|i| i.focused) {
            self.unseen = false;
        }
        // What has had its day goes while one looks.
        ui.ctx().request_repaint_after(super::LOOK);
        if self.me.is_none() || self.page.naming {
            egui::CentralPanel::default().show(ui, |ui| view::centred(ui, |ui| self.nickname(ui)));
            return;
        }
        Panel::top("global head").show(ui, |ui| view::centred(ui, |ui| self.head(ui)));
        Panel::bottom("global field").show(ui, |ui| view::centred(ui, |ui| self.field(ui)));
        egui::CentralPanel::default().show(ui, |ui| {
            ScrollArea::vertical().stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
                view::centred(ui, |ui| self.messages(ui));
            });
        });
    }

    fn nickname(&mut self, ui: &mut Ui) {
        ui.add_space(36.0);
        ui.label(RichText::new("Global Chat").heading().color(theme::accent()));
        ui.add_space(4.0);
        ui.label(
            "A public chat for everybody who has Claude HUD. Anybody can read it, and nobody checks who a nickname belongs \
             to. A message is gone after 24 hours. No Claude reads it.",
        );
        ui.add_space(4.0);
        ui.label(small(
            "Once you have joined, Claude HUD connects to the relay while it is open, and your PC passes on the messages of \
             the last 24 hours to others. Settings, Secure Chat switches it off.",
        ));
        ui.add_space(10.0);
        ui.label("Your nickname, 3 to 12 characters");
        let field = TextEdit::singleline(&mut self.page.name).char_limit(*store::NAME.end()).desired_width(220.0);
        let r = ui.add(field.font(egui::TextStyle::Body));
        if std::mem::take(&mut self.page.want_focus) {
            r.request_focus();
        }
        let fits = store::NAME.contains(&store::clean(&self.page.name, 1).chars().count());
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.horizontal(|ui| {
            let word = if self.me.is_some() { "Take this name" } else { "Join" };
            let clicked = ui.add_enabled(fits, egui::Button::new(word)).clicked();
            if (clicked || enter && fits) && self.join(&self.page.name.clone()) {
                (self.page.naming, self.page.want_focus) = (false, true);
            }
            if self.me.is_some() && ui.button("Cancel").clicked() {
                self.page.naming = false;
            }
        });
    }

    fn head(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Global Chat").heading().color(theme::accent()));
            let (state, color) = match (&self.line, self.trouble) {
                (Some(_), _) => match self.others {
                    0 => ("Nobody else is here at the moment".to_owned(), theme::dim()),
                    1 => ("1 other is here".to_owned(), theme::good()),
                    n => (format!("{n} others are here"), theme::good()),
                },
                (None, Some(why)) => (why.to_owned(), theme::warn()),
                (None, None) => ("Connecting …".to_owned(), theme::dim()),
            };
            ui.label(RichText::new(state).small().color(color));
        });
        ui.horizontal(|ui| {
            ui.label(small("You are"));
            ui.label(written(self.name().unwrap_or_default()).small().color(theme::strong()));
            if ui.small_button("Change name").clicked() {
                self.page.name = self.name().unwrap_or_default().to_owned();
                (self.page.naming, self.page.want_focus) = (true, true);
            }
            ui.label(small("· no Claude reads it"));
        });
        ui.add_space(4.0);
        notice(ui);
        ui.add_space(4.0);
    }

    fn messages(&mut self, ui: &mut Ui) {
        let me = self.me.as_ref().map(store::Me::who);
        let all = self.store.shown();
        let mut clicked = None;
        ui.add_space(8.0);
        if all.is_empty() {
            ui.label(small("Nothing was said in the last 24 hours, or nobody who has it is here."));
        }
        let from = all.len().saturating_sub(PART + self.page.more);
        if from > 0 && ui.button("Show earlier").clicked() {
            clicked = Some(Click::Earlier);
        }
        for (id, post) in &all[from..] {
            let id = *id;
            let mine = Some(id.0) == me;
            let line = if mine { theme::accent() } else { theme::line() };
            let frame = Frame::new().fill(theme::card()).stroke(Stroke::new(1.0, line)).corner_radius(3);
            ui.push_id(id, |ui| {
                frame.inner_margin(Margin::same(8)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let color = if mine { theme::accent() } else { theme::strong() };
                        ui.label(written(&post.name).strong().color(color));
                        let edited = if post.version > 1 { " · edited" } else { "" };
                        ui.label(small(format!("{}{edited}", clock(post.made))));
                    });
                    // Never as Markdown, and no link in it can be clicked.
                    ui.add(Label::new(written(&post.text)).wrap());
                    ui.horizontal_wrapped(|ui| {
                        for (emoji, (count, own)) in self.store.reactions(id, me) {
                            let text = written(format!("{emoji} {count}"));
                            if ui.add(egui::Button::new(text).selected(own)).clicked() {
                                clicked = Some(Click::React(id, emoji.to_owned()));
                            }
                        }
                        // egui closes a menu at any click, also one into the field.
                        let stays = MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside);
                        MenuButton::new("React").config(stays).ui(ui, |ui| {
                            ui.horizontal(|ui| {
                                for emoji in QUICK {
                                    if ui.button(written(emoji)).clicked() {
                                        clicked = Some(Click::React(id, emoji.to_owned()));
                                        ui.close();
                                    }
                                }
                            });
                            ui.label(small("Or another one: press Win + . and pick it"));
                            let field = TextEdit::singleline(&mut self.page.emoji).desired_width(120.0);
                            let r = ui.add(field.font(egui::FontId::new(14.0, FontFamily::Name(theme::CHAT.into()))));
                            // The menu has just opened: Windows' panel writes where the cursor is.
                            if ui.is_sizing_pass() {
                                self.page.emoji.clear();
                                r.request_focus();
                            }
                            if r.changed() {
                                let emoji = self.page.emoji.trim().to_owned();
                                if store::is_emoji(&emoji) {
                                    clicked = Some(Click::React(id, emoji));
                                    self.page.emoji.clear();
                                    ui.close();
                                }
                            }
                        });
                        let (votes, voted) = self.store.votes(id, me);
                        if mine {
                            if ui.small_button("Edit").clicked() {
                                clicked = Some(Click::Edit(id, post.text.clone()));
                            }
                            let sure = self.page.sure == Some(id);
                            if ui.small_button(if sure { "Really delete" } else { "Delete" }).clicked() {
                                clicked = Some(Click::Delete(id));
                            }
                        } else {
                            let vote = egui::Button::new("Vote To Remove").small();
                            let about =
                                format!("With {VOTES} votes it is gone for everyone. A vote can't be taken back");
                            if ui.add_enabled(!voted, vote).on_hover_text(about).clicked() {
                                clicked = Some(Click::Vote(id));
                            }
                        }
                        if votes > 0 {
                            ui.end_row();
                            let who = if votes == 1 { "person has" } else { "people have" };
                            let text = format!("{votes} {who} voted to remove this ({VOTES} removes it)");
                            ui.label(RichText::new(text).small().color(Color32::from_rgb(0xff, 0x5c, 0x5c)));
                        }
                    });
                });
            });
            ui.add_space(6.0);
        }
        match clicked {
            Some(Click::React(id, emoji)) => {
                self.react(id, &emoji);
            }
            Some(Click::Vote(id)) => {
                self.vote(id);
            }
            Some(Click::Edit(id, text)) => {
                if self.page.editing.is_none() {
                    self.page.set_aside = std::mem::take(&mut self.page.draft);
                }
                self.page.draft = text;
                (self.page.editing, self.page.want_focus, self.page.sure) = (Some(id), true, None);
            }
            Some(Click::Delete(id)) => {
                if self.page.sure == Some(id) {
                    self.change(id, "");
                    self.page.sure = None;
                } else {
                    self.page.sure = Some(id);
                }
            }
            Some(Click::Earlier) => self.page.more += PART,
            None => {}
        }
    }

    fn field(&mut self, ui: &mut Ui) {
        // The message that is being edited may have had its day, or was voted away.
        if self.page.editing.is_some_and(|id| self.store.get(id).is_none_or(|p| p.gone)) {
            self.stop_editing();
        }
        ui.add_space(6.0);
        if let Some(note) = self.page.note {
            ui.label(RichText::new(note).small().color(theme::warn()));
        }
        if self.page.editing.is_some() {
            ui.horizontal(|ui| {
                ui.label(small("Editing your message"));
                if ui.small_button("Cancel").clicked() {
                    self.stop_editing();
                }
            });
        }
        let id = egui::Id::unique("global message");
        let enter = view::enter_in(ui, id);
        let field = TextEdit::multiline(&mut self.page.draft)
            .id(id)
            .hint_text("Message to everybody")
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .font(egui::FontId::new(14.0, FontFamily::Name(theme::CHAT.into())));
        let r = ui.add(field.return_key(view::NEW_LINE));
        if std::mem::take(&mut self.page.want_focus) {
            r.request_focus();
        }
        let letters = self.page.draft.trim().chars().count();
        ui.horizontal(|ui| {
            let word = if self.page.editing.is_some() { "Save" } else { "Send" };
            let fits = (1..=store::LONGEST).contains(&letters);
            let clicked = ui.add_enabled(fits, egui::Button::new(word)).on_hover_text("Enter does the same").clicked();
            if clicked || enter && fits {
                self.send();
                r.request_focus();
            }
            let count = format!("{letters}/{}", store::LONGEST);
            let color = if letters > store::LONGEST { theme::warn() } else { theme::dim() };
            ui.label(RichText::new(count).small().color(color));
        });
        ui.add_space(6.0);
    }

    fn stop_editing(&mut self) {
        self.page.editing = None;
        self.page.draft = std::mem::take(&mut self.page.set_aside);
        self.page.note = None;
    }

    /// What is in the field: a new message, or the new text of one.
    pub(super) fn send(&mut self) {
        let text = self.page.draft.clone();
        if let Some(id) = self.page.editing {
            if self.change(id, &text) {
                self.stop_editing();
            }
            return;
        }
        match self.post(&text) {
            Ok(()) => {
                self.page.draft.clear();
                self.page.note = None;
            }
            Err(why) => self.page.note = Some(why),
        }
    }
}
