//! Spelling in the message field: which words are wrong, the red lines under them, the menu of a right click, and the popups when a
//! message is held back. Windows knows the words (`claude_media::spell`); the words the owner adds are in `words.txt`.

use std::{
    collections::{HashMap, HashSet},
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use eframe::egui::{self, Color32, Galley, Order, Pos2, Rect, Stroke, Ui, pos2, text::CCursor, vec2};

#[cfg(not(test))]
use claude_media::spell::{suggestions, wrong};
#[cfg(test)]
pub use fake::{suggestions, wrong};

/// Tests do not depend on the dictionaries of the PC: only these words are wrong, on the thread that says so.
#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;

    thread_local!(pub static WRONG: RefCell<Vec<(&'static str, &'static str)>> = const { RefCell::new(Vec::new()) });

    pub fn wrong(word: &str) -> bool {
        WRONG.with_borrow(|all| all.iter().any(|w| w.0 == word))
    }

    pub fn suggestions(word: &str) -> Vec<String> {
        WRONG.with_borrow(|all| all.iter().filter(|w| w.0 == word).map(|w| w.1.to_owned()).collect())
    }
}

/// The words of a text that are meant as language, so not code, paths, commands, names of files or anything like them.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    // A shell command.
    if text.trim_start().starts_with('!') {
        return found;
    }
    let (mut fence, mut code) = (false, false);
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let at = start;
        start += line.len();
        if line.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        code = false;
        let mut from = at;
        for chunk in line.split_inclusive(char::is_whitespace) {
            let here = from;
            from += chunk.len();
            let chunk = chunk.trim_end();
            let ticks = chunk.matches('`').count();
            let inside = code || ticks > 0;
            code ^= ticks % 2 == 1;
            if !inside {
                chunk_words(chunk, here, &mut found);
            }
        }
    }
    let _ = code;
    found
}

fn chunk_words(chunk: &str, at: usize, found: &mut Vec<Range<usize>>) {
    let opened = chunk.trim_start_matches(['(', '[', '{', '"', '\'', '*']);
    if opened.starts_with(['@', '/', '-', '#', '$', '%', '!', '\\', '~', '.'])
        || chunk.contains(['/', '\\', '_', '@', '=', '<', '>', '|'])
        || chunk.chars().any(|c| c.is_ascii_digit())
    {
        return;
    }
    let core = chunk.trim_matches(|c: char| !c.is_alphabetic());
    // `main.rs`, `std::fs`, `a.b`.
    if core.contains(['.', ':']) {
        return;
    }
    let mut from = 0;
    for part in chunk.split_inclusive(|c: char| !(c.is_alphabetic() || c == '\'' || c == '’')) {
        let here = at + from;
        from += part.len();
        let word = part.trim_start_matches(|c: char| !c.is_alphabetic());
        let here = here + part.len() - word.len();
        let word = word.trim_end_matches(|c: char| !c.is_alphabetic());
        // `API`, `TODOs`, `VoxelProject`.
        if word.chars().count() > 1 && !word.chars().skip(1).any(char::is_uppercase) {
            found.push(here..here + word.len());
        }
    }
}

#[derive(Default)]
pub struct Spelling {
    /// The text and what is wrong in it.
    seen: Option<(String, Vec<Range<usize>>)>,
    known: HashMap<String, bool>,
    /// One for all fields of a conversation: [`Spelling::sibling`].
    ignored: Arc<Mutex<HashSet<String>>>,
    /// The text that was held back. Sent as it is by the next Enter; the popups stay until then, or until Escape.
    held: Option<String>,
    /// The word of the last right click, and what it may have been meant to be.
    menu: Option<(Range<usize>, Vec<String>)>,
    /// What was suggested over the words, asked once.
    offered: HashMap<String, Vec<String>>,
}

/// What the owner chose in a menu or a popup.
enum Chosen {
    Put(Range<usize>, String),
    Ignore(String),
    Add(String),
}

fn file(home: &Path) -> PathBuf {
    home.join("words.txt")
}

impl Spelling {
    /// For another field: it holds back on its own, and what is ignored in one is ignored in all.
    pub fn sibling(&self) -> Spelling {
        Spelling { ignored: self.ignored.clone(), ..Spelling::default() }
    }

