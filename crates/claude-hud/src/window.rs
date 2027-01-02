//! The window: a tab for each open project, the start page, and what counts for all of them.
//! Every project is an `App` with its own Claude, conversations, message and terminal. It goes on while another is on screen.

pub mod phone;

use crate::{
    alert::{Alert, Wishes},
    app::{App, ChatTab, Shared, Sign, Start, name_of, save_png},
    assets,
    attach::Picture,
    global::Global,
    history::{self, Hit},
    intro,
    live::{self, Live},
    release::{self, Getting, News, Release},
    review,
    screen::{self, Group, One},
    secure::{Chats, Place, Task},
    servers::{Ask, Server},
    settings::{self, Choices, Known, Page, Part},
    setup::{self, Now, Setup, Ways},
    theme, timed, turns, view,
};
use claude_link::{
    State, Updater,
    place::{self, Area, Handle},
};
use eframe::egui::{
    self, Align, Align2, Key, Layout, Modifiers, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextStyle, Ui,
    ViewportCommand, ViewportId, vec2,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// What was clicked in the settings that is done once they are drawn.
#[derive(Default)]
struct Done {
    click: Option<settings::Click>,
    /// Look for a new version of the app.
    check: bool,
    /// Close the settings and go to the project: Claude's own screen is open there.
    close: bool,
    /// Only go to the project.
    go: bool,
}

/// What is chosen for the Live Queue, the projects in it with their names, and when both were on screen last.
type LiveChoice = (Live, Vec<(String, String)>, Instant);

/// The part of the settings about the Live Queue.
fn live_queue(ui: &mut Ui, store: &settings::Store, kept: &mut Option<LiveChoice>, error: &mut Option<String>) {
    // Read again when the page comes back, for it can be changed in the list too.
    let (mut live, projects) = match kept.take().filter(|k| k.2.elapsed() < Duration::from_secs(2)) {
        Some((live, projects, _)) => (live, projects),
        None => (store.live(), turns::projects(store)),
    };
    let was = live.clone();
    live::show(ui, &mut live, &projects);
    if live != was {
        *error = turns::choose(store, &live).err().map(|e| e.to_string());
    }
    *kept = Some((live, projects, Instant::now()));
}

/// How often the app lets Claude update itself, and looks for a version that another window installed.
const UPDATE: Duration = Duration::from_secs(6 * 3600);
const LOOK: Duration = Duration::from_secs(60);
/// After a check that could not decide or an update that failed.
const RETRY: Duration = Duration::from_secs(3600);
const TAB: egui::Vec2 = vec2(200.0, 28.0);
const GAP: f32 = 3.0;
/// A tab dragged this far above or below the tabs leaves them.
const AWAY: f32 = 30.0;
/// The top of a window that takes a tab dropped on it.
const STRIP: f32 = 44.0;
/// So long a window is held at its new place: on a screen of another scaling Windows changes its size afterwards.
const FRAMES: u8 = 12;
const CARRIED: &str = "Claude HUD tab";
/// In the title bar.
pub const TITLE: &str = concat!("Claude HUD v", env!("CARGO_PKG_VERSION"));
/// Pictures a second of a tab at work, as many as Jarvis has.
const RATE: f32 = 15.0;
const NEW_TAB: &str = "New tab";

enum Msg {
    Projects(Vec<PathBuf>),
    /// Chosen in this window.
    Folder(ViewportId, PathBuf),
    /// Where the new project goes.
    Place(ViewportId, PathBuf),
    /// What can be chosen in the defaults.
    Known(Result<Known, String>),
    Servers(Result<Vec<Server>, String>),
    /// News about Claude's versions.
    Update(State),
    /// The icon by the clock was clicked, or a project in its menu.
    Tray(claude_link::tray::Click),
    /// Another exe of the app is where ours was started from.
    Newer,
    /// The newest version of the app that is released.
    Released(Option<Release>),
    /// Some time has passed: ask again.
    Again,
    /// What came of "Get it now!".
    Got(release::Version, Result<(), String>),
    /// What came of the question for admin rights, for the tab with this key.
    Raised(u64, Result<(), String>),
    /// Claude is there, but nobody is signed in.
    SignedOut,
}

/// Nothing was touched for so long: a good moment to go over into a new version.
const QUIET: Duration = Duration::from_secs(10);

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

/// The question for the name of a tab.
pub struct Renaming {
    key: u64,
    pub name: String,
    /// The name of the folder.
    folder: String,
    titled: bool,
    asked: bool,
}

/// Why a project that is to have admin rights does not run.
#[derive(Debug, Clone, PartialEq)]
pub enum Raise {
    /// It waits for the owner's click: Windows never asks by itself.
    Wait,
    /// Windows asks the owner now.
    Asking,
    Failed(String),
}

/// Auto-Run goes on by itself after a new version only in conversations that were in use so short a time ago.
const LATELY: Duration = Duration::from_secs(2 * 3600);

pub struct Project {
    /// Used once.
    pub key: u64,
    /// Empty: a new tab, for which no project was chosen yet.
    pub cwd: PathBuf,
    /// The conversation it goes on with once it starts.
    resume: Option<String>,
    /// Conversations that were at work behind it.
    waiting: Vec<String>,
    /// It starts after these: its last Claude is still ending.
    pub after: Vec<JoinHandle<()>>,
    /// Conversations of it that went on without a window.
    kept: Vec<claude_link::Kept>,
    consoles: Vec<claude_link::KeptConsole>,
    /// Its window was closed just now, and what runs in it went on.
    left: bool,
    /// The app went over into a new version, and Auto-Run has to go on here though Claude has ended.
    went_over: bool,
    /// Said to Claude once it runs.
    first: Option<String>,
    /// It came from somebody else and has this number: Claude asks before each change.
    asks: Option<u64>,
    /// `None`: not on screen yet since the start of the app, so nothing runs for it.
    pub app: Option<App>,
    /// Claude and the terminal have admin rights.
    pub admin: bool,
    /// Set while it can't start for want of them.
    pub raise: Option<Raise>,
    /// Not sent yet when the rights were switched.
    draft: Option<(String, Vec<Picture>)>,
    /// What the owner calls it, while its app does not run.
    called: Option<String>,
    titled: bool,
}

impl Project {
    pub fn blank(&self) -> bool {
        self.cwd.as_os_str().is_empty()
    }

    /// The name the owner gave it.
    fn called(&self) -> Option<&String> {
        self.app.as_ref().map_or(&self.called, |a| &a.mine.name).as_ref()
    }

    fn name(&self) -> String {
        settings::full_name(self.called().map(String::as_str), self.titled(), name_of(&self.cwd))
    }

    /// The name of its folder stands before the one the owner gave it.
    fn titled(&self) -> bool {
        self.app.as_ref().map_or(self.titled, |a| a.mine.titled)
    }
}

/// One window on the screen: its tabs, and what is open on top of them.
pub struct Pane {
    id: ViewportId,
    /// `None`: not made yet.
    handle: Option<Handle>,
    /// Where it opens. Not for the main window.
    area: Option<Area>,
    pub open: Vec<Project>,
    /// The key of the tab on screen. `None`: no tab is open.
    active: Option<u64>,
    /// Where Escape on a new tab leads.
    before: Option<u64>,
    search: String,
    /// Written on a new tab, not sent yet.
    pub words: String,
    /// Why there is no folder to chat in.
    no_chat: Option<String>,
    pick: usize,
    want_focus: bool,
    /// The tab on screen has to be in sight.
    reveal: bool,
    keys: bool,
    pub settings: bool,
    /// Where in them.
    pub place: screen::Place,
    /// Jarvis is on in this window.
    pub jarvis: bool,
    /// The side panel is collapsed in this window.
    pub narrow: bool,
    /// The panel with the pictures is open in this window.
    pub assets: bool,
    /// Context, limits and pace are one line in this window.
    pub short: bool,
    /// Hold-to-talk is on.
    pub talk: bool,
    /// "Secure Chat" is on screen in place of the project.
    pub secure: bool,
    /// "Global Chat" is on screen in place of the project.
    pub global: bool,
    /// The owner is asked whether to close this one although it is at work.
    pub asked: Option<u64>,
    /// The question is about this one conversation of it.
    asked_chat: Option<u64>,
    /// Which project each tab in the row is of.
    slots: Vec<usize>,
    /// The owner is asked whether to close the window although something is at work.
    pub leaving: bool,
    pub creating: Option<Creating>,
    pub renaming: Option<Renaming>,
    /// The owner is asked whether to switch the admin rights of this tab although something is at work.
    pub switching: Option<u64>,
    title: String,
    /// Where the tabs start, and from one to the next.
    row: (f32, f32),
}

/// The field for the relay of "Global Chat".
const GLOBAL_RELAY: &str = "global-relay";

impl Pane {
    fn new(id: ViewportId) -> Pane {
        Pane {
            id,
            handle: None,
            area: None,
            open: Vec::new(),
            active: None,
            before: None,
            search: String::new(),
            words: String::new(),
            no_chat: None,
            pick: 0,
            want_focus: true,
            reveal: false,
            keys: false,
            settings: false,
            place: screen::Place::default(),
            jarvis: false,
            narrow: false,
            assets: false,
            short: false,
            talk: false,
            secure: false,
            global: false,
            asked: None,
            asked_chat: None,
            slots: Vec::new(),
            leaving: false,
            creating: None,
            renaming: None,
            switching: None,
            title: String::new(),
            row: (0.0, TAB.x),
        }
    }

    /// The place among the projects at this point of the tabs.
    fn slot(&self, x: f32) -> usize {
        let tab = ((x - self.row.0) / self.row.1).max(0.0) as usize;
        self.slots.get(tab).copied().unwrap_or(self.open.len())
    }

    fn at(&self, key: u64) -> Option<usize> {
        self.open.iter().position(|p| p.key == key)
    }

    fn shown(&self) -> Option<&Project> {
        self.open.get(self.at(self.active?)?)
    }

    #[cfg(test)]
    pub fn shown_raise(&self) -> Option<Raise> {
        self.shown()?.raise.clone()
    }

    /// The tab with this folder.
    pub fn with(&self, cwd: &Path) -> Option<u64> {
        self.open.iter().find(|p| same(&p.cwd, cwd)).map(|p| p.key)
    }

    pub fn apps(&self) -> impl Iterator<Item = &App> {
        self.open.iter().filter_map(|p| p.app.as_ref())
    }

    /// What tells it from the other windows.
    fn name(&self) -> String {
        self.shown().filter(|p| !p.blank()).map_or_else(|| NEW_TAB.into(), Project::name)
    }
}

/// A tab on its way out of its window.
pub struct Carry {
    key: u64,
    name: String,
    /// Where its window would be.
    area: Option<Area>,
    /// The window that takes it if it is let go now, and its place among the tabs there.
    pub over: Option<(ViewportId, usize)>,
    /// What letting go does otherwise.
    alone: bool,
}

/// Beside the setting that lets messages wait.
const IDLE_WARNING: &str = "Off: a message interrupts Claude while it works, which is inefficient.";

pub struct Window {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// How new projects start.
    base: Start,
    pub shared: Shared,
    versions: State,
    pub restart: Restart,
    /// The window being worked on: the main one, except while another is drawn (`within`).
    pub pane: Pane,
    /// Windows made by dragging a tab out.
    pub others: Vec<Pane>,
    pub carry: Option<Carry>,
    /// Windows on their way to a place, for so many frames more.
    moving: Vec<(Handle, Area, u8)>,
    last_key: u64,
    /// Closed ones, the last at the end.
    closed: Vec<Project>,
    closing: Vec<JoinHandle<()>>,
    /// Conversations that went on without a window and have no tab yet.
    held: Vec<claude_link::Kept>,
    /// The same for programs in terminals.
    consoles: Vec<claude_link::KeptConsole>,
    /// Open when the app was last closed.
    last: Kept,
    recent: Vec<PathBuf>,
    limits: Vec<crate::chat::Limit>,
    /// The animation is on screen since then.
    intro_since: Option<Instant>,
    /// After it, the ring is on its way into the place of Jarvis.
    landing_since: Option<Instant>,
    /// The defaults for projects, in the settings.
    page: Page,
    /// The first start: it stands in place of all else in the main window.
    pub setup: Option<Setup>,
    looking: bool,
    not_kept: Option<String>,
    live: Option<LiveChoice>,
    /// The sign for a Play-Test.
    pub alert: Alert,
    pub secure: Chats,
    pub global: Global,
    pub phones: crate::phone::Phones,
    frames_until_shot: u32,
    /// A new version of the app is ready to go over into.
    pub newer: bool,
    /// Newer versions of its source.
    pub releases: News,
    pub assets: assets::Assets,
    /// The window had the focus in the last frame.
    focused: bool,
    /// The app closes for it, with the choice of the owner about Claude at the end of the app.
    renewing: Option<bool>,
    /// The last sign of the owner here.
    touched: Instant,
    /// When projects that do not run yet were last asked for timed messages.
    timed_asked: Option<Instant>,
    /// For so many frames more the window is kept out of the owner's way.
    settling: u8,
    /// While a project runs as admin its keeper knows that the app is open, and does not end between two conversations.
    admin_here: Option<Arc<AtomicBool>>,
    /// The look as the keepers hear it, for the icon by the clock.
    pub worn: Arc<Mutex<&'static str>>,
    /// The icons made so far. They stay: Windows may still show one.
    icons: Vec<(theme::Look, place::Icons)>,
    /// The windows that have the icon of this look.
    dressed: Vec<(Handle, theme::Look)>,
}

impl Window {
    /// `folders`: open these, whatever else is. The last one is on screen.
    pub fn new(ctx: &egui::Context, mut base: Start, restart: Restart, last: Kept, folders: Vec<PathBuf>) -> Window {
        theme::apply(ctx, base.look);
        theme::set_flat(base.flat_jarvis);
        theme::set_flat_clawd(base.flat_clawd);
        theme::set_flat_cyber(base.flat_cyber);
        let (tx, rx) = channel();
        let updater = base.updater.take();
        let mut assets = assets::Assets::default();
        base.studio = assets.ready(base.make_assets, base.assets_folder.as_deref());
        let mut w = Window {
            ctx: ctx.clone(),
            tx,
            rx,
            shared: Shared {
                notify: base.notify,
                defaults: base.defaults.clone(),
                commands: base.commands,
                chat_list: base.chat_list,
                stop_on_close: base.stop_on_close,
                no_suggestions: base.no_suggestions,
                no_away: base.no_away,
                no_idle_send: base.no_idle_send,
                no_hold: base.no_hold,
                no_copy: base.no_copy,
                no_marks: base.no_marks,
                no_todos: base.no_todos,
                no_news: base.no_news,
                no_list: base.no_list,
                spelling: base.spelling,
                no_spell_hold: base.no_spell_hold,
                keep: base.keep,
                studio: base.studio.clone(),
                ..Shared::default()
            },
            versions: updater.as_ref().map(Updater::known).unwrap_or_default(),
            restart,
            pane: Pane {
                settings: base.settings || base.page,
                jarvis: base.jarvis,
                narrow: base.narrow,
                assets: base.assets,
                short: base.short,
                talk: base.talk,
                ..Pane::new(ViewportId::ROOT)
            },
            others: Vec::new(),
            carry: None,
            moving: Vec::new(),
            last_key: 0,
            closed: Vec::new(),
            closing: Vec::new(),
            held: Vec::new(),
            consoles: Vec::new(),
            last,
            recent: Vec::new(),
            limits: Vec::new(),
            intro_since: (base.intro && !base.skip_intro).then(Instant::now),
            landing_since: None,
            page: Page::default(),
            setup: None,
            looking: false,
            not_kept: None,
            live: None,
            alert: Alert::new(Wishes::default()),
            // A picture is taken beside the app that is open: it must not write, delete or connect in its place.
            secure: Chats::new(
                ctx,
                base.store.0.as_deref().filter(|_| base.shot.is_none()),
                &base.never_send,
                base.secure_at,
            ),
            global: Global::new(ctx, base.store.0.as_deref(), base.shot.is_none()),
            phones: crate::phone::Phones::new(ctx, base.store.0.clone()),
            frames_until_shot: 60,
            newer: false,
            releases: News::new(&base),
            assets,
            focused: false,
            renewing: None,
            touched: Instant::now(),
            timed_asked: None,
            admin_here: None,
            worn: Arc::new(Mutex::new(base.look.written())),
            icons: Vec::new(),
            dressed: Vec::new(),
            settling: if base.again.as_ref().is_some_and(|a| !a.front) { 6 } else { 0 },
            base,
        };
        if let Some(exe) = w.base.own.clone() {
            w.watch_exe(exe);
        }
        if let Some(updater) = updater {
            w.watch_versions(updater);
        }
        if w.base.news {
            w.watch_github();
        }
        w.look_for_claude();
        w.find_projects();
        w.held = w.hosts().flat_map(claude_link::Host::list).collect();
        w.held.retain(|k| !k.taken);
        w.consoles = w.hosts().flat_map(claude_link::Host::consoles).collect();
        w.consoles.retain(|k| !k.taken);
        w.look();
        // A picture is for a check, which has nothing to do with the owner's projects.
        let again = w.base.again.is_some();
        if (again || w.restart != Restart::Nothing) && w.base.shot.is_none() {
            w.reopen(again || w.restart == Restart::Conversations, folders.is_empty(), again);
        }
        let next = |w: &Window| {
            w.held.first().map(|k| k.options.cwd.clone()).or_else(|| w.consoles.first().map(|k| k.cwd.clone()))
        };
        while let Some(cwd) = next(&w) {
            let key = w.add(cwd, None);
            if w.pane.active.is_none() && folders.is_empty() {
                w.go(key);
            }
        }
        for folder in folders {
            w.open_folder(folder);
        }
        // They went on without a window, so all of them are at home again at once.
        for at in 0..w.pane.open.len() {
            let p = &w.pane.open[at];
            if !p.kept.is_empty() || !p.consoles.is_empty() || p.went_over {
                w.start(at);
            }
        }
        if w.base.page {
            w.pane.place.open(w.pane.active, None);
        }
        // Opening the projects has closed it.
        w.pane.secure = w.base.secure == Some(true);
        w.pane.global = !w.pane.secure && w.base.global == Some(true);
        w
    }

    /// What a click on the icon by the clock does.
    pub fn on_click(&self) -> impl FnMut(claude_link::tray::Click) + Send + 'static {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        move |click| {
            let _ = tx.send(Msg::Tray(click));
            ctx.request_repaint();
        }
    }

    /// The owner asked for it, so here it may take the focus.
    pub fn come_forward(&mut self, folder: Option<PathBuf>) {
        let id = folder.as_ref().and_then(|f| self.others.iter().find(|p| p.with(f).is_some())).map(|p| p.id);
        if let Some(folder) = folder {
            self.open_by_hand(folder);
        }
        let id = id.unwrap_or(ViewportId::ROOT);
        self.ctx.send_viewport_cmd_to(id, ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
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

    /// At the start: is there a Claude, and is somebody signed in? Only a clear no opens the page.
    fn look_for_claude(&mut self) {
        let Some(anyway) = self.base.setup else { return };
        let none = self.base.exe == Path::new(crate::app::NO_CLAUDE);
        if anyway || none && !setup::on_path() {
            self.setup = Some(Setup::new((!none).then(|| self.base.exe.clone()), Ways::default()));
            return;
        }
        let (tx, ctx, exe) = (self.tx.clone(), self.ctx.clone(), self.base.exe.clone());
        thread::spawn(move || {
            if claude_link::signed_in(&exe) == Some(false) {
                let _ = tx.send(Msg::SignedOut);
                ctx.request_repaint();
            }
        });
    }

    /// The page for it, if there is one. `true`: nothing else is drawn.
    fn set_up(&mut self, ui: &mut Ui) -> bool {
        if self.pane.id != ViewportId::ROOT {
            return false;
        }
        // All are asked, so that none opens the page again later.
        let wants = self.apps_mut().filter_map(|a| std::mem::take(&mut a.wants_claude).then_some(())).count() > 0;
        if wants && self.setup.is_none() {
            self.setup = Some(Setup::new(None, Ways::default()));
        }
        let Some(setup) = &mut self.setup else { return false };
        let now = setup.show(ui);
        if let Some(exe) = setup.exe().filter(|_| self.base.exe == Path::new(crate::app::NO_CLAUDE)) {
            // Projects that are open find it when they start Claude.
            self.base.exe.clone_from(exe);
        }
        if now == Now::Closed {
            self.setup = None;
            self.focus();
            ui.ctx().request_repaint();
        }
        true
    }

    fn watch_exe(&self, exe: PathBuf) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let mut watch = claude_link::renew::Watch::new(exe);
        thread::spawn(move || {
            while !watch.look() {
                thread::sleep(Duration::from_secs(3));
            }
            let _ = tx.send(Msg::Newer);
            ctx.request_repaint();
        });
    }

    /// Has the newest release asked for as often as it is set. The app only tells of it.
    fn watch_github(&self) {
        let (tx, ctx, every) = (self.tx.clone(), self.ctx.clone(), self.releases.every.clone());
        thread::spawn(move || {
            // The first time at once.
            let mut asked = None::<Instant>;
            loop {
                if asked.is_none_or(|a| release::time_for(a.elapsed(), &every)) {
                    asked = Some(Instant::now());
                    if tx.send(Msg::Again).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                thread::sleep(release::LOOK);
            }
        });
    }

    /// "Check now".
    fn check_now(&mut self) {
        self.releases.check_now();
        self.ask_news();
    }

    /// The button with the arrows: looks for a new version and brings it in.
    fn check_and_get(&mut self) {
        if !self.newer {
            self.releases.check_and_get();
            return self.ask_news();
        }
        // It is here already, only the restart is missing.
        match self.in_the_way() {
            None => self.renew(),
            Some(why) => {
                (self.releases.getting, self.releases.at_once) = (Getting::Done, true);
                self.releases.say(format!("The new version is here. The app restarts later: {why}"));
            }
        }
    }

    /// What a press of that button came to, for some seconds.
    fn tell_answer(&mut self, ui: &mut Ui) {
        const STAYS: Duration = Duration::from_secs(8);
        let Some((since, text)) = &self.releases.answer else { return };
        match STAYS.checked_sub(since.elapsed()) {
            Some(left) => {
                ui.ctx().request_repaint_after(left);
                let short = text.split_once(": ").map_or(text.as_str(), |t| t.0);
                ui.label(RichText::new(short).color(theme::dim())).on_hover_text(text);
            }
            None => self.releases.answer = None,
        }
    }

    /// Asks whether a newer version of the app is released: when the app opens, when its window is chosen again, when another
    /// project is, and as often as it is set, never more often.
    fn ask_news(&mut self) {
        let Some(ask) = self.releases.due() else { return };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            let _ = tx.send(Msg::Released(ask()));
            ctx.request_repaint();
        });
    }

    /// Tells it, and brings it in when the owner wants that.
    fn tell_news(&mut self, ui: &mut Ui) {
        let Some(new) = self.releases.shown().cloned() else { return };
        let version = format!("v{}", claude_link::dotted(new.version));
        let (text, color, about) = match &self.releases.getting {
            Getting::Failed(which, why) if *which == new.version => {
                let what = if why.starts_with(review::STOPPED) { "was stopped" } else { "did not work" };
                (format!("{version} {what}"), theme::bad(), format!("The app is as it was. {why}"))
            }
            Getting::No | Getting::Failed(..) => {
                let about = match (&self.releases.source, self.base.self_update) {
                    (Some(_), true) if !new.holds => {
                        "A newer Claude HUD is released. It is not installed by itself yet: its exe is not there, or your source has changes \
                         that are not in it"
                    }
                    (_, true) => "A newer Claude HUD is released. It is installed by itself",
                    _ => "A newer Claude HUD is released. Nothing changes without a click here",
                };
                (format!("{version} is out"), theme::good(), about.to_owned())
            }
            Getting::Busy => {
                let about = "It is on its way, which can take some minutes. Go on meanwhile: the app restarts by itself after it";
                let what = match self.releases.step.load(std::sync::atomic::Ordering::Relaxed) {
                    review::READING => "Claude checks",
                    review::BUILDING => "Building",
                    _ => "Getting",
                };
                ui.label(RichText::new(format!("{what} {version} …")).color(theme::good())).on_hover_text(about);
                ui.ctx().request_repaint_after(Duration::from_secs(1));
                return;
            }
            // From here on it is as with every new exe: "Restart" beside this, or by itself.
            Getting::Done => {
                if self.releases.at_once && !self.newer {
                    ui.label(RichText::new(format!("Restarting into {version} …")).color(theme::good()));
                }
                return;
            }
        };
        let mut get = false;
        let r = ui.menu_button(RichText::new(text).color(color), |ui| {
            // Who builds it from the source was only irritated by it (OmicronVega, 2026-12-25).
            if self.releases.can_get() && self.releases.source.is_none() {
                let about = if self.releases.build {
                    "Claude reads what has changed and this PC builds it, then the app restarts. Claude goes on meanwhile"
                } else {
                    "Gets it from GitHub, then the app restarts. Claude goes on meanwhile"
                };
                get = ui.button("Get it now!").on_hover_text(about).clicked();
            }
            if let Some(page) = &new.page
                && ui.button("What is new (GitHub)").clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(page));
            }
            if ui.button("Hide until the next one").clicked() {
                self.releases.hidden = Some(new.version);
            }
        });
        r.response.on_hover_text(about);
        if get {
            self.releases.at_once = true;
            self.get_release(new.version);
        }
    }

    fn get_release(&mut self, version: release::Version) {
        let Some(work) = self.releases.get(version, &self.base.exe) else { return };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            let _ = tx.send(Msg::Got(version, work()));
            ctx.request_repaint();
        });
    }

    /// Why the app can't go over into the new version now.
    fn in_the_way(&self) -> Option<&'static str> {
        if self.setup.as_ref().is_some_and(Setup::works) {
            return Some("Claude is being set up");
        }
        if self.assets.setup.works() {
            return Some("the models for assets are being downloaded");
        }
        if self.panes().any(|p| !p.words.trim().is_empty()) {
            return Some("there are words on a new tab that were not sent");
        }
        self.panes().flat_map(Pane::apps).find_map(App::in_the_way)
    }

    /// Goes over into the new version if that disturbs nobody and nothing is lost.
    fn renew_by_itself(&mut self) {
        // Who asked for it wants the restart too.
        let wanted = self.base.renew || self.releases.getting == Getting::Done;
        if !self.newer || self.renewing.is_some() || !wanted {
            return;
        }
        // After a press the owner waits for it, and it is as with the "Restart" button.
        let at_once = self.releases.at_once;
        let quiet = self.touched.elapsed();
        if quiet < QUIET && !at_once {
            self.ctx.request_repaint_after(QUIET - quiet);
            return;
        }
        let busy = |p: &Pane| {
            p.asked.is_some()
                || p.leaving
                || p.creating.is_some()
                || p.renaming.is_some()
                || p.settings && !at_once
                || p.switching.is_some()
                || p.open.iter().any(|p| p.raise == Some(Raise::Asking))
        };
        // More windows would come back as one.
        if !self.others.is_empty() && !at_once
            || self.carry.is_some()
            || busy(&self.pane)
            || self.in_the_way().is_some()
            || claude_link::renew::full_screen()
        {
            self.ctx.request_repaint_after(Duration::from_secs(5));
            return;
        }
        self.renew();
    }

    /// Lets go of the conversations, closes the app and has the new version started (`main.rs`). Claude notices nothing.
    pub fn renew(&mut self) {
        let see = |i: &egui::InputState| (i.viewport().focused == Some(true), i.viewport().minimized == Some(true));
        let (front, minimized) = self.ctx.input_for(ViewportId::ROOT, see);
        if let Ok(mut next) = self.base.next.lock() {
            *next = Some(crate::app::Again { front, minimized, drafts: Vec::new() });
        }
        self.close_all(false);
    }

    /// Closes all windows without a question. `ends`: whether Claude ends too, only this once instead of what the owner has set.
    fn close_all(&mut self, ends: bool) {
        self.renewing.get_or_insert(self.shared.stop_on_close);
        if self.shared.stop_on_close != ends {
            self.shared.stop_on_close = ends;
            let shared = self.shared.clone();
            self.apps_mut().for_each(|a| a.share(&shared));
        }
        self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
    }

    /// What is written in the message fields, also of tabs that were not opened since the last time.
    fn drafts(&self) -> Vec<(PathBuf, String)> {
        let open =
            self.panes().flat_map(|p| &p.open).filter_map(|p| Some((p.cwd.clone(), p.app.as_ref()?.input.clone())));
        let before = self.base.again.iter().flat_map(|a| a.drafts.clone());
        open.chain(before).filter(|d| !d.1.is_empty()).collect()
    }

    fn at(&self, key: u64) -> Option<usize> {
        self.pane.at(key)
    }

    /// Works on another window for a moment.
    pub fn within<R>(&mut self, i: usize, act: impl FnOnce(&mut Window) -> R) -> R {
        std::mem::swap(&mut self.pane, &mut self.others[i]);
        let r = act(self);
        std::mem::swap(&mut self.pane, &mut self.others[i]);
        r
    }

    /// Works on the window with this id, or on the present one if that is gone.
    fn on(&mut self, id: ViewportId, act: impl FnOnce(&mut Window)) {
        match self.others.iter().position(|p| p.id == id) {
            Some(i) => self.within(i, act),
            None => act(self),
        }
    }

    fn panes(&self) -> impl Iterator<Item = &Pane> {
        std::iter::once(&self.pane).chain(&self.others)
    }

    /// The projects that run, in all windows.
    fn panes_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        std::iter::once(&mut self.pane).chain(&mut self.others)
    }

    fn apps_mut(&mut self) -> impl Iterator<Item = &mut App> {
        self.panes_mut().flat_map(|p| &mut p.open).filter_map(|p| p.app.as_mut())
    }

    /// Shows the folder if it is open in another window.
    fn go_elsewhere(&mut self, cwd: &Path) -> bool {
        let found = self.others.iter().enumerate().find_map(|(i, p)| Some((i, p.with(cwd)?)));
        let Some((i, key)) = found else { return false };
        self.within(i, |w| w.go(key));
        let id = self.others[i].id;
        self.ctx.send_viewport_cmd_to(id, ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
        true
    }

    /// Where the tab on screen is. `None`: no tab is open.
    pub fn active(&self) -> Option<usize> {
        self.at(self.pane.active?)
    }

    pub fn app(&self) -> Option<&App> {
        self.pane.open[self.active()?].app.as_ref()
    }

    pub fn app_mut(&mut self) -> Option<&mut App> {
        let at = self.active()?;
        self.pane.open[at].app.as_mut()
    }

    fn add(&mut self, cwd: PathBuf, resume: Option<String>) -> u64 {
        self.was_closed(&cwd);
        self.put(cwd, resume)
    }

    /// A project opens that was closed until now: its messages for an idle Claude wait for the owner.
    fn was_closed(&mut self, cwd: &Path) {
        // A picture is for a check, and the owner may have the project open meanwhile.
        if cwd.as_os_str().is_empty() || self.base.shot.is_some() {
            return;
        }
        if let Err(e) = timed::missed(&self.base.store, cwd) {
            self.not_kept = Some(e.to_string());
        }
    }

    fn put(&mut self, cwd: PathBuf, resume: Option<String>) -> u64 {
        self.last_key += 1;
        // What runs already tells it itself.
        let runs = |admin: bool| {
            self.held.iter().any(|k| k.admin == admin && same(&k.options.cwd, &cwd))
                || self.consoles.iter().any(|k| k.admin == admin && same(&k.cwd, &cwd))
        };
        let admin = runs(true) || !runs(false) && self.wants_admin(&cwd);
        let held = std::mem::take(&mut self.held).into_iter();
        let (kept, others) = held.partition(|k| k.admin == admin && same(&k.options.cwd, &cwd));
        self.held = others;
        let consoles = std::mem::take(&mut self.consoles).into_iter();
        let (consoles, others) = consoles.partition(|k| k.admin == admin && same(&k.cwd, &cwd));
        self.consoles = others;
        let Choices { name: called, titled, .. } = self.base.store.project(&cwd);
        self.pane.open.push(Project {
            key: self.last_key,
            cwd,
            resume,
            waiting: Vec::new(),
            after: Vec::new(),
            kept,
            consoles,
            left: false,
            went_over: false,
            first: None,
            asks: None,
            app: None,
            admin,
            raise: None,
            draft: None,
            called,
            titled,
        });
        self.last_key
    }

    /// The keepers there are.
    fn hosts(&self) -> impl Iterator<Item = &claude_link::Host> {
        self.base.host.iter().chain(&self.base.admin)
    }

    /// Whether the owner switched the admin rights of this project on.
    fn wants_admin(&self, cwd: &Path) -> bool {
        self.base.admin.is_some() && self.base.store.project(cwd).admin
    }

    /// Opens a folder after a click of the owner: if it is to have admin rights, Windows may ask for them at once.
    pub fn open_by_hand(&mut self, cwd: PathBuf) {
        let cwd = std::path::absolute(&cwd).unwrap_or(cwd);
        // A new tab for a project that runs here is a further conversation of it.
        let fresh = self.active().is_some_and(|at| self.pane.open[at].blank());
        let runs = |key: u64| self.at(key).is_some_and(|at| self.pane.open[at].app.is_some());
        let further = fresh && self.pane.with(&cwd).is_some_and(runs);
        self.open_folder(cwd.clone());
        if further && let Some(app) = self.app_mut() {
            app.new_tab();
        }
        if let Some(p) = self.pane.shown().filter(|p| p.raise == Some(Raise::Wait) && same(&p.cwd, &cwd)) {
            self.raise(p.key);
        }
    }

    /// Shows this folder: its tab, wherever that is, or a new one.
    pub fn open_folder(&mut self, cwd: PathBuf) {
        let cwd = std::path::absolute(&cwd).unwrap_or(cwd);
        if self.pane.with(&cwd).is_none() && self.go_elsewhere(&cwd) {
            return;
        }
        // A new tab becomes the project; it is not left behind either if the project has a tab already.
        let blank = self.active().filter(|at| self.pane.open[*at].blank());
        let key = match (self.pane.with(&cwd), blank) {
            (Some(key), blank) => {
                blank.map(|at| self.pane.open.remove(at));
                key
            }
            (None, Some(at)) => {
                self.was_closed(&cwd);
                self.pane.open[at].cwd.clone_from(&cwd);
                self.pane.open[at].admin = self.wants_admin(&cwd);
                let Choices { name, titled, .. } = self.base.store.project(&cwd);
                (self.pane.open[at].called, self.pane.open[at].titled) = (name, titled);
                self.pane.open[at].key
            }
            (None, None) => self.add(cwd.clone(), None),
        };
        self.recent.retain(|p| !same(p, &cwd));
        self.recent.insert(0, cwd);
        self.go(key);
    }

    /// Talks to Claude without a project: a tab like any other, in a folder of our own.
    pub fn chat(&mut self) {
        let made = self.base.store.chat_folder().ok_or_else(|| "there is no folder for settings".to_owned());
        let made = made.and_then(|d| std::fs::create_dir_all(&d).map(|()| d).map_err(|e| e.to_string()));
        let cwd = match made {
            Ok(cwd) => cwd,
            Err(e) => {
                self.pane.no_chat = Some(format!("There is no folder to chat in: {e}"));
                return;
            }
        };
        self.pane.no_chat = None;
        let words = std::mem::take(&mut self.pane.words).trim().to_owned();
        self.open_folder(cwd.clone());
        if words.is_empty() {
            return;
        }
        let panes = std::iter::once(&mut self.pane).chain(&mut self.others);
        if let Some(p) = panes.flat_map(|p| &mut p.open).find(|p| same(&p.cwd, &cwd)) {
            match &mut p.app {
                Some(app) => app.begin(words),
                None => (p.first, p.asks) = (Some(words), None),
            }
        }
    }

    /// The open projects a task of somebody else can run in. With admin rights only in the open chat, and only if the owner says so.
    fn places(&self) -> Vec<Place> {
        let ours = self.base.store.0.as_deref().map(|d| plain(d) + "\\").unwrap_or_default();
        let fits = |p: &&Project| !p.blank() && (ours.is_empty() || !plain(&p.cwd).starts_with(&ours));
        let all = self.panes().flat_map(|p| &p.open).filter(fits);
        all.map(|p| Place { name: p.name(), folder: p.cwd.clone(), admin: p.admin }).collect()
    }

    /// Starts what came through Secure Chat and was approved and checked: in the open chat the owner chose, or as a new conversation
    /// in a project or in a folder made for it. Gives the name of the project.
    pub fn start_task(&mut self, task: &Task) -> Result<String, String> {
        if let Some(folder) = &task.folder {
            let places = self.places();
            let place = places.into_iter().find(|p| (!p.admin || task.open && task.admin) && same(&p.folder, folder));
            let name = place.ok_or("The project is not open any more, or has admin rights now.")?.name;
            if task.open {
                self.hand_over(task, folder)?;
            } else {
                self.begin_task(task, folder.clone())?;
            }
            return Ok(name);
        }
        let cwd = self.base.store.0.as_ref().ok_or("There is no folder for settings")?.join(if task.practice {
            "Secure Chat practice"
        } else {
            "Secure Chat"
        });
        std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
        self.begin_task(task, cwd).map(|()| String::new())
    }

    /// Into the chat that is open in this project, in whatever window, where it waits until Claude is idle. What is on screen stays there.
    fn hand_over(&mut self, task: &Task, folder: &Path) -> Result<(), String> {
        let find = |p: &Pane| p.open.iter().position(|p| same(&p.cwd, folder));
        if let Some(at) = find(&self.pane) {
            return self.hand_over_here(task, at);
        }
        let there = self.others.iter().enumerate().find_map(|(i, p)| Some((i, find(p)?)));
        let (i, at) = there.ok_or("The project is not open any more.")?;
        self.within(i, |w| w.hand_over_here(task, at))
    }

    fn hand_over_here(&mut self, task: &Task, at: usize) -> Result<(), String> {
        let p = &self.pane.open[at];
        if p.admin && !task.admin {
            return Err("This project has admin rights now. Choose again where the request runs.".into());
        }
        if p.raise.is_some() {
            return Err("This project is not open as admin yet. Open it first.".into());
        }
        if p.app.is_none() && p.after.iter().any(|t| !t.is_finished()) {
            return Err("Claude is just ending there. Try again in a moment.".into());
        }
        self.start(at);
        let app = self.pane.open[at].app.as_mut().ok_or("The project did not open")?;
        if app.claude_in_terminal() {
            return Err("Claude is open in the terminal of this project. Go back to the chat there first.".into());
        }
        app.take_in(task);
        Ok(())
    }

    fn begin_task(&mut self, task: &Task, cwd: PathBuf) -> Result<(), String> {
        self.open_folder(cwd.clone());
        let panes = std::iter::once(&mut self.pane).chain(&mut self.others);
        let p = panes.flat_map(|p| &mut p.open).find(|p| same(&p.cwd, &cwd)).ok_or("The project did not open")?;
        match &mut p.app {
            _ if p.admin => {
                return Err("This project has admin rights. A task of somebody else does not get them.".into());
            }
            Some(app) if app.claude_in_terminal() => {
                return Err("Claude is open in the terminal of this project. Go back to the chat there first.".into());
            }
            Some(app) => app.begin_for_another(task.text.clone(), task.mark),
            None => (p.first, p.asks) = (Some(task.text.clone()), Some(task.mark)),
        }
        Ok(())
    }

    /// Has Windows ask for admin rights for this tab, which then starts. Only after a click of the owner.
    pub fn raise(&mut self, key: u64) {
        let Some(at) = self.at(key) else { return };
        let (Some(host), p) = (self.base.admin.clone(), &mut self.pane.open[at]) else { return };
        if p.raise.is_none() || p.raise == Some(Raise::Asking) {
            return;
        }
        p.raise = Some(Raise::Asking);
        let (tx, ctx, window) = (self.tx.clone(), self.ctx.clone(), self.pane.handle.unwrap_or_default());
        thread::spawn(move || {
            let _ = tx.send(Msg::Raised(key, host.raise(window)));
            ctx.request_repaint();
        });
    }

    /// The projects of last time. Only the one on screen starts Claude. `went_on`: the app only went over into a new version.
    fn reopen(&mut self, conversations: bool, show: bool, went_on: bool) {
        let Kept { projects, active, behind } = self.last.clone();
        let mut wanted = None;
        for (i, (cwd, session)) in projects.into_iter().enumerate() {
            if !cwd.is_dir() || self.panes().any(|p| p.with(&cwd).is_some()) {
                continue;
            }
            let waiting = behind.iter().filter(|b| conversations && same(&b.0, &cwd)).map(|b| b.1.clone()).collect();
            let session = session.filter(|_| conversations);
            let key = if went_on { self.put(cwd, session) } else { self.add(cwd, session) };
            let runs = |p: &Project| {
                let auto = self.base.store.project(&p.cwd).over(&self.base.defaults).auto;
                let file = p.resume.as_ref().and_then(|id| history::file_of(&p.cwd, id));
                let used = file.and_then(|f| f.metadata().ok()?.modified().ok()?.elapsed().ok());
                p.kept.is_empty() && auto.is_some_and(crate::autorun::Mode::runs) && used.is_some_and(|t| t < LATELY)
            };
            if let Some(p) = self.pane.open.last_mut() {
                p.waiting = waiting;
                p.went_over = went_on && runs(p);
            }
            if i == active || wanted.is_none() {
                wanted = Some(key);
            }
        }
        if let Some(key) = wanted.filter(|_| show) {
            if let Some(at) = self.active().filter(|at| self.pane.open[*at].blank()) {
                self.pane.open.remove(at);
            }
            self.go(key);
        }
    }

    pub fn go(&mut self, key: u64) {
        if self.at(key).is_some_and(|at| self.pane.open[at].blank()) && self.pane.active != Some(key) {
            self.pane.before = self.pane.active;
            self.find_projects();
        }
        self.ask_news();
        (self.pane.secure, self.pane.global) = (false, false);
        self.pane.active = Some(key);
        self.pane.pick = 0;
        self.pane.want_focus = true;
        self.pane.reveal = true;
        self.pane.search.clear();
        self.wake();
        if let Some(app) = self.app_mut() {
            app.shown();
        }
    }

    /// Starts the project on screen if it has not run yet.
    fn wake(&mut self) {
        let Some(at) = self.active() else { return };
        let p = &self.pane.open[at];
        if p.app.is_some() || p.blank() || p.raise.is_some() {
            return;
        }
        if self.pane.open[at].after.iter().any(|t| !t.is_finished()) {
            self.ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        self.start(at);
    }

    /// Starts projects that were not on screen yet when one of their timed messages is due; they send it themselves.
    fn wake_timed(&mut self) {
        const PAUSE: Duration = Duration::from_secs(10);
        if self.base.shot.is_some()
            || self.renewing.is_some()
            || self.timed_asked.is_some_and(|at| at.elapsed() < PAUSE)
        {
            return;
        }
        self.timed_asked = Some(Instant::now());
        self.wake_timed_here();
        for i in 0..self.others.len() {
            self.within(i, Window::wake_timed_here);
        }
    }

    fn tell_of_play_tests(&mut self) {
        // Not for a picture.
        if self.base.shot.is_some() {
            return;
        }
        for project in self.alert.tick(&self.ctx, &self.base.store) {
            let with = |p: &&Pane| p.open.iter().any(|p| plain(&p.cwd) == project);
            let id = self.others.iter().find(with).map_or(ViewportId::ROOT, |p| p.id);
            // Until that window is used.
            let flash = ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical);
            self.ctx.send_viewport_cmd_to(id, flash);
        }
        // One that can't be told now, as while its usage limit is reached, may be able to a little later.
        const TRIES: Duration = Duration::from_secs(600);
        let words = std::mem::take(&mut self.alert.words);
        let left = words.into_iter().filter(|(w, since)| !self.tell_word(w) && since.elapsed() < TRIES).collect();
        self.alert.words = left;
    }

    /// Tells the conversation that opened a Play-Test, or the one on screen in its project. False: not now.
    pub fn tell_word(&mut self, w: &turns::Word) -> bool {
        let all = self.pane.open.iter_mut().chain(self.others.iter_mut().flat_map(|p| p.open.iter_mut()));
        let mut apps: Vec<&mut App> =
            all.filter(|p| plain(&p.cwd) == w.project).filter_map(|p| p.app.as_mut()).collect();
        let at = apps.iter().position(|a| a.has(&w.session)).unwrap_or(0);
        apps.get_mut(at).is_some_and(|a| a.tell_by_itself(&w.session, &w.text))
    }

    fn wake_timed_here(&mut self) {
        let now = timed::now();
        for at in 0..self.pane.open.len() {
            let p = &self.pane.open[at];
            if p.app.is_some() || p.blank() || p.raise.is_some() || p.after.iter().any(|t| !t.is_finished()) {
                continue;
            }
            let Some(next) = timed::next(&self.base.store, &p.cwd, now) else { continue };
            if next <= now {
                self.start(at);
            } else {
                self.ctx.request_repaint_after(Duration::from_secs((next - now).min(60)));
            }
        }
    }

    fn start(&mut self, at: usize) {
        let p = &mut self.pane.open[at];
        if p.app.is_some() {
            return;
        }
        let host = if p.admin { self.base.admin.clone() } else { self.base.host.clone() };
        if p.admin && !host.as_ref().is_some_and(claude_link::Host::runs) {
            p.raise = Some(Raise::Wait);
            return;
        }
        p.after.clear();
        if let Some(host) = host.as_ref().filter(|_| p.kept.is_empty() && p.consoles.is_empty()) {
            // It may have gone on since its window was closed. The keeper needs a moment to see that we let go.
            let end = Instant::now() + Duration::from_millis(if p.left { 500 } else { 0 });
            loop {
                (p.kept, p.consoles) = (host.list(), host.consoles());
                p.kept.retain(|k| same(&k.options.cwd, &p.cwd));
                p.consoles.retain(|k| same(&k.cwd, &p.cwd));
                let taken = p.kept.iter().any(|k| k.taken) || p.consoles.iter().any(|k| k.taken);
                if !taken || Instant::now() > end {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            p.kept.retain(|k| !k.taken);
            p.consoles.retain(|k| !k.taken);
        }
        p.left = false;
        let kept = std::mem::take(&mut p.kept);
        let waiting = std::mem::take(&mut p.waiting);
        let consoles = std::mem::take(&mut p.consoles);
        let start = Start {
            host,
            admin: self.base.admin.clone(),
            kept,
            consoles,
            waiting,
            went_over: std::mem::take(&mut p.went_over),
            ..self.base.project(p.cwd.clone(), p.resume.take())
        };
        let mut app = App::new(&self.ctx, p.key, start);
        app.share(&self.shared);
        app.update(self.versions.clone());
        if let Some(text) = p.first.take() {
            match p.asks.take() {
                Some(task) => app.begin_for_another(text, task),
                None => app.begin(text),
            }
        }
        let drafts = self.base.again.as_mut().map(|a| &mut a.drafts);
        if let Some(drafts) = drafts
            && let Some(i) = drafts.iter().position(|d| same(&d.0, &p.cwd))
        {
            app.write(&drafts.remove(i).1);
        }
        if let Some(draft) = p.draft.take() {
            app.give_draft(draft);
        }
        p.app = Some(app);
    }

    /// Switches the admin rights of a project, or asks first if that would stop something.
    pub fn switch_rights(&mut self, key: u64) {
        let Some(at) = self.at(key) else { return };
        if self.pane.open[at].app.as_ref().is_some_and(App::at_work) {
            self.pane.switching = Some(key);
        } else {
            self.switch_now(key);
        }
    }

    /// Rights belong to a keeper, so what runs ends, and the conversation goes on in the other one.
    pub fn switch_now(&mut self, key: u64) {
        let Some(at) = self.at(key).filter(|_| self.base.admin.is_some()) else { return };
        let p = &mut self.pane.open[at];
        if let Some(mut app) = p.app.take() {
            p.waiting = app.behind();
            p.draft = Some(app.take_draft());
            p.resume = app.saved();
            p.after = app.finish();
        }
        p.admin = !p.admin;
        p.raise = p.admin.then_some(Raise::Wait);
        // After it has let go: its own copy of the choices would be written over this.
        let choices = Choices { admin: p.admin, ..self.base.store.project(&p.cwd) };
        if let Err(e) = self.base.store.keep_project(&p.cwd, &choices) {
            self.not_kept = Some(e.to_string());
        }
        if choices.admin { self.raise(key) } else { self.wake() }
    }

    /// A new tab, as many as the owner likes. A project can be chosen in it later.
    pub fn new_tab(&mut self) {
        let key = self.add(PathBuf::new(), None);
        self.go(key);
    }

    /// The tabs of this window: one for each project, or for each of its conversations where several are open.
    fn entries(&self) -> Vec<(usize, Option<ChatTab>)> {
        let mut all = Vec::new();
        for (i, p) in self.pane.open.iter().enumerate() {
            match p.app.as_ref().filter(|a| a.has_tabs()) {
                Some(app) => all.extend(app.chat_tabs().into_iter().map(|c| (i, Some(c)))),
                None => all.push((i, None)),
            }
        }
        all
    }

    /// Puts this tab on screen.
    fn go_to(&mut self, key: u64, chat: Option<u64>) {
        self.go(key);
        if let (Some(chat), Some(app)) = (chat, self.app_mut()) {
            app.switch_tab(chat);
        }
    }

    /// Closes one conversation of several, else the project's tab. Asks first if that would stop something.
    fn close_entry(&mut self, key: u64, chat: Option<u64>) {
        let Some(at) = self.at(key) else { return };
        let app = self.pane.open[at].app.as_mut().filter(|a| a.has_tabs());
        let (Some(chat), Some(app)) = (chat, app) else { return self.close(key) };
        if app.tab_at_work(chat) {
            (self.pane.asked, self.pane.asked_chat) = (Some(key), Some(chat));
        } else {
            app.end_tab(chat);
        }
    }

    /// Closes the tab of the project, or asks first if that would stop something.
    pub fn close(&mut self, key: u64) {
        let Some(at) = self.at(key) else { return };
        if self.pane.open[at].app.as_ref().is_some_and(|a| a.at_work() || a.waits_for_time() > 0) {
            (self.pane.asked, self.pane.asked_chat) = (Some(key), None);
        } else {
            self.close_now(key);
        }
    }

    pub fn close_now(&mut self, key: u64) {
        let Some(at) = self.at(key) else { return };
        let p = self.take_out(at);
        self.put_away(p, App::finish);
    }

    /// Takes a tab out of this window, which then shows its right neighbour, as browsers do.
    fn take_out(&mut self, at: usize) -> Project {
        let p = self.pane.open.remove(at);
        if self.pane.active == Some(p.key) {
            self.pane.active = None;
            match self.pane.open.get(at).or(self.pane.open.last()).map(|p| p.key) {
                Some(next) => self.go(next),
                None => {
                    self.pane.search.clear();
                    self.pane.want_focus = true;
                    self.find_projects();
                }
            }
        }
        p
    }

    /// A closed project can be brought back. `end`: what becomes of what runs in it.
    fn put_away(&mut self, mut p: Project, end: fn(App) -> Vec<JoinHandle<()>>) {
        if p.blank() {
            return;
        }
        if let Some(app) = p.app.take() {
            p.resume = app.saved();
            p.after = end(app);
        }
        self.closed.push(p);
    }

    /// Gives a tab its own window. What runs in it goes on.
    pub fn detach(&mut self, key: u64, area: Option<Area>) {
        let Some(at) = self.at(key).filter(|_| self.pane.open.len() > 1) else { return };
        let p = self.take_out(at);
        let mut pane = Pane::new(ViewportId::from_hash_of(("window", self.last_key)));
        // Used once, like the keys of projects.
        self.last_key += 1;
        pane.area = area;
        pane.jarvis = self.pane.jarvis;
        pane.narrow = self.pane.narrow;
        pane.assets = self.pane.assets;
        pane.short = self.pane.short;
        pane.talk = self.pane.talk;
        pane.open.push(p);
        self.others.push(pane);
        self.within(self.others.len() - 1, |w| w.go(key));
        self.ctx.request_repaint();
    }

    /// Moves a tab to this place in another window. A window without tabs is gone.
    pub fn move_to(&mut self, key: u64, id: ViewportId, slot: usize) {
        let (Some(at), Some(i)) = (self.at(key), self.others.iter().position(|p| p.id == id)) else { return };
        let p = self.take_out(at);
        self.within(i, |w| {
            w.pane.open.insert(slot.min(w.pane.open.len()), p);
            w.go(key);
        });
        self.ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
        self.ctx.request_repaint();
        if self.pane.open.is_empty() {
            self.close_window();
        }
    }

    /// A point of the window being drawn, in pixels of the whole screen.
    fn on_screen(&self, at: Pos2) -> Option<(i32, i32)> {
        self.ctx.input(|i| {
            let at = (i.viewport().inner_rect?.min + at.to_vec2()).to_vec2() * i.pixels_per_point();
            Some((at.x.round() as i32, at.y.round() as i32))
        })
    }

    /// The other window whose tabs are at this point, and the place there that a tab would get.
    fn over(&self, at: Pos2) -> Option<(ViewportId, usize)> {
        let (x, y) = self.on_screen(at)?;
        let top = place::window_at(x, y);
        let p = self.others.iter().find(|p| p.handle == Some(top))?;
        self.ctx.input_for(p.id, |i| {
            let inner = i.viewport().inner_rect?.min.to_vec2();
            let at = vec2(x as f32, y as f32) / i.pixels_per_point() - inner;
            // The title above the tabs counts too.
            (at.y < STRIP).then(|| (p.id, p.slot(at.x)))
        })
    }

    /// Where the window of a tab goes that is let go at this point: a quarter of that screen, or the size it has.
    fn landing(&self, at: Pos2) -> Option<Area> {
        let (x, y) = self.on_screen(at)?;
        if self.pane.open.len() > 1 {
            return place::quarter(x, y);
        }
        Some(place::seen(self.pane.handle?)?.held(x, y))
    }

    /// A tab was dropped at this point of the window, away from the tabs.
    fn dropped(&mut self, key: u64, at: Pos2) {
        self.carry = None;
        let area = self.landing(at);
        if let Some((id, slot)) = self.over(at) {
            self.move_to(key, id, slot);
        } else if self.pane.open.len() > 1 {
            self.detach(key, area);
        } else if let (Some(area), Some(handle)) = (area, self.pane.handle) {
            // Its only tab: the window itself moves.
            self.ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            self.moving.push((handle, area, FRAMES));
        }
    }

    /// Closes this window with its projects. The app goes on in the others.
    pub fn close_window(&mut self) {
        for mut p in std::mem::take(&mut self.pane.open) {
            p.left = self.goes_on();
            self.put_away(p, App::leave);
        }
        // Without tabs the others go by themselves. The main one can't: it takes the place of the next.
        if self.pane.id != ViewportId::ROOT || self.others.is_empty() {
            return;
        }
        let next = self.others.remove(0);
        let info = self.ctx.input_for(next.id, |i| i.viewport().clone());
        let tell = |c| self.ctx.send_viewport_cmd_to(ViewportId::ROOT, c);
        // A minimized window can not be moved.
        tell(ViewportCommand::Minimized(false));
        tell(ViewportCommand::Maximized(false));
        let handle = self.pane.handle;
        if info.maximized == Some(true) {
            tell(ViewportCommand::Maximized(true));
        } else if info.minimized == Some(true) {
            tell(ViewportCommand::Minimized(true));
        } else if let (Some(handle), Some(area)) = (handle, next.handle.and_then(place::seen)) {
            self.moving.push((handle, area, FRAMES));
        }
        self.pane = Pane { id: ViewportId::ROOT, handle, title: String::new(), ..next };
        self.focus();
        self.ctx.request_repaint();
    }

    /// Brings back the tab that was closed last.
    fn undo_close(&mut self) {
        let Some(p) = self.closed.pop() else { return };
        if let Some(key) = self.pane.with(&p.cwd) {
            self.closing.extend(p.after);
            self.go(key);
        } else if self.go_elsewhere(&p.cwd) {
            self.closing.extend(p.after);
        } else {
            let key = p.key;
            self.was_closed(&p.cwd);
            self.pane.open.push(p);
            self.go(key);
        }
    }

    fn pick_folder(&self) {
        let (tx, ctx, id) = (self.tx.clone(), self.ctx.clone(), self.pane.id);
        let from = self.recent.first().and_then(|p| p.parent()).map(Path::to_owned);
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new();
            let dialog = if let Some(from) = from { dialog.set_directory(from) } else { dialog };
            if let Some(dir) = dialog.pick_folder() {
                let _ = tx.send(Msg::Folder(id, dir));
                ctx.request_repaint();
            }
        });
    }

    /// Asks for the name of a new project. The place offered is the last one, else where most projects are.
    pub fn ask_new(&mut self) {
        let place = self.base.place.clone().filter(|p| p.is_dir());
        let place = place.or_else(|| usual_place(&self.recent)).or_else(std::env::home_dir).unwrap_or_default();
        self.pane.creating = Some(Creating { place: place.to_string_lossy().into_owned(), ..Creating::default() });
    }

    fn create(&mut self) {
        let Some(new) = &mut self.pane.creating else { return };
        match make(&new.name, &new.place) {
            Ok(folder) => {
                self.pane.creating = None;
                self.base.place = folder.parent().map(Path::to_owned);
                // Its file is also what keeps it in the list.
                self.not_kept = self.base.store.keep_project(&folder, &Choices::default()).err().map(|e| e.to_string());
                self.open_by_hand(folder);
            }
            Err(e) => new.problem = Some(e),
        }
    }

    fn new_project(&mut self, ui: &mut Ui) {
        let Some(new) = &mut self.pane.creating else { return };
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
            ui.label(RichText::new(format!("Makes {}", all.display())).small().color(theme::dim()));
            if let Some(problem) = &new.problem {
                ui.label(RichText::new(problem).color(theme::bad()));
            }
            ui.horizontal(|ui| {
                create |= ui.button(RichText::new("Create project").color(theme::accent())).clicked();
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if browse {
            let (tx, ctx, id, from) = (self.tx.clone(), self.ctx.clone(), self.pane.id, new.place.clone());
            thread::spawn(move || {
                if let Some(dir) = rfd::FileDialog::new().set_directory(from).pick_folder() {
                    let _ = tx.send(Msg::Place(id, dir));
                    ctx.request_repaint();
                }
            });
        }
        if create {
            self.create();
        } else if cancel {
            self.pane.creating = None;
            self.focus();
        }
    }

    fn rename(&mut self, ui: &mut Ui) {
        let Some(new) = &mut self.pane.renaming else { return };
        let mut cancel = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut save = false;
        let window = egui::Window::new("Rename tab").collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            let label = ui.label("Name");
            let field = egui::TextEdit::singleline(&mut new.name).char_limit(60).desired_width(320.0);
            let mut out = field.show(ui);
            let r = out.response.response.labelled_by(label.id);
            save |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !std::mem::replace(&mut new.asked, true) {
                r.request_focus();
                let all = egui::text::CCursorRange::select_all(&out.galley);
                out.state.cursor.set_char_range(Some(all));
                out.state.store(ui.ctx(), r.id);
            }
            ui.checkbox(&mut new.titled, "Include the project title");
            let name = Some(new.name.trim()).filter(|n| !n.is_empty() && *n != new.folder);
            let all = settings::full_name(name, new.titled, new.folder.clone());
            ui.label(RichText::new(format!("The tab says: {all}")).small().color(theme::dim()));
            let about = "Also on your phone, if Remote Control is on. Empty: the name of the folder";
            ui.label(RichText::new(about).small().color(theme::dim()));
            ui.horizontal(|ui| {
                save |= ui.button(RichText::new("Save").color(theme::accent())).clicked();
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if !save && !cancel {
            return;
        }
        let Some(Renaming { key, name, titled, .. }) = self.pane.renaming.take() else { return };
        if save {
            self.call(key, &name, titled);
        }
        self.focus();
    }

    /// Gives a project another name. An empty one or that of its folder is none.
    /// `titled`: the name of the folder stands before it.
    pub fn call(&mut self, key: u64, name: &str, titled: bool) {
        let Some(at) = self.at(key) else { return };
        let p = &mut self.pane.open[at];
        let name = Some(name.trim().to_owned()).filter(|n| !n.is_empty() && *n != name_of(&p.cwd));
        let titled = titled && name.is_some();
        p.called.clone_from(&name);
        p.titled = titled;
        if let Some(app) = &mut p.app {
            return app.choose(Choices { name, titled, ..app.mine.clone() });
        }
        let choices = Choices { name, titled, ..self.base.store.project(&p.cwd) };
        if let Err(e) = self.base.store.keep_project(&p.cwd, &choices) {
            self.not_kept = Some(e.to_string());
        }
    }

    fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Projects(list) => self.recent = list,
                Msg::Folder(id, cwd) => self.on(id, |w| w.open_by_hand(cwd)),
                Msg::Place(id, place) => self.on(id, |w| {
                    if let Some(new) = &mut w.pane.creating {
                        new.place = place.to_string_lossy().into_owned();
                    }
                }),
                Msg::Tray(claude_link::tray::Click::Open(folder)) => self.come_forward(folder),
                // The icon has asked already.
                Msg::Tray(claude_link::tray::Click::Quit) => self.close_all(true),
                Msg::Newer => {
                    self.newer = true;
                    if let Some(why) = self.in_the_way().filter(|_| self.releases.at_once) {
                        self.releases.say(format!("The new version is here. The app restarts later: {why}"));
                    }
                }
                Msg::SignedOut => {
                    self.setup.get_or_insert_with(|| Setup::new(Some(self.base.exe.clone()), Ways::default()));
                }
                // Without a network what was known stays.
                Msg::Got(version, done) => {
                    self.releases.at_once &= done.is_ok();
                    self.releases.look_back();
                    self.releases.getting = done.map_or_else(|e| Getting::Failed(version, e), |()| Getting::Done);
                }
                Msg::Released(now) => {
                    self.releases.told(now);
                    let by_itself = self.releases.by_itself().filter(|_| self.base.self_update);
                    if let Some(version) = self.releases.pressed().or(by_itself) {
                        self.get_release(version);
                    }
                }
                Msg::Again => self.ask_news(),
                Msg::Raised(key, told) => {
                    let panes = std::iter::once(&mut self.pane).chain(&mut self.others);
                    if let Some(p) = panes.flat_map(|p| &mut p.open).find(|p| p.key == key) {
                        // Once it is on screen it starts.
                        p.raise = told.err().map(Raise::Failed);
                    }
                }
                Msg::Known(known) => {
                    self.looking = false;
                    self.page.known = Some(known);
                }
                Msg::Servers(list) => self.page.servers.fill(list),
                Msg::Update(now) => {
                    if let Some(good) = &now.good {
                        self.base.exe.clone_from(&good.exe);
                    }
                    self.versions = now.clone();
                    self.apps_mut().for_each(|a| a.update(now.clone()));
                }
            }
        }
    }

    /// What was changed in a project on screen counts in the others too. The usage limits belong to the account.
    fn sync(&mut self) {
        let mut on_screen = self.panes().filter_map(|p| p.shown()?.app.as_ref());
        let now = on_screen.find_map(|a| Some(a.shared()).filter(|s| *s != self.shared));
        drop(on_screen);
        if let Some(now) = now {
            self.shared = now;
        }
        let ready = self.assets.ready(self.base.make_assets, self.base.assets_folder.as_deref());
        self.base.studio.clone_from(&ready);
        self.shared.studio = ready;
        let mut limits = self.panes().flat_map(Pane::apps).map(|a| &a.chat.limits);
        let new = limits.find(|l| !l.is_empty() && **l != self.limits).cloned();
        drop(limits);
        if let Some(new) = new {
            self.limits = new;
        }
        let (shared, limits) = (self.shared.clone(), self.limits.clone());
        for app in self.apps_mut() {
            app.share(&shared);
            if app.chat.limits != limits {
                app.chat.limits.clone_from(&limits);
            }
        }
    }

    fn sign(p: &Project) -> Sign {
        p.app.as_ref().map_or(Sign::Quiet, App::sign)
    }

    /// Which projects test now, for their tabs.
    fn mark_testing(&mut self) {
        let looked = self.panes().flat_map(|p| &p.open).filter_map(|p| p.app.as_ref()).map(App::tested);
        let (_, tested, waiting) = looked.max_by_key(|t| t.0).unwrap_or_default();
        let others = self.others.iter_mut().flat_map(|o| &mut o.open);
        for p in self.pane.open.iter_mut().chain(others) {
            let here = plain(&p.cwd);
            if let Some(app) = p.app.as_mut() {
                app.testing = tested.contains(&here);
                app.in_line = waiting.contains(&here);
            }
        }
    }

    /// The title tells it in the taskbar, without a sound or taking the focus.
    fn set_title(&mut self) {
        let app = if self.others.is_empty() { TITLE.into() } else { format!("{} - {TITLE}", self.pane.name()) };
        let title = match self.pane.open.iter().map(Window::sign).max() {
            Some(Sign::Asks) => format!("Needs you - {app}"),
            Some(Sign::Working | Sign::Compacting) => format!("Working - {app}"),
            _ => app,
        };
        if self.pane.title != title {
            self.pane.title.clone_from(&title);
            self.ctx.send_viewport_cmd_to(self.pane.id, ViewportCommand::Title(title));
        }
    }

    /// The names the owner gave them, else the folders; two of the same name also get the folder they are in.
    fn names(&self) -> Vec<String> {
        let plain: Vec<String> = self.pane.open.iter().map(Project::name).collect();
        let full = |(p, name): (&Project, &String)| match p.cwd.parent().filter(|_| p.called().is_none()) {
            Some(parent) if plain.iter().filter(|n| *n == name).count() > 1 => format!("{name} ({})", name_of(parent)),
            _ if p.blank() => NEW_TAB.into(),
            _ => name.clone(),
        };
        // Also before a name of the owner's: these rights must be seen, whatever colour the tab has now.
        let marked =
            |both: (&Project, &String)| if both.0.admin { format!("Admin: {}", full(both)) } else { full(both) };
        self.pane.open.iter().zip(&plain).map(marked).collect()
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        let (ctrl, both) = (Modifiers::CTRL, Modifiers::CTRL | Modifiers::SHIFT);
        let key = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        // Terminals have no use for this one, so it works there too.
        // The longer one first: a pattern without Shift also takes the key with it.
        let step = if key(both, Key::Tab) { -1 } else { key(ctrl, Key::Tab).into() };
        if step != 0 && !self.pane.open.is_empty() {
            let tabs = self.entries();
            let on = |(i, c): &(usize, Option<ChatTab>)| {
                Some(self.pane.open[*i].key) == self.pane.active && c.as_ref().is_none_or(|c| c.on)
            };
            let at = match tabs.iter().position(on) {
                Some(at) => (at as i32 + step).rem_euclid(tabs.len() as i32) as usize,
                None => 0,
            };
            self.go_entry(&tabs, at);
        }
        if !self.pane.secure && !self.pane.global && self.app().is_some_and(App::in_terminal) {
            return;
        }
        if key(ctrl, Key::Slash) || self.pane.keys && key(Modifiers::NONE, Key::Escape) {
            self.pane.keys = !self.pane.keys;
            self.focus();
        }
        // An open dropdown takes Escape for itself.
        if self.pane.settings
            && !self.page.sure
            && !egui::Popup::is_any_open(ui.ctx())
            && key(Modifiers::NONE, Key::Escape)
        {
            if self.pane.place.searches() {
                self.pane.place.search.clear();
            } else {
                self.pane.settings = false;
                self.focus();
            }
        }
        if self.pane.settings && key(ctrl, Key::F) {
            self.pane.place.focus = true;
        }
        if key(ctrl, Key::Comma) {
            if self.pane.settings && self.pane.place.project {
                self.pane.settings = false;
                self.focus();
            } else {
                self.project_settings(None);
            }
        }
        // An open menu there takes Escape for itself.
        if (self.pane.secure || self.pane.global && !egui::Popup::is_any_open(ui.ctx()))
            && key(Modifiers::NONE, Key::Escape)
        {
            (self.pane.secure, self.pane.global) = (false, false);
            self.focus();
        }
        if key(both, Key::T) {
            self.undo_close();
        }
        if key(ctrl, Key::T) {
            self.new_tab();
        }
        if key(ctrl, Key::W)
            && let Some(active) = self.pane.active
        {
            let chat = self.app().filter(|a| a.has_tabs()).map(App::on_screen);
            self.close_entry(active, chat);
        }
        let numbers = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8];
        for (i, number) in numbers.into_iter().enumerate() {
            if key(ctrl, number) {
                let tabs = self.entries();
                self.go_entry(&tabs, i);
            }
        }
        if key(ctrl, Key::Num9) {
            let tabs = self.entries();
            self.go_entry(&tabs, tabs.len().saturating_sub(1));
        }
    }

    fn go_entry(&mut self, tabs: &[(usize, Option<ChatTab>)], at: usize) {
        if let Some((i, chat)) = tabs.get(at) {
            self.go_to(self.pane.open[*i].key, chat.as_ref().map(|c| c.generation));
        }
    }

    fn focus(&mut self) {
        self.pane.want_focus = true;
        if let Some(app) = self.app_mut() {
            app.shown();
        }
    }

    fn strip(&mut self, ui: &mut Ui) {
        let frame = egui::Frame::side_top_panel(ui.style()).fill(theme::strip());
        Panel::top("projects").frame(frame).show(ui, |ui| {
            ui.spacing_mut().interact_size.y = TAB.y;
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let about = "For the app, all projects, or one of them (Ctrl+, for this project)";
                    if ui.button("Settings").on_hover_text(about).clicked() {
                        self.pane.settings = !self.pane.settings;
                        self.pane.place.project = false;
                        self.pane.place.key = self.pane.active;
                        self.look();
                    }
                    if ui.button("Keys").on_hover_text("Keyboard shortcuts (Ctrl+/)").clicked() {
                        self.pane.keys = !self.pane.keys;
                    }
                    let (waiting, new) = (self.secure.waiting(), self.secure.is_unseen());
                    if self.base.global != Some(false)
                        && global_tab(ui, self.pane.global, self.global.is_unseen()).clicked()
                    {
                        self.pane.global = !self.pane.global;
                        self.pane.secure = false;
                        self.global.page.want_focus = self.pane.global;
                        // The field of the chat had it.
                        ui.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
                        self.focus();
                    }
                    if self.base.secure.is_some() && secure_tab(ui, self.pane.secure, waiting, new).clicked() {
                        self.pane.secure = !self.pane.secure;
                        self.pane.global = false;
                        self.secure.want_focus = self.pane.secure;
                        // The field of the chat had it.
                        ui.memory_mut(|m| m.focused().into_iter().for_each(|f| m.surrender_focus(f)));
                        self.focus();
                    }
                    if self.phones.on && phone_button(ui, &self.phones).clicked() {
                        self.pane.settings = !(self.pane.settings && self.pane.place.shows(Group::Phone));
                        self.pane.place.show(Group::Phone);
                        self.look();
                    }
                    if update_button(ui, self.releases.works()).clicked() && !self.releases.works() {
                        self.check_and_get();
                    }
                    self.tell_answer(ui);
                    self.tell_news(ui);
                    if self.newer {
                        let why = self.in_the_way();
                        let about = "A new version of Claude HUD is ready. The app closes and opens again; Claude goes on meanwhile";
                        let about = why.map_or_else(|| about.to_owned(), |w| format!("A new version is ready, but {w}"));
                        let button = egui::Button::new(RichText::new("Restart").color(theme::accent()));
                        let r = ui.add_enabled(why.is_none(), button);
                        if r.on_hover_text(&about).on_disabled_hover_text(&about).clicked() {
                            self.renew();
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        self.tabs(ui);
                        let plus = egui::Button::new("+").min_size(vec2(TAB.y, TAB.y));
                        let r = ui.add(plus);
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, NEW_TAB));
                        if r.on_hover_text("New tab (Ctrl+T)").clicked() {
                            self.new_tab();
                        }
                    });
                });
            });
        });
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let coming =
            self.carry.as_ref().and_then(|c| Some((c.over.filter(|o| o.0 == self.pane.id)?.1, c.name.clone())));
        if self.pane.open.is_empty() && coming.is_none() {
            return;
        }
        let names = self.names();
        let tabs = self.entries();
        self.pane.slots = tabs.iter().map(|t| t.0).collect();
        let several = self.pane.open.len() + usize::from(coming.is_some()) > 1;
        let count = (tabs.len() + usize::from(coming.is_some())) as f32;
        let room = ui.available_width() - TAB.y - 2.0 * GAP;
        let width = (room / count - GAP).clamp(90.0, TAB.x).floor();
        let (mut go, mut close, mut drag, mut out, mut carried) = (None, None, None, None, None);
        let (mut to_window, mut rename, mut rights, mut further) = (None, None, None, None);
        let windows: Vec<(ViewportId, String)> = self.others.iter().map(|p| (p.id, p.name())).collect();
        let strip = ui.available_rect_before_wrap().y_range().expand(AWAY);
        ScrollArea::horizontal().id_salt("tabs").max_width(room).show(ui, |ui| {
            ui.horizontal(|ui| {
                let left = ui.cursor().left();
                self.pane.row = (left, width + GAP);
                let mut last = None;
                for (i, chat) in &tabs {
                    let (i, chat) = (*i, chat.as_ref());
                    let (p, name) = (&self.pane.open[i], &names[i]);
                    if let Some((_, name)) = coming.as_ref().filter(|c| c.0 == i && last != Some(i)) {
                        ghost(ui, name, width);
                    }
                    last = Some(i);
                    let name = &chat.map_or_else(|| name.clone(), |c| format!("{name} · {}", c.title));
                    let shown = chat.is_none_or(|c| c.on);
                    let covered = self.pane.secure || self.pane.global;
                    let on = shown && self.pane.active == Some(p.key) && !covered;
                    let (r, x) = tab(ui, p, chat, name, on, width);
                    if on && std::mem::take(&mut self.pane.reveal) {
                        r.scroll_to_me(None);
                    }
                    if x || r.middle_clicked() {
                        close = Some((p.key, chat.map(|c| c.generation)));
                    } else if r.clicked() {
                        go = Some((p.key, chat.map(|c| c.generation)));
                    }
                    let mouse = ui.input(|i| i.pointer.latest_pos());
                    if let Some(at) = mouse.filter(|_| r.dragged() || r.drag_stopped()) {
                        if strip.contains(at.y) && ui.ctx().content_rect().x_range().contains(at.x) {
                            let to = ((at.x - left) / (width + GAP)).max(0.0) as usize;
                            drag = Some((i, self.pane.slots[to.min(tabs.len() - 1)]));
                        } else if r.drag_stopped() {
                            out = Some((p.key, at));
                        } else {
                            carried = Some((p.key, name.clone(), at));
                        }
                    }
                    if count > 1.0 || !windows.is_empty() || !p.blank() {
                        r.context_menu(|ui| {
                            if !p.blank() && ui.button("Rename…").clicked() {
                                let folder = name_of(&p.cwd);
                                let name = p.called().unwrap_or(&folder).clone();
                                rename = Some(Renaming { key: p.key, name, folder, titled: p.titled(), asked: false });
                            }
                            if p.app.is_some() && !p.blank() && ui.button("New chat in a new tab").clicked() {
                                further = Some(p.key);
                            }
                            if self.base.admin.is_some() && !p.blank() {
                                let mut on = p.admin;
                                let about = if on {
                                    "Admin rights are on for this project. A click turns them off and starts Claude again"
                                } else {
                                    "Admin rights for Claude and the terminal of this project. Windows asks you first, and Claude \
                                     starts again.\nThey can then change everything on this computer, and while such a project is \
                                     open, other programs of yours could use these rights too"
                                };
                                let text = RichText::new("Admin");
                                let text = if on { text.color(theme::admin()) } else { text };
                                if ui.checkbox(&mut on, text).on_hover_text(about).changed() {
                                    rights = Some(p.key);
                                    ui.close();
                                }
                            }
                            if several && ui.button("Move to a new window").clicked() {
                                to_window = Some((p.key, None));
                            }
                            for (id, name) in &windows {
                                if ui.button(format!("Move to the window with {name}")).clicked() {
                                    to_window = Some((p.key, Some(*id)));
                                }
                            }
                        });
                    }
                }
                if let Some((_, name)) = coming.as_ref().filter(|c| c.0 >= names.len()) {
                    ghost(ui, name, width);
                }
            });
        });
        if let Some((key, name, at)) = carried {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let alone = self.pane.open.len() == 1;
            self.carry = Some(Carry { key, name, area: self.landing(at), over: self.over(at), alone });
            ui.ctx().request_repaint();
        } else if self.carry.as_ref().is_some_and(|c| self.at(c.key).is_some()) {
            // Back among its own tabs, or let go.
            self.carry = None;
        }
        if let Some((from, to)) = drag.filter(|d| d.0 != d.1) {
            let p = self.pane.open.remove(from);
            self.pane.open.insert(to, p);
        }
        if let Some(key) = further {
            self.go(key);
            if let Some(app) = self.app_mut() {
                app.new_tab();
            }
        }
        if let Some((key, chat)) = go {
            self.go_to(key, chat);
            if self.pane.shown().is_some_and(|p| p.raise == Some(Raise::Wait)) {
                self.raise(key);
            }
        }
        if let Some((key, chat)) = close {
            self.close_entry(key, chat);
        }
        if let Some((key, at)) = out {
            self.dropped(key, at);
        }
        if rename.is_some() {
            self.pane.renaming = rename;
        }
        if let Some(key) = rights {
            // On screen, so that the question or what Windows says is seen.
            if self.pane.active != Some(key) {
                self.go(key);
            }
            self.switch_rights(key);
        }
        match to_window {
            Some((key, Some(id))) => self.move_to(key, id, usize::MAX),
            Some((key, None)) => self.detach(key, self.landing(ui.ctx().content_rect().center())),
            None => {}
        }
    }

    /// No project on screen: which one to open.
    fn welcome(&mut self, ui: &mut Ui) {
        let field = ui.scope_id().with(("words", self.pane.active));
        let writing = ui.memory(|m| m.has_focus(field));
        let key = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let free = !self.pane.keys
            && !self.pane.settings
            && self.pane.asked.is_none()
            && self.pane.creating.is_none()
            && self.pane.renaming.is_none()
            && self.pane.switching.is_none();
        if free
            && key(Key::Escape)
            && let Some(before) = self.pane.before.filter(|b| self.at(*b).is_some())
        {
            return self.go(before);
        }
        let wanted = self.pane.search.trim().to_lowercase();
        let fits = |p: &&PathBuf| p.to_string_lossy().to_lowercase().contains(&wanted);
        let chats = self.base.store.chat_folder();
        let project = |p: &&PathBuf| chats.as_ref().is_none_or(|c| !same(c, p));
        let found: Vec<PathBuf> = self.recent.iter().filter(project).filter(fits).cloned().collect();
        let last = found.len().saturating_sub(1);
        if !writing && key(Key::ArrowDown) {
            self.pane.pick += 1;
        }
        if !writing && key(Key::ArrowUp) {
            self.pane.pick = self.pane.pick.min(last).saturating_sub(1);
        }
        self.pane.pick = self.pane.pick.min(last);
        let enter = free && key(Key::Enter);
        let mut chat = enter && writing && !self.pane.words.trim().is_empty();
        let mut open = if enter && !writing { found.get(self.pane.pick).cloned() } else { None };

        ui.add_space((ui.available_height() * 0.08).min(60.0));
        ui.label(RichText::new("Chat with Claude").heading().strong().color(theme::accent()));
        ui.add_space(6.0);
        let rows = self.pane.words.lines().count().clamp(2, 6);
        let words = egui::TextEdit::multiline(&mut self.pane.words)
            .id(field)
            .hint_text("Ask anything, without a project. Enter sends, Shift+Enter makes a new line")
            .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
            .desired_rows(rows)
            .desired_width(f32::INFINITY);
        ScrollArea::vertical().id_salt("words").max_height(150.0).show(ui, |ui| view::typing(ui, words, Some('A')));
        let about = "Opens the chat tab. Earlier chats are in its list";
        chat |= free && ui.button("Start chat").on_hover_text(about).clicked();
        if let Some(why) = &self.pane.no_chat {
            ui.label(RichText::new(why).color(theme::bad()));
        }
        if chat {
            return self.chat();
        }
        ui.add_space(18.0);
        ui.label(RichText::new("Open a project").heading().strong().color(theme::accent()));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Open folder…").on_hover_text("Any folder on this computer").clicked() {
                self.pick_folder();
            }
            if ui.button("New project…").on_hover_text("Makes a new folder and opens it").clicked() {
                self.ask_new();
            }
            let count = self.last.projects.iter().filter(|p| p.0.is_dir()).count();
            if self.panes().flat_map(|p| &p.open).all(Project::blank) && count > 0 {
                let text =
                    if count == 1 { "Reopen the last project".into() } else { format!("Reopen the last {count}") };
                let names: Vec<String> = self.last.projects.iter().map(|p| name_of(&p.0)).collect();
                if ui.button(text).on_hover_text(format!("With their conversations:\n{}", names.join("\n"))).clicked() {
                    self.reopen(true, true, false);
                }
            }
        });
        let field = egui::TextEdit::singleline(&mut self.pane.search).hint_text("Search projects. Enter opens");
        let r = ui.add(field.desired_width(f32::INFINITY));
        if r.changed() {
            self.pane.pick = 0;
        }
        if std::mem::take(&mut self.pane.want_focus) {
            r.request_focus();
        }
        ui.add_space(4.0);
        ScrollArea::vertical().id_salt("recent").auto_shrink(false).show(ui, |ui| {
            if found.is_empty() {
                let text = if self.recent.is_empty() { "No projects yet" } else { "Nothing found" };
                ui.label(RichText::new(text).color(theme::dim()));
            }
            for (i, p) in found.iter().enumerate() {
                let there = self.panes().any(|o| o.with(p).is_some());
                let mut text = egui::text::LayoutJob::default();
                let font = TextStyle::Button.resolve(ui.style());
                let on = theme::chosen().filter(|_| i == self.pane.pick);
                let color = on.unwrap_or(ui.visuals().text_color());
                text.append(&name_of(p), 0.0, egui::TextFormat::simple(font, color));
                let small = TextStyle::Small.resolve(ui.style());
                let about = format!("{}{}", p.display(), if there { "  (open)" } else { "" });
                text.append(&about, 14.0, egui::TextFormat::simple(small, on.unwrap_or(theme::dim())));
                let row = egui::Button::selectable(i == self.pane.pick, (text, egui::Atom::grow())).truncate();
                let r = ui.add_sized([ui.available_width(), 28.0], row);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Open {}", p.display())));
                if r.clicked() {
                    open = Some(p.clone());
                }
            }
        });
        if let Some(cwd) = open {
            self.open_by_hand(cwd);
        }
    }

    fn ask_to_switch(&mut self, ui: &mut Ui) {
        let Some(at) = self.pane.switching.and_then(|key| self.at(key)) else { return };
        let (key, name) = (self.pane.open[at].key, name_of(&self.pane.open[at].cwd));
        let on = if self.pane.open[at].admin { "off" } else { "on" };
        let (mut go, mut keep) = (false, ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
        let window = egui::Window::new(format!("Turn admin rights {on} for {name}?"));
        let window = window.id(egui::Id::unique("switch admin rights")).collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.label("Something is still going on in this project. Claude has to start again, which stops that.");
            ui.label("The conversation goes on afterwards.");
            ui.horizontal(|ui| {
                go = ui.button(RichText::new("Stop and switch").color(theme::admin())).clicked();
                keep |= ui.button("Leave it").clicked();
            });
        });
        if go || keep {
            self.pane.switching = None;
            self.focus();
        }
        if go {
            self.switch_now(key);
        }
    }

    /// In place of a project that has no admin rights yet.
    fn without_rights(&mut self, ui: &mut Ui) {
        let Some((key, raise)) = self.pane.shown().and_then(|p| Some((p.key, p.raise.clone()?))) else { return };
        ui.add_space((ui.available_height() * 0.2).min(160.0));
        ui.label(RichText::new("Admin, not open").heading().strong().color(theme::admin()));
        ui.add_space(6.0);
        let text = match &raise {
            Raise::Wait => "Admin rights are switched on for this project. Nothing runs in it yet.",
            Raise::Asking => "Windows asks you for permission. If you don't see it, look for a shield in the taskbar.",
            Raise::Failed(why) => why,
        };
        ui.label(text);
        ui.add_space(6.0);
        let (mut admin, mut plain) = (false, false);
        ui.add_enabled_ui(raise != Raise::Asking, |ui| {
            ui.horizontal(|ui| {
                admin = ui.button(RichText::new("Open as admin").color(theme::admin())).clicked();
                plain = ui.button("Open normally").clicked();
            });
        });
        if admin {
            self.raise(key);
        } else if plain {
            self.switch_now(key);
        }
    }

    /// The keeper with admin rights hears that the app is open for as long as a project uses it.
    fn tell_admin(&mut self) {
        let used = self.panes().flat_map(|p| &p.open).any(|p| p.admin && p.app.is_some());
        if used == self.admin_here.is_some() {
            return;
        }
        if let Some(on) = self.admin_here.take() {
            on.store(false, Ordering::Relaxed);
        } else if let (Some(host), Ok(exe)) = (&self.base.admin, std::env::current_exe()) {
            let on = Arc::new(AtomicBool::new(true));
            host.here(exe, Vec::new(), on.clone(), self.worn.clone(), self.on_click());
            self.admin_here = Some(on);
        }
    }

    /// Gives the windows, and by the keepers the icon by the clock, the picture of the look.
    fn dress(&mut self) {
        let look = self.base.look;
        *self.worn.lock().unwrap_or_else(PoisonError::into_inner) = look.written();
        let windows: Vec<Handle> = self.panes().filter_map(|p| p.handle).collect();
        self.dressed.retain(|d| d.1 == look && windows.contains(&d.0));
        for window in windows {
            if self.dressed.iter().any(|d| d.0 == window) {
                continue;
            }
            if !self.icons.iter().any(|i| i.0 == look) {
                let icons = place::Icons::new(|size| crate::icon::drawn(size, true, look.written()));
                self.icons.push((look, icons));
            }
            self.icons.iter().filter(|i| i.0 == look).for_each(|i| i.1.put_on(window));
            self.dressed.push((window, look));
        }
    }

    fn ask_to_close(&mut self, ui: &mut Ui) {
        let Some(at) = self.pane.asked.and_then(|key| self.at(key)) else { return };
        let (key, name) = (self.pane.open[at].key, name_of(&self.pane.open[at].cwd));
        let app = self.pane.open[at].app.as_ref();
        let chat = self.pane.asked_chat;
        let works = app.is_some_and(|a| chat.map_or_else(|| a.at_work(), |c| a.tab_at_work(c)));
        let timed = app.filter(|_| chat.is_none()).map_or(0, App::waits_for_time);
        let (mut close, mut keep) = (false, ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
        let what = if chat.is_some() { format!("this chat of {name}") } else { name };
        let window =
            egui::Window::new(format!("Close {what}?")).id(egui::Id::unique("close project")).collapsible(false);
        window.resizable(false).anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            if works {
                let here = if chat.is_some() { "chat" } else { "project" };
                ui.label(format!("Something is still going on in this {here}. Closing it stops that."));
                ui.label("The conversation stays in the project's list.");
            }
            if timed > 0 {
                ui.label(unsent(timed, "project"));
            }
            ui.horizontal(|ui| {
                close = ui
                    .button(RichText::new(if works { "Stop and close" } else { "Close" }).color(theme::bad()))
                    .clicked();
                keep |= ui.button("Keep it open").clicked();
            });
        });
        if close || keep {
            self.pane.asked = None;
            self.focus();
        }
        if close {
            match chat {
                Some(chat) => self.pane.open[at].app.iter_mut().for_each(|a| a.end_tab(chat)),
                None => self.close_now(key),
            }
        }
    }

    /// After going over into a new version while the owner was elsewhere.
    fn keep_out_of_the_way(&mut self) {
        let Some(window) = self.pane.handle.filter(|_| self.settling > 0) else { return };
        self.settling -= 1;
        self.ctx.request_repaint();
        place::behind(window);
        if self.settling == 0 && self.base.again.as_ref().is_some_and(|a| a.minimized) {
            place::put_down(window);
        }
    }

    /// Claude does not end with its window.
    fn goes_on(&self) -> bool {
        self.base.host.is_some() && !self.shared.stop_on_close
    }

    /// The cross of the window: the owner is asked first if that would stop something.
    fn leave(&mut self) {
        let id = self.pane.id;
        if self.renewing.is_some() {
            return;
        }
        if self.base.shot.is_some() || !self.ctx.input_for(id, |i| i.viewport().close_requested()) {
            return;
        }
        // A second click on the cross means it.
        if !self.pane.leaving && self.pane.apps().any(|a| a.ends_with_window() || a.waits_for_time() > 0) {
            self.pane.leaving = true;
            self.ctx.send_viewport_cmd_to(id, ViewportCommand::CancelClose);
            // It may have been closed from the taskbar.
            self.ctx.send_viewport_cmd_to(id, ViewportCommand::Minimized(false));
            self.ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
        } else if !self.others.is_empty() {
            self.ctx.send_viewport_cmd_to(id, ViewportCommand::CancelClose);
            self.close_window();
        }
    }

    fn ask_to_leave(&mut self, ui: &mut Ui) {
        if !self.pane.leaving {
            return;
        }
        let count: usize = self.pane.apps().map(App::working).sum();
        let kept = self.goes_on();
        let ends = self.pane.apps().any(App::ends_with_window);
        let timed: usize = self.pane.apps().map(App::waits_for_time).sum();
        let text = match count {
            _ if kept => "A command is still running.".to_owned(),
            0 => "Something is still going on.".to_owned(),
            1 => "1 conversation is at work.".to_owned(),
            n => format!("{n} conversations are at work."),
        };
        let mut keep = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let (title, what) =
            if self.others.is_empty() { ("Close Claude HUD?", "app") } else { ("Close this window?", "window") };
        let window = egui::Window::new(title).collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            if ends {
                ui.label(format!("{text} Closing the {what} stops that."));
            }
            if timed > 0 {
                ui.label(unsent(timed, what));
            }
            ui.label(if kept {
                "Conversations and terminals go on without the window. They are back when you open the project again."
            } else {
                "Conversations stay in the list. Auto-Run can go on there later with Continue."
            });
            ui.horizontal(|ui| {
                let close = if ends { "Stop and close" } else { "Close" };
                if ui.button(RichText::new(close).color(theme::bad())).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
                keep |= ui.button("Keep it open").clicked();
            });
        });
        if keep {
            self.pane.leaving = false;
            self.focus();
        }
    }

    /// Reads what can be chosen in the defaults, once.
    fn look(&mut self) {
        if !self.pane.settings || self.looking || matches!(self.page.known, Some(Ok(_))) {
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

    fn look_servers(&mut self) {
        self.page.servers.asking = true;
        let (tx, ctx, exe, tools) = (self.tx.clone(), self.ctx.clone(), self.base.exe.clone(), self.base.tools.clone());
        let home = std::env::home_dir().unwrap_or_default();
        thread::spawn(move || {
            let _ = tx.send(Msg::Servers(settings::look_servers(&exe, &home, tools.as_deref())));
            ctx.request_repaint();
        });
    }

    /// The settings of the project on screen. Without one, those for all.
    fn project_settings(&mut self, part: Option<Part>) {
        self.pane.settings = true;
        match self.pane.shown().filter(|p| !p.blank()).map(|p| p.key) {
            Some(key) => self.pane.place.open(Some(key), part),
            None => self.pane.place.project = false,
        }
        self.look();
    }

    /// The open projects of all windows, by the keys of their tabs. Same names get the folder they are in.
    fn open_projects(&self) -> Vec<(u64, String)> {
        let all: Vec<&Project> = self.panes().flat_map(|p| &p.open).filter(|p| !p.blank()).collect();
        let name = |p: &&Project| {
            let name = p.name();
            let same = all.iter().filter(|o| o.name() == name).count() > 1;
            match p.cwd.parent().filter(|_| same) {
                Some(parent) => format!("{name} ({})", name_of(parent)),
                None => name,
            }
        };
        all.iter().map(|p| (p.key, name(p))).collect()
    }

    /// Only a project whose settings are on screen in one of the windows reads what can be chosen in it.
    fn show_pages(&mut self) {
        let shown = |p: &Pane| p.place.key.filter(|_| p.settings && p.place.project);
        let shown: Vec<u64> = self.panes().filter_map(shown).collect();
        for p in self.panes_mut().flat_map(|p| &mut p.open) {
            let on = shown.contains(&p.key);
            p.app.iter_mut().for_each(|a| a.show_page(on));
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        if self.pane.settings && self.pane.place.project {
            let all = self.open_projects();
            let there = |key: &u64| all.iter().any(|p| p.0 == *key);
            let key = self.pane.place.key.filter(there).or(self.pane.active.filter(there));
            self.pane.place.key = key.or_else(|| all.first().map(|p| p.0));
        }
        self.show_pages();
        if !self.pane.settings {
            return;
        }
        let before = self.shared.clone();
        let screen = ui.ctx().content_rect();
        let most = (screen.size() - vec2(40.0, 80.0)).max(vec2(300.0, 200.0));
        let mut open = true;
        // The id is not the title: what egui kept under older ones are windows of another size.
        let window = egui::Window::new("Claude HUD settings").id(egui::Id::unique("settings screen"));
        let window = window.open(&mut open).collapsible(false).pivot(Align2::CENTER_CENTER);
        let window = window.default_pos(screen.center()).default_size(vec2(980.0, 820.0).min(most)).max_size(most);
        let window = window.frame(egui::Frame::window(ui.style()).fill(ui.visuals().panel_fill));
        let mut place = std::mem::take(&mut self.pane.place);
        let mut done = Done::default();
        window.min_size([420.0_f32.min(most.x), 200.0]).show(ui.ctx(), |ui| {
            place.top(ui);
            ui.separator();
            let narrow = ui.available_width() < 620.0;
            if narrow {
                place.menu(ui, true);
                self.settings_parts(ui, &mut place, &mut done);
                return;
            }
            let all = ui.available_rect_before_wrap();
            let (menu, rest) = all.split_left_right_at_x(all.left() + 190.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(menu), |ui| place.menu(ui, false));
            let rest = rest.with_min_x(rest.left() + 14.0);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
                self.settings_parts(ui, &mut place, &mut done);
            });
        });
        let key = place.key;
        self.pane.place = place;
        self.pane.settings &= open && !done.close;
        if let Some(key) = key.filter(|_| done.close || done.go) {
            self.settings_go(key);
        }
        if done.check {
            self.check_now();
        }
        match done.click {
            Some(settings::Click::Servers(Ask::Look)) => self.look_servers(),
            Some(_) => self.look(),
            None => {}
        }
        if self.shared.defaults != before.defaults {
            let kept = self.base.store.change_defaults(&before.defaults, &self.shared.defaults);
            self.not_kept = kept.as_ref().err().map(|e| e.to_string());
            if let Ok(all) = kept {
                self.shared.defaults = all;
            }
            self.base.defaults.clone_from(&self.shared.defaults);
        }
        if self.shared != before {
            let shared = self.shared.clone();
            self.apps_mut().for_each(|a| a.share(&shared));
        }
    }

    /// To the tab of a project, in whatever window it is.
    fn settings_go(&mut self, key: u64) {
        if self.at(key).is_some() {
            return self.go(key);
        }
        let Some(i) = self.others.iter().position(|p| p.at(key).is_some()) else { return };
        self.within(i, |w| w.go(key));
        let id = self.others[i].id;
        self.ctx.send_viewport_cmd_to(id, ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
    }

    /// Beside the menu: the parts of the group, or what the search found.
    fn settings_parts(&mut self, ui: &mut Ui, place: &mut screen::Place, done: &mut Done) {
        if let Some(e) = &self.not_kept {
            ui.label(RichText::new(format!("The settings could not be saved: {e}")).color(theme::bad()));
        }
        let cards = place.cards();
        let found = place.searches();
        if !place.project {
            let area = ScrollArea::vertical().id_salt(("app settings", found, cards.first().map(|c| c.one)));
            area.auto_shrink(false).show(ui, |ui| {
                self.page.servers.seen = false;
                for card in &cards {
                    let title = match card.one {
                        One::Part(p) => p.title(&self.page, &self.shared.defaults, None),
                        _ => card.title.to_owned(),
                    };
                    screen::part(ui, card.one, &title, found, |ui| self.settings_part(ui, card.one, done));
                }
                place.after(ui, cards.len());
            });
            return;
        }
        let all = self.open_projects();
        let Some((mut key, name)) = all.iter().find(|p| Some(p.0) == place.key).cloned() else {
            ui.label("No project is open. Open one in a tab first.");
            return;
        };
        ui.horizontal(|ui| {
            let label = ui.label("Project");
            let list = egui::ComboBox::from_id_salt("settings project").width(280.0).selected_text(&name);
            let r = list.show_ui(ui, |ui| {
                for (one, name) in &all {
                    ui.selectable_value(&mut key, *one, name);
                }
            });
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Project"));
            r.response.labelled_by(label.id);
        });
        if Some(key) != place.key {
            // Its page is read first.
            place.key = Some(key);
            ui.ctx().request_repaint();
            return;
        }
        let text = "Only for this project. What you don't choose here follows the global settings.";
        ui.label(RichText::new(text).small().color(theme::dim()));
        let app = self.panes_mut().flat_map(|p| &mut p.open).find(|p| p.key == key).and_then(|p| p.app.as_mut());
        let Some(app) = app else {
            ui.add_space(6.0);
            ui.label("This project has not started yet. Its settings are here once it is open.");
            done.go = ui.button("Open it").clicked();
            return;
        };
        done.close |= app.settings(ui, |ui, page, mine, defaults| {
            let area = ScrollArea::vertical().id_salt(("project settings", key, found, cards.first().map(|c| c.one)));
            let drawn = area.auto_shrink(false).show(ui, |ui| {
                let mut click = None;
                for card in &cards {
                    let One::Part(part) = card.one else { continue };
                    let title = part.title(page, mine, Some(defaults));
                    let id = (key, card.one);
                    let new =
                        screen::part(ui, id, &title, found, |ui| settings::show(ui, part, page, mine, Some(defaults)));
                    click = click.or(new.flatten());
                }
                place.after(ui, cards.len());
                click
            });
            drawn.inner
        });
    }

    /// One part of the settings for all projects.
    fn settings_part(&mut self, ui: &mut Ui, one: One, done: &mut Done) {
        use screen::{explain, switch, switch_off};
        match one {
            One::Theme => {
                let look = self.base.look;
                for (one, _, name) in theme::Look::ALL {
                    ui.radio_value(&mut self.base.look, one, settings::name(ui, name));
                }
                if self.base.look != look {
                    theme::wear(ui.ctx(), self.base.look);
                }
                ui.add_space(6.0);
                ui.checkbox(&mut self.base.intro, settings::name(ui, "Animation at the start"));
                if self.base.look == theme::Look::Jarvis {
                    let mut solid = !self.base.flat_jarvis;
                    if ui.checkbox(&mut solid, settings::name(ui, "Jarvis in 3D")).changed() {
                        self.base.flat_jarvis = !solid;
                        theme::set_flat(!solid);
                    }
                }
                if self.base.look == theme::Look::Terminal {
                    let mut solid = !self.base.flat_clawd;
                    if ui.checkbox(&mut solid, settings::name(ui, "Clawd in 3D")).changed() {
                        self.base.flat_clawd = !solid;
                        theme::set_flat_clawd(!solid);
                    }
                }
                if self.base.look == theme::Look::Night {
                    let mut solid = !self.base.flat_cyber;
                    if ui.checkbox(&mut solid, settings::name(ui, "Cyber in 3D")).changed() {
                        self.base.flat_cyber = !solid;
                        theme::set_flat_cyber(!solid);
                    }
                }
            }
            One::Drawing => {
                let text = "For a window that stays white, such as over remote desktop while no monitor is connected. \
                            Uses more memory. Counts from the next start of the app.";
                if switch(ui, &mut self.base.direct3d, "Draw with Direct3D 12 instead of OpenGL", text).changed() {
                    self.not_kept = self.base.store.keep_direct3d(self.base.direct3d).err().map(|e| e.to_string());
                }
            }
            One::Signs => self.shared.notify.settings(ui),
            One::Plays => self.alert.settings(ui),
            One::Opens => {
                ui.label("When the app starts, open");
                for (restart, _, name) in Restart::ALL {
                    ui.radio_value(&mut self.restart, restart, settings::name(ui, name));
                }
            }
            One::Closes => {
                let text = if self.shared.stop_on_close {
                    "Closing a window ends the conversations and terminals of its projects. Other windows go on."
                } else {
                    "Conversations and terminals go on without the window and are back when you open the app or the project again."
                };
                switch_off(
                    ui,
                    &mut self.shared.stop_on_close,
                    "Keep Claude running when a window or the app closes",
                    text,
                );
            }
            One::Helps => {
                let text = "What you send while Claude works waits in the list above the message field until Claude is idle: nothing \
                            it works on or runs in the background, and no question to you. \"Send now\" there sends it at once.";
                let mut on = !self.shared.no_idle_send;
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut on, settings::name(ui, "Send messages \"When idle\""));
                    ui.label(RichText::new(IDLE_WARNING).small().color(theme::warn()));
                });
                self.shared.no_idle_send = !on;
                explain(ui, text);
                let text =
                    "After each turn Claude guesses what you may write next, with a small request. Tab takes it.";
                switch_off(ui, &mut self.shared.no_suggestions, "Suggest the next message", text);
                let text = "A few lines above the message field when you are back after 10 minutes or more. The app writes them \
                            itself, without tokens.";
                switch_off(ui, &mut self.shared.no_away, "Show what happened while you were away", text);
            }
            One::Select => {
                let text = "While you hold the mouse button, new text does not move the conversation. When you let go, it follows \
                            again.";
                switch_off(ui, &mut self.shared.no_hold, "Hold the conversation still while you select text", text);
                let text = "What you selected is in the clipboard at once, as in a terminal. Ctrl+C works either way.";
                switch_off(ui, &mut self.shared.no_copy, "Copy selected text by itself", text);
                let text = "A slim strip at the right edge, one mark for each message of yours. The mouse over a mark shows the \
                            message, a click goes there.";
                switch_off(ui, &mut self.shared.no_marks, "Show marks for your messages beside the conversation", text);
                let text = "Under the project's name: what is open in it, in groups. A small Claude (Haiku) makes the list when a \
                            conversation starts fresh, and is told the changes after a compaction. It uses tokens only then, and \
                            only for the project on screen. Off: no list and no tokens.";
                switch_off(ui, &mut self.shared.no_todos, "Show the project's TODO list in the side panel", text);
                todo_costs(ui, &self.base.store);
                let text = "The tasks of the project in this conversation. A small Claude (Haiku) writes them after a message of \
                            yours and when Claude finishes, only while the list is open. Off: no list and no tokens.";
                switch_off(ui, &mut self.shared.no_list, "Show \"Working on\" above the chat", text);
            }
            One::Spelling => {
                let text = "A red line under a misspelled word in the message field. A right click on it shows how it may be written. \
                            The spell checker of Windows does it on this PC, without tokens. Code, paths and commands are not marked.";
                switch(ui, &mut self.shared.spelling, "Check spelling in the message field", text);
                let text = "Enter shows what was suggested over each misspelled word instead of sending. A second Enter sends the \
                            message as it is.";
                ui.add_enabled_ui(self.shared.spelling, |ui| {
                    switch_off(ui, &mut self.shared.no_spell_hold, "Hold back a message with misspelled words", text);
                });
            }
            One::Memory => {
                ui.label("Keep in memory of each conversation");
                keep_many(ui, "Messages", &mut self.shared.keep.text);
                keep_many(ui, "Pictures", &mut self.shared.keep.pictures);
                let text = "Older messages and pictures only leave the memory: the files of Claude stay as they are. A button at the \
                            top of a conversation shows its earlier messages again. Pictures go with their messages at the latest.";
                ui.label(RichText::new(text).small().color(theme::dim()));
            }
            One::Updates => {
                let text =
                    "Above the Live Queue, after an update: what it brought, in plain words, until you dismiss it.";
                switch_off(ui, &mut self.shared.no_news, "Show What's new in the side panel", text);
                done.check |= look_for_news(ui, &self.releases);
                explain(ui, "The app asks GitHub itself, so that costs no tokens. What it finds is shown at the top.");
                let text = if self.releases.build {
                    "Only after Claude has checked it, see below. Off: a new version is only shown at the top."
                } else if self.releases.source.is_none() {
                    "From GitHub, checked against its checksum. Off: a new version is only shown at the top, with a button to get it."
                } else {
                    "From GitHub, checked against its checksum, and only if all of your source is in it: what you \
                     changed is never replaced. Off: a new version is only shown at the top."
                };
                switch(ui, &mut self.base.self_update, "Get new versions of the app by itself", text);
                let text = "Before a new version is installed, a Claude (Sonnet) without tools, files or internet reads all that has changed in its \
                            code. If it finds nothing harmful, this PC builds the app from exactly that code, and the exe on GitHub is \
                            not used. It needs git and Rust, some minutes and about 2 GB, and uses tokens for each new version. Claude \
                            can miss something.";
                if switch(
                    ui,
                    &mut self.releases.build,
                    "Let Claude check each new version, and build it on this PC",
                    text,
                )
                .changed()
                {
                    self.releases.choose_build();
                }
                if self.releases.build
                    && let Some(last) = &self.releases.last
                {
                    ui.label(RichText::new(last).small().color(theme::dim()));
                }
                let text = if self.base.renew {
                    "At a quiet moment, never over a full-screen program. Claude goes on meanwhile, and your tabs and text come back."
                } else {
                    "A Restart button at the top shows that a new version is ready."
                };
                switch(ui, &mut self.base.renew, "Restart by itself when a new version of the app is there", text);
            }
            One::Secure => {
                let mut secure = self.base.secure.is_some();
                let text = "Requests between you and one person you know. You approve, set conditions or deny, and a Claude without \
                            tools, files or internet checks each one. While it is on and you are connected with somebody, this PC \
                            waits for their call or calls them. Everything in it fades 24 hours after it was sent.";
                if switch(ui, &mut secure, "Show Secure Chat at the top", text).changed() {
                    self.base.secure = secure.then_some(false);
                    self.pane.secure &= secure;
                }
                let mut global = self.base.global != Some(false);
                let text = "A public chat for everybody who has Claude HUD: text only, gone after 24 hours, and no Claude reads \
                            it. Once you have chosen a nickname there, this PC connects to the relay while Claude HUD is open \
                            and passes the messages on. Switched off, it does neither.";
                if switch(ui, &mut global, "Show Global Chat at the top", text).changed() {
                    self.base.global = (!global).then_some(false);
                    self.pane.global &= global;
                }
                let label = ui.label("Global Chat relay").on_hover_text(
                    "The address of the relay that passes the messages on, like name.duckdns.org or name.duckdns.org:47831. \
                     Empty: the one built into Claude HUD. Everybody who is to read each other needs the same one",
                );
                let field = egui::TextEdit::singleline(&mut self.base.global_relay)
                    .id(egui::Id::unique(GLOBAL_RELAY))
                    .hint_text("the built-in one")
                    .desired_width(320.0);
                ui.add(field).labelled_by(label.id);
            }
            One::Phone => self.phones.settings(ui),
            One::Assets => self.assets.show(ui, &mut self.base.make_assets, &mut self.base.assets_folder),
            One::Queue => {
                if self.shared.defaults.checks.turns != Some(true) {
                    let text = "It counts in projects that have \"One test at a time\" on, under Checks.";
                    ui.label(RichText::new(text).color(theme::warn()));
                }
                live_queue(ui, &self.base.store, &mut self.live, &mut self.not_kept);
            }
            One::Part(part) => {
                let click = settings::show(ui, part, &mut self.page, &mut self.shared.defaults, None);
                done.click = done.click.take().or(click);
            }
        }
    }

    /// Shows a conversation that the search found, at the place that has the text.
    pub fn open_hit(&mut self, hit: Hit, text: String) {
        let here = self.panes().flat_map(|p| &p.open).find(|p| p.app.as_ref().is_some_and(|a| a.has(&hit.id)));
        let here = here.map(|p| (p.key, p.cwd.clone()));
        // Two at once would mix up the file.
        if here.is_none() && history::is_open(&hit.id) {
            if let Some(app) = self.app_mut() {
                app.find.get_or_insert_default().refuse(&hit.id);
            }
            return;
        }
        // Its own folder may be written in another way, and belongs to the tab then.
        let cwd = here.map_or_else(|| hit.cwd.clone(), |h| h.1);
        let known = self.panes().find_map(|p| p.with(&cwd));
        if known.is_none() {
            // It starts with this conversation, not with a new one.
            let key = self.add(cwd.clone(), Some(hit.id.clone()));
            self.go(key);
        }
        self.open_by_hand(cwd.clone());
        let app = self.panes_mut().flat_map(|p| &mut p.open).find(|p| same(&p.cwd, &cwd)).and_then(|p| p.app.as_mut());
        if let Some(app) = app {
            app.show_hit(hit, text, known.is_none());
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
            ("Up / Enter", "Edit a message Claude has not read yet / send it now, in an empty field"),
            ("Esc", "Stop Claude"),
            ("Left / Right", "The picture before or the next one, while one is shown large"),
            ("Mouse wheel", "Zoom in or out, while a picture is shown large. Drag it to move it"),
            ("Alt+Y / Alt+N", "Allow or deny what Claude asks"),
            ("Shift+Tab", "Next permission mode"),
            ("Ctrl+T", "New tab"),
            ("Ctrl+W", "Close the project"),
            ("Ctrl+Shift+T", "Bring back the closed project"),
            ("Drag a tab out", "Its own window. Drop it on the tabs of another to put it there"),
            ("Ctrl+Tab", "Next project, with Shift the one before"),
            ("Ctrl+1 to 8 / 9", "This project / the last one"),
            ("Ctrl+N", "New chat"),
            ("Alt+Up / Down", "The conversation above or below"),
            ("Ctrl+F", "Search in this chat, the project or all projects"),
            ("Ctrl+O", "More or less detail"),
            ("Ctrl+D", "Changes in the project"),
            ("Ctrl+,", "Settings of the project; Ctrl+F searches in them"),
            ("Ctrl+L", "To the message field"),
            ("Ctrl+End", "To the end of the conversation"),
            ("Ctrl+Shift+P", "Commands"),
            ("Ctrl+`", "Terminal"),
            ("Ctrl+Plus / Minus / 0", "Larger, smaller, normal size"),
            ("Ctrl+/", "This list"),
        ];
        let window = egui::Window::new("Keyboard").open(&mut self.pane.keys).collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            egui::Grid::new("keys").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                for (key, what) in KEYS {
                    ui.label(RichText::new(*key).monospace().color(theme::accent()));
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
            if self.pane.active.is_some() { self.app().is_some_and(App::settled) } else { !self.recent.is_empty() };
        if settled && self.frames_until_shot > 0 {
            self.frames_until_shot -= 1;
            if self.frames_until_shot == 0 {
                let (path, ctx) = (path.clone(), self.ctx.clone());
                self.ctx.request_screenshot(move |image| {
                    if let Err(e) = save_png(&path, &image) {
                        eprintln!("no picture: {e}");
                    }
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                });
            }
        }
    }

    /// For the next start. With nothing open, the last ones are still offered.
    pub fn kept(&self) -> Kept {
        let all: Vec<&Project> = self.panes().flat_map(|p| &p.open).filter(|p| !p.blank()).collect();
        if all.is_empty() {
            return self.last.clone();
        }
        let session = |p: &Project| p.app.as_ref().map_or_else(|| p.resume.clone(), App::saved);
        let behind = |p: &&Project| {
            let ids = p.app.as_ref().map_or_else(|| p.waiting.clone(), App::behind);
            ids.into_iter().map(|id| (p.cwd.clone(), id)).collect::<Vec<_>>()
        };
        let at = |key: Option<u64>| all.iter().position(|p| Some(p.key) == key);
        let active = at(self.pane.active).or_else(|| at(self.pane.before)).unwrap_or_default();
        let projects = all.iter().map(|p| (p.cwd.clone(), session(p))).collect();
        Kept { projects, active, behind: all.iter().flat_map(behind).collect() }
    }

    /// How far the ring of the start is on its way into the place of Jarvis, 0 to 1.
    fn coming_down(&self) -> Option<f32> {
        let t = |since: Instant| since.elapsed().as_secs_f32() / intro::LANDING.as_secs_f32();
        self.base.landing.or_else(|| self.landing_since.map(t).filter(|t| *t < 1.0))
    }

    /// Everything in one window.
    fn draw(&mut self, ui: &mut Ui) {
        if self.set_up(ui) {
            return self.ask_to_leave(ui);
        }
        self.shortcuts(ui);
        self.strip(ui);
        self.key_list(ui);
        self.settings(ui);
        self.ask_to_close(ui);
        self.ask_to_leave(ui);
        self.ask_to_switch(ui);
        self.new_project(ui);
        self.rename(ui);
        if self.pane.secure {
            let places = self.places();
            return self.secure.ui(ui, &self.base.exe, &places);
        }
        if self.pane.global {
            return self.global.ui(ui);
        }
        let (jarvis, narrow, short) = (self.pane.jarvis, self.pane.narrow, self.pane.short);
        let (assets, talk) = (self.pane.assets, self.pane.talk);
        // Only the main window has a start.
        let landing = self.coming_down().filter(|_| self.pane.id == ViewportId::ROOT);
        let open = self.panes().flat_map(|p| &p.open).map(|p| p.cwd.clone()).collect();
        if let Some(app) = self.app_mut() {
            app.open_with(open);
            app.jarvis_light = landing.map_or(1.0, intro::arrived);
            app.jarvis_on = jarvis;
            app.narrow = narrow;
            app.assets = assets;
            app.short = short;
            app.talk = talk;
            app.ui(ui);
            let talk = app.talk;
            let (short, assets) = (app.short, app.assets);
            let (jarvis, narrow, folder) = (app.jarvis_on, app.narrow, app.wants_folder.take());
            let rules = std::mem::take(&mut app.wants_rules);
            let hit = app.wants_hit.take();
            self.pane.jarvis = jarvis;
            self.pane.narrow = narrow;
            self.pane.talk = talk;
            self.pane.assets = assets;
            self.pane.short = short;
            self.sync();
            if rules {
                self.project_settings(Some(Part::Rules));
            }
            if let Some(folder) = folder {
                self.open_by_hand(folder);
            }
            if let Some((hit, text)) = hit {
                self.open_hit(hit, text);
            }
        } else if self.pane.shown().is_some_and(|p| p.raise.is_some()) {
            egui::CentralPanel::default().show(ui, |ui| view::centred(ui, |ui| self.without_rights(ui)));
        } else if self.pane.shown().is_some_and(|p| !p.blank()) {
            egui::CentralPanel::default().show(ui, |ui| ui.centered_and_justified(|ui| ui.spinner()));
        } else {
            egui::CentralPanel::default().show(ui, |ui| view::centred(ui, |ui| self.welcome(ui)));
        }
    }

    /// The windows besides the main one. They are part of its frame, so it also draws them while it is minimized.
    fn draw_others(&mut self) {
        let ctx = self.ctx.clone();
        for i in 0..self.others.len() {
            let p = &self.others[i];
            let id = p.id;
            // It stays hidden until it is in its place. Until then its title is one that no other window has.
            let new = p.handle.is_none().then(|| format!("Claude HUD {id:?}"));
            let title = new.as_ref().unwrap_or(&p.title);
            let builder =
                theme::window().with_title(title).with_inner_size([1000.0, 640.0]).with_visible(new.is_none());
            self.within(i, |w| {
                ctx.show_viewport_immediate(id, builder, |ui, _| {
                    w.leave();
                    w.draw(ui);
                });
            });
            if let Some(handle) = new.and_then(|title| place::titled(&title)) {
                let p = &mut self.others[i];
                p.handle = Some(handle);
                self.moving.extend(p.area.map(|area| (handle, area, FRAMES)));
                ctx.request_repaint();
            }
        }
        self.others.retain(|p| !p.open.is_empty());
        self.draw_carried();
        for (handle, area, left) in &mut self.moving {
            place::place(*handle, *area);
            *left -= 1;
            ctx.request_repaint();
        }
        self.moving.retain(|m| m.2 > 0);
    }

    /// The window that a tab on its way would get, at its place and in its size, see-through. It takes no clicks and no focus.
    fn draw_carried(&self) {
        let Some(carry) = &self.carry else { return };
        let Some(area) = carry.area.filter(|_| !self.ctx.embed_viewports()) else { return };
        let what = if carry.alone { "Let go to move the window here" } else { "Let go for its own window here" };
        let builder = egui::ViewportBuilder::default()
            .with_title(CARRIED)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_always_on_top()
            .with_mouse_passthrough(true);
        self.ctx.show_viewport_immediate(ViewportId::from_hash_of(CARRIED), builder, |ui, _| {
            let all = ui.ctx().content_rect();
            let paint = ui.painter();
            paint.rect(all, 0.0, theme::card(), Stroke::new(3.0, theme::accent()), egui::StrokeKind::Inside);
            paint.hline(all.x_range(), all.top() + STRIP, Stroke::new(1.0, theme::line()));
            let tab = Rect::from_min_size(all.min + vec2(8.0, 8.0), TAB);
            paint.rect_filled(tab, 3.0, theme::line());
            paint.hline(tab.x_range(), tab.top() + 1.0, Stroke::new(2.0, theme::accent()));
            let font = TextStyle::Button.resolve(ui.style());
            let inside = paint.with_clip_rect(tab.shrink(4.0));
            inside.text(tab.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, &carry.name, font, theme::text());
            let font = TextStyle::Heading.resolve(ui.style());
            paint.text(all.center(), Align2::CENTER_CENTER, what, font, theme::accent());
        });
        if let Some(handle) = place::titled(CARRIED) {
            place::place(handle, area);
            // Over the tabs of another window the place among them is shown there.
            place::fade(handle, if carry.over.is_some() { 0 } else { 150 });
        }
    }
}

