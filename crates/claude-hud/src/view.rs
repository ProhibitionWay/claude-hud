//! Draws one part of a conversation.

use crate::spell::Spelling;
use crate::{
    chat::{self, Detail, Item, Outcome, Shell, Tool, summary},
    rules,
    table::{self, Part},
    theme,
};
use claude_link::{Ask, keep::NOT_LOADED, request};
#[cfg(not(test))]
use claude_media::Sound;
use claude_media::{Film, Playing, Reel};
#[cfg(not(test))]
pub use claude_media::{set_volume, volume};
use eframe::egui::{
    self, Color32, Frame, Label, RichText, ScrollArea, Stroke, TextEdit, Ui,
    text::{CCursor, CCursorRange},
};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use serde_json::Value;
use similar::{ChangeTag, TextDiff};
use std::{
    collections::{HashMap, hash_map::Entry},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
};

const MAX_SHOWN: usize = 20_000;
/// Lines of a command or a result that are shown before it is opened.
const FEW: usize = 3;

/// What drawing a conversation keeps from frame to frame. Goes with the conversation.
#[derive(Default)]
pub struct Cache {
    pub md: CommonMarkCache,
    /// By where the data stands in memory: it does not move while the conversation has it. `None`: not a picture we can read.
    pictures: HashMap<(usize, usize), Option<egui::TextureHandle>>,
    /// Those of files that Claude has sent.
    files: HashMap<PathBuf, Option<egui::TextureHandle>>,
    /// The frame in which the last one was made.
    made: u64,
    /// The picture that was clicked, over the whole window.
    large: Option<Large>,
    /// The sound that was played last.
    sound: Option<(PathBuf, Sound)>,
    /// When the wheel last moved the list, and when it last changed the volume.
    rolled: Option<f64>,
    louder: Option<f64>,
    /// The owner wants to see pictures that are not in memory.
    pub wants: bool,
    /// The files of the pictures that were shown, the oldest first: they can be copied also when they are gone.
    kept: Vec<(PathBuf, Vec<u8>)>,
    /// The video in the large view, with its picture of now.
    film: Option<(PathBuf, Film, Option<egui::TextureHandle>)>,
}

/// So much of picture files stays in memory, in bytes.
const KEPT: usize = 200_000_000;

/// Where a picture comes from.
#[derive(Clone)]
pub enum Source {
    /// With its file, if that is known.
    Data(String, Option<PathBuf>),
    File(PathBuf),
}

impl Source {
    fn whole(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        match self {
            Source::Data(data, _) => texture(ctx, data, WHOLE),
            Source::File(path) if claude_media::is_video(path) => {
                Some(load(ctx, claude_media::video_preview(path, WHOLE).ok()?))
            }
            Source::File(path) => Some(load(ctx, claude_media::preview_file(path, WHOLE).ok()?)),
        }
    }

    /// The size of the whole one, known before it is made.
    fn size(&self) -> Option<egui::Vec2> {
        let size = match self {
            Source::Data(data, _) => claude_media::size(data, WHOLE),
            Source::File(path) => claude_media::size_of_file(path, WHOLE),
        };
        size.map(|s| egui::vec2(s[0] as f32, s[1] as f32))
    }

    /// The video file, if it is one. A picture out of a video is none.
    fn video(&self) -> Option<&Path> {
        match self {
            Source::File(path) if claude_media::is_video(path) => Some(path),
            _ => None,
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Source::Data(_, path) => path.as_deref(),
            Source::File(path) => Some(path),
        }
    }
}

/// A picture or sound of the conversation, as the panel at the right lists it.
pub enum Asset<'a> {
    /// With its file, if that is known.
    Data(&'a str, Option<PathBuf>),
    File(PathBuf),
    Sound(PathBuf),
    Video(PathBuf),
}

impl Asset<'_> {
    fn path(&self) -> Option<&Path> {
        match self {
            Asset::Data(_, path) => path.as_deref(),
            Asset::File(path) | Asset::Sound(path) | Asset::Video(path) => Some(path),
        }
    }
}

/// All pictures that the chat shows, the oldest first: the owner's, those in results and those Claude has sent. Its sounds too.
pub fn assets(items: &[Item]) -> Vec<Asset<'_>> {
    let mut all = Vec::new();
    for item in items {
        match item {
            Item::User { pictures, .. } => {
                all.extend(pictures.iter().filter(|p| *p != NOT_LOADED).map(|p| Asset::Data(p, None)));
            }
            Item::Tool(t) => {
                all.extend(chat::shown(t).filter(|p| p.0 != NOT_LOADED).map(|(data, path)| Asset::Data(data, path)));
                all.extend(chat::sent(t).into_iter().filter_map(|p| match () {
                    () if claude_media::is_picture(&p) => Some(Asset::File(p)),
                    () if claude_media::is_sound(&p) => Some(Asset::Sound(p)),
                    () if claude_media::is_video(&p) => Some(Asset::Video(p)),
                    () => None,
                }));
            }
            _ => {}
        }
    }
    all
}

/// The picture over the whole window, and those that came with it.
struct Large {
    /// Each with the small one, which stands in until the whole one is made.
    all: Vec<(Source, Option<egui::TextureHandle>)>,
    at: usize,
    /// The whole ones near to it. `None`: being made, or it can't be.
    near: HashMap<usize, Option<egui::TextureHandle>>,
    /// The size of the whole ones that were shown, if it can be known.
    sizes: HashMap<usize, Option<egui::Vec2>>,
    made: (Sender<Made>, Receiver<Made>),
    /// 1: as it opens, and never smaller.
    zoom: f32,
    /// What of the picture is in the middle, each from 0 to 1.
    middle: egui::Vec2,
}

type Made = (usize, Option<egui::TextureHandle>);

impl Large {
    /// So many before and after are made ahead, so that a held arrow key goes through them at once.
    const AHEAD: usize = 2;
    const MOST_ZOOM: f32 = 8.0;

    fn go(&mut self, ctx: &egui::Context, by: isize) {
        if by != 0 {
            (self.zoom, self.middle) = (1.0, egui::Vec2::splat(0.5));
        }
        self.at = self.at.saturating_add_signed(by).min(self.all.len() - 1);
        for (n, picture) in self.made.1.try_iter() {
            self.near.entry(n).and_modify(|p| *p = picture);
        }
        let ahead = self.at.saturating_sub(Self::AHEAD)..=(self.at + Self::AHEAD).min(self.all.len() - 1);
        self.near.retain(|n, _| ahead.contains(n));
        for n in ahead {
            if let Entry::Vacant(new) = self.near.entry(n) {
                new.insert(None);
                let (ctx, source, made) = (ctx.clone(), self.all[n].0.clone(), self.made.0.clone());
                std::thread::spawn(move || {
                    let _ = made.send((n, source.whole(&ctx)));
                    ctx.request_repaint();
                });
            }
        }
    }

    /// This one, and its size in `room`.
    fn picture(&mut self, room: egui::Vec2) -> Option<(egui::TextureId, egui::Vec2)> {
        let fit = |size: egui::Vec2, most: f32| size * (room / size).min_elem().min(most);
        if let Some(Some(p)) = self.near.get(&self.at) {
            return Some((p.id(), fit(p.resolution_vec2(), 1.0)));
        }
        let p = self.all[self.at].1.as_ref()?;
        let size = p.resolution_vec2();
        // It stands exactly where the whole one will be: if the window changed its size when that one is there, a click
        // on an arrow could go beside it, and that closes it.
        let whole = *self.sizes.entry(self.at).or_insert_with(|| self.all[self.at].0.size());
        Some((p.id(), fit(whole.unwrap_or(size), 1.0)))
    }

    /// How large a picture of this size is now on the screen, and which part of it is seen there.
    fn seen(&mut self, size: egui::Vec2, room: egui::Vec2) -> (egui::Vec2, egui::Rect) {
        let whole = size * self.zoom;
        let shown = whole.min(room);
        let part = shown / whole;
        self.middle = self.middle.clamp(part / 2.0, egui::Vec2::ONE - part / 2.0);
        (shown, egui::Rect::from_center_size(self.middle.to_pos2(), part))
    }