    fn ignored(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.ignored.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the wrong words are.
    pub fn wrong(&mut self, text: &str, home: Option<&Path>) -> Vec<Range<usize>> {
        if let Some((seen, all)) = &self.seen
            && seen == text
        {
            return all.clone();
        }
        let added = home.and_then(|h| std::fs::read_to_string(file(h)).ok()).unwrap_or_default();
        let added: HashSet<String> = added.lines().map(|l| l.trim().to_lowercase()).collect();
        let ignored = self.ignored.clone();
        let ignored = ignored.lock().unwrap_or_else(PoisonError::into_inner);
        let all: Vec<_> = words(text)
            .into_iter()
            .filter(|r| {
                let word = &text[r.clone()];
                let low = word.to_lowercase();
                !added.contains(&low)
                    && !ignored.contains(&low)
                    && *self.known.entry(word.to_owned()).or_insert_with(|| wrong(word))
            })
            .collect();
        self.seen = Some((text.to_owned(), all.clone()));
        all
    }

    /// Whether this message stays in the field: it has wrong words, and was not held back just so.
    pub fn holds(&mut self, text: &str, home: Option<&Path>) -> bool {
        let holds = self.held.as_deref() != Some(text) && !self.wrong(text, home).is_empty();
        self.held = holds.then(|| text.to_owned());
        holds
    }

    pub fn held(&self) -> bool {
        self.held.is_some()
    }

    /// Escape, or the message is gone.
    pub fn let_go(&mut self) {
        self.held = None;
    }

    /// Draws all of it over the field that was just drawn. The new cursor, in characters, if a word was replaced.
    pub fn show(&mut self, ui: &Ui, field: &Field<'_>, text: &mut String, home: Option<&Path>) -> Option<usize> {
        let all = self.wrong(text, home);
        if all.is_empty() {
            (self.held, self.menu) = (None, None);
            return None;
        }
        let at = |byte: usize| {
            let cursor = CCursor::new(text[..byte].chars().count());
            field.galley.pos_from_cursor(cursor).translate(field.origin.to_vec2())
        };
        let paint = ui.painter().with_clip_rect(field.shown);
        let mut places = Vec::new();
        for r in &all {
            let (from, mut to) = (at(r.start), at(r.end));
            // A word that goes on in the next line is marked to the end of its first.
            if to.top() > from.top() + 1.0 {
                to = Rect::from_min_size(pos2(field.shown.right() - 2.0, from.top()), vec2(0.0, from.height()));
            }
            places.push(Rect::from_min_max(from.min, pos2(to.left(), from.bottom())));
            // Not while the word is still being typed.
            if self.held.is_none() && field.cursor == Some(text[..r.end].chars().count()) {
                continue;
            }
            squiggle(&paint, from.left(), to.left(), from.bottom() - 1.0);
        }
        let mut chosen = None;
        if field.response.secondary_clicked() {
            let under = field.response.interact_pointer_pos();
            let hit = under.and_then(|p| places.iter().position(|w| w.expand2(vec2(1.0, 2.0)).contains(p)));
            self.menu = hit.map(|i| (all[i].clone(), suggestions(&text[all[i].clone()])));
        }
        if let Some((r, offered)) = &self.menu
            && all.contains(r)
        {
            let word = text[r.clone()].to_owned();
            field.response.context_menu(|ui| {
                if offered.is_empty() {
                    ui.label("No suggestions");
                }
                for s in offered {
                    if ui.button(s).clicked() {
                        chosen = Some(Chosen::Put(r.clone(), s.clone()));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Ignore").on_hover_text("Until the app closes").clicked() {
                    chosen = Some(Chosen::Ignore(word.clone()));
                    ui.close();
                }
                if ui.button("Add to dictionary").on_hover_text("Claude HUD's own list").clicked() {
                    chosen = Some(Chosen::Add(word.clone()));
                    ui.close();
                }
            });
        }
        // Not over a window that lies on the field. Its last line is never under a popup.
        let low = field.shown.left_bottom() + vec2(4.0, -2.0);
        let covered = ui.ctx().layer_id_at(low).is_some_and(|top| top != field.response.layer_id);
        if self.held.is_some() && !covered {
            let mut taken: Vec<Rect> = Vec::new();
            for (r, place) in all.iter().zip(&places) {
                if !field.shown.expand(2.0).contains(place.center()) {
                    continue;
                }
                let word = &text[r.clone()];
                let offered = self.offered.entry(word.to_owned()).or_insert_with(|| suggestions(word));
                let best = offered.first().cloned();
                let label = best.clone().unwrap_or_else(|| "spelling?".to_owned());
                let font = egui::TextStyle::Button.resolve(ui.style());
                let wide = ui.painter().layout_no_wrap(label.clone(), font, Color32::WHITE).size().x + 22.0;
                let high = ui.spacing().interact_size.y + 8.0;
                let mut here = Rect::from_min_size(pos2(place.left(), place.top() - high), vec2(wide, high));
                // Words that are close get their popups one above the other.
                while taken.iter().any(|t| t.intersects(here)) {
                    here = here.translate(vec2(0.0, -high - 1.0));
                }
                taken.push(here);
                let area = egui::Area::new(field.response.id.with(("spelling", r.start)));
                area.order(Order::Foreground).fixed_pos(here.min).show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style())
                        .inner_margin(2.0)
                        .stroke(Stroke::new(1.0, crate::theme::bad()))
                        .show(ui, |ui| {
                            let button = ui.add(egui::Button::new(&label).wrap_mode(egui::TextWrapMode::Extend));
                            if button.on_hover_text(format!("In place of \"{word}\"")).clicked()
                                && let Some(best) = best.clone()
                            {
                                chosen = Some(Chosen::Put(r.clone(), best));
                            }
                        });
                });
            }
        }
        match chosen? {
            Chosen::Put(r, new) => {
                let cursor = text[..r.start].chars().count() + new.chars().count();
                text.replace_range(r, &new);
                return Some(cursor);
            }
            Chosen::Ignore(word) => {
                self.ignored().insert(word.to_lowercase());
            }
            Chosen::Add(word) => {
                let added = home.ok_or_else(|| std::io::Error::other("no folder")).and_then(|h| {
                    std::fs::create_dir_all(h)?;
                    let mut list = std::fs::OpenOptions::new().append(true).create(true).open(file(h))?;
                    writeln!(list, "{word}")
                });
                // Without a file it counts until the app closes.
                if added.is_err() {
                    self.ignored().insert(word.to_lowercase());
                }
            }
        }
        self.seen = None;
        ui.ctx().request_repaint();
        None
    }
}