impl eframe::App for Window {
    /// Runs also while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // At the start it is the only one, with the title of `main`.
        if self.pane.handle.is_none() && self.others.is_empty() {
            self.pane.handle = place::titled(TITLE);
        }
        for pane in std::iter::once(&self.pane).chain(&self.others) {
            if let Some(window) = pane.handle {
                place::hold_keys(window);
            }
        }
        self.dress();
        self.receive();
        self.wake();
        self.mark_testing();
        self.set_title();
        for i in 0..self.others.len() {
            self.within(i, |w| {
                w.wake();
                w.set_title();
            });
        }
        let (mut results, mut requests, mut moved) = (Vec::new(), Vec::new(), Vec::new());
        let may_ask = self.base.secure.is_some() && self.secure.may_ask();
        for pane in std::iter::once(&mut self.pane).chain(&mut self.others) {
            for p in &mut pane.open {
                let from = (p.name(), p.cwd.clone());
                if let Some(app) = &mut p.app {
                    app.may_ask = may_ask;
                    app.logic(ctx, pane.id);
                    moved.append(&mut app.moved);
                    results.append(&mut app.results);
                    requests.extend(app.requests.drain(..).map(|text| (from.clone(), text)));
                    app.news &= pane.active != Some(p.key) || pane.secure || pane.global;
                }
            }
        }
        self.wake_timed();
        self.tell_of_play_tests();
        self.secure.switch(self.base.secure.is_some());
        moved.into_iter().for_each(|(key, sent)| self.secure.moved(key, sent));
        results.into_iter().for_each(|(task, text)| self.secure.result(task, text));
        requests.into_iter().for_each(|((name, folder), text)| self.secure.wants_to_ask(name, folder, text));
        if self.secure.has_chat() {
            let places = self.places();
            self.secure.open_now(&places);
        }
        self.secure.tick();
        self.global.switch(self.base.global != Some(false));
        // Not while it is typed: each letter would be another relay.
        if !self.ctx.memory(|m| m.has_focus(egui::Id::unique(GLOBAL_RELAY))) {
            self.global.share_relay(&mut self.base.global_relay);
            self.global.use_relay(&self.base.global_relay);
        }
        self.global.tick();
        if self.secure.looked() && self.base.shot.is_none() {
            let now = timed::now();
            let panes = std::iter::once(&mut self.pane).chain(&mut self.others);
            panes.flat_map(|p| &mut p.open).filter_map(|p| p.app.as_mut()).for_each(|app| app.fade_timed(now));
            timed::fade(&self.base.store, now);
        }
        self.secure.send_results(&self.base.exe);
        if self.secure.take_sign() {
            self.shared.notify.give(ctx, ViewportId::ROOT);
        }
        if let Some(task) = self.secure.task() {
            let result = self.start_task(&task.1);
            self.secure.started(&task, result);
        }
        if let Some(back) = self.secure.back() {
            let result = self.hand_over(&back.1.task, &back.1.folder);
            self.secure.gave_back(&back, result);
        }
        self.serve_phones();
        self.sync();
        self.tell_admin();
        if ctx.input(|i| !i.events.is_empty()) {
            self.touched = Instant::now();
        }
        let focused = ctx.input(|i| i.focused);
        if focused && !std::mem::replace(&mut self.focused, focused) {
            self.ask_news();
        }
        self.focused = focused;
        self.renew_by_itself();
        self.keep_out_of_the_way();
        self.leave();
        self.closing.retain(|t| !t.is_finished());
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if let Some(since) = self.intro_since {
            let lands = self.pane.jarvis && !self.pane.narrow && self.app().is_some();
            if intro::show(ui, since, lands) {
                return;
            }
            self.intro_since = None;
            // Not after a key or a click: that one wants to go on at once.
            self.landing_since = (lands && since.elapsed() >= intro::LENGTH).then(Instant::now);
            // What ended it may be the start of a message: the field gets its first letters only now.
            let typed = |e: &egui::Event| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None };
            let typed: String = ui.input(|i| i.events.iter().filter_map(typed).collect());
            match self.app_mut() {
                Some(app) => app.write(&typed),
                None => self.pane.search += &typed,
            }
        }
        if intro::skipped(ui) {
            self.landing_since = None;
        }
        self.draw(ui);
        if let Some(t) = self.coming_down() {
            intro::land(ui, t, self.app().and_then(|a| a.jarvis_at));
            ui.ctx().request_repaint();
        }
        self.draw_others();
        self.alert.show(&self.ctx);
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
        storage.set_string("play_alert", self.alert.wishes.written());
        storage.set_string("keep_running", (!self.renewing.unwrap_or(self.shared.stop_on_close)).to_string());
        storage.set_string("suggestions", (!self.shared.no_suggestions).to_string());
        storage.set_string("away", (!self.shared.no_away).to_string());
        storage.set_string("idle_send", (!self.shared.no_idle_send).to_string());
        storage.set_string("hold_still", (!self.shared.no_hold).to_string());
        storage.set_string("copy_selected", (!self.shared.no_copy).to_string());
        storage.set_string("volume", format!("{:.2}", crate::view::volume()));
        storage.set_string("marks", (!self.shared.no_marks).to_string());
        storage.set_string("todos", (!self.shared.no_todos).to_string());
        storage.set_string("whats_new", (!self.shared.no_news).to_string());
        storage.set_string("working_on", (!self.shared.no_list).to_string());
        storage.set_string("spelling", self.shared.spelling.to_string());
        storage.set_string("spell_hold", (!self.shared.no_spell_hold).to_string());
        storage.set_string("keep_text", self.shared.keep.text.to_string());
        storage.set_string("keep_pictures", self.shared.keep.pictures.to_string());
        storage.set_string("secure_chat", self.base.secure.is_some().to_string());
        storage.set_string("secure_open", self.pane.secure.to_string());
        storage.set_string("secure_at", self.secure.shown().to_string());
        storage.set_string("never_send", self.secure.never.clone());
        // `open`: it is on screen. `hidden`: its button is off.
        let global = match (self.base.global, self.pane.global) {
            (Some(false), _) => "hidden",
            (_, true) => "open",
            _ => "shown",
        };
        storage.set_string("global_chat", global.into());
        storage.set_string("global_relay", self.base.global_relay.trim().to_owned());
        if self.base.shot.is_none() {
            self.secure.save();
        }
        storage.set_string("renew", self.base.renew.to_string());
        let every = self.releases.every.load(std::sync::atomic::Ordering::Relaxed);
        storage.set_string("news_every", every.to_string());
        storage.set_string("self_update", self.base.self_update.to_string());
        storage.set_string("make_assets", self.base.make_assets.to_string());
        let folder = self.base.assets_folder.as_ref().map(|f| f.to_string_lossy().into_owned());
        storage.set_string("assets_folder", folder.unwrap_or_default());
        storage.set_string("hidden_release", self.releases.written());
        let drafts = if self.renewing.is_some() { self.drafts() } else { Vec::new() };
        let drafts: Vec<Value> = drafts.iter().map(|d| json!([d.0.to_string_lossy(), d.1])).collect();
        storage.set_string("drafts", Value::from(drafts).to_string());
        storage.set_string("look", self.base.look.written().into());
        storage.set_string("jarvis_3d", (!self.base.flat_jarvis).to_string());
        storage.set_string("clawd_3d", (!self.base.flat_clawd).to_string());
        storage.set_string("cyber_3d", (!self.base.flat_cyber).to_string());
        storage.set_string("intro", self.base.intro.to_string());
        storage.set_string("jarvis", self.pane.jarvis.to_string());
        storage.set_string("narrow", self.pane.narrow.to_string());
        storage.set_string("assets", self.pane.assets.to_string());
        storage.set_string("short", self.pane.short.to_string());
        storage.set_string("talk", self.pane.talk.to_string());
        storage.set_string("chat_list", self.shared.chat_list.to_string());
        storage.set_string("commands", self.shared.commands.to_string());
        storage.set_string("terminal_commands", self.base.terminal_commands.join(" "));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Claude can take seconds to end, and until then a window would only hang there.
        claude_link::hide_windows();
        let store = self.base.store.clone();
        store.quitting("the window is closing");
        self.phones.shut();
        self.secure.shut();
        self.global.shut();
        store.quitting("the ports are closed");
        self.admin_here.iter().for_each(|on| on.store(false, Ordering::Relaxed));
        let mut ending = std::mem::take(&mut self.closing);
        let open = std::iter::once(&mut self.pane).chain(&mut self.others).flat_map(|p| p.open.drain(..));
        for p in open.chain(self.closed.drain(..)) {
            ending.extend(p.after);
            ending.extend(p.app.map(App::leave).unwrap_or_default());
        }
        // Also what went on from a window that was closed before.
        if self.shared.stop_on_close {
            self.hosts().for_each(|h| ending.extend(h.end_rest()));
        }
        store.quitting(&format!("waits for {} that still end", ending.len()));
        for t in ending {
            let _ = t.join();
        }
        store.quitting("all have ended, the window goes");
    }
}

