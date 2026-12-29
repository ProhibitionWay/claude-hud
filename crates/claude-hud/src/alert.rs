//! The strong sign that a Play-Test starts: a game that a Claude opened for the owner to try. A notice on top of all windows, the
//! taskbar and a sound, each as chosen in the settings. It never takes the focus.

use crate::{
    settings,
    settings::Store,
    theme,
    turns::{self, Row, Seen, Word},
};
use claude_link::place::{self, Area, Handle};
use eframe::egui::{
    self, Align, Color32, Context, Layout, RichText, Sense, Stroke, StrokeKind, Ui, ViewportCommand, ViewportId,
};
use std::{
    collections::HashMap,
    f32::consts::TAU,
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// So often it is looked whether one has started.
const EVERY: Duration = Duration::from_secs(5);
/// One that began longer ago is no news: the app was only just started.
const NEW: u64 = 60;
/// A server and then the game are two commands for one test.
const AGAIN: u64 = 30;
/// Between two programs of one test nothing of it is seen for a moment.
const GONE: u64 = 40;
/// How long the notice stands if it does not wait for a click.
const SHORT: Duration = Duration::from_secs(15);
/// So long its edge blinks.
const BLINKS: Duration = Duration::from_secs(6);
const SIZE: egui::Vec2 = egui::vec2(620.0, 210.0);
const TITLE: &str = "Claude HUD Play-Test";
/// So long it is held at its place: on a screen of another scaling Windows changes its size afterwards.
const FRAMES: u8 = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    Chime,
    Bell,
    Alarm,
}

impl Tone {
    const ALL: [(Tone, &str); 3] = [(Tone::Chime, "Chime"), (Tone::Bell, "Bell"), (Tone::Alarm, "Alarm")];

    fn name(self) -> &'static str {
        Tone::ALL.iter().find(|t| t.0 == self).map_or("", |t| t.1)
    }

    /// A wave file: one channel, 16 bit.
    fn wave(self) -> Vec<u8> {
        const RATE: u32 = 44_100;
        // Overtones: how many times the note, and how strong. Then the notes: when, how high, how long, how fast they fade.
        let (over, notes): (&[(f32, f32)], Vec<[f32; 4]>) = match self {
            Tone::Chime => {
                let run = [523.25, 659.25, 783.99, 1046.5];
                let notes = (0..8).map(|n| [n as f32 * 0.16 + (n / 4) as f32 * 0.5, run[n % 4], 1.2, 4.0]);
                (&[(1.0, 1.0), (2.0, 0.3), (3.0, 0.1)], notes.collect())
            }
            Tone::Bell => {
                let notes = (0..3).map(|n| [n as f32 * 0.8, 587.33, 1.8, 2.5]);
                (&[(1.0, 1.0), (2.0, 0.6), (2.76, 0.4), (5.4, 0.2)], notes.collect())
            }
            Tone::Alarm => {
                let notes = (0..12).map(|n| [n as f32 * 0.2, if n % 2 == 0 { 880.0 } else { 660.0 }, 0.19, 0.0]);
                (&[(1.0, 1.0), (3.0, 0.33), (5.0, 0.2)], notes.collect())
            }
        };
        let end = notes.iter().map(|n| n[0] + n[2]).fold(0.0, f32::max);
        let mut all = vec![0.0_f32; (end * RATE as f32) as usize + 1];
        for [at, high, long, fades] in notes {
            let first = (at * RATE as f32) as usize;
            for (i, to) in all[first..].iter_mut().take((long * RATE as f32) as usize).enumerate() {
                let t = i as f32 / RATE as f32;
                // Without a soft beginning and end it clicks.
                let strength = (t / 0.005).min(1.0) * ((long - t) / 0.02).clamp(0.0, 1.0) * (-fades * t).exp();
                *to += strength * over.iter().map(|o| o.1 * (TAU * high * o.0 * t).sin()).sum::<f32>();
            }
        }
        let most = all.iter().fold(0.01_f32, |m, v| m.max(v.abs()));
        let data = all.len() as u32 * 2;
        let mut file = Vec::with_capacity(44 + data as usize);
        file.extend(b"RIFF");
        file.extend((36 + data).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        file.extend([1_u16, 1].iter().flat_map(|n| n.to_le_bytes()));
        file.extend([RATE, RATE * 2].iter().flat_map(|n| n.to_le_bytes()));
        file.extend([2_u16, 16].iter().flat_map(|n| n.to_le_bytes()));
        file.extend(b"data");
        file.extend(data.to_le_bytes());
        file.extend(all.iter().flat_map(|v| ((v / most * 0.9 * f32::from(i16::MAX)) as i16).to_le_bytes()));
        file
    }
}