    /// The wheel: what is under the mouse stays there. Dragging moves what does not fit.
    fn moved(&mut self, ui: &Ui, r: &egui::Response, size: egui::Vec2) {
        let (wheel, mouse) = ui.input(|i| (i.smooth_scroll_delta().y, i.pointer.latest_pos()));
        let before = (self.zoom, self.middle);
        self.middle -= r.drag_delta() / (size * self.zoom);
        if wheel != 0.0 {
            let from_middle = mouse.map_or(egui::Vec2::ZERO, |p| r.rect.clamp(p) - r.rect.center());
            let under = self.middle + from_middle / (size * self.zoom);
            self.zoom = (self.zoom * (wheel / 200.0).exp()).clamp(1.0, Self::MOST_ZOOM);
            self.middle = under - from_middle / (size * self.zoom);
        }
        if before != (self.zoom, self.middle) {
            ui.ctx().request_repaint();
        }
    }
}

/// Longest side of a picture over the whole window. Those sent along are not larger.
const WHOLE: u32 = 2048;
/// A picture in the chat is not larger than this, as on a phone. A click shows it large.
pub const SMALL: egui::Vec2 = egui::vec2(180.0, 96.0);
/// Its longest side in pixels: sharp on a screen of twice the points too.
const SHARP: u32 = 360;