/// How often GitHub is asked for a new version of the app. True: now.
fn look_for_news(ui: &mut Ui, news: &News) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    const NAME: &str = "Look for new versions of the app";
    let name = |minutes: u64| match minutes {
        0 => "Only when the app starts".to_owned(),
        60 => "Every hour".to_owned(),
        n => format!("Every {n} minutes"),
    };
    ui.horizontal(|ui| {
        let mut value = news.every.load(Relaxed);
        let r = egui::ComboBox::from_id_salt("news every").width(260.0).selected_text(name(value)).show_ui(ui, |ui| {
            for n in release::EVERY {
                ui.selectable_value(&mut value, n, name(n));
            }
        });
        r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, NAME));
        news.every.store(value, Relaxed);
        ui.label(settings::name(ui, NAME));
        let now = ui.add_enabled(news.check != release::Check::Busy, egui::Button::new("Check now")).clicked();
        if let Some(found) = news.found() {
            ui.label(RichText::new(found).color(theme::dim()));
        }
        now
    })
    .inner
}

/// How many compactions back something stays in memory. 0: all.
fn keep_many(ui: &mut Ui, what: &str, value: &mut usize) {
    let name = |n: usize| match n {
        0 => "All of them".to_owned(),
        1 => "Since the last compaction".to_owned(),
        n => format!("Since the last {n} compactions"),
    };
    ui.horizontal(|ui| {
        let shown = name(*value);
        let r = egui::ComboBox::from_id_salt(("keep", what)).width(260.0).selected_text(shown).show_ui(ui, |ui| {
            for n in [1, 2, 3, 5, 10, 0] {
                ui.selectable_value(value, n, name(n));
            }
        });
        r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, what));
        ui.label(settings::name(ui, what));
    });
}

