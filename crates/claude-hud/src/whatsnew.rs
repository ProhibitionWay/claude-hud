//! "What's new" above the Live Queue: the notes of `docs/WHATS-NEW.md`, built into the app, those the owner has not dismissed.

use crate::{settings::Store, theme};
use eframe::egui::{self, RichText, ScrollArea, Ui};

const NOTES: &str = include_str!("../../../docs/WHATS-NEW.md");
/// In the folder of the settings: the number of the newest note that was dismissed.
const SEEN: &str = "whats-new.txt";
/// The most it takes of the side panel; more is scrolled to.
pub const HIGH: f32 = 220.0;
/// With less room it is not shown.
pub const LOW: f32 = 90.0;

pub struct Note {
    pub number: u32,
    pub title: &'static str,
    pub text: &'static str,
}

/// The newest first.
pub fn notes() -> Vec<Note> {
    let read = |part: &'static str| {
        let (head, text) = part.split_once('\n')?;
        let (number, title) = head.split_once(" · ")?;
        Some(Note { number: number.parse().ok()?, title: title.trim(), text: text.trim() })
    };
    NOTES.split("\n## ").skip(1).filter_map(read).collect()
}

pub fn seen(store: &Store) -> u32 {
    let kept = store.0.as_ref().and_then(|d| std::fs::read_to_string(d.join(SEEN)).ok());
    kept.and_then(|t| t.trim().parse().ok()).unwrap_or(0)
}

/// Returns the number that counts as seen now. If it can't be kept, the panel is back after the next start.
pub fn dismiss(store: &Store) -> u32 {
    let newest = notes().iter().map(|n| n.number).max().unwrap_or(0);
    if let Some(folder) = &store.0 {
        let _ = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(folder.join(SEEN), newest.to_string()));
    }
    newest
}

/// Whether "Dismiss" was clicked.
pub fn show(ui: &mut Ui, new: &[Note]) -> bool {
    let mut dismissed = false;
    let frame = egui::Frame::new().fill(theme::card()).stroke(egui::Stroke::new(1.0, theme::line()));
    frame.corner_radius(3).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("What's new").color(theme::accent()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                dismissed = ui.small_button("Dismiss").clicked();
            });
        });
        ScrollArea::vertical().id_salt("whats new").auto_shrink([false, false]).show(ui, |ui| {
            for note in new {
                ui.add(egui::Label::new(RichText::new(note.title).strong()).wrap());
                ui.add(egui::Label::new(RichText::new(note.text).small().color(theme::dim())).wrap());
                ui.add_space(6.0);
            }
        });
    });
    dismissed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_note_has_its_own_number_and_a_dismissed_one_stays_away() {
        let all = notes();
        assert_eq!(all.len(), NOTES.matches("\n## ").count(), "a heading is not of the form");
        assert!(all.windows(2).all(|w| w[0].number > w[1].number), "the newest first");
        assert!(all.iter().all(|n| !n.title.is_empty() && !n.text.is_empty()));
        let dir = tempfile::tempdir().unwrap();
        let store = Store(Some(dir.path().join("settings")));
        assert_eq!(seen(&store), 0);
        assert_eq!(dismiss(&store), all[0].number);
        assert_eq!(seen(&store), all[0].number);
    }
}