impl Cache {
    /// Each with its file, if that is known.
    pub fn pictures<'a>(&mut self, ui: &mut Ui, all: impl Iterator<Item = (&'a str, Option<PathBuf>)>) {
        let all: Vec<_> = all.collect();
        if all.is_empty() {
            return;
        }
        let (mut clicked, mut copy) = (None, None);
        ui.horizontal_wrapped(|ui| {
            let away = all.iter().filter(|p| p.0 == NOT_LOADED).count();
            if away > 0 {
                let text = if away == 1 { "Show the picture".into() } else { format!("Show the {away} pictures") };
                let about =
                    "Not in memory, to save it. A click reads the older pictures of this conversation from its file";
                self.wants |= ui.small_button(text).on_hover_text(about).clicked();
            }
            for (n, (data, path)) in all.iter().enumerate().filter(|(_, p)| p.0 != NOT_LOADED) {
                match self.of_data(ui.ctx(), data) {
                    Some(Some(p)) => match small(ui, &p, path.as_deref(), false) {
                        Picked::Large => clicked = Some(n),
                        Picked::Copy => copy = Some(Source::Data((*data).to_owned(), path.clone())),
                        Picked::Nothing => {}
                    },
                    Some(None) => unreadable(ui),
                    None => drop(ui.spinner()),
                }
            }
        });
        if let Some(source) = copy {
            self.copy(ui.ctx(), &source);
        }
        if let Some(n) = clicked {
            let small = |d: &str| if d == NOT_LOADED { Some(None) } else { self.pictures.get(&place(d)).cloned() };
            let group = all.iter().map(|(d, path)| (Source::Data((*d).to_owned(), path.clone()), small(d))).collect();
            self.enlarge(ui.ctx(), group, n);
        }
    }

    /// The small one of this data. `None`: not made yet, `Some(None)`: not a picture we can read.
    fn of_data(&mut self, ctx: &egui::Context, data: &str) -> Option<Option<egui::TextureHandle>> {
        if !self.pictures.contains_key(&place(data)) {
            self.turn(ctx)?;
            self.pictures.insert(place(data), texture(ctx, data, SHARP));
        }
        self.pictures.get(&place(data)).cloned()
    }

    /// The same of a file.
    fn of_file(&mut self, ctx: &egui::Context, path: &Path) -> Option<Option<egui::TextureHandle>> {
        if !self.files.contains_key(path) {
            self.turn(ctx)?;
            let video = claude_media::is_video(path);
            let made = match video {
                true => claude_media::video_preview(path, SHARP),
                false => claude_media::preview_file(path, SHARP),
            };
            let made = made.ok().map(|p| load(ctx, p));
            // A video is not for the clipboard.
            if made.is_some() && !video {
                self.keep(path);
            }
            self.files.insert(path.to_owned(), made);
        }
        self.files.get(path).cloned()
    }

    fn keep(&mut self, path: &Path) {
        if !std::fs::metadata(path).is_ok_and(|m| m.len() <= KEPT as u64) {
            return;
        }
        let Ok(bytes) = std::fs::read(path) else { return };
        let mut all = bytes.len() + self.kept.iter().map(|k| k.1.len()).sum::<usize>();
        while all > KEPT && !self.kept.is_empty() {
            all -= self.kept.remove(0).1.len();
        }
        self.kept.push((path.to_owned(), bytes));
    }

    /// The whole picture into the clipboard: as it was shown, whatever has become of its file.
    fn copy(&self, ctx: &egui::Context, source: &Source) {
        let whole = match source {
            Source::Data(data, _) => claude_media::preview(data, u32::MAX),
            Source::File(path) => match self.kept.iter().rev().find(|k| k.0 == *path) {
                Some((_, bytes)) => claude_media::preview_bytes(bytes, u32::MAX),
                None => claude_media::preview_file(path, u32::MAX),
            },
        };
        if let Ok((size, rgba)) = whole {
            ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(size, &rgba));
        }
    }

    /// Whether one may be made now: one a frame, so a page full of them does not freeze the window.
    fn turn(&mut self, ctx: &egui::Context) -> Option<()> {
        let frame = ctx.cumulative_frame_nr();
        if self.made == frame {
            ctx.request_repaint();
            return None;
        }
        self.made = frame;
        Some(())
    }

    /// All pictures and sounds of a conversation in one column, the newest at the bottom, where it stays. Only those in sight are made.
    /// `id`: of the conversation, each has its own place in the list.
    pub fn column(&mut self, ui: &mut Ui, all: &[Asset], id: impl egui::AsIdSalt) {
        let (mut clicked, mut copy) = (None, None);
        let (wheel, time) = ui.input(|i| (i.smooth_scroll_delta().y, i.time));
        let area = ScrollArea::vertical().id_salt(id).auto_shrink(false).stick_to_bottom(true);
        area.show_rows(ui, SMALL.y, all.len(), |ui, seen| {
            for n in seen {
                // All of one height, so that the list does not move while they are made.
                let line = egui::vec2(ui.available_width(), SMALL.y);
                let mut place = ui.allocate_exact_size(line, egui::Sense::hover()).0;
                let made = match &all[n] {
                    Asset::Data(data, _) => self.of_data(ui.ctx(), data),
                    Asset::File(path) | Asset::Video(path) => self.of_file(ui.ctx(), path),
                    Asset::Sound(path) => {
                        let place = egui::Rect::from_center_size(place.center(), egui::Vec2::splat(SMALL.y));
                        ui.push_id(n, |ui| self.square(ui, place, path));
                        continue;
                    }
                };
                if let Some(Some(p)) = &made {
                    // What is free beside it is not to be clicked, as in the chat.
                    place = egui::Rect::from_center_size(place.center(), small_size(p));
                }
                let middle = egui::Layout::centered_and_justified(egui::Direction::TopDown);
                let mut own = ui.new_child(egui::UiBuilder::new().id_salt(n).max_rect(place).layout(middle));
                match made {
                    Some(Some(p)) => match small(&mut own, &p, all[n].path(), matches!(all[n], Asset::Video(_))) {
                        Picked::Large => clicked = Some(n),
                        Picked::Copy => copy = Some(n),
                        Picked::Nothing => {}
                    },
                    Some(None) => unreadable(&mut own),
                    None => drop(own.spinner()),
                }
            }
        });
        if wheel != 0.0 && self.louder != Some(time) {
            self.rolled = Some(time);
        }
        match copy.map(|n| &all[n]) {
            Some(Asset::Data(data, path)) => self.copy(ui.ctx(), &Source::Data((*data).to_owned(), path.clone())),
            Some(Asset::File(path)) => self.copy(ui.ctx(), &Source::File(path.clone())),
            _ => {}
        }
        if let Some(n) = clicked {
            let group = all.iter().map(|a| match a {
                Asset::Data(d, path) => {
                    (Source::Data((*d).to_owned(), path.clone()), self.pictures.get(&place(d)).cloned())
                }
                Asset::File(p) | Asset::Video(p) => (Source::File(p.clone()), self.files.get(p).cloned()),
                // Left out: there is nothing to see.
                Asset::Sound(p) => (Source::File(p.clone()), Some(None)),
            });
            self.enlarge(ui.ctx(), group.collect(), n);
        }
    }

    /// A sound: its name, and the button that plays it, stops it and plays it again.
    fn square(&mut self, ui: &mut Ui, place: egui::Rect, path: &Path) {
        let name = path.file_stem().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let now = self.sound.as_ref().filter(|s| s.0 == path).map(|s| s.1.now());
        let (at, there) = (if let Some(Playing::At(at)) = now { Some(at) } else { None }, path.is_file());
        let failed = if let Some(Playing::Failed(why)) = &now { Some(why.as_str()) } else { None };
        ui.painter().rect(
            place,
            4,
            theme::card(),
            Stroke::new(1.0, if at.is_some() { theme::accent() } else { theme::line() }),
            egui::StrokeKind::Inside,
        );
        // Below the buttons, which come after it.
        let r = ui.interact(place, ui.scope_id().with("sound"), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("Sound {name}")));
        r.context_menu(|ui| folder_of(ui, Some(path)));
        let under = r.contains_pointer();
        if under {
            self.wheel(ui);
        }
        let gone = if there { "" } else { "\nIt is no longer there" };
        let why = failed.map(|w| format!("\n{w}")).unwrap_or_default();
        r.on_hover_text(format!(
            "{}{gone}{why}\nMouse wheel: volume of all sounds\nRight click for its folder",
            path.display()
        ));

        let inside = place.shrink(6.0);
        let color = if failed.is_some() || !there { theme::dim() } else { theme::text() };
        let font = egui::TextStyle::Small.resolve(ui.style());
        let mut job = egui::text::LayoutJob::simple(name.clone(), font, color, inside.width());
        // Names have no spaces.
        (job.wrap.max_rows, job.wrap.break_anywhere, job.halign) = (3, true, egui::Align::Center);
        let text = ui.painter().layout_job(job);
        ui.painter().galley(inside.center_top(), text, color);
        let line = match failed {
            Some(_) => Some(("Can't be played".to_owned(), theme::warn())),
            None => under.then(|| (format!("Volume {:.0}%", volume() * 100.0), theme::text())),
        };
        if let Some((line, color)) = line {
            let small = egui::FontId::proportional(9.0);
            let at = inside.center_bottom() - egui::vec2(0.0, 26.0);
            ui.painter().text(at, egui::Align2::CENTER_BOTTOM, line, small, color);
        }

        let mut buttons = Vec::new();
        if at.is_some() {
            buttons.push(("⏹", format!("Stop {name}"), "Stop", false));
            buttons.push(("⟲", format!("Replay {name}"), "From the start", true));
        } else if now.is_some() && failed.is_none() {
            buttons.push(("⟲", format!("Replay {name}"), "Play it again", true));
        } else {
            buttons.push(("▶", format!("Play {name}"), "Play", true));
        }
        let (size, gap) = (egui::vec2(32.0, 22.0), 6.0);
        let wide = buttons.len() as f32 * (size.x + gap) - gap;
        let mut left = inside.center_bottom() - egui::vec2(wide / 2.0, size.y);
        let mut clicked = None;
        // They take no room in the column: else those below would move with the number of buttons.
        let mut over = ui.new_child(egui::UiBuilder::new().max_rect(place));
        for (sign, label, about, plays) in buttons {
            let on = there || !plays;
            let button = egui::Button::new(RichText::new(sign).color(theme::accent()));
            let r = over.push_id(sign, |ui| {
                let own = egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(left, size));
                ui.scope_builder(own, |ui| {
                    ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                    ui.add_enabled_ui(on, |ui| ui.add_sized(size, button)).inner
                })
                .inner
            });
            let r = r.inner;
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label.clone()));
            if r.on_hover_text(about).on_disabled_hover_text("It is no longer there").clicked() {
                clicked = Some(plays);
            }
            left.x += size.x + gap;
        }
        if let Some(at) = at {
            let line = egui::Rect::from_min_size(
                place.left_bottom() + egui::vec2(4.0, -4.0),
                egui::vec2((place.width() - 8.0) * at, 2.0),
            );
            ui.painter().rect_filled(line, 0, theme::accent());
        }
        match clicked {
            Some(true) => {
                self.sound = None;
                let ctx = ui.ctx().clone();
                self.sound = Some((path.to_owned(), Sound::play(path, move || ctx.request_repaint())));
            }
            // It stays the one that was played last: its button plays it again.
            Some(false) => {
                if let Some((_, sound)) = &self.sound {
                    sound.stop();
                }
            }
            None => {}
        }
    }

    /// The wheel over a square: the volume of all sounds. The list around it stands still, but not if it was just moved and
    /// brought the square under the mouse.
    fn wheel(&mut self, ui: &Ui) {
        /// Of the list, until a square takes the wheel.
        const REST: f64 = 0.4;
        /// One notch is 40 points, and 5 percent.
        const WHOLE: f32 = 800.0;
        let (by, time) = ui.input(|i| (i.smooth_scroll_delta().y, i.time));
        if by == 0.0 || self.rolled.is_some_and(|t| time - t < REST) {
            return;
        }
        set_volume(volume() + by / WHOLE);
        self.louder = Some(time);
        ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
        ui.ctx().request_repaint();
    }

    /// No sound goes on without its button: only one of these may.
    pub fn only_sounds(&mut self, all: &[Asset]) {
        self.sound.take_if(|s| !all.iter().any(|a| matches!(a, Asset::Sound(p) if *p == s.0)));
    }

    /// The files that Claude has sent: pictures as such, others by name.
    fn files(&mut self, ui: &mut Ui, all: &[PathBuf]) {
        let (mut clicked, mut copy) = (None, None);
        ui.horizontal_wrapped(|ui| {
            for (n, path) in all.iter().enumerate() {
                let video = claude_media::is_video(path);
                if !claude_media::is_picture(path) && !video {
                    file(ui, path);
                    continue;
                }
                match self.of_file(ui.ctx(), path) {
                    Some(Some(p)) => match small(ui, &p, Some(path), video) {
                        Picked::Large => clicked = Some(n),
                        Picked::Copy => copy = Some(Source::File(path.clone())),
                        Picked::Nothing => {}
                    },
                    Some(None) => file(ui, path),
                    None => drop(ui.spinner()),
                }
            }
        });
        if let Some(source) = copy {
            self.copy(ui.ctx(), &source);
        }
        if let Some(n) = clicked {
            // Files that are no pictures or videos are not among them.
            let seen = |p: &Path| claude_media::is_picture(p) || claude_media::is_video(p);
            let small = |p: &PathBuf| if seen(p) { self.files.get(p).cloned() } else { Some(None) };
            let group = all.iter().map(|p| (Source::File(p.clone()), small(p))).collect();
            self.enlarge(ui.ctx(), group, n);
        }
    }

    /// Those that Claude took or looked at in these steps.
    pub fn pictures_of(&mut self, ui: &mut Ui, items: &[Item]) {
        let tools = items.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None });
        self.pictures(ui, tools.flat_map(chat::shown));
    }

    /// Shows the one at `at` over the whole window; the arrow keys go through all that came with it. Each has the small
    /// one: `None` if it is not made yet, `Some(None)` if it can't be, and then it is left out.
    pub fn enlarge(&mut self, ctx: &egui::Context, all: Vec<(Source, Option<Option<egui::TextureHandle>>)>, at: usize) {
        let fine = |small: &Option<Option<egui::TextureHandle>>| !matches!(small, Some(None));
        let before = all[..at].iter().filter(|(_, small)| fine(small)).count();
        let all: Vec<_> = all.into_iter().filter(|(_, s)| fine(s)).map(|(source, s)| (source, s.flatten())).collect();
        // The clicked one at once, as sharp as it is.
        let Some(first) = all.get(before).and_then(|(source, _)| source.whole(ctx)) else { return };
        let near = HashMap::from([(before, Some(first))]);
        let (zoom, middle) = (1.0, egui::Vec2::splat(0.5));
        self.large = Some(Large { all, at: before, near, sizes: HashMap::new(), made: channel(), zoom, middle });
        ctx.request_repaint();
    }

    /// How far the large one is zoomed, and what of it is in the middle.
    #[cfg(test)]
    pub fn zoomed(&self) -> (f32, egui::Vec2) {
        self.large.as_ref().map(|l| (l.zoom, l.middle)).unwrap()
    }

    /// One is over the whole window.
    pub fn is_large(&self) -> bool {
        self.large.is_some()
    }

    /// The clicked picture, as large as it is or fits. The X, a click beside it or Escape puts it back, and the arrow keys
    /// go to the one before and the next. The wheel zooms. Goes before all else that listens to these keys.
    pub fn show_large(&mut self, ui: &mut Ui) {
        let Some(large) = &mut self.large else { return };
        let key = |k| ui.input_mut(|i| i.count_and_consume_key(egui::Modifiers::NONE, k)) as isize;
        let mut close = key(egui::Key::Escape) > 0;
        let by = key(egui::Key::ArrowRight) - key(egui::Key::ArrowLeft);
        if by != 0 {
            // Else they also go from button to button.
            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
        large.go(ui.ctx(), by);
        // The video of the one on screen runs, no other.
        let video = large.all[large.at].0.video().map(Path::to_path_buf);
        if self.film.as_ref().map(|f| &f.0) != video.as_ref() {
            self.film = video.clone().map(|path| {
                let ctx = ui.ctx().clone();
                let film = Film::play(&path, move || ctx.request_repaint());
                (path, film, None)
            });
        }
        let reel = self.film.as_mut().map(|(_, film, texture)| {
            if let Some(picture) = film.picture() {
                let size = [picture.width() as usize, picture.height() as usize];
                let picture = egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw());
                match texture {
                    Some(t) => t.set(picture, egui::TextureOptions::LINEAR),
                    None => *texture = Some(ui.ctx().load_texture("film", picture, egui::TextureOptions::LINEAR)),
                }
            }
            film.reel()
        });
        let below = if reel.is_some() { 130.0 } else { 100.0 };
        let room = (ui.ctx().content_rect().size() - egui::vec2(60.0, below)).max(egui::Vec2::splat(50.0));
        let (mut picture, many) = (large.picture(room), large.all.len());
        // Its own pictures take the place of the one that stood for it.
        if let Some((_, _, Some(t))) = &self.film {
            let size = t.resolution_vec2();
            picture = Some((t.id(), size * (room / size).min_elem().min(1.0)));
        }
        // What the owner does with the video: play or halt, and where to.
        let space = |i: &mut egui::InputState| i.consume_key(egui::Modifiers::NONE, egui::Key::Space);
        let mut go = reel.as_ref().filter(|_| ui.input_mut(space)).map(|r| !r.playing);
        let mut seek = None;
        let (mut by, mut copy) = (0, false);
        let shown = egui::Modal::new(egui::Id::unique("large picture")).show(ui.ctx(), |ui| {
            let whole = picture.map_or(egui::Vec2::splat(200.0), |(_, size)| size);
            let (size, part) = large.seen(whole, room);
            let least = match () {
                () if reel.is_some() => 320.0_f32.min(room.x),
                () if many > 1 => 180.0_f32.min(room.x),
                () => ui.spacing().interact_size.x,
            };
            ui.set_width(size.x.max(least));
            let line = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            let right = egui::Layout::right_to_left(egui::Align::Center);
            let x = ui.allocate_ui_with_layout(line, right, |ui| {
                let x = ui.button("✖").on_hover_text("Close (Esc)");
                if many > 1 {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        for (sign, name, key, step, on) in [
                            ("◀", "The picture before", "Left arrow", -1, large.at > 0),
                            ("▶", "The next picture", "Right arrow", 1, large.at + 1 < many),
                        ] {
                            let r =
                                ui.add_enabled(on, egui::Button::new(sign)).on_hover_text(format!("{name} ({key})"));
                            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, name));
                            if r.clicked() {
                                by = step;
                            }
                        }
                        ui.label(RichText::new(format!("{} of {many}", large.at + 1)).color(theme::dim()));
                    });
                }
                x
            });
            let x = x.inner;
            x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close the picture"));
            ui.vertical_centered(|ui| match picture {
                Some((id, _)) => {
                    let picture = egui::Image::new((id, size)).uv(part).fit_to_exact_size(size);
                    let mut r = ui.add(picture.alt_text("Large picture").sense(egui::Sense::click_and_drag()));
                    if part.size().min_elem() < 1.0 {
                        r = r.on_hover_and_drag_cursor(egui::CursorIcon::Move);
                    }
                    r.context_menu(|ui| {
                        if reel.is_none() {
                            copy |= copy_of(ui);
                        }
                        folder_of(ui, large.all[large.at].0.path());
                    });
                    match &reel {
                        // A click on a video plays or halts it, and it stays as large as it is.
                        Some(reel) if r.clicked() => go = Some(!reel.playing),
                        Some(_) => {}
                        None => large.moved(ui, &r, whole),
                    }
                }
                None => drop(ui.add_sized(size, egui::Spinner::new())),
            });
            if let Some(reel) = &reel {
                controls(ui, reel, &mut go, &mut seek);
            }
            x.clicked()
        });
        if let Some((_, film, _)) = &self.film {
            if let Some(to) = seek {
                film.seek(to);
            }
            if let Some(go) = go {
                film.set_playing(go);
            }
        }
        if by != 0 {
            large.go(ui.ctx(), by);
            ui.ctx().request_repaint();
        }
        close |= shown.inner || shown.backdrop_response.clicked();
        let copy = copy.then(|| large.all[large.at].0.clone());
        if close {
            (self.large, self.film) = (None, None);
            ui.ctx().request_repaint();
        }
        if let Some(source) = copy {
            self.copy(ui.ctx(), &source);
        }
    }
}