/// What the owner is told of timed messages before they close something.
fn unsent(count: usize, what: &str) -> String {
    let some = if count == 1 { "1 timed message waits".to_owned() } else { format!("{count} timed messages wait") };
    format!("{some} to be sent. With the {what} closed that does not happen; you find it here again.")
}

/// As `save` wrote them.
pub fn drafts(text: &str) -> Vec<(PathBuf, String)> {
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    let one = |d: &Value| Some((PathBuf::from(d[0].as_str()?), d[1].as_str()?.to_owned()));
    v.as_array().into_iter().flatten().filter_map(one).collect()
}

/// Where a tab from another window lands if it is let go now.
fn ghost(ui: &mut Ui, name: &str, width: f32) {
    let (rect, r) = ui.allocate_exact_size(vec2(width, TAB.y), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name} lands here")));
    let line = Stroke::new(1.5, theme::accent());
    ui.painter().rect_filled(rect, 3.0, theme::accent().gamma_multiply(0.18));
    let r = rect.shrink(1.0);
    let round = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    ui.painter().extend(egui::Shape::dashed_line(&round, line, 5.0, 4.0));
    let text = egui::WidgetText::from(RichText::new(name).color(theme::accent().gamma_multiply(0.7)));
    let text = text.into_galley(ui, Some(egui::TextWrapMode::Truncate), width - 24.0, TextStyle::Button);
    ui.painter().galley(rect.center() - text.size() / 2.0, text, theme::accent());
}