/// The field as it was drawn.
pub struct Field<'a> {
    pub response: &'a egui::Response,
    pub galley: &'a Galley,
    /// Where the text starts.
    pub origin: Pos2,
    /// What of it can be seen.
    pub shown: Rect,
    /// Where the cursor is, in characters, while the keys go to the field.
    pub cursor: Option<usize>,
}

fn squiggle(paint: &egui::Painter, left: f32, right: f32, y: f32) {
    let steps = ((right - left) / 2.0).ceil().max(1.0) as usize;
    let points = (0..=steps).map(|i| {
        let x = (left + 2.0 * i as f32).min(right);
        pos2(x, if i % 2 == 0 { y + 1.0 } else { y - 1.0 })
    });
    paint.add(egui::Shape::line(points.collect(), Stroke::new(1.0, crate::theme::bad())));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        words(text).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn only_words_of_the_language_are_looked_at() {
        assert_eq!(found("Fix the \"lift\", please (it's stuck)."), ["Fix", "the", "lift", "please", "it's", "stuck"]);
        assert_eq!(
            found("see main.rs and src/app @docs/a.md /compact -v VoxelProject TODOs API x2 a_b"),
            ["see", "and"]
        );
        assert_eq!(
            found("run `cargo tset --al` now\n```\nlet teh = 1;\n```\nwell-known"),
            ["run", "now", "well", "known"]
        );
        assert!(found("!git stauts").is_empty());
    }

    #[test]
    fn a_message_is_held_back_once_and_again_after_a_change() {
        fake::WRONG.set(vec![("teh", "the")]);
        let mut s = Spelling::default();
        assert!(!s.holds("the lift", None));
        assert!(s.holds("teh lift", None) && s.held());
        assert!(!s.holds("teh lift", None), "the second Enter sends it");
        assert!(s.holds("teh lift", None) && s.holds("teh lifts", None), "a changed text is held again");
        fake::WRONG.set(Vec::new());
    }

    #[test]
    fn words_that_were_added_are_right_also_at_the_next_start() {
        fake::WRONG.set(vec![("Voxel", "Vowel")]);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Spelling::default().wrong("Voxel", Some(dir.path())).len(), 1);
        std::fs::write(file(dir.path()), "voxel\n").unwrap();
        assert!(Spelling::default().wrong("Voxel", Some(dir.path())).is_empty());
        fake::WRONG.set(Vec::new());
    }
}