/// Below a video: play or halt, where it is, and how long it takes.
fn controls(ui: &mut Ui, reel: &Reel, go: &mut Option<bool>, seek: &mut Option<f64>) {
    let time = |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60);
    ui.horizontal(|ui| {
        let (sign, name) = if reel.playing { ("⏸", "Halt the video") } else { ("▶", "Play the video") };
        let r = ui.button(sign).on_hover_text(format!("{name} (Space)"));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if r.clicked() {
            *go = Some(!reel.playing);
        }
        let text = format!("{} / {}", time(reel.at), time(reel.seconds));
        ui.label(RichText::new(text).color(theme::dim()));
        let mut at = reel.at;
        ui.spacing_mut().slider_width = (ui.available_width() - 4.0).max(40.0);
        let bar = egui::Slider::new(&mut at, 0.0..=reel.seconds.max(0.1)).show_value(false);
        let r = ui.add(bar);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Place in the video"));
        if r.changed() {
            *seek = Some(at);
        }
    });
    if let Some(why) = &reel.failed {
        ui.label(RichText::new(why).small().color(theme::warn()));
    }
}

/// By where the data stands in memory.
fn place(data: &str) -> (usize, usize) {
    (data.as_ptr() as usize, data.len())
}

fn unreadable(ui: &mut Ui) {
    ui.label(RichText::new("A picture that can't be shown").small().color(theme::dim()));
}

/// `None`: not a picture we can read.
fn texture(ctx: &egui::Context, data: &str, longest: u32) -> Option<egui::TextureHandle> {
    Some(load(ctx, claude_media::preview(data, longest).ok()?))
}

fn load(ctx: &egui::Context, (size, rgba): ([usize; 2], Vec<u8>)) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
    ctx.load_texture("picture", image, egui::TextureOptions::LINEAR)
}

/// As large as `small` shows it.
fn small_size(p: &egui::TextureHandle) -> egui::Vec2 {
    egui::Image::new(p).max_size(SMALL).calc_size(SMALL, Some(p.resolution_vec2()))
}

/// What the owner did with a small picture.
enum Picked {
    Nothing,
    Large,
    Copy,
}

/// In the menu of a picture. True: it is wanted in the clipboard.
fn copy_of(ui: &mut Ui) -> bool {
    let wanted = ui.button("Copy picture").clicked();
    if wanted {
        ui.close();
    }
    wanted
}

/// A picture in the chat, with its file, if that is known.
fn small(ui: &mut Ui, p: &egui::TextureHandle, path: Option<&Path>, video: bool) -> Picked {
    let alt = if video { "Video" } else { "Picture" };
    let small = egui::Image::new(p).max_size(SMALL).corner_radius(4).alt_text(alt);
    let r = ui.add(small.sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::ZoomIn);
    let mut copy = false;
    r.context_menu(|ui| {
        if !video {
            copy = copy_of(ui);
        }
        folder_of(ui, path);
    });
    if video {
        // The sign that it can be played, drawn so that every font has it.
        let (painter, middle) = (ui.painter(), r.rect.center());
        painter.circle_filled(middle, 14.0, Color32::from_black_alpha(160));
        let tip = [egui::vec2(-4.0, -7.0), egui::vec2(8.0, 0.0), egui::vec2(-4.0, 7.0)].map(|d| middle + d);
        painter.add(egui::Shape::convex_polygon(tip.to_vec(), Color32::WHITE, Stroke::NONE));
    }
    let about = match video {
        true => "Click to play it, right click to find its file",
        false => "Click to see it large, right click to copy it or find its file",
    };
    match r.on_hover_text(about).clicked() {
        _ if copy => Picked::Copy,
        true => Picked::Large,
        false => Picked::Nothing,
    }
}