/// The tab of "Global Chat", with a globe. Something new shows in its colour; it does not blink, as anybody can write there.
fn global_tab(ui: &mut Ui, on: bool, new: bool) -> egui::Response {
    let color = if new { theme::warn() } else { ui.visuals().text_color() };
    let text = egui::WidgetText::from(RichText::new("Global Chat").color(color));
    let text = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, TextStyle::Button);
    let (rect, r) = ui.allocate_exact_size(vec2(text.size().x + 38.0, TAB.y), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Global Chat"));
    let style = if r.hovered() { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
    let paint = ui.painter();
    paint.rect(rect, style.corner_radius, style.bg_fill, style.bg_stroke, egui::StrokeKind::Inside);
    if on {
        paint.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, theme::accent()));
    }
    let (at, line) = (rect.left_center() + vec2(16.0, 0.0), Stroke::new(1.2, theme::accent()));
    paint.circle_stroke(at, 6.5, line);
    paint.hline(at.x - 6.5..=at.x + 6.5, at.y, line);
    // The meridian, seen from the side.
    let half = [(0.0, -6.5), (2.4, -4.0), (3.2, 0.0), (2.4, 4.0), (0.0, 6.5)];
    for side in [-1.0, 1.0] {
        paint.line(half.iter().map(|p| at + vec2(side * p.0, p.1)).collect(), line);
    }
    paint.galley(egui::pos2(rect.left() + 28.0, rect.center().y - text.size().y / 2.0), text, color);
    let about = if new { "Something new was said" } else { "A public chat for everybody who has Claude HUD" };
    r.on_hover_text(about)
}

