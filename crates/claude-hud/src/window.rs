//! The window: a tab for each open project, the start page, and what counts for all of them.
//! Every project is an `App` with its own Claude, conversations, message and terminal. It goes on while another is on screen.

use crate::{
    app::{App, Shared, Sign, Start, name_of, save_png},
    history, intro,
    settings::{self, Choices, Known, Page},
    theme, view,
};
use claude_link::{State, Updater};
use eframe::egui::{
    self, Align, Align2, Key, Layout, Modifiers, Panel, Rect, RichText, ScrollArea, Sense, Stroke, TextStyle, Ui, vec2,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How often the app lets Claude update itself, and looks for a version that another window installed.
const UPDATE: Duration = Duration::from_secs(6 * 3600);
const LOOK: Duration = Duration::from_secs(60);
/// After a check that could not decide or an update that failed.
const RETRY: Duration = Duration::from_secs(3600);
const TAB: egui::Vec2 = vec2(200.0, 28.0);
const GAP: f32 = 3.0;

enum Msg {
    Projects(Vec<PathBuf>),
    Folder(PathBuf),
    /// Where the new project goes.
    Place(PathBuf),
    /// What can be chosen in the defaults.
    Known(Result<Known, String>),
    /// News about Claude's versions.
    Update(State),
}

/// What the app opens by itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Restart {
    Nothing,
    Projects,
    #[default]
    Conversations,
}

impl Restart {
    const ALL: [(Restart, &str, &str); 3] = [
        (Restart::Nothing, "nothing", "No projects open"),
        (Restart::Projects, "projects", "The projects of last time, with new chats"),
        (Restart::Conversations, "conversations", "The projects of last time and their conversations"),
    ];

    pub fn read(text: &str) -> Restart {
        Restart::ALL.into_iter().find(|r| r.1 == text).map(|r| r.0).unwrap_or_default()
    }

    pub fn written(self) -> &'static str {
        Restart::ALL.into_iter().find(|r| r.0 == self).map_or("", |r| r.1)
    }
}

/// The projects that were open, for the next start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    /// The folder, and the conversation if something was said in it.
    pub projects: Vec<(PathBuf, Option<String>)>,
    /// Which one was on screen.
    pub active: usize,
    /// Conversations that were at work behind the one on screen, with their folders.
    pub behind: Vec<(PathBuf, String)>,
}