/// In the menu of a picture.
fn folder_of(ui: &mut Ui, path: Option<&Path>) {
    let (there, about) = match path {
        Some(p) if p.is_file() => (true, p.display().to_string()),
        Some(p) if p.parent().is_some_and(Path::is_dir) => {
            (true, format!("{}\nIt is no longer there, only its folder", p.display()))
        }
        Some(p) => (false, format!("{}\nIt is no longer there", p.display())),
        None => (false, "It was put into the message, so only the picture is known and not its file".into()),
    };
    let r = ui.add_enabled(there, egui::Button::new("Open its folder"));
    if r.on_hover_text(&about).on_disabled_hover_text(&about).clicked()
        && let Some(path) = path
    {
        show_in_folder(path);
    }
}

/// Explorer with the file selected, or only its folder if the file is gone.
pub fn show_in_folder(path: &Path) {
    let arg = match path.parent() {
        Some(folder) if !path.is_file() => format!("\"{}\"", folder.display()),
        _ => format!("/select,\"{}\"", path.display()),
    };
    // Explorer knows only this way of writing it.
    explorer(arg.replace('/', "\\").replacen("\\select,", "/select,", 1));
}

/// The file in the program Windows uses for it, or its folder if it is gone.
pub fn open(path: &Path) {
    match path.is_file() {
        true => explorer(format!("\"{}\"", path.display()).replace('/', "\\")),
        false => show_in_folder(path),
    }
}

fn explorer(arg: String) {
    #[cfg(not(test))]
    use std::os::windows::process::CommandExt;
    #[cfg(test)]
    SHOWN.with_borrow_mut(|s| s.push(arg));
    #[cfg(not(test))]
    let _ = std::process::Command::new("explorer.exe").raw_arg(arg).spawn();
}

#[cfg(test)]
pub fn volume() -> f32 {
    VOLUME.get()
}

#[cfg(test)]
pub fn set_volume(to: f32) {
    VOLUME.set(to.clamp(0.0, 1.0));
}

/// Tests are not heard.
#[cfg(test)]
pub struct Sound;

#[cfg(test)]
impl Sound {
    fn play(path: &Path, _: impl Fn() + Send + 'static) -> Sound {
        PLAYED.with_borrow_mut(|p| p.push(path.to_owned()));
        PLAYS.set(Some(Playing::At(0.5)));
        Sound
    }

    fn stop(&self) {
        PLAYS.set(Some(Playing::Over));
    }

    fn now(&self) -> Playing {
        PLAYS.with_borrow(|p| p.clone().unwrap())
    }
}

#[cfg(test)]
impl Drop for Sound {
    fn drop(&mut self) {
        PLAYS.set(None);
    }
}

#[cfg(test)]
thread_local! {
    /// What was played, and how the last one stands.
    pub static PLAYED: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
    pub static PLAYS: std::cell::RefCell<Option<Playing>> = const { std::cell::RefCell::new(None) };
    pub static VOLUME: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// What Explorer would have been started with.
    pub static SHOWN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A file by its name; a click shows it in its folder.
fn file(ui: &mut Ui, path: &Path) {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    let there = path.is_file();
    let r = ui.add_enabled(there, egui::Button::new(name));
    let r = r.on_disabled_hover_text(format!("{}\nIt is no longer there", path.display()));
    if r.on_hover_text(format!("{}\nClick to see it in its folder", path.display())).clicked() {
        show_in_folder(path);
    }
}

pub fn card(line: Color32) -> Frame {
    Frame::new().fill(theme::card()).stroke(Stroke::new(1.0, line)).corner_radius(3).inner_margin(8)
}

pub fn markdown(ui: &mut Ui, md: &mut CommonMarkCache, text: &str) {
    for (n, part) in table::split(text).into_iter().enumerate() {
        match part {
            Part::Text(text) => drop(ui.push_id(n, |ui| CommonMarkViewer::new().show(ui, md, text))),
            Part::Table(rows) => table::show(ui, n, &rows, |ui, cell| drop(CommonMarkViewer::new().show(ui, md, cell))),
        }
    }
}

/// Where the block of a message field stands, and the letter under it.
pub fn block(ui: &Ui, field: &egui::text_edit::TextEditOutput, hint: Option<char>) -> (egui::Rect, Option<char>) {
    let galley = &field.galley;
    let at = field.state.cursor.range(galley).map_or_else(|| galley.end(), |r| r.primary);
    let place = galley.layout_from_cursor(at);
    let row = galley.rows.get(place.row);
    let glyph = row.and_then(|r| r.glyphs.get(place.column.0));
    let font = egui::TextStyle::Body.resolve(ui.style());
    let letter = if galley.text().is_empty() { hint } else { glyph.map(|g| g.chr) }.filter(|c| !c.is_whitespace());
    let width = |c| ui.fonts_mut(|f| f.glyph_width(&font, c));
    // At the end of a line as wide as in the middle of a word.
    let wide = glyph.map(|g| g.advance_width).or(letter.map(width)).filter(|w| *w > 2.0).unwrap_or_else(|| width('n'));
    let line = galley.pos_from_cursor(at).translate(field.galley_pos.to_vec2());
    (egui::Rect::from_min_size(line.min, egui::vec2(wide, line.height())), letter)
}

/// A message field with the block of an old terminal for a cursor. It is always there: full where the keys go, else hollow.
/// `hint`: the first letter of what an empty field says.
pub fn typing(ui: &mut Ui, field: TextEdit<'_>, hint: Option<char>) -> egui::Response {
    typing_at(ui, field, hint).0
}

/// The same, with the laid out text and where it starts.
pub fn typing_at(
    ui: &mut Ui,
    field: TextEdit<'_>,
    hint: Option<char>,
) -> (egui::Response, std::sync::Arc<egui::Galley>, egui::Pos2) {
    let own = std::mem::replace(
        &mut ui.visuals_mut().text_cursor,
        egui::style::TextCursorStyle { stroke: Stroke::NONE, blink: false, ..Default::default() },
    );
    let out = field.show(ui);
    ui.visuals_mut().text_cursor = own;
    let (rect, letter) = block(ui, &out, hint);
    let color = if theme::terminal() { theme::text() } else { theme::accent() };
    let r = out.response.response;
    let paint = ui.painter();
    if r.has_focus() && ui.input(|i| i.focused) {
        paint.rect_filled(rect, 0.0, color);
        if let Some(c) = letter {
            let font = egui::TextStyle::Body.resolve(ui.style());
            paint.text(rect.min, egui::Align2::LEFT_TOP, c, font, ui.visuals().panel_fill);
        }
    } else {
        paint.rect_stroke(rect, 0.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
    }
    (r, out.galley, out.galley_pos)
}

/// The widest line that is still easy to read; code and tables need more than plain text would.
pub const COLUMN: f32 = 760.0;

/// Free space left and right of the conversation.
pub const MARGIN: f32 = 24.0;

/// Draws over the whole width, from the left, with a margin on both sides.
pub fn column<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap().shrink2(egui::vec2(MARGIN, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), add).inner
}

/// Draws in a centred column.
pub fn centred<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut rect = ui.available_rect_before_wrap();
    let side = ((rect.width() - COLUMN) / 2.0).max(0.0).floor();
    rect.min.x += side;
    rect.max.x -= side;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), add).inner
}

/// The title of something that opens, cut off at the edge. Laid out here, because the header ignores the limit of a text.
fn one_line(ui: &Ui, mut title: egui::text::LayoutJob) -> std::sync::Arc<egui::Galley> {
    title.wrap = egui::text::TextWrapping::truncate_at_width((ui.available_width() - 30.0).max(0.0));
    ui.fonts_mut(|f| f.layout_job(title))
}

/// One item, or several quiet steps folded into one line.
pub fn unit(ui: &mut Ui, cache: &mut Cache, items: &[Item], detail: Detail) {
    if theme::terminal() {
        return crate::plain::unit(ui, cache, items, detail);
    }
    let steps = items.iter().filter(|i| matches!(i, Item::Tool(_))).count();
    if steps < 2 || detail == Detail::Everything {
        for i in items.iter().filter(|i| detail != Detail::Normal || !matches!(i, Item::Thinking(_))) {
            item(ui, cache, i, detail);
        }
        return;
    }
    // A line for each kind of work.
    for (kind, these) in crate::plain::kinds(items) {
        if let [one] = these[..] {
            ui.push_id(one, |ui| item(ui, cache, &items[one], detail));
            continue;
        }
        let font = egui::TextStyle::Body.resolve(ui.style());
        let title = crate::plain::kind_title(items, &these);
        let title = egui::text::LayoutJob::simple_singleline(title, font, theme::dim());
        let head = egui::CollapsingHeader::new(one_line(ui, title)).id_salt(("steps", &kind)).show(ui, |ui| {
            for n in &these {
                ui.push_id(n, |ui| item(ui, cache, &items[*n], detail));
            }
        });
        // Closed, the pictures are still there to be seen.
        if head.body_returned.is_none() {
            for n in &these {
                cache.pictures_of(ui, std::slice::from_ref(&items[*n]));
            }
        }
    }
}