/// The tab of "Secure Chat", with a lock that is closed. It blinks while something new was not looked at.
fn secure_tab(ui: &mut Ui, on: bool, waiting: usize, new: bool) -> egui::Response {
    const HALF: f64 = 0.6;
    let time = ui.input(|i| i.time);
    let lit = new && ((time / HALF) as u64).is_multiple_of(2);
    if new {
        ui.ctx().request_repaint_after(Duration::from_secs_f64((HALF - time % HALF).max(0.01)));
    }
    let name = if waiting > 0 { format!("Secure Chat ({waiting})") } else { "Secure Chat".to_owned() };
    let color = match () {
        () if lit => theme::deep(),
        () if waiting > 0 || new => theme::warn(),
        () => ui.visuals().text_color(),
    };
    let text = egui::WidgetText::from(RichText::new(&name).color(color));
    let text = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, TextStyle::Button);
    let (rect, r) = ui.allocate_exact_size(vec2(text.size().x + 38.0, TAB.y), Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Secure Chat"));
    let style = if r.hovered() { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
    let paint = ui.painter();
    let fill = if lit { theme::warn() } else { style.bg_fill };
    paint.rect(rect, style.corner_radius, fill, style.bg_stroke, egui::StrokeKind::Inside);
    if on {
        paint.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, theme::accent()));
    }
    let lock = if lit { theme::deep() } else { theme::good() };
    let (at, line) = (rect.left_center() + vec2(16.0, 0.0), Stroke::new(1.5, lock));
    paint.rect_filled(Rect::from_center_size(at + vec2(0.0, 2.5), vec2(10.0, 7.5)), 1.0, lock);
    let bow = [(-3.0, -1.0), (-3.0, -4.0), (-1.6, -5.8), (1.6, -5.8), (3.0, -4.0), (3.0, -1.0)];
    paint.line(bow.iter().map(|b| at + vec2(b.0, b.1)).collect(), line);
    paint.galley(egui::pos2(rect.left() + 28.0, rect.center().y - text.size().y / 2.0), text, color);
    let about = if new { "Something new has come" } else { "Requests between you and one person you know" };
    r.on_hover_text(about)
}