impl Kept {
    pub fn read(text: &str) -> Kept {
        let v: Value = serde_json::from_str(text).unwrap_or_default();
        let one = |p: &Value| Some((PathBuf::from(p["folder"].as_str()?), p["session"].as_str().map(str::to_owned)));
        Kept {
            projects: v["projects"].as_array().into_iter().flatten().filter_map(one).collect(),
            active: v["active"].as_u64().unwrap_or_default() as usize,
            behind: v["behind"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(one)
                .filter_map(|p| Some((p.0, p.1?)))
                .collect(),
        }
    }

    pub fn written(&self) -> String {
        let one = |p: &(PathBuf, Option<String>)| json!({"folder": p.0.to_string_lossy(), "session": p.1});
        let behind = self.behind.iter().map(|p| one(&(p.0.clone(), Some(p.1.clone())))).collect::<Vec<_>>();
        json!({"projects": self.projects.iter().map(one).collect::<Vec<_>>(), "active": self.active, "behind": behind})
            .to_string()
    }
}

/// The questions for a new project.
#[derive(Default)]
pub struct Creating {
    pub name: String,
    pub place: String,
    problem: Option<String>,
    asked: bool,
}

pub struct Project {
    /// Used once.
    pub key: u64,
    pub cwd: PathBuf,
    /// The conversation it goes on with once it starts.
    resume: Option<String>,
    /// Conversations that were at work behind it.
    waiting: Vec<String>,
    /// It starts after these: its last Claude is still ending.
    after: Vec<JoinHandle<()>>,
    /// Conversations of it that went on without a window.
    kept: Vec<claude_link::Kept>,
    consoles: Vec<claude_link::KeptConsole>,
    /// `None`: not on screen yet since the start of the app, so nothing runs for it.
    pub app: Option<App>,
}

pub struct Window {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// How new projects start.
    base: Start,
    shared: Shared,
    versions: State,
    pub restart: Restart,
    pub open: Vec<Project>,
    /// The key of the project on screen. `None`: the start page.
    active: Option<u64>,
    /// Where Escape on the start page leads.
    before: Option<u64>,
    last_key: u64,
    /// Closed ones, the last at the end.
    closed: Vec<Project>,
    /// The owner is asked whether to close this one although it is at work.
    pub asked: Option<u64>,
    /// The owner is asked whether to close the app although something is at work.
    pub leaving: bool,
    closing: Vec<JoinHandle<()>>,
    /// Conversations that went on without a window and have no tab yet.
    held: Vec<claude_link::Kept>,
    /// The same for programs in terminals.
    consoles: Vec<claude_link::KeptConsole>,
    /// Open when the app was last closed.
    last: Kept,
    recent: Vec<PathBuf>,
    search: String,
    pick: usize,
    want_focus: bool,
    /// The tab on screen has to be in sight.
    reveal: bool,
    limits: Vec<crate::chat::Limit>,
    /// The animation is on screen since then.
    intro_since: Option<Instant>,
    keys: bool,
    settings: bool,
    /// The defaults for projects, in the settings.
    page: Page,
    looking: bool,
    not_kept: Option<String>,
    pub creating: Option<Creating>,
    title: String,
    frames_until_shot: u32,
}

impl Window {
    /// `folders`: open these, whatever else is. The last one is on screen.
    pub fn new(ctx: &egui::Context, mut base: Start, restart: Restart, last: Kept, folders: Vec<PathBuf>) -> Window {
        theme::apply(ctx);
        let (tx, rx) = channel();
        let updater = base.updater.take();
        let mut w = Window {
            ctx: ctx.clone(),
            tx,
            rx,
            shared: Shared {
                notify: base.notify,
                defaults: base.defaults.clone(),
                commands: base.commands,
                ..Shared::default()
            },
            versions: updater.as_ref().map(Updater::known).unwrap_or_default(),
            restart,
            open: Vec::new(),
            active: None,
            before: None,
            last_key: 0,
            closed: Vec::new(),
            asked: None,
            leaving: false,
            closing: Vec::new(),
            held: Vec::new(),
            consoles: Vec::new(),
            last,
            recent: Vec::new(),
            search: String::new(),
            pick: 0,
            want_focus: true,
            reveal: false,
            limits: Vec::new(),
            intro_since: (base.intro && !base.skip_intro).then(Instant::now),
            keys: false,
            settings: false,
            page: Page::default(),
            looking: false,
            not_kept: None,
            creating: None,
            title: String::new(),
            frames_until_shot: 60,
            base,
        };
        if let Some(updater) = updater {
            w.watch_versions(updater);
        }
        w.find_projects();
        w.held = w.base.host.as_ref().map(claude_link::Host::list).unwrap_or_default();
        w.held.retain(|k| !k.taken);
        w.consoles = w.base.host.as_ref().map(claude_link::Host::consoles).unwrap_or_default();
        w.consoles.retain(|k| !k.taken);
        // A picture is for a check, which has nothing to do with the owner's projects.
        if w.restart != Restart::Nothing && w.base.shot.is_none() {
            w.reopen(w.restart == Restart::Conversations, folders.is_empty());
        }
        let next = |w: &Window| {
            w.held.first().map(|k| k.options.cwd.clone()).or_else(|| w.consoles.first().map(|k| k.cwd.clone()))
        };
        while let Some(cwd) = next(&w) {
            let key = w.add(cwd, None);
            if w.active.is_none() && folders.is_empty() {
                w.go(key);
            }
        }
        for folder in folders {
            w.open_folder(folder);
        }
        // They went on without a window, so all of them are at home again at once.
        for at in 0..w.open.len() {
            if !w.open[at].kept.is_empty() || !w.open[at].consoles.is_empty() {
                w.start(at);
            }
        }
        w
    }

    fn find_projects(&self) {
        let (tx, ctx, store) = (self.tx.clone(), self.ctx.clone(), self.base.store.clone());
        thread::spawn(move || {
            let mut all = history::projects();
            // New ones in which nothing was said yet; Claude does not know them.
            for folder in store.folders() {
                if !all.iter().any(|p| same(p, &folder)) {
                    all.push(folder);
                }
            }
            let _ = tx.send(Msg::Projects(all));
            ctx.request_repaint();
        });
    }