fn item(ui: &mut Ui, cache: &mut Cache, item: &Item, detail: Detail) {
    let all = detail == Detail::Everything;
    match item {
        Item::User { text, pictures, .. } => {
            card(theme::accent().gamma_multiply(0.5)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(title) = crate::fold::message(text) {
                    folded(ui, &title, theme::accent(), all, |ui| ui.label(text));
                } else if !text.is_empty() {
                    ui.label(text);
                }
                cache.pictures(ui, pictures.iter().map(|p| (p.as_str(), None)));
            });
        }
        Item::Text(text) => match crate::fold::proof(text).filter(|_| !all) {
            Some((body, proofs)) => {
                markdown(ui, &mut cache.md, &body);
                folded(ui, "proof", theme::dim(), false, |ui| {
                    ui.push_id("proof", |ui| markdown(ui, &mut cache.md, &proofs));
                });
            }
            None => markdown(ui, &mut cache.md, text),
        },
        Item::Reminder(text) => {
            if all {
                ui.label(RichText::new(text).small().color(theme::dim()));
            }
        }
        Item::Thinking(text) => {
            egui::CollapsingHeader::new(RichText::new("Thinking").color(theme::dim()))
                .id_salt(("thinking", all))
                .default_open(all)
                .show(ui, |ui| ui.label(RichText::new(text).color(theme::dim())));
        }
        Item::Tool(t) => tool(ui, cache, t, all),
        Item::Shell(s) => shell(ui, s),
        Item::Note { text, error } => {
            if !all && !error && crate::fold::housekeeping(text) {
                return;
            }
            let said = RichText::new(text).small().color(if *error { theme::bad() } else { theme::dim() });
            match crate::fold::note(text).filter(|_| !*error) {
                Some(title) => folded(ui, &title, theme::dim(), all, |ui| ui.label(said)),
                None => drop(ui.label(said)),
            }
        }
    }
}

/// A long block under its title, shut until it is clicked.
fn folded<R>(ui: &mut Ui, title: &str, color: Color32, open: bool, body: impl FnOnce(&mut Ui) -> R) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let job = egui::text::LayoutJob::simple_singleline(title.to_owned(), font, color);
    egui::CollapsingHeader::new(one_line(ui, job)).id_salt(("fold", title, open)).default_open(open).show(ui, body);
}

fn shell(ui: &mut Ui, s: &Shell) {
    let failed = s.output.as_ref().is_some_and(|o| o.failed);
    card(if failed { theme::bad().gamma_multiply(0.6) } else { theme::accent().gamma_multiply(0.3) }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(format!("! {}", s.command)).monospace().color(theme::accent()));
        let Some(o) = &s.output else {
            ui.label(RichText::new("Running").small().color(theme::dim()));
            return;
        };
        for (n, (text, error)) in [(&o.out, false), (&o.err, true)].into_iter().enumerate() {
            if !text.is_empty() {
                ui.push_id(n, |ui| output(ui, text, error));
            }
        }
        if o.out.is_empty() && o.err.is_empty() {
            ui.label(RichText::new("No output").small().color(theme::dim()));
        }
        if !s.sent {
            ui.label(RichText::new("Claude gets this with your next message").small().color(theme::dim()));
        }
    });
}

fn tool(ui: &mut Ui, cache: &mut Cache, t: &Tool, all: bool) {
    let mark = match chat::outcome(t) {
        Outcome::Running => "…",
        Outcome::Good => "✔",
        Outcome::Failed => "✖",
        Outcome::NotRun => "–",
    };
    let color = went(t);
    card(ui.visuals().widgets.noninteractive.bg_stroke.color).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut title = egui::text::LayoutJob::default();
        let font = egui::TextStyle::Body.resolve(ui.style());
        let mut add = |text: String, color| title.append(&text, 0.0, egui::TextFormat::simple(font.clone(), color));
        add(format!("{mark} "), color);
        let (name, about) = self::title(t);
        add(format!("{name}  "), theme::accent());
        add(about, theme::dim());
        let steps = egui::CollapsingHeader::new(one_line(ui, title))
            .id_salt((&t.id, all))
            .default_open(all)
            .show(ui, |ui| {
                // Its boxes and those of the result need different ids, else they scroll together.
                ui.push_id("input", |ui| input_of(ui, t));
                inner(ui, t);
                if told(t).is_some() {
                    ui.separator();
                }
                result(ui, t);
            });
        if steps.body_returned.is_none() {
            gist(ui, t);
        }
        sent(ui, cache, t);
        cache.pictures(ui, chat::shown(t));
    });
}

/// The color of the mark of a step. Never red, in no look.
pub fn went(t: &Tool) -> Color32 {
    match chat::outcome(t) {
        Outcome::Running | Outcome::Failed => theme::warn(),
        Outcome::Good => theme::good(),
        Outcome::NotRun => theme::dim(),
    }
}

/// Whether Claude has said in words what its command does.
pub fn says(t: &Tool) -> bool {
    t.input["command"].is_string() && t.input["description"].is_string()
}

/// The name of a tool and what it does, for its title. The looks draw what is below here too, so they tell the same.
pub fn title(t: &Tool) -> (String, String) {
    let files = t.input["files"].as_array().filter(|_| !chat::sent(t).is_empty());
    let about = match (files, t.input["description"].as_str().filter(|_| says(t))) {
        (Some(files), _) => format!("{} file{}", files.len(), if files.len() == 1 { "" } else { "s" }),
        (None, Some(about)) => about.to_owned(),
        (None, None) => summary(&t.input),
    };
    (t.name.clone(), about)
}

/// The first lines, and how many more there are. What is cut off a long line is marked too.
pub fn few(text: &str) -> String {
    const LONG: usize = 300;
    let start = |l: &&str| match l.char_indices().nth(LONG) {
        Some((end, _)) => format!("{}…", &l[..end]),
        None => (*l).to_owned(),
    };
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let mut shown = lines.iter().take(FEW).map(start).collect::<Vec<String>>();
    if lines.len() > FEW {
        shown.push(format!("… +{} lines", lines.len() - FEW));
    }
    shown.join("\n")
}

fn quiet(text: String, color: Color32) -> RichText {
    let text = RichText::new(text).color(color);
    if theme::terminal() { text } else { text.monospace() }
}

/// What stays in sight of a shut step: a question with the owner's answer, and what an agent at work is doing. The command and its
/// result are behind the title (owner, 2027-01-01).
pub fn gist(ui: &mut Ui, t: &Tool) {
    for (q, answer) in questions(t) {
        ui.label(quiet(few(q["question"].as_str().unwrap_or_default()), theme::dim()));
        if !answer.is_empty() {
            // The owner's own words, all of them: else they can't tell whether Claude got them.
            ui.label(quiet(format!("You: {answer}"), theme::accent()));
        }
    }
    // Answered in a way the app can't read: then all that was said, as the owner's words are in it.
    if t.name == "AskUserQuestion" && let Some(r) = told(t) {
        ui.label(quiet(few(&r.text), theme::dim()));
    }
    if matches!(chat::outcome(t), Outcome::Running) {
        inner(ui, t);
    }
}

/// Whether anything of a shut step stays below its title: what [`gist`] tells, or what it has sent or shows.
pub fn shows(t: &Tool) -> bool {
    let asks = questions(t).next().is_some();
    let agent = matches!(chat::outcome(t), Outcome::Running) && !t.inner.is_empty();
    asks || agent || !chat::sent(t).is_empty() || chat::shown(t).next().is_some()
}

/// The steps of an agent.
pub fn inner(ui: &mut Ui, t: &Tool) {
    for line in &t.inner {
        ui.label(quiet(line.clone(), theme::dim()));
    }
}

/// All of the result.
pub fn result(ui: &mut Ui, t: &Tool) {
    if let Some(r) = told(t) {
        output(ui, &r.text, false);
    }
}

/// The result, if it says more than what is there already.
fn told(t: &Tool) -> Option<&claude_link::ToolResult> {
    let known = is_edit(&t.input) || !chat::sent(t).is_empty() || chat::answers(t).is_some();
    t.result.as_ref().filter(|r| !r.text.is_empty() && (r.is_error || !known))
}