/// The way to the page "Phone". The little phone is lit while one is connected.
fn phone_button(ui: &mut Ui, phones: &crate::phone::Phones) -> egui::Response {
    let there: Vec<&str> = phones.all.iter().filter(|p| p.there).map(|p| p.name.as_str()).collect();
    let color = ui.visuals().text_color();
    let text = egui::WidgetText::from(RichText::new("Phone").color(color));
    let text = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, TextStyle::Button);
    let (rect, r) = ui.allocate_exact_size(vec2(text.size().x + 34.0, TAB.y), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Phone"));
    let style = if r.hovered() { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
    let paint = ui.painter();
    paint.rect(rect, style.corner_radius, style.bg_fill, style.bg_stroke, egui::StrokeKind::Inside);
    let lit = if there.is_empty() { theme::dim() } else { theme::good() };
    let body = Rect::from_center_size(rect.left_center() + vec2(15.0, 0.0), vec2(9.0, 15.0));
    paint.rect_stroke(body, 2.0, Stroke::new(1.4, lit), egui::StrokeKind::Inside);
    paint.hline(body.center().x - 1.5..=body.center().x + 1.5, body.bottom() - 3.2, Stroke::new(1.2, lit));
    paint.galley(egui::pos2(rect.left() + 25.0, rect.center().y - text.size().y / 2.0), text, color);
    r.on_hover_text(if there.is_empty() {
        "No phone is connected".to_owned()
    } else {
        format!("Connected: {}", there.join(", "))
    })
}

/// Two arrows that chase each other in a circle, and do so while it `works`.
fn update_button(ui: &mut Ui, works: bool) -> egui::Response {
    const NAME: &str = "Check for updates";
    let (rect, r) = ui.allocate_exact_size(vec2(TAB.y, TAB.y), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, NAME));
    let style = if r.hovered() { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
    let paint = ui.painter();
    paint.rect(rect, style.corner_radius, style.bg_fill, style.bg_stroke, egui::StrokeKind::Inside);
    let turn = if works { ui.input(|i| i.time * 0.8).fract() as f32 } else { 0.0 };
    if works {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
    let color = if works { theme::accent() } else { ui.visuals().text_color() };
    let at = |r: f32, turn: f32| crate::vector::on_circle(rect.center(), r, turn);
    const R: f32 = 6.5;
    for start in [turn + 0.04, turn + 0.54] {
        let end = start + 0.29;
        let line = (0..=12).map(|i| at(R, start + (end - start) * i as f32 / 12.0)).collect();
        paint.line(line, Stroke::new(1.6, color));
        let head = vec![at(R - 3.4, end), at(R + 3.4, end), at(R + 0.4, end + 0.13)];
        paint.add(egui::Shape::convex_polygon(head, color, Stroke::NONE));
    }
    r.on_hover_text(if works {
        "Looking for a new version, or getting it. The app restarts by itself after it"
    } else {
        "Look for a new version of Claude HUD, and install it if there is one. The app then restarts; Claude goes on meanwhile"
    })
}

fn hand(paint: &egui::Painter, at: Pos2, size: f32, color: egui::Color32) {
    let bar = |from: (f32, f32), to: (f32, f32), wide: f32| {
        let (from, to, wide) = (at + size * vec2(from.0, from.1), at + size * vec2(to.0, to.1), size * wide);
        paint.line_segment([from, to], Stroke::new(wide, color));
        paint.circle_filled(from, wide / 2.0, color);
        paint.circle_filled(to, wide / 2.0, color);
    };
    for (x, top) in [(-2.9, -4.6), (-0.6, -6.2), (1.7, -5.6), (4.0, -3.6)] {
        bar((x, top), (x, 2.0), 1.7);
    }
    // The thumb, and the palm below the fingers.
    bar((-6.0, 0.6), (-2.6, 4.2), 1.9);
    let palm = Rect::from_min_max(at + size * vec2(-3.7, 0.6), at + size * vec2(4.8, 7.0));
    paint.rect_filled(palm, egui::CornerRadius { nw: 0, ne: 0, sw: 3, se: 3 }, color);
}

/// So many questions are kept for later: a hand with the number in its palm.
fn draw_questions(paint: &egui::Painter, at: Pos2, count: usize) {
    const SIZE: f32 = 1.55;
    hand(paint, at, SIZE, theme::warn());
    let text = if count > 9 { "9+".to_owned() } else { count.to_string() };
    let font = egui::FontId::proportional(if count > 9 { 8.5 } else { 11.0 });
    paint.text(at + SIZE * vec2(0.55, 2.9), Align2::CENTER_CENTER, text, font, egui::Color32::BLACK);
}

/// The picture at the left of a tab. Each state has a shape of its own, not only a colour.
pub fn draw_sign(ui: &Ui, at: Pos2, sign: Sign, color: egui::Color32) {
    let (paint, time) = (ui.painter(), ui.input(|i| i.time));
    match sign {
        Sign::Working => {
            // One turn takes 1.2 seconds, and a quarter of the ring is open.
            let start = (time / 1.2).fract() as f32 * std::f32::consts::TAU;
            let point = |n: i32| at + 5.0 * egui::Vec2::angled(start + n as f32 / 18.0 * 0.75 * std::f32::consts::TAU);
            paint.line((0..=18).map(point).collect::<Vec<_>>(), Stroke::new(2.0, color));
            ui.ctx().request_repaint_after(Duration::from_secs_f32(1.0 / RATE));
        }
        // Two arrowheads that press toward a line in the middle.
        Sign::Compacting => {
            let open = 1.0 - (time / 0.8).fract() as f32;
            let stroke = Stroke::new(1.5, color);
            paint.line_segment([at - vec2(5.0, 0.0), at + vec2(5.0, 0.0)], stroke);
            for way in [-1.0, 1.0] {
                let tip = at + vec2(0.0, way * (2.0 + 1.5 * open));
                let back = way * 2.5;
                paint.line(vec![tip + vec2(-3.0, back), tip, tip + vec2(3.0, back)], stroke);
            }
            ui.ctx().request_repaint_after(Duration::from_secs_f32(1.0 / RATE));
        }
        Sign::Asks => hand(paint, at, 1.0, color),
        Sign::Shell => {
            let stroke = Stroke::new(1.7, color);
            paint.line(vec![at + vec2(-5.5, -4.0), at + vec2(-1.5, 0.0), at + vec2(-5.5, 4.0)], stroke);
            if time.fract() < 0.5 {
                paint.line_segment([at + vec2(0.5, 4.5), at + vec2(6.0, 4.5)], stroke);
            }
            ui.ctx().request_repaint_after(Duration::from_secs_f64((0.5 - time % 0.5).max(0.01)));
        }
        Sign::Done => drop(paint.circle_filled(at, 4.0, color)),
        // A small hammer that pounds: up slowly, down fast.
        Sign::Testing => {
            let beat = (time / 0.6).fract() as f32;
            let up = if beat < 0.75 { beat / 0.75 } else { (1.0 - beat) / 0.25 };
            let grip = at + vec2(5.0, 4.5);
            let along = egui::Vec2::angled((200.0 + 60.0 * up).to_radians());
            let head = grip + 8.0 * along;
            paint.line_segment([grip, head], Stroke::new(1.6, color));
            paint.line_segment([head - 3.2 * along.rot90(), head + 3.2 * along.rot90()], Stroke::new(3.6, color));
            ui.ctx().request_repaint_after(Duration::from_secs_f32(1.0 / RATE));
        }
        // A small clock.
        Sign::Queued => {
            let stroke = Stroke::new(1.3, color);
            paint.circle_stroke(at, 5.0, stroke);
            paint.line(vec![at + vec2(0.0, -3.0), at, at + vec2(2.5, 1.0)], stroke);
        }
        Sign::Limit | Sign::Quiet => drop(paint.circle_stroke(at, 3.5, Stroke::new(1.2, color))),
    }
}

/// The picture on a tab, its colour, and what it says in words.
pub fn shown(p: &Project) -> (Sign, egui::Color32, &'static str) {
    words(p, p.app.as_ref().map_or(Sign::Quiet, |a| a.or_testing(a.sign())))
}

fn words(p: &Project, sign: Sign) -> (Sign, egui::Color32, &'static str) {
    let (color, state) = match sign {
        Sign::Asks => (theme::warn(), "Needs you"),
        Sign::Working => (theme::accent(), "Working"),
        Sign::Compacting => (theme::accent(), "Compacting the conversation"),
        // One look, seen or not. That a command still runs must not wait for the owner's click.
        Sign::Done if p.app.as_ref().is_some_and(App::command_runs) => {
            return (Sign::Shell, theme::accent(), "Done, but a command still runs");
        }
        Sign::Shell => (theme::accent(), "Done, but a command still runs"),
        Sign::Queued => (theme::warn(), "Waiting in the queue"),
        Sign::Testing => (theme::warn(), "Testing"),
        Sign::Limit => (theme::warn(), "Goes on once the usage limit has reset"),
        Sign::Done => (theme::good(), "Done"),
        Sign::Quiet if p.blank() => (theme::dim(), "No project yet"),
        Sign::Quiet if p.raise.is_some() => (theme::admin(), "Admin, not open"),
        Sign::Quiet => (theme::dim(), if p.app.is_some() { "Open" } else { "Starts when you open it" }),
    };
    (sign, color, state)
}

/// One tab, of a project or of one of its conversations. Returns also whether its cross was clicked.
fn tab(ui: &mut Ui, p: &Project, chat: Option<&ChatTab>, name: &str, on: bool, width: f32) -> (egui::Response, bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, TAB.y), Sense::hover());
    let id = ui.scope_id().with(("project", p.key, chat.map(|c| c.generation)));
    let r = ui.interact(rect, id, Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    let cross = Rect::from_center_size(rect.right_center() - vec2(14.0, 0.0), vec2(18.0, 18.0));
    let x = ui.interact(cross, id.with("close"), Sense::click());
    x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close {name}")));

    let hovered = r.hovered() || x.hovered();
    let style = if hovered { ui.visuals().widgets.hovered } else { ui.visuals().widgets.inactive };
    let fill = if on || hovered { style.bg_fill } else { theme::card() };
    let paint = ui.painter();
    if theme::terminal() {
        crate::plain::tab(paint, rect, on, hovered);
    } else {
        paint.rect_filled(rect, 3.0, fill);
    }
    if on && !theme::terminal() {
        paint.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, theme::accent()));
    }
    let (sign, color, state) = chat.map_or_else(|| shown(p), |c| words(p, c.sign));
    let dot = rect.left_center() + vec2(13.0, 0.0);
    draw_sign(ui, dot, sign, color);
    let text = RichText::new(name).color(match sign {
        Sign::Asks => theme::warn(),
        _ if p.admin && p.called().is_some() => theme::admin(),
        _ if on => ui.visuals().text_color(),
        _ => theme::dim(),
    });
    let questions = chat.map_or_else(|| p.app.as_ref().map_or(0, App::questions), |c| c.questions);
    let left = if questions > 0 { 46.0 } else { 24.0 };
    if questions > 0 {
        draw_questions(ui.painter(), rect.left_center() + vec2(33.0, -0.5), questions);
    }
    let room = rect.width() - left - 26.0;
    let text = egui::WidgetText::from(text);
    let text = text.into_galley(ui, Some(egui::TextWrapMode::Truncate), room, TextStyle::Button);
    let place = egui::pos2(rect.left() + left, rect.center().y - text.size().y / 2.0);
    ui.painter().galley(place, text, theme::dim());
    if on || hovered {
        let color = if x.hovered() { theme::bad() } else { theme::dim() };
        ui.painter().text(cross.center(), Align2::CENTER_CENTER, "✖", TextStyle::Small.resolve(ui.style()), color);
    }
    let closed = x.on_hover_text("Close (Ctrl+W)").clicked();
    let mode = p.app.as_ref().filter(|_| chat.is_none_or(|c| c.on));
    let auto = mode.map(|a| format!("\n{}", a.auto_state())).unwrap_or_default();
    let admin = if p.admin { "\nHas admin rights" } else { "" };
    let kept = match questions {
        0 => String::new(),
        1 => "\n1 question waits for you".into(),
        n => format!("\n{n} questions wait for you"),
    };
    let title = chat.map(|c| format!("\n{}", c.title)).unwrap_or_default();
    (r.on_hover_text(format!("{}{title}{admin}\n{state}{auto}{kept}", p.cwd.display())), closed)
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

/// What the TODO lists of the projects have cost so far.
fn todo_costs(ui: &mut Ui, store: &settings::Store) {
    let id = egui::Id::unique("todo costs");
    let now = ui.input(|i| i.time);
    let read = ui.data(|d| d.get_temp::<(f64, Arc<Vec<crate::todos::Spent>>)>(id));
    let all = read.filter(|r| now - r.0 < 5.0).map(|r| r.1).unwrap_or_else(|| {
        let all = Arc::new(crate::todos::spent(store));
        ui.data_mut(|d| d.insert_temp(id, (now, all.clone())));
        all
    });
    if all.is_empty() {
        return;
    }
    let small = |text: String| RichText::new(text).small().color(theme::dim());
    ui.label(small("What the lists have cost so far, at API prices:".into()));
    egui::Grid::new("todo costs").num_columns(3).spacing([16.0, 2.0]).show(ui, |ui| {
        for one in all.iter() {
            ui.label(small(one.name.clone()));
            ui.label(small(one.money()));
            ui.label(small(one.told()));
            ui.end_row();
        }
    });
}

/// The same folder, however it is written.
pub fn same(a: &Path, b: &Path) -> bool {
    plain(a) == plain(b)
}