    fn watch_versions(&self, updater: Updater) {
        let (tx, ctx, mut last) = (self.tx.clone(), self.ctx.clone(), self.versions.clone());
        thread::spawn(move || {
            let mut update_at = Instant::now();
            loop {
                let now = updater.look();
                let wait = if now.unclear.is_some() { RETRY } else { LOOK };
                if now != last {
                    last = now.clone();
                    if tx.send(Msg::Update(now)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                if Instant::now() >= update_at {
                    // Without a network it fails; that is no news for the owner.
                    let done = updater.update().is_ok();
                    update_at = Instant::now() + if done { UPDATE } else { RETRY };
                    if done && wait == LOOK {
                        continue;
                    }
                }
                thread::sleep(wait);
            }
        });
    }

    fn at(&self, key: u64) -> Option<usize> {
        self.open.iter().position(|p| p.key == key)
    }

    /// Where the tab on screen is. `None`: the start page.
    pub fn active(&self) -> Option<usize> {
        self.at(self.active?)
    }

    pub fn app(&self) -> Option<&App> {
        self.open[self.active()?].app.as_ref()
    }

    pub fn app_mut(&mut self) -> Option<&mut App> {
        let at = self.active()?;
        self.open[at].app.as_mut()
    }

    fn add(&mut self, cwd: PathBuf, resume: Option<String>) -> u64 {
        self.last_key += 1;
        let (kept, others) = std::mem::take(&mut self.held).into_iter().partition(|k| same(&k.options.cwd, &cwd));
        self.held = others;
        let (consoles, others) = std::mem::take(&mut self.consoles).into_iter().partition(|k| same(&k.cwd, &cwd));
        self.consoles = others;
        self.open.push(Project {
            key: self.last_key,
            cwd,
            resume,
            waiting: Vec::new(),
            after: Vec::new(),
            kept,
            consoles,
            app: None,
        });
        self.last_key
    }

    /// Shows this folder: its tab, or a new one.
    pub fn open_folder(&mut self, cwd: PathBuf) {
        let cwd = std::path::absolute(&cwd).unwrap_or(cwd);
        let key = match self.open.iter().find(|p| same(&p.cwd, &cwd)) {
            Some(p) => p.key,
            None => self.add(cwd.clone(), None),
        };
        self.recent.retain(|p| !same(p, &cwd));
        self.recent.insert(0, cwd);
        self.go(key);
    }

    /// The projects of last time. Only the one on screen starts Claude.
    fn reopen(&mut self, conversations: bool, show: bool) {
        let Kept { projects, active, behind } = self.last.clone();
        let mut wanted = None;
        for (i, (cwd, session)) in projects.into_iter().enumerate() {
            if !cwd.is_dir() || self.open.iter().any(|p| same(&p.cwd, &cwd)) {
                continue;
            }
            let waiting = behind.iter().filter(|b| conversations && same(&b.0, &cwd)).map(|b| b.1.clone()).collect();
            let key = self.add(cwd, session.filter(|_| conversations));
            if let Some(p) = self.open.last_mut() {
                p.waiting = waiting;
            }
            if i == active || wanted.is_none() {
                wanted = Some(key);
            }
        }
        if let Some(key) = wanted.filter(|_| show) {
            self.go(key);
        }
    }

    fn go(&mut self, key: u64) {
        self.active = Some(key);
        self.reveal = true;
        self.search.clear();
        self.wake();
        if let Some(app) = self.app_mut() {
            app.shown();
        }
    }

    /// Starts the project on screen if it has not run yet.
    fn wake(&mut self) {
        let Some(at) = self.active() else { return };
        if self.open[at].app.is_some() {
            return;
        }
        if self.open[at].after.iter().any(|t| !t.is_finished()) {
            self.ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        self.start(at);
    }

    fn start(&mut self, at: usize) {
        let p = &mut self.open[at];
        if p.app.is_some() {
            return;
        }
        p.after.clear();
        let kept = std::mem::take(&mut p.kept);
        let waiting = std::mem::take(&mut p.waiting);
        let consoles = std::mem::take(&mut p.consoles);
        let start = Start { kept, consoles, waiting, ..self.base.project(p.cwd.clone(), p.resume.take()) };
        let mut app = App::new(&self.ctx, p.key, start);
        app.share(&self.shared);
        app.update(self.versions.clone());
        p.app = Some(app);
    }

    pub fn start_page(&mut self) {
        if self.active.is_some() {
            self.before = self.active.take();
            self.find_projects();
        }
        self.search.clear();
        self.pick = 0;
        self.want_focus = true;
    }

    /// Closes the tab, or asks first if that would stop something.
    pub fn close(&mut self, key: u64) {
        let Some(at) = self.at(key) else { return };
        if self.open[at].app.as_ref().is_some_and(App::at_work) {
            self.asked = Some(key);
        } else {
            self.close_now(key);
        }
    }

    pub fn close_now(&mut self, key: u64) {
        let Some(at) = self.at(key) else { return };
        let mut p = self.open.remove(at);
        if let Some(app) = p.app.take() {
            p.resume = app.saved();
            p.after = app.finish();
        }
        self.closed.push(p);
        if self.active == Some(key) {
            self.active = None;
            // Its right neighbour, as browsers do.
            match self.open.get(at).or(self.open.last()).map(|p| p.key) {
                Some(next) => self.go(next),
                None => self.start_page(),
            }
        }
    }

    /// Brings back the tab that was closed last.
    fn undo_close(&mut self) {
        let Some(p) = self.closed.pop() else { return };
        let key = match self.open.iter().find(|o| same(&o.cwd, &p.cwd)) {
            Some(there) => {
                let key = there.key;
                self.closing.extend(p.after);
                key
            }
            None => {
                let key = p.key;
                self.open.push(p);
                key
            }
        };
        self.go(key);
    }

    fn pick_folder(&self) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let from = self.recent.first().and_then(|p| p.parent()).map(Path::to_owned);
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new();
            let dialog = if let Some(from) = from { dialog.set_directory(from) } else { dialog };
            if let Some(dir) = dialog.pick_folder() {
                let _ = tx.send(Msg::Folder(dir));
                ctx.request_repaint();
            }
        });
    }

    /// Asks for the name of a new project. The place offered is the last one, else where most projects are.
    pub fn ask_new(&mut self) {
        let place = self.base.place.clone().filter(|p| p.is_dir());
        let place = place.or_else(|| usual_place(&self.recent)).or_else(std::env::home_dir).unwrap_or_default();
        self.creating = Some(Creating { place: place.to_string_lossy().into_owned(), ..Creating::default() });
    }