/// The files that Claude has sent, with what it says about them.
pub fn sent(ui: &mut Ui, cache: &mut Cache, t: &Tool) {
    let files = chat::sent(t);
    if files.is_empty() {
        return;
    }
    if let Some(about) = t.input["caption"].as_str() {
        ui.label(about);
    }
    cache.files(ui, &files);
}

pub fn is_edit(input: &Value) -> bool {
    input["old_string"].is_string() && input["new_string"].is_string()
}

/// The questions of Claude in this call, each with what was answered, if it was.
fn questions(t: &Tool) -> impl Iterator<Item = (&Value, String)> {
    let all = t.input["questions"].as_array().filter(|_| t.name == "AskUserQuestion");
    let mut answers = chat::answers(t).unwrap_or_default().into_iter();
    all.into_iter().flatten().map(move |q| (q, answers.next().unwrap_or_default()))
}

/// What it was asked to do. Questions once, with what was chosen marked, and below it what was written instead.
pub fn input_of(ui: &mut Ui, t: &Tool) {
    let mut any = false;
    for (n, (q, answer)) in questions(t).enumerate() {
        if n > 0 {
            ui.add_space(8.0);
        }
        any = true;
        ui.label(RichText::new(q["question"].as_str().unwrap_or_default()).color(theme::strong()));
        let mut rest = answer.as_str();
        for o in q["options"].as_array().into_iter().flatten() {
            let label = o["label"].as_str().unwrap_or_default();
            // More than one is told as "one, two".
            let after = rest.strip_prefix(label).filter(|r| r.is_empty() || r.starts_with([',', '\n']));
            let on = !label.is_empty() && after.is_some();
            if let Some(after) = after.filter(|_| on) {
                rest = after.trim_start_matches(", ").trim_start();
            }
            let (mark, color) = if on { ("✔", theme::accent()) } else { ("•", theme::dim()) };
            let r = ui.label(RichText::new(format!("{mark} {label}")).color(color));
            if let Some(about) = o["description"].as_str() {
                r.on_hover_text(about);
            }
        }
        if !rest.is_empty() {
            ui.label(RichText::new(format!("You: {rest}")).color(theme::accent()));
        }
    }
    if !any {
        input(ui, &t.name, &t.input);
    }
}

/// What a tool is asked to do, in the form that is easiest to check.
pub fn input(ui: &mut Ui, name: &str, v: &Value) {
    if let Some(path) = v["file_path"].as_str() {
        ui.label(RichText::new(path).monospace().color(theme::dim()));
    }
    if let (Some(old), Some(new)) = (v["old_string"].as_str(), v["new_string"].as_str()) {
        if v["replace_all"] == true {
            ui.label(RichText::new("Replaces every match").color(theme::warn()));
        }
        diff(ui, old, new);
    } else if let Some(content) = v["content"].as_str().filter(|_| name == "Write") {
        diff(ui, "", content);
    } else if let Some(command) = v["command"].as_str() {
        if let Some(d) = v["description"].as_str() {
            ui.label(RichText::new(d).color(theme::dim()));
        }
        output(ui, command, false);
    } else {
        for (key, value) in v.as_object().into_iter().flatten().filter(|(k, _)| *k != "file_path") {
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            ui.label(RichText::new(key).small().color(theme::dim()));
            ui.push_id(key, |ui| output(ui, &text, false));
        }
    }
}

pub fn output(ui: &mut Ui, text: &str, error: bool) {
    let shown: String = text.chars().take(MAX_SHOWN).collect();
    let cut = shown.len() < text.len();
    let color = if error { theme::bad() } else { ui.visuals().text_color() };
    ScrollArea::vertical().id_salt("output").max_height(300.0).show(ui, |ui| {
        ui.add(Label::new(RichText::new(shown).monospace().color(color)).wrap());
    });
    if cut && ui.button("Too long to show: copy all").clicked() {
        ui.ctx().copy_text(text.to_owned());
    }
}

fn diff(ui: &mut Ui, old: &str, new: &str) {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let diff = TextDiff::from_lines(old, new);
    for (n, change) in diff.iter_all_changes().enumerate() {
        if n == 600 {
            job.append("… (more lines)", 0.0, egui::TextFormat::simple(font.clone(), theme::warn()));
            break;
        }
        let (sign, color) = match change.tag() {
            ChangeTag::Delete => ('-', theme::bad()),
            ChangeTag::Insert => ('+', theme::good()),
            ChangeTag::Equal => (' ', theme::dim()),
        };
        let line = format!("{sign} {}\n", change.value().trim_end_matches(['\r', '\n']));
        let mut format = egui::TextFormat::simple(font.clone(), color);
        if sign != ' ' {
            format.background = color.gamma_multiply(0.12);
        }
        job.append(&line, 0.0, format);
    }
    ScrollArea::vertical().id_salt("diff").max_height(360.0).show(ui, |ui| ui.add(Label::new(job).wrap()));
}

/// What the user has filled in for the ask on screen.
#[derive(Default)]
pub struct Draft {
    pub request_id: String,
    pub reason: String,
    pub picks: Vec<Vec<bool>>,
    pub other: Vec<String>,
    /// Rules to keep for the project: always allow.
    pub keep: Vec<String>,
    /// The form of an MCP server.
    pub form: Option<Vec<crate::form::Field>>,
    /// The spelling in `reason` and in each of `other`.
    pub reason_spell: Spelling,
    pub other_spell: Vec<Spelling>,
}

/// The spell checking of the message field, for the fields of a question too.
pub struct Speller<'a> {
    pub base: &'a Spelling,
    /// Where the added words are.
    pub home: Option<&'a Path>,
    /// Enter holds a text with wrong words back once.
    pub hold: bool,
}

/// Marks the wrong words of a field that was just drawn.
fn checked(
    ui: &Ui,
    spell: &mut Spelling,
    by: Option<&Speller<'_>>,
    out: &egui::text_edit::TextEditOutput,
    text: &mut String,
) {
    let Some(by) = by else { return };
    let response = &out.response.response;
    let cursor = out.cursor_range.filter(|_| response.has_focus()).map(|c| c.primary.index.into());
    let shown = response.rect.intersect(ui.clip_rect());
    if spell.held() && response.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        spell.let_go();
    }
    let field = crate::spell::Field { response, galley: &out.galley, origin: out.galley_pos, shown, cursor };
    if let Some(to) = spell.show(ui, &field, text, by.home) {
        let mut state = out.state.clone();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(to))));
        state.store(ui.ctx(), response.id);
        response.request_focus();
    }
}

/// Whether what was to be sent stays, for its spelling. All of the texts are looked at, so that each shows its words.
fn held<'a>(by: Option<&Speller<'_>>, texts: impl Iterator<Item = (&'a mut Spelling, &'a str)>) -> bool {
    let Some(by) = by.filter(|by| by.hold) else { return false };
    texts.fold(false, |held, (spell, text)| spell.holds(text, by.home) | held)
}

/// The arrow down was pressed in this text field of a question: on to the button that sends it, which Enter then presses.
pub fn down(ui: &Ui, field: &egui::Response) -> bool {
    field.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
}

/// Enter was pressed in this text field of a question: that sends it, as its button does.
pub fn enter(ui: &Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

pub const NEW_LINE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter);

/// The same for a field of several lines, before it is drawn: Enter does not get into the text, [`NEW_LINE`] does.
pub fn enter_in(ui: &Ui, field: egui::Id) -> bool {
    // Windows repeats a key that is held: that must not send what is written next.
    let fresh =
        |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. });
    ui.memory(|m| m.has_focus(field))
        && ui.input_mut(|i| {
            let fresh = i.modifiers.is_none() && i.events.iter().any(fresh);
            i.modifiers.is_none() && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) && fresh
        })
}

/// Draws a waiting ask. Gives the reply once the user has decided.
pub fn ask(
    ui: &mut Ui,
    md: &mut CommonMarkCache,
    ask: &Ask,
    draft: &mut Draft,
    by: Option<&Speller<'_>>,
) -> Option<Value> {
    if draft.request_id != ask.request_id {
        *draft = Draft { request_id: ask.request_id.clone(), ..Draft::default() };
        draft.reason_spell = by.map(|by| by.base.sibling()).unwrap_or_default();
    }
    let mut reply = None;
    card(theme::warn()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if ask.tool == claude_link::ELICITATION {
            reply = crate::form::show(ui, ask, &mut draft.form);
            return;
        }
        reply = match ask.input["questions"].as_array().filter(|_| ask.tool == "AskUserQuestion") {
            Some(questions) => question(ui, ask, questions, draft, by),
            None => permission(ui, md, ask, draft, by),
        };
    });
    reply
}

