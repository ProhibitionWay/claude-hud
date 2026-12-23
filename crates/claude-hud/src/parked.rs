//! Conversations that go on working while another one is on screen.

use crate::{
    autorun::Moment,
    chat::{Chat, Do, Item},
    theme,
};
use claude_link::{Event, Session};
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Parked {
    /// The number its events carry.
    pub generation: u64,
    /// The version it runs in.
    pub exe: PathBuf,
    pub session: Option<Session>,
    pub chat: Chat,
    pub context: Option<f64>,
    pub resume_at: Option<String>,
    pub busy_since: Option<Instant>,
    /// How long the last turn took.
    pub worked: Option<Duration>,
    /// The keeper is still telling what was said before.
    pub coming_back: bool,
    /// What it was told of this conversation.
    pub base: Base,
}

/// Where the lines of a process begin: what the keeper has to give back to the next window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Base {
    pub id: Option<String>,
    /// Size of the saved file then.
    pub bytes: u64,
    pub resume_at: Option<String>,
    /// Told last.
    pub told: serde_json::Value,
}

impl Parked {
    pub fn apply(&mut self, event: Event) -> Option<Do> {
        if matches!(event, Event::TurnEnd(_) | Event::Assistant { .. }) {
            self.resume_at = None;
        }
        if let Event::CaughtUp { busy } = event {
            self.coming_back = false;
            crate::app::caught_up(&mut self.chat, busy, &self.base);
            return None;
        }
        let moment = Moment::of(&event);
        self.chat.apply(event);
        if let Some(time) = time(self.chat.busy, &mut self.busy_since) {
            self.worked = Some(time);
        }
        if self.coming_back {
            return None;
        }
        self.session.as_ref()?;
        self.chat.steer(&moment)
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
            c if c.ended => ("ended", theme::bad()),
            c if !c.asks.is_empty() => ("asks you", theme::warn()),
            c if c.busy => ("working", theme::accent()),
            c if c.auto.waits().is_some() => ("until the reset", theme::dim()),
            c if !c.idle() => ("waiting", theme::dim()),
            c if c.auto.reopened => ("stopped", theme::warn()),
            _ => ("done", theme::good()),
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
    ui.label(RichText::new("AT WORK").small().color(theme::accent()));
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

/// Starts and stops the clock of a turn. Gives how long it took, once, when it is over.
pub fn time(busy: bool, since: &mut Option<Instant>) -> Option<Duration> {
    if busy {
        since.get_or_insert_with(Instant::now);
        return None;
    }
    since.take().map(|at| at.elapsed())
}