    fn create(&mut self) {
        let Some(new) = &mut self.creating else { return };
        match make(&new.name, &new.place) {
            Ok(folder) => {
                self.creating = None;
                self.base.place = folder.parent().map(Path::to_owned);
                // Its file is also what keeps it in the list.
                self.not_kept = self.base.store.keep_project(&folder, &Choices::default()).err().map(|e| e.to_string());
                self.open_folder(folder);
            }
            Err(e) => new.problem = Some(e),
        }
    }

    fn new_project(&mut self, ui: &mut Ui) {
        let Some(new) = &mut self.creating else { return };
        let mut cancel = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let (mut create, mut browse) = (false, false);
        let window = egui::Window::new("New project").collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            let label = ui.label("Name");
            let r = ui.add(egui::TextEdit::singleline(&mut new.name).desired_width(420.0)).labelled_by(label.id);
            create |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !std::mem::replace(&mut new.asked, true) {
                r.request_focus();
            }
            let label = ui.label("In the folder");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut new.place).desired_width(340.0)).labelled_by(label.id);
                browse = ui.button("Browse…").clicked();
            });
            let all = Path::new(new.place.trim()).join(new.name.trim());
            ui.label(RichText::new(format!("Makes {}", all.display())).small().color(theme::DIM));
            if let Some(problem) = &new.problem {
                ui.label(RichText::new(problem).color(theme::BAD));
            }
            ui.horizontal(|ui| {
                create |= ui.button(RichText::new("Create project").color(theme::ACCENT)).clicked();
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if browse {
            let (tx, ctx, from) = (self.tx.clone(), self.ctx.clone(), new.place.clone());
            thread::spawn(move || {
                if let Some(dir) = rfd::FileDialog::new().set_directory(from).pick_folder() {
                    let _ = tx.send(Msg::Place(dir));
                    ctx.request_repaint();
                }
            });
        }
        if create {
            self.create();
        } else if cancel {
            self.creating = None;
            self.focus();
        }
    }

    fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Projects(list) => self.recent = list,
                Msg::Folder(cwd) => self.open_folder(cwd),
                Msg::Place(place) => {
                    if let Some(new) = &mut self.creating {
                        new.place = place.to_string_lossy().into_owned();
                    }
                }
                Msg::Known(known) => {
                    self.looking = false;
                    self.page.known = Some(known);
                }
                Msg::Update(now) => {
                    if let Some(good) = &now.good {
                        self.base.exe.clone_from(&good.exe);
                    }
                    self.versions = now;
                    self.open.iter_mut().filter_map(|p| p.app.as_mut()).for_each(|a| a.update(self.versions.clone()));
                }
            }
        }
    }

    /// What was changed in the project on screen counts in the others too. The usage limits belong to the account.
    fn sync(&mut self) {
        if let Some(now) = self.app().map(App::shared) {
            self.shared = now;
        }
        let apps = || self.open.iter().filter_map(|p| p.app.as_ref());
        if let Some(new) = apps().map(|a| &a.chat.limits).find(|l| !l.is_empty() && **l != self.limits) {
            self.limits = new.clone();
        }
        for app in self.open.iter_mut().filter_map(|p| p.app.as_mut()) {
            app.share(&self.shared);
            if app.chat.limits != self.limits {
                app.chat.limits.clone_from(&self.limits);
            }
        }
    }

    fn sign(p: &Project) -> Sign {
        p.app.as_ref().map_or(Sign::Quiet, App::sign)
    }

    /// The title tells it in the taskbar, without a sound or taking the focus.
    fn set_title(&mut self) {
        let title = match self.open.iter().map(Window::sign).max() {
            Some(Sign::Asks) => "Asks you - Claude HUD",
            Some(Sign::Working) => "Working - Claude HUD",
            _ => "Claude HUD",
        };
        if self.title != title {
            self.title = title.into();
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.into()));
        }
    }

    /// Folder names; two of the same name also get the folder they are in.
    fn names(&self) -> Vec<String> {
        let plain: Vec<String> = self.open.iter().map(|p| name_of(&p.cwd)).collect();
        let full = |(p, name): (&Project, &String)| match p.cwd.parent() {
            Some(parent) if plain.iter().filter(|n| *n == name).count() > 1 => format!("{name} ({})", name_of(parent)),
            _ => name.clone(),
        };
        self.open.iter().zip(&plain).map(full).collect()
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        let (ctrl, both) = (Modifiers::CTRL, Modifiers::CTRL | Modifiers::SHIFT);
        let key = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        // Terminals have no use for this one, so it works there too.
        // The longer one first: a pattern without Shift also takes the key with it.
        let step = if key(both, Key::Tab) { -1 } else { key(ctrl, Key::Tab).into() };
        if step != 0 && !self.open.is_empty() {
            let at = match self.active() {
                Some(at) => (at as i32 + step).rem_euclid(self.open.len() as i32) as usize,
                None => 0,
            };
            self.go(self.open[at].key);
        }
        if self.app().is_some_and(App::in_terminal) {
            return;
        }
        if key(ctrl, Key::Slash) || self.keys && key(Modifiers::NONE, Key::Escape) {
            self.keys = !self.keys;
            self.focus();
        }
        if self.settings && key(Modifiers::NONE, Key::Escape) {
            self.settings = false;
            self.focus();
        }
        if key(both, Key::T) {
            self.undo_close();
        }
        if key(ctrl, Key::T) {
            self.start_page();
        }
        if key(ctrl, Key::W)
            && let Some(active) = self.active
        {
            self.close(active);
        }
        let numbers = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8];
        for (i, number) in numbers.into_iter().enumerate() {
            if key(ctrl, number)
                && let Some(p) = self.open.get(i)
            {
                self.go(p.key);
            }
        }
        if key(ctrl, Key::Num9)
            && let Some(p) = self.open.last()
        {
            self.go(p.key);
        }
    }

    fn focus(&mut self) {
        self.want_focus = true;
        if let Some(app) = self.app_mut() {
            app.shown();
        }
    }

    fn strip(&mut self, ui: &mut Ui) {
        Panel::top("projects").show(ui, |ui| {
            ui.spacing_mut().interact_size.y = TAB.y;
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Settings").on_hover_text("Defaults for projects, notifications, start").clicked() {
                        self.settings = !self.settings;
                        self.look();
                    }
                    if ui.button("Keys").on_hover_text("Keyboard shortcuts (Ctrl+/)").clicked() {
                        self.keys = !self.keys;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        self.tabs(ui);
                        let plus = egui::Button::new("+").selected(self.active.is_none()).min_size(vec2(TAB.y, TAB.y));
                        let r = ui.add(plus);
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Open a project"));
                        if r.on_hover_text("Open a project (Ctrl+T)").clicked() {
                            self.start_page();
                        }
                    });
                });
            });
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        if self.open.is_empty() {
            return;
        }
        let (names, count) = (self.names(), self.open.len() as f32);
        let room = ui.available_width() - TAB.y - 2.0 * GAP;
        let width = (room / count - GAP).clamp(90.0, TAB.x).floor();
        let (mut go, mut close, mut drag) = (None, None, None);
        ScrollArea::horizontal().id_salt("tabs").max_width(room).show(ui, |ui| {
            ui.horizontal(|ui| {
                let left = ui.cursor().left();
                for (i, (p, name)) in self.open.iter().zip(&names).enumerate() {
                    let on = self.active == Some(p.key);
                    let (r, x) = tab(ui, p, name, on, width);
                    if on && std::mem::take(&mut self.reveal) {
                        r.scroll_to_me(None);
                    }
                    if x || r.middle_clicked() {
                        close = Some(p.key);
                    } else if r.clicked() {
                        go = Some(p.key);
                    }
                    if r.dragged()
                        && let Some(at) = r.interact_pointer_pos()
                    {
                        drag = Some((i, ((at.x - left) / (width + GAP)).clamp(0.0, count - 1.0) as usize));
                    }
                }
            });
        });
        if let Some((from, to)) = drag.filter(|d| d.0 != d.1) {
            let p = self.open.remove(from);
            self.open.insert(to, p);
        }
        if let Some(key) = go {
            self.go(key);
        }
        if let Some(key) = close {
            self.close(key);
        }
    }

    /// No project on screen: which one to open.
    fn welcome(&mut self, ui: &mut Ui) {
        let key = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let free = !self.keys && !self.settings && self.asked.is_none() && self.creating.is_none();
        if free
            && key(Key::Escape)
            && let Some(before) = self.before.filter(|b| self.at(*b).is_some())
        {
            return self.go(before);
        }
        let wanted = self.search.trim().to_lowercase();
        let fits = |p: &&PathBuf| p.to_string_lossy().to_lowercase().contains(&wanted);
        let found: Vec<PathBuf> = self.recent.iter().filter(fits).cloned().collect();
        let last = found.len().saturating_sub(1);
        if key(Key::ArrowDown) {
            self.pick += 1;
        }
        if key(Key::ArrowUp) {
            self.pick = self.pick.min(last).saturating_sub(1);
        }
        self.pick = self.pick.min(last);
        let mut open = if free && key(Key::Enter) { found.get(self.pick).cloned() } else { None };

        ui.add_space((ui.available_height() * 0.12).min(90.0));
        ui.label(RichText::new("Open a project").heading().strong().color(theme::ACCENT));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Open folder…").on_hover_text("Any folder on this computer").clicked() {
                self.pick_folder();
            }
            if ui.button("New project…").on_hover_text("Makes a new folder and opens it").clicked() {
                self.ask_new();
            }
            let count = self.last.projects.iter().filter(|p| p.0.is_dir()).count();
            if self.open.is_empty() && count > 0 {
                let text =
                    if count == 1 { "Reopen the last project".into() } else { format!("Reopen the last {count}") };
                let names: Vec<String> = self.last.projects.iter().map(|p| name_of(&p.0)).collect();
                if ui.button(text).on_hover_text(format!("With their conversations:\n{}", names.join("\n"))).clicked() {
                    self.reopen(true, true);
                }
            }
        });
        let field = egui::TextEdit::singleline(&mut self.search).hint_text("Search projects. Enter opens");
        let r = ui.add(field.desired_width(f32::INFINITY));
        if r.changed() {
            self.pick = 0;
        }
        if std::mem::take(&mut self.want_focus) {
            r.request_focus();
        }
        ui.add_space(4.0);
        ScrollArea::vertical().id_salt("recent").auto_shrink(false).show(ui, |ui| {
            if found.is_empty() {
                let text = if self.recent.is_empty() { "No projects yet" } else { "Nothing found" };
                ui.label(RichText::new(text).color(theme::DIM));
            }
            for (i, p) in found.iter().enumerate() {
                let there = self.open.iter().any(|o| same(&o.cwd, p));
                let mut text = egui::text::LayoutJob::default();
                let font = TextStyle::Button.resolve(ui.style());
                text.append(&name_of(p), 0.0, egui::TextFormat::simple(font, ui.visuals().text_color()));
                let small = TextStyle::Small.resolve(ui.style());
                let about = format!("{}{}", p.display(), if there { "  (open)" } else { "" });
                text.append(&about, 14.0, egui::TextFormat::simple(small, theme::DIM));
                let row = egui::Button::selectable(i == self.pick, (text, egui::Atom::grow())).truncate();
                let r = ui.add_sized([ui.available_width(), 28.0], row);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Open {}", p.display())));
                if r.clicked() {
                    open = Some(p.clone());
                }
            }
        });
        if let Some(cwd) = open {
            self.open_folder(cwd);
        }
    }

    fn ask_to_close(&mut self, ui: &mut Ui) {
        let Some(at) = self.asked.and_then(|key| self.at(key)) else { return };
        let (key, name) = (self.open[at].key, name_of(&self.open[at].cwd));
        let (mut close, mut keep) = (false, ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
        let window =
            egui::Window::new(format!("Close {name}?")).id(egui::Id::unique("close project")).collapsible(false);
        window.resizable(false).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.label("Something is still going on in this project. Closing it stops that.");
            ui.label("The conversation stays in the project's list.");
            ui.horizontal(|ui| {
                close = ui.button(RichText::new("Stop and close").color(theme::BAD)).clicked();
                keep |= ui.button("Keep it open").clicked();
            });
        });
        if close || keep {
            self.asked = None;
            self.focus();
        }
        if close {
            self.close_now(key);
        }
    }

    /// The cross of the app: the owner is asked first if that would stop something.
    fn leave(&mut self, ctx: &egui::Context) {
        // A second click on the cross means it.
        if self.leaving || self.base.shot.is_some() || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.open.iter().filter_map(|p| p.app.as_ref()).any(App::ends_with_window) {
            self.leaving = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // It may have been closed from the taskbar.
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn ask_to_leave(&mut self, ui: &mut Ui) {
        if !self.leaving {
            return;
        }
        let count: usize = self.open.iter().filter_map(|p| p.app.as_ref()).map(App::working).sum();
        let kept = self.base.host.is_some();
        let text = match count {
            _ if kept => "A command is still running.".to_owned(),
            0 => "Something is still going on.".to_owned(),
            1 => "1 conversation is at work.".to_owned(),
            n => format!("{n} conversations are at work."),
        };
        let mut keep = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let window = egui::Window::new("Close Claude HUD?").collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.label(format!("{text} Closing the app stops that."));
            ui.label(if kept {
                "Conversations and terminals go on without the window. They are here again when you open the app."
            } else {
                "Conversations stay in the list. Auto-Run can go on there later with Continue."
            });
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Stop and close").color(theme::BAD)).clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
                keep |= ui.button("Keep it open").clicked();
            });
        });
        if keep {
            self.leaving = false;
            self.focus();
        }
    }

    /// Reads what can be chosen in the defaults, once.
    fn look(&mut self) {
        if !self.settings || self.looking || matches!(self.page.known, Some(Ok(_))) {
            return;
        }
        self.looking = true;
        self.page.known = None;
        // Not in a project: its own skills are no matter for the defaults.
        let (tx, ctx, exe) = (self.tx.clone(), self.ctx.clone(), self.base.exe.clone());
        let home = std::env::home_dir().unwrap_or_default();
        thread::spawn(move || {
            let _ = tx.send(Msg::Known(settings::look(&exe, &home)));
            ctx.request_repaint();
        });
    }

    fn settings(&mut self, ui: &mut Ui) {
        let window = egui::Window::new("Settings of the app").open(&mut self.settings).collapsible(false);
        let before = self.shared.clone();
        let height = (ui.ctx().content_rect().height() - 120.0).max(200.0);
        let mut click = None;
        window.resizable(false).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.set_width(600.0);
            ScrollArea::vertical().id_salt("app settings").max_height(height).show(ui, |ui| {
                self.shared.notify.settings(ui);
                ui.separator();
                ui.label("When the app starts, open");
                for (restart, _, name) in Restart::ALL {
                    ui.radio_value(&mut self.restart, restart, name);
                }
                ui.checkbox(&mut self.base.intro, "Animation at the start");
                ui.separator();
                ui.label(RichText::new("DEFAULTS FOR PROJECTS").color(theme::ACCENT));
                let text = "They count where a project has not chosen something else on its own Project settings page.";
                ui.label(RichText::new(text).color(theme::DIM));
                if let Some(e) = &self.not_kept {
                    ui.label(RichText::new(format!("The settings could not be saved: {e}")).color(theme::BAD));
                }
                ui.add_space(4.0);
                click = settings::show(ui, &mut self.page, &mut self.shared.defaults, None);
            });
        });
        if click.is_some() {
            self.look();
        }
        if self.shared.defaults != before.defaults {
            self.base.defaults.clone_from(&self.shared.defaults);
            self.not_kept = self.base.store.keep_defaults(&self.base.defaults).err().map(|e| e.to_string());
        }
        if self.shared != before {
            let shared = self.shared.clone();
            self.open.iter_mut().filter_map(|p| p.app.as_mut()).for_each(|a| a.share(&shared));
        }
    }

    fn key_list(&mut self, ui: &mut Ui) {
        const KEYS: &[(&str, &str)] = &[
            ("Enter", "Send"),
            ("Shift+Enter", "New line"),
            ("@", "Mention a file, which Claude reads, or an agent"),
            ("!", "Run a command; Claude gets the result with your next message"),
            ("Ctrl+V", "Paste text or a picture"),
            ("Up / Down", "Earlier messages, in an empty field"),
            ("Esc", "Stop Claude"),
            ("Alt+Y / Alt+N", "Allow or deny what Claude asks"),
            ("Shift+Tab", "Next permission mode"),
            ("Ctrl+T", "Open a project"),
            ("Ctrl+W", "Close the project"),
            ("Ctrl+Shift+T", "Bring back the closed project"),
            ("Ctrl+Tab", "Next project, with Shift the one before"),
            ("Ctrl+1 to 8 / 9", "This project / the last one"),
            ("Ctrl+N", "New chat"),
            ("Alt+Up / Down", "The conversation above or below"),
            ("Ctrl+O", "More or less detail"),
            ("Ctrl+D", "Changes in the project"),
            ("Ctrl+,", "Settings of the project"),
            ("Ctrl+L", "To the message field"),
            ("Ctrl+End", "To the end of the conversation"),
            ("Ctrl+Shift+P", "Commands"),
            ("Ctrl+`", "Terminal"),
            ("Ctrl+Plus / Minus / 0", "Larger, smaller, normal size"),
            ("Ctrl+/", "This list"),
        ];
        let window = egui::Window::new("Keyboard").open(&mut self.keys).collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            egui::Grid::new("keys").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                for (key, what) in KEYS {
                    ui.label(RichText::new(*key).monospace().color(theme::ACCENT));
                    ui.label(*what);
                    ui.end_row();
                }
            });
        });
    }

    /// `--shot`: waits for something to look at, takes the picture, saves it, quits.
    fn shoot(&mut self) {
        let Some(path) = &self.base.shot else { return };
        self.ctx.request_repaint_after(Duration::from_millis(30));
        let settled =
            if self.active.is_some() { self.app().is_some_and(App::settled) } else { !self.recent.is_empty() };
        if settled && self.frames_until_shot > 0 {
            self.frames_until_shot -= 1;
            if self.frames_until_shot == 0 {
                let (path, ctx) = (path.clone(), self.ctx.clone());
                self.ctx.request_screenshot(move |image| {
                    if let Err(e) = save_png(&path, &image) {
                        eprintln!("no picture: {e}");
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
    }

    /// For the next start. With nothing open, the last ones are still offered.
    pub fn kept(&self) -> Kept {
        if self.open.is_empty() {
            return self.last.clone();
        }
        let session = |p: &Project| p.app.as_ref().map_or_else(|| p.resume.clone(), App::saved);
        let projects = self.open.iter().map(|p| (p.cwd.clone(), session(p))).collect();
        let shown = self.active.or(self.before).and_then(|key| self.at(key));
        let behind = |p: &Project| {
            let ids = p.app.as_ref().map_or_else(|| p.waiting.clone(), App::behind);
            ids.into_iter().map(|id| (p.cwd.clone(), id)).collect::<Vec<_>>()
        };
        Kept { projects, active: shown.unwrap_or_default(), behind: self.open.iter().flat_map(behind).collect() }
    }
}

impl eframe::App for Window {
    /// Runs also while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        self.wake();
        self.open.iter_mut().filter_map(|p| p.app.as_mut()).for_each(|a| a.logic(ctx));
        if let Some(app) = self.app_mut() {
            app.news = false;
        }
        self.sync();
        self.set_title();
        self.leave(ctx);
        self.closing.retain(|t| !t.is_finished());
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if let Some(since) = self.intro_since {
            if intro::show(ui, since) {
                return;
            }
            self.intro_since = None;
            // What ended it may be the start of a message: the field gets its first letters only now.
            let typed = |e: &egui::Event| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None };
            let typed: String = ui.input(|i| i.events.iter().filter_map(typed).collect());
            match self.app_mut() {
                Some(app) => app.write(&typed),
                None => self.search += &typed,
            }
        }
        self.shortcuts(ui);
        self.strip(ui);
        self.key_list(ui);
        self.settings(ui);
        self.ask_to_close(ui);
        self.ask_to_leave(ui);
        self.new_project(ui);
        if let Some(app) = self.app_mut() {
            app.ui(ui);
            self.sync();
        } else if self.active.is_some() {
            egui::CentralPanel::default().show(ui, |ui| ui.centered_and_justified(|ui| ui.spinner()));
        } else {
            egui::CentralPanel::default().show(ui, |ui| view::column(ui, |ui| self.welcome(ui)));
        }
        self.shoot();
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(app) = self.app() {
            self.base.terminal_commands = app.terminal_commands().to_vec();
        }
        if self.base.shot.is_none() {
            storage.set_string("projects", self.kept().written());
        }
        storage.set_string("reopen", self.restart.written().into());
        if let Some(place) = &self.base.place {
            storage.set_string("place", place.to_string_lossy().into_owned());
        }
        storage.set_string("notify", self.shared.notify.written());
        storage.set_string("intro", self.base.intro.to_string());
        storage.set_string("commands", self.shared.commands.to_string());
        storage.set_string("terminal_commands", self.base.terminal_commands.join(" "));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Claude can take seconds to end, and until then a window would only hang there.
        claude_link::hide_windows();
        let mut ending = std::mem::take(&mut self.closing);
        for p in self.open.drain(..).chain(self.closed.drain(..)) {
            ending.extend(p.after);
            ending.extend(p.app.map(App::let_go).unwrap_or_default());
        }
        for t in ending {
            let _ = t.join();
        }
    }
}

/// One tab. Returns also whether its cross was clicked.
fn tab(ui: &mut Ui, p: &Project, name: &str, on: bool, width: f32) -> (egui::Response, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, TAB.y), Sense::hover());
    let id = ui.scope_id().with(("project", p.key));
    let r = ui.interact(rect, id, Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let cross = Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(18.0, 18.0));
    let x = ui.interact(cross, id.with("close"), Sense::click());
    x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close {name}")));

    let hovered = r.hovered() || x.hovered();
    let style = if hovered { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
    let fill = if on || hovered { style.bg_fill } else { theme::CARD };
    let paint = ui.painter();
    paint.rect_filled(rect, 3.0, fill);
    if on {
        paint.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, theme::ACCENT));
    }
    let sign = Window::sign(p);
    let (color, state) = match sign {
        Sign::Asks => (theme::WARN, "Asks you"),
        Sign::Working => (theme::ACCENT, "Working"),
        Sign::Limit => (theme::WARN, "Goes on once the usage limit has reset"),
        Sign::Done => (theme::GOOD, "Done"),
        Sign::Quiet => (theme::DIM, if p.app.is_some() { "Open" } else { "Starts when you open it" }),
    };
    let dot = rect.left_center() + vec2(13.0, 0.0);
    if matches!(sign, Sign::Quiet | Sign::Limit) {
        paint.circle_stroke(dot, 3.0, Stroke::new(1.0, color));
    } else {
        paint.circle_filled(dot, 4.0, color);
    }
    let text = RichText::new(name).color(match sign {
        Sign::Asks => theme::WARN,
        _ if on => ui.visuals().text_color(),
        _ => theme::DIM,
    });
    let room = rect.width() - 24.0 - 26.0;
    let text = egui::WidgetText::from(text);
    let text = text.into_galley(ui, Some(egui::TextWrapMode::Truncate), room, TextStyle::Button);
    let place = egui::pos2(rect.left() + 24.0, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(place, text, theme::DIM);
    if on || hovered {
        let color = if x.hovered() { theme::BAD } else { theme::DIM };
        ui.painter().text(cross.center(), Align2::CENTER_CENTER, "✖", TextStyle::Small.resolve(ui.style()), color);
    }
    let closed = x.on_hover_text("Close (Ctrl+W)").clicked();
    let auto = p.app.as_ref().map(|a| format!("\n{}", a.auto_state())).unwrap_or_default();
    (r.on_hover_text(format!("{}\n{state}{auto}", p.cwd.display())), closed)
}