/// What the owner wants to happen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wishes {
    pub notice: bool,
    /// The notice stands until it is clicked, or the test is over.
    pub stay: bool,
    pub flash: bool,
    pub sound: bool,
    pub tone: Tone,
    /// Of this sound alone, 0 to 1.
    pub volume: f32,
}

impl Default for Wishes {
    fn default() -> Wishes {
        Wishes { notice: true, stay: true, flash: true, sound: true, tone: Tone::Chime, volume: 0.5 }
    }
}

impl Wishes {
    /// As it is saved: the names of what is on, the sound and its volume. Nothing saved yet: as at first.
    pub fn read(text: &str) -> Wishes {
        let first = Wishes::default();
        if text.is_empty() {
            return first;
        }
        let on = |name| text.split(' ').any(|t| t == name);
        let volume = text.split(' ').find_map(|t| t.parse().ok()).filter(|v: &f32| v.is_finite());
        Wishes {
            notice: on("notice"),
            stay: on("stay"),
            flash: on("flash"),
            sound: on("sound"),
            tone: Tone::ALL.iter().find(|t| on(t.1)).map_or(first.tone, |t| t.0),
            volume: volume.unwrap_or(first.volume).clamp(0.0, 1.0),
        }
    }

    pub fn written(self) -> String {
        let all = [(self.notice, "notice"), (self.stay, "stay"), (self.flash, "flash"), (self.sound, "sound")];
        let on: String = all.iter().filter(|a| a.0).map(|a| format!("{} ", a.1)).collect();
        format!("{on}{} {:.2}", self.tone.name(), self.volume)
    }

    fn any(self) -> bool {
        self.notice || self.flash || self.sound
    }
}

/// A Play-Test in the notice.
#[derive(Debug, Clone)]
struct Test {
    project: String,
    name: String,
    what: String,
    /// When something of it was seen last. `None`: only tried in the settings.
    seen: Option<u64>,
}

struct Notice {
    tests: Vec<Test>,
    since: Instant,
    /// The screen it is on: that with the mouse.
    screen: Option<Area>,
    window: Option<Handle>,
    hold: u8,
    /// Asks whether the owner is still there, before Claude closes it.
    still: bool,
}

pub struct Alert {
    pub wishes: Wishes,
    /// The runs that were told of, or were not new, by project: when the last one began, and when it was told.
    known: HashMap<String, (u64, u64)>,
    notice: Option<Notice>,
    looked: Option<Instant>,
    looks: bool,
    tx: Sender<Seen>,
    rx: Receiver<Seen>,
    /// What conversations are still to be told, and since when.
    pub words: Vec<(Word, Instant)>,
    /// Tried in the settings: the main window flashes too.
    tried: bool,
    #[cfg(test)]
    pub sounds: usize,
}

impl Alert {
    pub fn new(wishes: Wishes) -> Alert {
        let (tx, rx) = channel();
        Alert {
            wishes,
            known: HashMap::new(),
            notice: None,
            looked: None,
            looks: false,
            tx,
            rx,
            words: Vec::new(),
            tried: false,
            #[cfg(test)]
            sounds: 0,
        }
    }