fn permission(
    ui: &mut Ui,
    md: &mut CommonMarkCache,
    ask: &Ask,
    draft: &mut Draft,
    by: Option<&Speller<'_>>,
) -> Option<Value> {
    let plan = ask.input["plan"].as_str().filter(|_| ask.tool == "ExitPlanMode");
    let title = if plan.is_some() { "Start with this plan?".into() } else { format!("Allow {}?", ask.tool) };
    ui.label(RichText::new(title).heading().color(theme::warn()));
    if let Some(d) = ask.description.as_ref().filter(|_| ask.input["description"].is_null()) {
        ui.label(RichText::new(d).color(theme::dim()));
    }
    let room = (ui.ctx().content_rect().height() * 0.4).max(120.0);
    ScrollArea::vertical().id_salt("ask").max_height(room).show(ui, |ui| match plan {
        Some(plan) => markdown(ui, md, plan),
        None => input(ui, &ask.tool, &ask.input),
    });
    let mut reply = None;
    let (yes, no) = ui.input_mut(|i| {
        (i.consume_key(egui::Modifiers::ALT, egui::Key::Y), i.consume_key(egui::Modifiers::ALT, egui::Key::N))
    });
    ui.horizontal_wrapped(|ui| {
        if yes | ui.button(RichText::new(if plan.is_some() { "Approve" } else { "Allow" }).color(theme::good())).clicked()
        {
            reply = Some(request::allow(ask, &[]));
        }
        for s in &ask.suggestions {
            // Kept by the app, not by Claude in its own file: there they can be seen and removed on the settings page.
            if let Some(offer) = rules::offer(s) {
                let text: String = format!("Always allow {}", offer.plain).chars().take(110).collect();
                let tip = format!(
                    "Claude does not ask about this again in this project. To take it back: Project settings (Ctrl+,)\n\n{}",
                    offer.rules.join("\n")
                );
                if ui.button(text).on_hover_text(tip).clicked() {
                    draft.keep = offer.rules;
                    reply = Some(request::allow(ask, &[]));
                }
            } else if ui.button(also(s)).on_hover_text(s.to_string()).clicked() {
                reply = Some(request::allow(ask, std::slice::from_ref(s)));
            }
        }
        let deny = ui.button(RichText::new(if plan.is_some() { "Keep planning" } else { "Deny" }).color(theme::bad()));
        let mut refused = no | deny.clicked();
        let field = TextEdit::singleline(&mut draft.reason).hint_text("Reason or what to do instead");
        let out = field.desired_width(280.0).show(ui);
        checked(ui, &mut draft.reason_spell, by, &out, &mut draft.reason);
        let field = out.response.response;
        if down(ui, &field) {
            // What is written there goes with a no.
            deny.request_focus();
        }
        if enter(ui, &field) {
            // Nothing written is no answer yet.
            match draft.reason.trim() {
                "" => field.request_focus(),
                _ => refused = true,
            }
        }
        if refused {
            if held(by, std::iter::once((&mut draft.reason_spell, draft.reason.as_str()))) {
                field.request_focus();
            } else {
                let reason = draft.reason.trim();
                reply = Some(request::deny(ask, if reason.is_empty() { "The user said no." } else { reason }));
            }
        }
        ui.label(RichText::new("Alt+Y yes, Alt+N no").small().color(theme::dim()));
    });
    reply
}

/// Button text for a choice that allows this and changes something else too. New kinds show as they come.
fn also(s: &Value) -> String {
    let scope = match s["destination"].as_str() {
        Some("session") => " in this conversation".into(),
        None => String::new(),
        Some(d) => format!(" ({d})"),
    };
    let what = match s["type"].as_str() {
        Some("setMode") if s["mode"] == "acceptEdits" => "all file edits".into(),
        Some("setMode") => format!("mode {}", s["mode"].as_str().unwrap_or("?")),
        Some("addRules") => {
            let rules = s["rules"].as_array().into_iter().flatten().map(|r| {
                let tool = r["toolName"].as_str().unwrap_or("?");
                r["ruleContent"].as_str().map_or(tool.to_owned(), |c| format!("{tool}({c})"))
            });
            format!("rule {}", rules.collect::<Vec<_>>().join(", "))
        }
        Some("addDirectories") => {
            let dirs = s["directories"].as_array().into_iter().flatten().filter_map(Value::as_str);
            format!("work in the folder {}", dirs.collect::<Vec<_>>().join(", "))
        }
        _ => s.to_string(),
    };
    let short: String = what.chars().take(90).collect();
    format!("Allow, and {short}{scope}")
}

fn question(ui: &mut Ui, ask: &Ask, questions: &[Value], draft: &mut Draft, by: Option<&Speller<'_>>) -> Option<Value> {
    draft.picks.resize(questions.len(), Vec::new());
    draft.other.resize(questions.len(), String::new());
    draft.other_spell.resize_with(questions.len(), || by.map(|by| by.base.sibling()).unwrap_or_default());
    let mut answers = Vec::new();
    // The questions that are still open, by their text field, and the one in which the arrow down or Enter was pressed.
    let (mut open, mut from, mut entered) = (Vec::new(), None, false);
    let room = (ui.ctx().content_rect().height() * 0.5).max(120.0);
    ScrollArea::vertical().id_salt("questions").max_height(room).show(ui, |ui| {
        for (i, q) in questions.iter().enumerate() {
            let text = q["question"].as_str().unwrap_or_default();
            let options = q["options"].as_array().map(Vec::as_slice).unwrap_or_default();
            let many = q["multiSelect"] == true;
            let (picks, other) = (&mut draft.picks[i], &mut draft.other[i]);
            picks.resize(options.len(), false);
            ui.label(RichText::new(text).heading().color(theme::warn()));
            for (n, o) in options.iter().enumerate() {
                let label = o["label"].as_str().unwrap_or_default();
                let clicked = if many {
                    ui.checkbox(&mut picks[n], label).clicked()
                } else {
                    let hit = ui.radio(picks[n], label).clicked();
                    if hit {
                        picks.fill(false);
                        picks[n] = true;
                    }
                    hit
                };
                if clicked && !many {
                    other.clear();
                }
                if let Some(d) = o["description"].as_str() {
                    ui.indent(("about", i, n), |ui| ui.label(RichText::new(d).small().color(theme::dim())));
                }
            }
            // It grows with its text, so that a long note can be read as a whole while it is written.
            let id = ui.make_persistent_id(("other", i));
            let enter = enter_in(ui, id);
            let before = TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
            let field = TextEdit::multiline(other).id(id).hint_text("Something else").return_key(NEW_LINE);
            let shown = field.desired_rows(1).desired_width(f32::INFINITY).show(ui);
            // The arrow down goes through the text first.
            let row = before.map_or(0, |c| shown.galley.layout_from_cursor(c.primary).row);
            let last = row + 1 >= shown.galley.rows.len();
            checked(ui, &mut draft.other_spell[i], by, &shown, other);
            let typed = shown.response.response;
            if typed.changed() && !many {
                picks.fill(false);
            }
            let chosen = options.iter().zip(picks.iter()).filter(|p| *p.1).filter_map(|(o, _)| o["label"].as_str());
            let all: Vec<&str> = chosen.chain(Some(other.trim()).filter(|t| !t.is_empty())).collect();
            if all.is_empty() {
                open.push((i, typed.id));
            } else {
                answers.push((text.to_owned(), all.join(", ")));
            }
            if enter || last && down(ui, &typed) {
                from = Some(i);
                entered = enter;
            }
        }
    });
    let mut reply = None;
    ui.horizontal(|ui| {
        let ready = answers.len() == questions.len();
        let send = ui.add_enabled(ready, egui::Button::new("Answer"));
        if let Some(from) = from {
            // To the next one that is open, or the first; with none left it can be sent.
            match open.iter().find(|o| o.0 > from).or(open.first()) {
                Some((_, field)) => ui.memory_mut(|m| m.request_focus(*field)),
                None => send.request_focus(),
            }
        }
        if (send.clicked() || (entered && ready))
            && !held(by, draft.other_spell.iter_mut().zip(draft.other.iter().map(String::as_str)))
        {
            reply = Some(request::answer_questions(ask, &answers));
        }
        if ui.button("Skip").clicked() {
            reply = Some(request::deny(ask, "The user didn't answer the questions."));
        }
    });
    reply
}
