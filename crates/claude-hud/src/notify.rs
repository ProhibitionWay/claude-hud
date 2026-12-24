//! Signs that Claude needs the owner or is done, when the window is not the one in use. They never take the focus.

use claude_link::{Event, TurnEnd};
use eframe::egui::{self, UserAttentionType, ViewportCommand, ViewportId};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Notify {
    /// When: Claude asks something, Claude is done.
    pub asks: bool,
    pub done: bool,
    /// How.
    pub flash: bool,
    pub sound: bool,
}

impl Default for Notify {
    fn default() -> Notify {
        Notify { asks: true, done: true, flash: true, sound: false }
    }
}

impl Notify {
    /// As it is saved: the names of what is on.
    pub fn read(text: &str) -> Notify {
        let on = |name| text.split(' ').any(|t| t == name);
        Notify { asks: on("asks"), done: on("done"), flash: on("flash"), sound: on("sound") }
    }

    pub fn written(self) -> String {
        let all = [(self.asks, "asks"), (self.done, "done"), (self.flash, "flash"), (self.sound, "sound")];
        all.iter().filter(|a| a.0).map(|a| a.1).collect::<Vec<_>>().join(" ")
    }

    /// Whether this is worth a sign. A turn the owner stopped is not.
    pub fn wants(self, event: &Event) -> bool {
        match event {
            Event::Ask(_) => self.asks,
            Event::TurnEnd(TurnEnd { reason, .. }) => {
                self.done && !reason.as_ref().is_some_and(|r| r.starts_with("aborted"))
            }
            _ => false,
        }
    }

    /// `window`: the one the project is in.
    pub fn give(self, ctx: &egui::Context, window: ViewportId) {
        let in_use =
            ctx.input_for(window, |i| i.viewport().focused == Some(true) && i.viewport().minimized != Some(true));
        if in_use {
            return;
        }
        if self.flash {
            // Only the button in the taskbar, until the window is used again.
            let flash = ViewportCommand::RequestUserAttention(UserAttentionType::Informational);
            ctx.send_viewport_cmd_to(window, flash);
        }
        if self.sound {
            claude_link::beep();
        }
    }

    pub fn settings(&mut self, ui: &mut egui::Ui) {
        ui.label("When this window is not in use, give a sign if Claude");
        ui.checkbox(&mut self.asks, "asks something");
        ui.checkbox(&mut self.done, "is done and nothing goes on by itself");
        ui.label("The sign").on_hover_text("Also when a newer Claude HUD is on GitHub: the app looks every 3 hours");
        ui.checkbox(&mut self.flash, "Flash in the taskbar");
        ui.checkbox(&mut self.sound, "Sound");
    }
}