    /// Also while the window is hidden. Returns the projects whose window is to flash; an empty name is the main window.
    pub fn tick(&mut self, ctx: &Context, store: &Store) -> Vec<String> {
        let mut flash = Vec::new();
        while let Ok(seen) = self.rx.try_recv() {
            self.looks = false;
            for w in seen.words {
                // That the owner is back replaces that they went, if that did not get through.
                self.words.retain(|old| old.0.project != w.project);
                self.words.push((w, Instant::now()));
            }
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
            flash.extend(self.told(&seen.plays, now));
            self.ask_still(&seen.plays, &seen.still, now);
        }
        if std::mem::take(&mut self.tried) {
            flash.push(String::new());
        }
        if store.0.is_some() {
            if !self.looks && self.looked.is_none_or(|at| at.elapsed() >= EVERY) {
                (self.looks, self.looked) = (true, Some(Instant::now()));
                let (tx, ctx, store, signs) = (self.tx.clone(), ctx.clone(), store.clone(), self.wishes.any());
                thread::spawn(move || {
                    let _ = tx.send(turns::seen(&store, signs));
                    ctx.request_repaint();
                });
            }
            ctx.request_repaint_after(EVERY);
        }
        let over = |n: &Notice| !self.wishes.stay && !n.still && n.since.elapsed() >= SHORT;
        if self.notice.as_ref().is_some_and(over) {
            self.notice = None;
        }
        if self.notice.is_some() {
            // Else nothing is drawn while the main window is minimized, and so no notice either.
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if self.wishes.flash { flash } else { Vec::new() }
    }

    /// `rows`: the Play-Tests of now. Returns the projects of the new ones.
    pub fn told(&mut self, rows: &[Row], now: u64) -> Vec<String> {
        let mut new = Vec::new();
        for row in rows {
            let Some(since) = row.since else { continue };
            let (began, told) = self.known.get(&row.project).copied().unwrap_or_default();
            if since <= began {
                continue;
            }
            let fresh = now < since + NEW && now >= told + AGAIN;
            self.known.insert(row.project.clone(), (since, if fresh { now } else { told }));
            if fresh {
                let (project, name, what) = (row.project.clone(), row.name.clone(), row.what.clone());
                new.push(Test { project, name, what, seen: Some(now) });
            }
        }
        if let Some(notice) = &mut self.notice {
            for t in &mut notice.tests {
                if t.seen.is_some() && rows.iter().any(|r| r.project == t.project) {
                    t.seen = Some(now);
                }
            }
            notice.tests.retain(|t| t.seen.is_none_or(|seen| now < seen + GONE));
        }
        if self.notice.as_ref().is_some_and(|n| n.tests.is_empty()) {
            self.notice = None;
        }
        let projects: Vec<String> = new.iter().map(|t| t.project.clone()).collect();
        if !new.is_empty() {
            self.give(new);
        }
        projects
    }

    /// Asks whether somebody is there. `still`: the projects whose Play-Test is closed soon. The question goes when it is answered or over.
    fn ask_still(&mut self, rows: &[Row], still: &[String], now: u64) {
        let asks = self.notice.as_ref().is_some_and(|n| n.still);
        if still.is_empty() && asks {
            self.notice = None;
        }
        let rows = rows.iter().filter(|r| still.contains(&r.project));
        let test =
            |r: &Row| Test { project: r.project.clone(), name: r.name.clone(), what: r.what.clone(), seen: Some(now) };
        let tests: Vec<Test> = rows.map(test).collect();
        if !asks && !tests.is_empty() {
            self.notice = None;
            self.give(tests);
            if let Some(n) = &mut self.notice {
                n.still = true;
            }
        }
    }

    fn give(&mut self, new: Vec<Test>) {
        if self.wishes.notice {
            let mut tests = self.notice.take().map(|n| n.tests).unwrap_or_default();
            tests.retain(|t| t.seen.is_some() && !new.iter().any(|n| n.project == t.project));
            tests.extend(new);
            let since = Instant::now();
            self.notice =
                Some(Notice { tests, since, screen: place::screen_in_use(), window: None, hold: FRAMES, still: false });
        }
        if self.wishes.sound {
            #[cfg(test)]
            {
                self.sounds += 1;
            }
            // Tests are not heard.
            if !cfg!(test) {
                claude_media::signal(self.wishes.tone.wave(), self.wishes.volume);
            }
        }
    }

    /// The notice, in a window of its own. Only while drawing.
    pub fn show(&mut self, ctx: &Context) {
        let Some(notice) = &mut self.notice else { return };
        let builder = egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size(SIZE)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_always_on_top()
            // Until it is in its place.
            .with_visible(notice.window.is_some() || ctx.embed_viewports());
        let id = ViewportId::from_hash_of(TITLE);
        let closed = ctx.show_viewport_immediate(id, builder, |ui, _| {
            let closed = body(ui, &notice.tests, notice.since.elapsed(), notice.still);
            closed || ui.input(|i| i.viewport().close_requested())
        });
        if notice.hold > 0 && !ctx.embed_viewports() {
            if notice.window.is_none() {
                notice.window = place::titled(TITLE);
            }
            if let (Some(window), Some(screen)) = (notice.window, notice.screen) {
                place::on_top(window, screen);
            }
            notice.hold -= 1;
            ctx.request_repaint();
        }
        if closed {
            self.notice = None;
        }
    }

    pub fn settings(&mut self, ui: &mut Ui) {
        let w = &mut self.wishes;
        ui.label("When a Play-Test starts, a game that Claude opens for you to try");
        ui.checkbox(&mut w.notice, settings::name(ui, "Show a large notice on top of all windows"));
        ui.indent("notice", |ui| {
            let stay = egui::Checkbox::new(&mut w.stay, "until I click it or the test is over");
            ui.add_enabled(w.notice, stay).on_hover_text("Without this it goes away after 15 seconds");
        });
        ui.checkbox(&mut w.flash, settings::name(ui, "Flash in the taskbar until I use the window"));
        ui.checkbox(&mut w.sound, settings::name(ui, "Play a sound"));
        ui.indent("sound", |ui| {
            ui.add_enabled_ui(w.sound, |ui| {
                ui.horizontal(|ui| {
                    for (tone, name) in Tone::ALL {
                        ui.radio_value(&mut w.tone, tone, name);
                    }
                });
                ui.horizontal(|ui| {
                    let label = ui.label("Volume");
                    let mut percent = w.volume * 100.0;
                    ui.spacing_mut().slider_width = 220.0;
                    let slider = egui::Slider::new(&mut percent, 0.0..=100.0).integer().suffix("%");
                    if ui.add(slider).labelled_by(label.id).changed() {
                        w.volume = percent / 100.0;
                    }
                });
            });
        });
        let any = w.any();
        if ui.add_enabled(any, egui::Button::new("Try it")).clicked() {
            self.tried = true;
            let (name, what) = ("Example project".to_owned(), "only a try".to_owned());
            self.give(vec![Test { project: String::new(), name, what, seen: None }]);
        }
        let text = "Noticed in projects with the check \"One test at a time\", within about 5 seconds.";
        ui.label(RichText::new(text).small().color(theme::dim()));
    }
}

/// What stands in the notice. True: it was clicked.
fn body(ui: &mut Ui, tests: &[Test], since: Duration, still: bool) -> bool {
    let all = ui.ctx().viewport_rect();
    let all = if ui.ctx().embed_viewports() { ui.available_rect_before_wrap() } else { all };
    let anywhere = ui.interact(all, ui.scope_id().with("notice"), Sense::click());
    let blinks = since < BLINKS;
    let lit = !blinks || (since.as_millis() / 350).is_multiple_of(2);
    let edge: Color32 = if lit { theme::accent() } else { theme::line() };
    ui.painter().rect(all, 0.0, theme::card(), Stroke::new(6.0, edge), StrokeKind::Inside);
    if blinks {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
    let inside = egui::UiBuilder::new().max_rect(all.shrink2(egui::vec2(26.0, 20.0)));
    let clicked = ui.scope_builder(inside.layout(Layout::top_down(Align::Min)), |ui| {
        let title = if still { "STILL THERE?" } else { "PLAY-TEST STARTING" };
        ui.label(RichText::new(title).size(20.0).strong().color(theme::accent()));
        let names: Vec<&str> = tests.iter().map(|t| t.name.as_str()).collect();
        let name = RichText::new(names.join(", ")).size(38.0).strong().color(theme::strong());
        ui.add(egui::Label::new(name).truncate().selectable(false));
        let what: Vec<&str> = tests.iter().map(|t| t.what.as_str()).filter(|w| !w.is_empty()).collect();
        let text = if still {
            "Move the mouse, or Claude closes this Play-Test in a minute".to_owned()
        } else {
            format!("Claude opens it for you to try: {}", what.join(", "))
        };
        ui.add(egui::Label::new(RichText::new(text).color(theme::dim())).truncate().selectable(false));
        let size = egui::vec2(120.0, 36.0);
        let at = egui::Rect::from_min_size(ui.max_rect().max - size, size);
        ui.put(at, egui::Button::new(RichText::new(if still { "I'm here" } else { "Got it" }).size(18.0))).clicked()
    });
    clicked.inner || anywhere.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::Kind;

    fn row(project: &str, since: u64) -> Row {
        let kind = Some(Kind::Play);
        Row {
            project: project.into(),
            name: project.to_uppercase(),
            what: "game".into(),
            kind,
            since: Some(since),
            ..Row::default()
        }
    }

    #[test]
    fn each_start_is_told_once_and_old_ones_not() {
        let mut a = Alert::new(Wishes::default());
        assert_eq!(a.told(&[row("old", 1000)], 1000 + NEW), Vec::<String>::new(), "it ran before the app did");
        assert!(a.notice.is_none());
        assert_eq!(a.told(&[row("old", 1000), row("a", 1100)], 1103), ["a"]);
        assert_eq!((a.told(&[row("a", 1100)], 1108).len(), a.sounds), (0, 1));
        assert_eq!(a.told(&[row("a", 1110)], 1113).len(), 0, "the game after its server");
        assert_eq!(a.told(&[row("a", 1200), row("b", 1201)], 1204), ["a", "b"], "a new test");
        let names = |a: &Alert| a.notice.as_ref().unwrap().tests.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!((names(&a), a.sounds), (vec!["A".to_owned(), "B".into()], 2));
        // One that is over goes from the notice, but not in a gap between two of its programs.
        a.told(&[row("b", 1201)], 1204 + GONE - 1);
        assert_eq!(names(&a).len(), 2);
        a.told(&[row("b", 1201)], 1204 + GONE);
        assert_eq!(names(&a), ["B"]);
        a.told(&[], 1204 + 3 * GONE);
        assert!(a.notice.is_none());
    }

    #[test]
    fn it_asks_whether_somebody_is_there_and_stops_when_they_are() {
        let mut a = Alert::new(Wishes { stay: false, ..Wishes::default() });
        let rows = [row("a", 100)];
        a.told(&rows, 101);
        a.ask_still(&rows, &[], 105);
        assert!(!a.notice.as_ref().unwrap().still, "the sign for the start stays");
        for now in [640, 645] {
            a.ask_still(&rows, &["a".into()], now);
            assert!(a.notice.as_ref().unwrap().still);
        }
        assert_eq!(a.sounds, 2, "one for the start, one for this");
        a.ask_still(&rows, &[], 650);
        assert!(a.notice.is_none());
    }

    #[test]
    fn only_what_is_wanted_happens() {
        let mut a = Alert::new(Wishes { notice: false, sound: false, ..Wishes::default() });
        assert_eq!(a.told(&[row("a", 100)], 101), ["a"]);
        assert!(a.notice.is_none() && a.sounds == 0);
        for w in [Wishes::default(), Wishes { stay: false, tone: Tone::Alarm, volume: 0.07, ..a.wishes }] {
            assert_eq!(Wishes::read(&w.written()), w);
        }
        assert_eq!(Wishes::read(""), Wishes::default());
        assert_eq!(Wishes::default().volume, 0.5);
        assert_eq!(Wishes::read("sound 7").volume, 1.0);
        assert!(!Wishes::read("Bell 0.50").any());
    }

    #[test]
    fn the_sounds_are_wave_files_that_begin_and_end_softly() {
        for (tone, name) in Tone::ALL {
            let file = tone.wave();
            assert_eq!((&file[..4], &file[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
            assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()) as usize, file.len() - 44);
            let at = |i: usize| i16::from_le_bytes([file[44 + i * 2], file[45 + i * 2]]);
            let all: Vec<i16> = (0..(file.len() - 44) / 2).map(at).collect();
            let seconds = all.len() as f32 / 44_100.0;
            assert!((2.0..4.0).contains(&seconds), "{name}: {seconds}");
            let most = all.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!((29_000..30_000).contains(&most), "{name}: {most}");
            assert!(all[0].abs() < 300 && all[all.len() - 1].abs() < 300, "{name}");
        }
    }

    /// Without being heard. `TONES`: a folder to keep them in, to listen to.
    #[test]
    #[ignore = "needs a sound card"]
    fn windows_plays_the_sounds_to_their_end() {
        use claude_media::{Playing, Sound};
        let dir = tempfile::tempdir().unwrap();
        let keep = std::env::var_os("TONES").map_or_else(|| dir.path().to_owned(), Into::into);
        claude_media::set_volume(0.0);
        for (tone, name) in Tone::ALL {
            let file = keep.join(format!("{name}.wav"));
            std::fs::write(&file, tone.wave()).unwrap();
            let (began, sound) = (Instant::now(), Sound::play(&file, || ()));
            while matches!(sound.now(), Playing::At(_)) {
                assert!(began.elapsed() < Duration::from_secs(15), "{name}");
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(sound.now(), Playing::Over, "{name}");
            assert!(began.elapsed() > Duration::from_secs(2), "{name}");
        }
    }
}