/// The folder that most of these are in; the first of equals.
pub fn usual_place(projects: &[PathBuf]) -> Option<PathBuf> {
    let parents: Vec<&Path> = projects.iter().filter_map(|p| p.parent()).filter(|p| p.is_dir()).collect();
    let count = |p: &Path| parents.iter().filter(|o| same(o, p)).count();
    parents.iter().rev().max_by_key(|p| count(p)).map(|p| p.to_path_buf())
}

/// Makes the folder of a new project.
pub fn make(name: &str, place: &str) -> Result<PathBuf, String> {
    let (name, place) = (name.trim(), Path::new(place.trim()));
    if name.is_empty() {
        return Err("Give it a name".into());
    }
    if name.ends_with('.') || name.contains(|c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c)) {
        return Err(r#"A name can't end with a dot or have any of \ / : * ? " < > |"#.into());
    }
    if !place.is_absolute() || !place.is_dir() {
        return Err("The folder to put it in does not exist".into());
    }
    let folder = place.join(name);
    match std::fs::create_dir(&folder) {
        Ok(()) => Ok(folder),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err("There is already something with that name. To use that folder, take Open folder".into())
        }
        Err(e) => Err(format!("The folder could not be made: {e}")),
    }
}

/// One way to write a folder.
pub fn plain(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// The same folder, however it is written.
fn same(a: &Path, b: &Path) -> bool {
    plain(a) == plain(b)
}
