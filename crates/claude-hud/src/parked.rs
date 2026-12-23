//! Conversations that go on working while another one is on screen.

use crate::{
    autorun::Moment,
    chat::{Chat, Item},
    theme,
};
use claude_link::{Event, Session};
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui};
use std::{path::PathBuf, time::Instant};

pub struct Parked {
    /// The number its events carry.
    pub generation: u64,
    /// The version it runs in.
    pub exe: PathBuf,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub session: Option<Session>,
    pub chat: Chat,
    pub context: Option<f64>,
    pub resume_at: Option<String>,
    pub busy_since: Option<Instant>,
}

impl Parked {
    /// `true`: the app told Claude to go on.
    pub fn apply(&mut self, event: Event) -> bool {
        if matches!(event, Event::TurnEnd(_) | Event::Assistant { .. }) {
            self.resume_at = None;
        }
        let moment = Moment::of(&event);
        self.chat.apply(event);
        let Some(s) = &self.session else { return false };
        let more = self.chat.steer(&moment);
        more.inspect(|text| s.say(text)).is_some()
    }

    pub fn is(&self, id: &str) -> bool {
        self.chat.session_id.as_deref() == Some(id)
    }

    fn title(&self) -> String {
        let said = self.chat.items.iter().find_map(|i| match i {
            Item::User { text, .. } => text.lines().next().filter(|t| !t.is_empty()),
            _ => None,
        });
        said.unwrap_or("Conversation").chars().take(80).collect()
    }

    fn state(&self) -> (&'static str, Color32) {
        match &self.chat {
            c if c.ended => ("ended", theme::BAD),
            c if !c.asks.is_empty() => ("asks you", theme::WARN),
            c if c.busy => ("working", theme::ACCENT),
            c if !c.idle() => ("waiting", theme::DIM),
            _ => ("done", theme::GOOD),
        }
    }
}

pub enum Click {
    Open(usize),
    End(usize),
}

pub fn list(ui: &mut Ui, parked: &[Parked]) -> Option<Click> {
    let mut click = None;
    if parked.is_empty() {
        return click;
    }
    ui.label(RichText::new("AT WORK").small().color(theme::ACCENT));
    for (i, p) in parked.iter().enumerate() {
        let title = p.title();
        let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.push_id(("parked", p.generation), |ui| {
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                let x = ui.small_button("✖").on_hover_text("End it. The conversation stays in the list");
                x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("End {title}")));
                if x.clicked() {
                    click = Some(Click::End(i));
                }
                let (state, color) = p.state();
                ui.label(RichText::new(state).small().color(color));
                ui.with_layout(Layout::left_to_right(Align::Center).with_main_justify(true), |ui| {
                    let r = ui.add(egui::Button::selectable(false, (&title, egui::Atom::grow())).truncate());
                    if r.on_hover_text(format!("{title}\n{}", p.chat.doing_or(state))).clicked() {
                        click = Some(Click::Open(i));
                    }
                });
            });
        });
    }
    ui.separator();
    click
}
