//! The window: session list on the left, conversation in the middle, input below.

use crate::{
    attach::{self, Pick, Picture},
    changes::{self, Click},
    chat::{Chat, Detail, Item, Shell},
    commands::{self, Action},
    history::{self, Saved},
    intro,
    notify::Notify,
    parked::{self, Parked},
    rewind::{self, Choice, Files, Rewind},
    shell,
    terminal::Terminal,
    theme, view,
};
use claude_link::{Event, Options, Session, State, Updater, dotted, parse_version, request};
use claude_media::Attachment;
use eframe::egui::{self, Align, ComboBox, Key, KeyboardShortcut, Layout, Modifiers, Panel, RichText, ScrollArea, Ui};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// What background threads tell the window. The number says which session it is about; old ones are dropped.
enum Msg {
    Claude(u64, Box<Event>),
    Loaded(u64, String, std::io::Result<Chat>),
    Sessions(PathBuf, Vec<Saved>),
    Projects(Vec<PathBuf>),
    Modes(Vec<String>),
    Folder(PathBuf),
    /// Files of this folder, for `@`.
    Files(PathBuf, Vec<String>),
    /// Files to give to Claude.
    Add(Vec<PathBuf>),
    /// A picture is ready to be sent: its name.
    Picture(String, Result<Attachment, String>),
    /// The chat process has ended: open the session in the terminal, with this command.
    Moved(u64, Option<String>),
    /// The terminal Claude has ended (`false`: it would not): go on with this session here.
    Back(u64, Option<String>, bool),
    /// The old process has ended: go on with this conversation in the new version.
    Switched(u64),
    /// The process has ended for a rewind to before this message, and this is the line to go on from.
    Rewound(u64, usize, Result<Option<String>, String>),
    /// What has changed in this folder.
    Changes(PathBuf, Result<Vec<changes::File>, String>),
    /// A `!command` has ended.
    Shell(u64, shell::Output),
    /// News about Claude's versions.
    Update(State),
}

/// How often the app lets Claude update itself, and looks for a version that another window installed.
const UPDATE: Duration = Duration::from_secs(6 * 3600);
/// The list of files for `@` is read again after this.
const FILES: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_secs(60);
/// After a check that could not decide or an update that failed.
const RETRY: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct Start {
    pub exe: PathBuf,
    pub cwd: PathBuf,
    pub model: Option<String>,
    /// First message, sent at once.
    pub say: Option<String>,
    /// Put in the message field: pictures are attached, others mentioned.
    pub files: Vec<PathBuf>,
    /// Saves a picture of the window here once Claude is done or asks something, then quits. For checking the look.
    pub shot: Option<PathBuf>,
    pub extra_args: Vec<String>,
    /// Our own tools for Claude, as `--mcp-config` takes them.
    pub tools: Option<String>,
    /// Opens the terminal section and runs this in it.
    pub terminal: Option<String>,
    /// Commands that work only in the terminal, from the last run: Claude names them only after the first message.
    pub terminal_commands: Vec<String>,
    /// The command panel is open.
    pub commands: bool,
    /// The animation at the start.
    pub intro: bool,
    pub skip_intro: bool,
    pub notify: Notify,
    pub detail: Detail,
    /// Finds, checks and installs new versions. Without it the app stays on `exe`.
    pub updater: Option<Updater>,
}

/// The same conversation in the real `claude`. A session is never open in both: one process ends before the other starts.
#[derive(Default)]
pub enum Tab {
    #[default]
    Closed,
    Moving,
    Open(Terminal),
}

pub struct App {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub start: Start,
    pub session: Option<Session>,
    /// The conversation on screen, for messages from threads. Each number is used once.
    generation: u64,
    last_generation: u64,
    /// The animation is on screen since then.
    pub intro: Option<Instant>,
    title: String,
    /// Still at work, but not on screen.
    pub parked: Vec<Parked>,
    closing: Vec<JoinHandle<()>>,
    pub chat: Chat,
    /// Claude's answer to `initialize`: commands, models, ...
    info: Value,
    modes: Vec<String>,
    effort: Option<String>,
    context_id: Option<String>,
    context: Option<f64>,
    pub input: String,
    menu_pick: usize,
    /// Escape closed the menu for what is being typed.
    menu_off: bool,
    files: Vec<String>,
    files_read: Option<Instant>,
    /// Files that fit the text behind the `@`.
    found: Option<(String, Vec<String>)>,
    /// They go with the next message.
    pub pictures: Vec<Picture>,
    /// So many are still being made smaller.
    loading: usize,
    /// Send as soon as they are ready.
    send_then: bool,
    /// The message field gets the focus on the next frame.
    want_focus: bool,
    /// The app wrote in the message field: the cursor goes here, in characters.
    cursor_to: Option<usize>,
    command_search: String,
    session_search: String,
    /// The list of keys is on screen.
    keys: bool,
    settings: bool,
    /// Something happened that is worth a sign.
    alert: bool,
    busy_since: Option<Instant>,
    /// How many of our messages back the message field shows.
    recalled: usize,
    /// The next frame shows the end of the conversation.
    to_end: bool,
    draft: view::Draft,
    cache: view::Cache,
    /// Height of each unit at `width`, by its first item, so what is out of sight needs no drawing.
    heights: HashMap<usize, f32>,
    width: f32,
    sessions: Vec<Saved>,
    projects: Vec<PathBuf>,
    frames_until_shot: u32,
    pub terminal: Option<Terminal>,
    /// Hidden, the shell goes on.
    terminal_open: bool,
    pub tab: Tab,
    tab_checked: Option<Instant>,
    pub tab_busy: bool,
    /// Another version than `start.exe`, for the terminal tab only.
    tab_exe: Option<PathBuf>,
    pub versions: State,
    hide_refused: bool,
    /// The owner chose a refused version; it stays until the app closes.
    trying: bool,
    /// The version the open conversation runs in.
    session_exe: PathBuf,
    /// The open conversation still runs in the old version.
    pub outdated: bool,
    /// The old process is ending; messages wait here for the new one.
    switching: Option<Vec<Value>>,
    pub rewind: Option<Rewind>,
    /// The list of changes is in place of the conversation.
    pub changes: Option<changes::View>,
    /// The `!command` that runs now: its number, and how to stop it.
    shell: Option<(u64, Arc<AtomicBool>)>,
    shells: u64,
    /// Claude goes on from this line of the saved file. It counts until something new is said: only that makes the new branch.
    resume_at: Option<String>,
}

impl App {
    pub fn new(ctx: &egui::Context, start: Start) -> App {
        theme::apply(ctx);
        let (tx, rx) = channel();
        let mut app = App {
            ctx: ctx.clone(),
            tx,
            rx,
            session: None,
            generation: 0,
            last_generation: 0,
            intro: (start.intro && !start.skip_intro).then(Instant::now),
            title: String::new(),
            parked: Vec::new(),
            closing: Vec::new(),
            chat: Chat::default(),
            info: Value::Null,
            modes: Vec::new(),
            effort: None,
            context_id: None,
            context: None,
            input: String::new(),
            menu_pick: 0,
            menu_off: false,
            files: Vec::new(),
            files_read: None,
            found: None,
            pictures: Vec::new(),
            loading: 0,
            send_then: false,
            want_focus: true,
            cursor_to: None,
            command_search: String::new(),
            session_search: String::new(),
            keys: false,
            settings: false,
            alert: false,
            busy_since: None,
            recalled: 0,
            to_end: false,
            draft: view::Draft::default(),
            cache: view::Cache::default(),
            heights: HashMap::new(),
            width: 0.0,
            sessions: Vec::new(),
            projects: Vec::new(),
            frames_until_shot: 60,
            terminal: None,
            terminal_open: false,
            tab: Tab::Closed,
            tab_checked: None,
            tab_busy: false,
            tab_exe: None,
            versions: State::default(),
            hide_refused: false,
            trying: false,
            session_exe: PathBuf::new(),
            outdated: false,
            switching: None,
            rewind: None,
            changes: None,
            shell: None,
            shells: 0,
            resume_at: None,
            start,
        };
        if let Some(updater) = app.start.updater.take() {
            app.versions = updater.known();
            app.watch_versions(updater);
        }
        app.read_modes();
        app.background(|| Msg::Projects(history::projects()));
        app.open_folder(app.start.cwd.clone());
        let files = std::mem::take(&mut app.start.files);
        if let Some(text) = app.start.say.take() {
            if files.is_empty() {
                app.say(text);
            } else {
                app.input = text;
                app.send_then = true;
            }
        }
        for file in files {
            app.add(file);
        }
        if let Some(command) = app.start.terminal.take() {
            app.toggle_terminal();
            if let Some(t) = &app.terminal {
                t.send(command + "\r");
            }
        }
        app
    }

    fn background(&self, work: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    fn read_modes(&self) {
        let exe = self.start.exe.clone();
        self.background(move || Msg::Modes(claude_link::permission_modes(&exe)));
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

    /// New sessions use the good version at once, the open one moves over when it is idle.
    pub fn update(&mut self, now: State) {
        if now.refused != self.versions.refused {
            self.hide_refused = false;
        }
        if let Some(good) = &now.good
            && good.exe != self.start.exe
            && !self.trying
        {
            self.use_version(good.exe.clone());
        }
        self.versions = now;
    }

    fn use_version(&mut self, exe: PathBuf) {
        self.start.exe = exe;
        self.outdated = self.session.is_some() || matches!(self.tab, Tab::Moving);
        self.read_modes();
    }

    /// Ends the old version's process once nothing would be lost by it.
    fn move_over(&mut self) {
        if !self.outdated || self.switching.is_some() || !matches!(self.tab, Tab::Closed) || !self.chat.idle() {
            return;
        }
        let Some(old) = self.session.take() else { return };
        self.renumber(); // the old process has nothing more to say
        self.context_id = None;
        self.switching = Some(Vec::new());
        let generation = self.generation;
        self.background(move || {
            old.close(Duration::from_secs(5));
            Msg::Switched(generation)
        });
    }

    fn switched(&mut self) {
        self.launch(self.saved());
        for message in self.switching.take().unwrap_or_default() {
            if let Some(s) = &self.session {
                s.send(message);
            }
        }
    }

    /// Asks how far to go back: to before the message at `index`.
    pub fn ask_rewind(&mut self, index: usize) {
        if self.switching.is_some() {
            return;
        }
        let Some((uuid, text)) = self.chat.way_back(index) else { return };
        let (uuid, text) = (uuid.to_owned(), text.to_owned());
        let request = self.session.as_ref().map(|s| s.rewind_files(&uuid, true));
        let files = match request {
            Some(_) => Files::Asking,
            None => Files::None("Claude has ended here, so files can't be put back.".into()),
        };
        self.rewind = Some(Rewind { index, uuid, text, request, files, then_talk: false });
    }

    /// Claude's answer about the files: first what would change, then that it is done.
    fn files_answer(&mut self, answer: &Result<Value, String>) {
        let Some(r) = &mut self.rewind else { return };
        let files = Files::read(answer);
        if r.files != Files::PuttingBack {
            r.files = files;
            return;
        }
        let talk = r.then_talk;
        let failed = match answer {
            Err(e) => Some(e.as_str()),
            Ok(v) if v["canRewind"] == false => Some(v["error"].as_str().unwrap_or("no reason given")),
            Ok(_) => None,
        };
        if let Some(e) = failed {
            self.chat.note(format!("The files were not put back: {e}"), true);
            self.rewind = None;
        } else if talk {
            self.rewind_talk();
        } else {
            self.chat.note("The files are back to how they were before that message.", false);
            self.rewind = None;
        }
    }

    pub fn choose_rewind(&mut self, choice: Choice) {
        let Some(r) = &mut self.rewind else { return };
        match choice {
            Choice::Cancel => self.rewind = None,
            Choice::Talk => self.rewind_talk(),
            Choice::Both | Choice::Files => {
                r.request = self.session.as_ref().map(|s| s.rewind_files(&r.uuid, false));
                r.files = Files::PuttingBack;
                r.then_talk = choice == Choice::Both;
            }
        }
        self.want_focus = true;
    }

    /// Ends the process; a new one goes on from the line before the message.
    fn rewind_talk(&mut self) {
        let Some(r) = self.rewind.take() else { return };
        let Some(id) = self.chat.session_id.clone() else { return };
        self.renumber(); // the old process has nothing more to say
        self.context_id = None;
        self.switching = Some(Vec::new());
        let (generation, session, cwd) = (self.generation, self.session.take(), self.start.cwd.clone());
        self.background(move || {
            if let Some(s) = session {
                s.close(Duration::from_secs(5));
            }
            let file = history::file_of(&cwd, &id).ok_or_else(|| "the conversation was not saved".to_owned());
            Msg::Rewound(generation, r.index, file.and_then(|f| history::before(&f, &r.uuid)))
        });
    }

    fn rewound(&mut self, index: usize, to: Result<Option<String>, String>) {
        let to = match to {
            Ok(to) => to,
            Err(e) => {
                self.chat.note(format!("Could not go back: {e}"), true);
                return self.switched();
            }
        };
        // What was sent in the meantime stays, behind the point we go back to.
        let waiting = self.switching.as_ref().map_or(0, Vec::len);
        let end = self.chat.items.len().saturating_sub(waiting).max(index);
        let mut gone = self.chat.items.drain(index..end);
        if let Some(Item::User { text, pictures, .. }) = gone.next()
            && self.input.is_empty()
            && self.pictures.is_empty()
        {
            self.pictures = pictures.into_iter().filter_map(|p| Picture::again(&self.ctx, p)).collect();
            self.input = text;
            self.cursor_to = Some(usize::MAX);
        }
        drop(gone);
        self.cache = view::Cache::default();
        // Commands that went with the message are unknown to Claude again.
        for i in self.chat.items[..index].iter_mut().rev() {
            let Item::Shell(s) = i else { break };
            s.sent = false;
        }
        self.heights.clear();
        self.context = None;
        self.chat.ended = false;
        if to.is_none() {
            // Nothing is left of it, so a new conversation starts; the old one stays in the list.
            self.chat.session_id = None;
            self.chat.cost_usd = 0.0;
        }
        self.resume_at = to;
        self.switched();
    }

    /// Id of the open conversation, if it has been saved: only then it can be resumed.
    fn saved(&self) -> Option<String> {
        self.chat.session_id.clone().filter(|id| history::file_of(&self.start.cwd, id).is_some())
    }

    /// A new version failed the check: say so and let the owner choose.
    fn refused(&mut self, ui: &mut Ui) {
        let Some((bad, why)) = self.versions.refused.clone().filter(|_| !self.hide_refused && !self.trying) else {
            return;
        };
        Panel::top("refused").show(ui, |ui| {
            let new = dotted(bad.version);
            ui.label(RichText::new(format!("Claude {new} failed the check: {why}")).color(theme::WARN));
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("The app stays on {}.", self.version())).color(theme::DIM));
                let open =
                    ui.add_enabled(matches!(self.tab, Tab::Closed), egui::Button::new("Open it in the terminal"));
                if open.on_hover_text("This conversation in the new version's own screen").clicked() {
                    self.open_tab(None);
                    if matches!(self.tab, Tab::Moving) {
                        self.tab_exe = Some(bad.exe.clone());
                    }
                }
                let hover = "Uses the new version until you close the app. Something may not work";
                if ui.button("Try anyway").on_hover_text(hover).clicked() {
                    self.trying = true;
                    self.use_version(bad.exe.clone());
                }
                if ui.button("Hide").on_hover_text("Shows again at the next start").clicked() {
                    self.hide_refused = true;
                }
            });
        });
    }

    fn version(&self) -> String {
        let name = self.start.exe.file_name().and_then(|n| n.to_str());
        name.and_then(parse_version).map_or_else(|| "the installed version".into(), dotted)
    }

    /// Shows the terminal section, with a new shell in the open folder if none is running, or hides it.
    fn toggle_terminal(&mut self) {
        self.terminal_open = !self.terminal_open;
        if !self.terminal_open {
            self.want_focus = true;
            return;
        }
        if self.terminal.is_none() {
            match Terminal::shell(&self.ctx, &self.start.cwd) {
                Ok(t) => self.terminal = Some(t),
                Err(e) => {
                    self.terminal_open = false;
                    self.chat.note(format!("The terminal did not start: {e}"), true);
                }
            }
        }
        if let Some(t) = &mut self.terminal {
            t.focus();
            self.want_focus = false;
        }
    }

    fn terminal(&mut self, ui: &mut Ui) {
        if self.terminal.as_ref().is_some_and(Terminal::ended) {
            self.terminal = None;
            self.terminal_open = false;
            self.want_focus = true;
        }
        let Some(t) = self.terminal.as_mut().filter(|_| self.terminal_open) else { return };
        let mut close = false;
        Panel::bottom("terminal").resizable(true).default_size(260.0).size_range(90.0..=900.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("End").on_hover_text("Ends the shell and what runs in it").clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new("TERMINAL").color(theme::ACCENT));
                        let started = RichText::new(t.cwd.to_string_lossy()).color(theme::DIM);
                        ui.add(egui::Label::new(started).truncate()).on_hover_text("Started in this folder");
                    });
                });
            });
            t.show(ui);
        });
        if close {
            self.terminal = None;
            self.terminal_open = false;
            self.want_focus = true;
        }
    }

    fn list_sessions(&self) {
        let cwd = self.start.cwd.clone();
        self.background(move || Msg::Sessions(cwd.clone(), history::sessions(&cwd)));
    }

    fn open_folder(&mut self, cwd: PathBuf) {
        self.enter(cwd);
        self.new_chat();
    }

    #[cfg(test)]
    pub fn enter_for_test(&mut self, cwd: PathBuf) {
        self.open_folder(cwd);
    }

    /// Leaves the conversation on screen and goes to this folder.
    fn enter(&mut self, cwd: PathBuf) {
        self.show(Chat::default());
        self.projects.retain(|p| *p != cwd);
        self.projects.insert(0, cwd.clone());
        self.start.cwd = cwd;
        self.sessions.clear();
        self.files.clear();
        self.files_read = None;
        self.found = None;
        self.changes = None;
    }

    /// Shows or hides the changes in the project.
    pub fn toggle_changes(&mut self) {
        self.want_focus = true;
        self.changes = if self.changes.is_some() { None } else { Some(changes::View::default()) };
        self.read_changes();
    }

    fn read_changes(&self) {
        if self.changes.is_some() {
            let cwd = self.start.cwd.clone();
            self.background(move || Msg::Changes(cwd.clone(), changes::read(&cwd)));
        }
    }

    /// `false`: they are not open.
    fn show_changes(&mut self, ui: &mut Ui) -> bool {
        let Some(view) = &mut self.changes else { return false };
        match view.show(ui) {
            Some(Click::Back) => self.toggle_changes(),
            Some(Click::Refresh) => self.read_changes(),
            Some(Click::Mention(place)) => {
                if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                    self.input.push('\n');
                }
                self.input += &place;
                self.cursor_to = Some(usize::MAX);
            }
            None => {}
        }
        true
    }

    fn new_chat(&mut self) {
        self.show(Chat::default());
        self.launch(None);
        self.list_sessions();
    }

    fn renumber(&mut self) {
        self.last_generation += 1;
        self.generation = self.last_generation;
    }

    /// The conversation on screen goes on in the background if it has something to do.
    fn park(&mut self) {
        if self.chat.idle() || self.chat.ended || !matches!(self.tab, Tab::Closed) {
            return;
        }
        let Some(session) = self.session.take() else { return };
        self.keep_commands();
        self.parked.push(Parked {
            generation: self.generation,
            cwd: self.start.cwd.clone(),
            exe: self.session_exe.clone(),
            model: self.start.model.clone(),
            effort: self.effort.clone(),
            session: Some(session),
            chat: std::mem::take(&mut self.chat),
            context: self.context,
            resume_at: self.resume_at.take(),
            busy_since: self.busy_since.take(),
        });
    }

    /// Brings one back on screen, as it is now.
    pub fn unpark(&mut self, index: usize) {
        let p = self.parked.remove(index);
        if p.cwd != self.start.cwd {
            self.enter(p.cwd);
        } else {
            self.show(Chat::default());
        }
        self.generation = p.generation;
        self.outdated = p.exe != self.start.exe;
        self.session_exe = p.exe;
        self.start.model = p.model;
        self.effort = p.effort;
        self.session = p.session;
        self.chat = p.chat;
        self.context = p.context;
        self.resume_at = p.resume_at;
        self.busy_since = p.busy_since;
        self.to_end = true;
        self.list_sessions();
    }

    fn end(&mut self, session: Option<Session>) {
        if let Some(old) = session {
            self.closing.retain(|t| !t.is_finished());
            self.closing.push(thread::spawn(move || {
                old.close(Duration::from_secs(5));
            }));
        }
    }

    /// Puts another conversation on screen. The process of the last one ends, unless it is at work.
    fn show(&mut self, chat: Chat) {
        self.park();
        self.renumber();
        self.want_focus = true;
        self.tab = Tab::Closed;
        self.switching = None;
        self.rewind = None;
        self.stop_shell();
        self.resume_at = None;
        self.keep_commands();
        self.chat = chat;
        self.heights.clear();
        self.cache = view::Cache::default();
        self.context = None;
        let old = self.session.take();
        self.end(old);
    }

    fn keep_commands(&mut self) {
        if !self.chat.terminal_commands.is_empty() {
            self.start.terminal_commands.clone_from(&self.chat.terminal_commands);
        }
    }

    /// Moves the conversation to the real `claude`, which may run `command` at once.
    pub fn open_tab(&mut self, command: Option<String>) {
        if !matches!(self.tab, Tab::Closed) {
            return;
        }
        if self.switching.is_some() {
            self.chat.note("Claude is starting again. Try again in a moment.", true);
            return;
        }
        if self.chat.busy || !self.chat.asks.is_empty() {
            self.chat.note("Claude is still working. Wait or press Stop, then open the terminal.", true);
            return;
        }
        if self.resume_at.is_some() {
            self.chat.note("You went back in this conversation. Send a message first, then open the terminal.", true);
            return;
        }
        self.rewind = None;
        self.keep_commands();
        self.renumber(); // the old process has nothing more to say
        self.tab = Tab::Moving;
        let (generation, session) = (self.generation, self.session.take());
        self.background(move || {
            if let Some(s) = session {
                s.close(Duration::from_secs(5));
            }
            Msg::Moved(generation, command)
        });
    }

    fn start_tab(&mut self, command: Option<&str>) {
        let saved = self.saved();
        let exe = self.tab_exe.take().unwrap_or_else(|| self.start.exe.clone());
        self.outdated = false;
        let mut args = Vec::new();
        for (flag, value) in [
            // First: it takes every word up to the next option, so also the command at the end.
            ("--mcp-config", &self.start.tools),
            ("--resume", &saved),
            ("--model", &self.start.model),
            ("--effort", &self.effort),
            ("--permission-mode", &self.chat.mode),
        ] {
            if let Some(v) = value {
                args.extend([flag, v]);
            }
        }
        args.extend(self.start.extra_args.iter().map(String::as_str));
        if let Some(c) = command {
            args.extend(["--", c]);
        }
        let env = [("DISABLE_AUTOUPDATER", "1")];
        match Terminal::start(&self.ctx, &exe, &args, &self.start.cwd, &env) {
            Ok(t) => self.tab = Tab::Open(t),
            Err(e) => {
                self.tab = Tab::Closed;
                self.chat.note(format!("Claude did not start in the terminal: {e}"), true);
                self.launch(saved);
            }
        }
    }

    /// Ends the terminal Claude and shows its conversation here.
    pub fn close_tab(&mut self) {
        let Tab::Open(t) = std::mem::replace(&mut self.tab, Tab::Moving) else { return };
        let (pid, id, generation) = (t.pid, self.chat.session_id.clone(), self.generation);
        drop(t);
        self.background(move || {
            let end = Instant::now() + Duration::from_secs(10);
            let runs = || pid.is_some_and(claude_link::is_running);
            while runs() && Instant::now() < end {
                thread::sleep(Duration::from_millis(50));
            }
            Msg::Back(generation, id, !runs())
        });
    }

    fn back(&mut self, id: Option<String>, ended: bool) {
        self.tab = Tab::Closed;
        if !ended {
            self.chat.ended = true;
            self.chat.note("Claude in the terminal did not end, so this session stays closed here.", true);
            return;
        }
        match id.and_then(|id| Some((history::file_of(&self.start.cwd, &id)?, id))) {
            Some((file, id)) => {
                self.resume(id, file);
                self.list_sessions();
            }
            None => self.new_chat(),
        }
    }

    /// The real `claude` in place of the conversation. `false`: it isn't open.
    fn tab(&mut self, ui: &mut Ui) -> bool {
        let t = match &mut self.tab {
            Tab::Closed => return false,
            Tab::Moving => {
                egui::CentralPanel::default().show(ui, |ui| ui.centered_and_justified(|ui| ui.spinner()));
                return true;
            }
            Tab::Open(t) => t,
        };
        // `/clear` or `/resume` in the terminal changes the session, so keep looking which one it is.
        if self.tab_checked.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
            self.tab_checked = Some(Instant::now());
            let now = t.pid.and_then(history::running);
            self.tab_busy = now.as_ref().is_some_and(|n| n.1);
            if let Some((id, _)) = now {
                self.chat.session_id = Some(id);
            }
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        let mut back = t.ended();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("CLAUDE IN THE TERMINAL").color(theme::ACCENT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let r = ui.add_enabled(!self.tab_busy, egui::Button::new("Back to chat"));
                    let r = r.on_hover_text("Goes on with this conversation in the normal view");
                    back |= r.on_disabled_hover_text("Claude is working. Esc stops it").clicked();
                });
            });
            t.show(ui);
        });
        if back {
            self.close_tab();
        }
        true
    }

    pub fn resume(&mut self, id: String, file: PathBuf) {
        if let Some(i) = self.parked.iter().position(|p| p.is(&id)) {
            return self.unpark(i);
        }
        self.show(Chat::default());
        self.chat.note("Loading…", false);
        let generation = self.generation;
        self.background(move || Msg::Loaded(generation, id, history::load(&file)));
    }

    fn launch(&mut self, resume: Option<String>) {
        self.outdated = false;
        self.session_exe.clone_from(&self.start.exe);
        self.chat.tasks.clear();
        let tools = self.start.tools.iter().flat_map(|t| ["--mcp-config".to_owned(), t.clone()]);
        let options = Options {
            exe: self.start.exe.clone(),
            cwd: self.start.cwd.clone(),
            resume_at: self.resume_at.clone().filter(|_| resume.is_some()),
            resume,
            model: self.start.model.clone(),
            permission_mode: self.chat.mode.clone(),
            effort: self.effort.clone(),
            extra_args: tools.chain(self.start.extra_args.iter().cloned()).collect(),
            ..Options::default()
        };
        match Session::start(&options) {
            Ok((session, events)) => {
                self.session = Some(session);
                let (tx, ctx, generation) = (self.tx.clone(), self.ctx.clone(), self.generation);
                thread::spawn(move || {
                    for e in events {
                        let _ = tx.send(Msg::Claude(generation, Box::new(e)));
                        ctx.request_repaint();
                    }
                });
            }
            Err(e) => {
                self.chat.ended = true;
                self.chat.note(format!("Claude did not start: {e}"), true);
            }
        }
    }

    fn receive(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Claude(g, event) if g == self.generation => self.event(*event),
                Msg::Claude(g, event) if self.parked.iter().any(|p| p.generation == g) => {
                    self.alert |= self.start.notify.wants(&event);
                    if matches!(*event, Event::TurnEnd(_)) {
                        self.list_sessions();
                    }
                    self.parked.iter_mut().filter(|p| p.generation == g).for_each(|p| p.apply((*event).clone()));
                }
                Msg::Loaded(g, id, chat) if g == self.generation => {
                    self.heights.clear();
                    match chat {
                        Ok(chat) => {
                            self.chat = Chat { busy: false, session_id: Some(id.clone()), ..chat };
                            self.launch(Some(id));
                        }
                        Err(e) => self.chat.note(format!("Could not read the session: {e}"), true),
                    }
                }
                Msg::Moved(g, command) if g == self.generation => self.start_tab(command.as_deref()),
                Msg::Back(g, id, ended) if g == self.generation => self.back(id, ended),
                Msg::Switched(g) if g == self.generation => self.switched(),
                Msg::Rewound(g, index, to) if g == self.generation => self.rewound(index, to),
                Msg::Claude(..)
                | Msg::Loaded(..)
                | Msg::Moved(..)
                | Msg::Back(..)
                | Msg::Switched(..)
                | Msg::Rewound(..) => {}
                Msg::Changes(cwd, files) => {
                    if let Some(c) = self.changes.as_mut().filter(|_| cwd == self.start.cwd) {
                        c.fill(files);
                    }
                }
                Msg::Shell(id, output) => {
                    self.read_changes();
                    self.shell.take_if(|s| s.0 == id);
                    self.chat.shell_done(id, output);
                }
                Msg::Update(now) => self.update(now),
                Msg::Sessions(cwd, list) if cwd == self.start.cwd => self.sessions = list,
                Msg::Sessions(..) => {}
                Msg::Projects(mut list) => {
                    list.retain(|p| *p != self.start.cwd);
                    list.insert(0, self.start.cwd.clone());
                    self.projects = list;
                }
                Msg::Modes(modes) => self.modes = modes,
                Msg::Folder(cwd) => self.open_folder(cwd),
                Msg::Files(cwd, list) if cwd == self.start.cwd => {
                    self.files = list;
                    self.found = None;
                }
                Msg::Files(..) => {}
                Msg::Add(files) => files.into_iter().for_each(|f| self.add(f)),
                Msg::Picture(name, picture) => {
                    self.loading -= 1;
                    match picture {
                        Ok(a) => self.pictures.push(Picture::new(&self.ctx, name, a)),
                        Err(e) => {
                            self.send_then = false;
                            self.chat.note(format!("Could not add {name}: {e}"), true);
                        }
                    }
                }
            }
        }
    }

    pub fn event(&mut self, event: Event) {
        self.alert |= self.start.notify.wants(&event);
        match &event {
            Event::Reply { request_id, result: Ok(v) } if request_id == "hud-0" => {
                if self.chat.mode.is_none() {
                    self.chat.mode = v["current_permission_mode"].as_str().map(str::to_owned);
                }
                self.info = v.clone();
            }
            Event::Reply { request_id, result: Ok(v) } if self.context_id.as_ref() == Some(request_id) => {
                self.context = v["percentage"].as_f64();
            }
            Event::Reply { request_id, result }
                if self.rewind.as_ref().is_some_and(|r| r.request.as_ref() == Some(request_id)) =>
            {
                self.files_answer(result);
            }
            Event::Reply { request_id, result: Err(e) } if request_id.starts_with("hud-") => {
                self.chat.note(format!("Claude refused: {e}"), true);
            }
            _ => {}
        }
        let turn_end = matches!(event, Event::TurnEnd(_));
        if turn_end || matches!(event, Event::Assistant { .. }) {
            self.resume_at = None;
        }
        if matches!(event, Event::Exited { .. }) {
            self.rewind = None;
        }
        if matches!(&event, Event::Unknown(v) if v["type"] == "conversation_reset") {
            self.cache = view::Cache::default();
            self.heights.clear();
            self.context = None;
        }
        self.chat.apply(event);
        if self.chat.busy {
            self.rewind = None; // Claude began a turn by itself
        }
        if turn_end {
            self.context_id = self.session.as_ref().map(|s| s.control("get_context_usage", json!({})));
            self.list_sessions();
            self.read_changes();
        }
    }

    /// Commands that Claude says work only in the terminal.
    fn terminal_commands(&self) -> &[String] {
        match self.chat.terminal_commands.as_slice() {
            [] => &self.start.terminal_commands,
            now => now,
        }
    }

    fn set_model(&mut self, value: String) {
        self.session.as_ref().map(|s| s.set_model(&value));
        self.start.model = Some(value);
    }

    fn set_effort(&mut self, level: String) {
        let fields = json!({"settings": {"effortLevel": level}});
        self.session.as_ref().map(|s| s.control("apply_flag_settings", fields));
        self.effort = Some(level);
    }

    fn commands(&mut self, ui: &mut Ui) {
        if !self.start.commands || !matches!(self.tab, Tab::Closed) {
            return;
        }
        let terminal = self.terminal_commands().to_vec();
        let action = Panel::right("commands")
            .default_size(290.0)
            .size_range(180.0..=520.0)
            .show(ui, |ui| commands::panel(ui, &self.info, &terminal, &mut self.command_search))
            .inner;
        match action {
            Some(Action::Run(text)) => self.say(text),
            Some(Action::Terminal(text)) if text == "/diff" => self.toggle_changes(),
            Some(Action::Terminal(text)) => self.open_tab(Some(text)),
            Some(Action::Model(value)) => self.set_model(value),
            Some(Action::Effort(level)) => self.set_effort(level),
            Some(Action::Fill(command)) => {
                // What is already written becomes what the command is about.
                let written = if self.input.starts_with('/') { "" } else { self.input.trim() };
                self.input = format!("{command} {written}");
                self.cursor_to = Some(usize::MAX);
            }
            None => {}
        }
    }

    pub fn say(&mut self, text: String) {
        self.tell(text, Vec::new());
    }

    fn tell(&mut self, text: String, pictures: Vec<Picture>) {
        if let Some(command) = text.strip_prefix('!').map(str::trim).filter(|c| !c.is_empty()) {
            self.pictures.extend(pictures);
            return self.run(command.to_owned());
        }
        if text == "/diff" {
            self.pictures.extend(pictures);
            return self.toggle_changes();
        }
        let command = text.strip_prefix('/').and_then(|t| t.split_whitespace().next());
        let reported = |c: &str| self.info["commands"].as_array().is_some_and(|all| all.iter().any(|r| r["name"] == c));
        let in_terminal =
            |c: &str| self.terminal_commands().iter().any(|t| t == c) || commands::is_screen(c) && !reported(c);
        if command.is_some_and(in_terminal) {
            self.pictures = pictures;
            self.open_tab(Some(text));
            return;
        }
        self.rewind = None;
        // A command has to stand alone to be one.
        let shells = if command.is_some() { Vec::new() } else { self.chat.take_shells() };
        let mut message = request::user_content(attach::content(&text, &pictures, &shells));
        // Claude echoes a message with commands in it only if it has an id from us, and a rewind needs one.
        let uuid = (!shells.is_empty()).then(new_uuid);
        if let Some(id) = &uuid {
            message["uuid"] = json!(id);
        }
        let sent = pictures.into_iter().map(|p| p.data).collect();
        if let Some(waiting) = &mut self.switching {
            self.chat.said(&text, sent, uuid);
            waiting.push(message);
            return;
        }
        if self.chat.ended || self.session.is_none() {
            // Claude has ended: go on in a new process.
            self.chat.ended = false;
            self.launch(self.chat.session_id.clone());
        }
        if let Some(s) = &self.session {
            s.send(message);
            self.chat.said(&text, sent, uuid);
        }
    }

    fn run(&mut self, command: String) {
        if self.shell.is_some() {
            self.chat.note("A command is still running. Stop it first, or use the terminal (Ctrl+`).", true);
            self.input = format!("!{command}");
            return;
        }
        self.shells += 1;
        let (id, stop) = (self.shells, Arc::new(AtomicBool::new(false)));
        self.shell = Some((id, stop.clone()));
        self.chat.items.push(Item::Shell(Shell { id, command: command.clone(), output: None, sent: false }));
        let (tx, ctx, cwd) = (self.tx.clone(), self.ctx.clone(), self.start.cwd.clone());
        self.closing.retain(|t| !t.is_finished());
        // The app waits for it at the end, so nothing keeps running.
        self.closing.push(thread::spawn(move || {
            let _ = tx.send(Msg::Shell(id, shell::run(&command, &cwd, &stop)));
            ctx.request_repaint();
        }));
    }

    fn stop_shell(&mut self) {
        if let Some((_, stop)) = &self.shell {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Gives a file to Claude: a picture goes along, any other file is mentioned, and Claude reads it.
    pub fn add(&mut self, file: PathBuf) {
        self.want_focus = true;
        if claude_media::is_picture(&file) && file.is_file() {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.loading += 1;
            self.background(move || Msg::Picture(name, claude_media::attach_file(&file)));
            return;
        }
        let path = file.strip_prefix(&self.start.cwd).unwrap_or(&file).to_string_lossy().replace('\\', "/");
        if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
            self.input.push(' ');
        }
        self.input += &(attach::written(&path) + " ");
        self.cursor_to = Some(usize::MAX);
    }

    #[cfg(test)]
    pub fn found_files(&self) -> &[String] {
        self.found.as_ref().map_or(&[], |f| &f.1)
    }

    /// Pictures from the clipboard and files dropped on the window.
    fn take_given(&mut self, ui: &mut Ui) {
        let terminal = self.terminal_open && self.terminal.as_ref().is_some_and(|t| t.focused);
        let mut pasted = Vec::new();
        if !terminal {
            ui.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::PasteImage(image) => {
                        pasted.push(image.clone());
                        false
                    }
                    _ => true,
                })
            });
        }
        for image in pasted {
            self.want_focus = true;
            self.loading += 1;
            self.background(move || {
                let rgba = image.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
                let made = claude_media::attach_pixels(image.width() as u32, image.height() as u32, rgba);
                Msg::Picture("Pasted picture".into(), made)
            });
        }
        let (dropped, hovers) = ui.input(|i| (i.raw.dropped_files.clone(), !i.raw.hovered_files.is_empty()));
        for path in dropped.into_iter().map(|f| f.path().to_owned()) {
            self.add(path);
        }
        if hovers {
            ui.label(
                RichText::new("Drop it: a picture is sent along, any other file is mentioned").color(theme::ACCENT),
            );
        }
    }

    /// The pictures that go with the next message.
    fn attached(&mut self, ui: &mut Ui) {
        if self.pictures.is_empty() && self.loading == 0 {
            return;
        }
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (i, p) in self.pictures.iter().enumerate() {
                ui.add(egui::Image::new(&p.preview).max_height(44.0)).on_hover_text(&p.about);
                let x = ui.small_button("✖").on_hover_text("Leave this picture out");
                x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {}", p.name)));
                if x.clicked() {
                    remove = Some(i);
                }
            }
            if self.loading > 0 {
                ui.spinner();
            }
        });
        if let Some(i) = remove {
            self.pictures.remove(i);
        }
    }

    fn side(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new("CLAUDE HUD").heading().strong().color(theme::ACCENT));
        let about = match &self.versions {
            State { unclear: Some(why), .. } => format!("A newer version could not be checked yet: {why}"),
            State { good: None, .. } => "Not checked yet".into(),
            _ => "New versions are checked before the app uses them".into(),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Claude {}", self.version())).small().color(theme::DIM))
                .on_hover_text(about);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Keys").on_hover_text("Keyboard shortcuts (Ctrl+/)").clicked() {
                    self.keys = !self.keys;
                }
                if ui.small_button("Settings").on_hover_text("Notifications and more").clicked() {
                    self.settings = !self.settings;
                }
            });
        });
        let mut folder = None;
        let name = |p: &PathBuf| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
        let r = ComboBox::from_id_salt("folder")
            .width(ui.available_width())
            .selected_text(name(&self.start.cwd))
            .show_ui(ui, |ui| {
                for p in &self.projects {
                    let here = *p == self.start.cwd;
                    if ui.selectable_label(here, name(p)).on_hover_text(p.to_string_lossy()).clicked() && !here {
                        folder = Some(p.clone());
                    }
                }
            });
        named(&r.response, "Folder");
        ui.horizontal(|ui| {
            if ui.button("Open folder…").clicked() {
                let (tx, ctx, from) = (self.tx.clone(), self.ctx.clone(), self.start.cwd.clone());
                thread::spawn(move || {
                    if let Some(dir) = rfd::FileDialog::new().set_directory(from).pick_folder() {
                        let _ = tx.send(Msg::Folder(dir));
                        ctx.request_repaint();
                    }
                });
            }
            if ui
                .button(RichText::new("New chat").color(theme::ACCENT))
                .on_hover_text("Ctrl+N. Work that is going on here continues")
                .clicked()
            {
                folder = Some(self.start.cwd.clone());
            }
        });
        let r = ui.add_enabled(matches!(self.tab, Tab::Closed), egui::Button::new("Claude in the terminal"));
        if r.on_hover_text("This conversation in the real claude, with everything it can do").clicked() {
            self.open_tab(None);
        }
        let label = if self.terminal_open { "Hide terminal" } else { "Show terminal" };
        if ui.button(label).on_hover_text("PowerShell in this folder (Ctrl+`)").clicked() {
            self.toggle_terminal();
        }
        let label = if self.changes.is_some() { "Hide changes" } else { "Show changes" };
        let r = ui.add_enabled(matches!(self.tab, Tab::Closed), egui::Button::new(label));
        if r.on_hover_text("All changed files since the last commit (Ctrl+D)").clicked() {
            self.toggle_changes();
        }
        let label = if self.start.commands { "Hide commands" } else { "Show commands" };
        let r = ui.add_enabled(matches!(self.tab, Tab::Closed), egui::Button::new(label));
        if r.on_hover_text("Every command of Claude, by a click (Ctrl+Shift+P)").clicked() {
            self.start.commands = !self.start.commands;
        }
        ui.separator();
        match parked::list(ui, &self.parked) {
            Some(parked::Click::Open(i)) => self.unpark(i),
            Some(parked::Click::End(i)) => {
                let p = self.parked.remove(i);
                self.end(p.session);
            }
            None => {}
        }
        if self.sessions.len() > 8 {
            let field = egui::TextEdit::singleline(&mut self.session_search).hint_text("Search conversations");
            ui.add(field.desired_width(f32::INFINITY));
        } else {
            self.session_search.clear();
        }
        let wanted = self.session_search.trim().to_lowercase();
        let mut open = None;
        let limits = 24.0 * self.chat.limits.len() as f32 + 10.0;
        ScrollArea::vertical().max_height(ui.available_height() - limits).auto_shrink(false).show(ui, |ui| {
            for s in self.sessions.iter().filter(|s| s.title.to_lowercase().contains(&wanted)) {
                let here = self.chat.session_id.as_ref() == Some(&s.id);
                let elsewhere = s.open_elsewhere && !self.is_ours(s);
                // Titles repeat; the age tells them apart.
                let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
                let row = ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(short_ago(s.changed)).small().color(theme::DIM));
                    ui.with_layout(Layout::left_to_right(Align::Center).with_main_justify(true), |ui| {
                        let title = egui::Button::selectable(here, (&s.title, egui::Atom::grow())).truncate();
                        ui.add_enabled(!elsewhere, title)
                    })
                    .inner
                });
                let r = row.inner.on_disabled_hover_text("Open in another window");
                if r.on_hover_text(format!("{}\n{}", s.title, ago(s.changed))).clicked() && !here {
                    open = Some((s.id.clone(), s.file.clone()));
                }
            }
        });
        for (name, used) in &self.chat.limits {
            let color = if *used > 0.9 { theme::BAD } else { theme::ACCENT.gamma_multiply(0.4) };
            let text = format!("{name}: {:.0}%", used * 100.0);
            ui.add(egui::ProgressBar::new(*used as f32).fill(color).text(text).desired_height(16.0));
        }
        if let Some(cwd) = folder {
            self.open_folder(cwd);
        } else if let Some((id, file)) = open {
            self.resume(id, file);
        }
    }

    fn pickers(&mut self, ui: &mut Ui) {
        let models = self.info["models"].as_array().cloned().unwrap_or_default();
        let current = models
            .iter()
            .find(|m| self.start.model.as_deref().is_some_and(|v| m["value"] == v))
            .or_else(|| models.iter().find(|m| self.chat.model.as_deref().is_some_and(|v| m["resolvedModel"] == v)))
            .or(models.first());
        let shown = current.and_then(|m| m["displayName"].as_str()).or(self.chat.model.as_deref()).unwrap_or("Model");
        let r = ComboBox::from_id_salt("model").width(150.0).selected_text(shown).show_ui(ui, |ui| {
            for m in &models {
                let (Some(value), Some(name)) = (m["value"].as_str(), m["displayName"].as_str()) else { continue };
                let on = current == Some(m);
                let r = ui.selectable_label(on, name).on_hover_text(m["description"].as_str().unwrap_or(value));
                if r.clicked() && !on {
                    self.set_model(value.to_owned());
                }
            }
        });
        named(&r.response, "Model");
        let levels = current.and_then(|m| m["supportedEffortLevels"].as_array()).cloned().unwrap_or_default();
        if !levels.is_empty() {
            let shown = self.effort.clone().unwrap_or_else(|| "Effort".into());
            let r = ComboBox::from_id_salt("effort").width(80.0).selected_text(shown).show_ui(ui, |ui| {
                for level in levels.iter().filter_map(Value::as_str) {
                    if ui.selectable_label(self.effort.as_deref() == Some(level), level).clicked() {
                        self.set_effort(level.to_owned());
                    }
                }
            });
            named(&r.response, "Effort");
        }
        let mode = self.chat.mode.clone().unwrap_or_else(|| "Mode".into());
        let r = ComboBox::from_id_salt("mode").width(120.0).selected_text(&mode).show_ui(ui, |ui| {
            for m in &self.modes {
                if ui.selectable_label(*m == mode, m).clicked() {
                    self.session.as_ref().map(|s| s.set_permission_mode(m));
                }
            }
        });
        named(&r.response, "Permission mode");
        let r =
            ComboBox::from_id_salt("detail").width(100.0).selected_text(self.start.detail.name()).show_ui(ui, |ui| {
                for d in Detail::ALL {
                    if ui.selectable_label(d == self.start.detail, d.name()).clicked() {
                        self.show_detail(d);
                    }
                }
            });
        named(&r.response, "Detail");
        r.response.on_hover_text("How much of Claude's work you see (Ctrl+O)");
        if let Some(p) = self.context {
            ui.label(RichText::new(format!("context {p:.0}%")).color(if p > 80.0 { theme::WARN } else { theme::DIM }));
        }
    }

    /// What fits the command or the `@file` being typed.
    fn menu(&mut self, cursor: Option<usize>) -> Vec<Pick> {
        if let Some((range, query)) = attach::mention(&self.input, cursor) {
            if self.files_read.is_none_or(|t| t.elapsed() > FILES) {
                self.files_read = Some(Instant::now());
                let cwd = self.start.cwd.clone();
                self.background(move || Msg::Files(cwd.clone(), attach::files(&cwd)));
            }
            if self.found.as_ref().is_none_or(|f| f.0 != query) {
                let found = attach::matching(&self.files, &query);
                self.found = Some((query, found));
            }
            let (query, found) = self.found.as_ref().map_or(("", &[][..]), |f| (&f.0, &f.1));
            let files = found.iter().map(|f| Pick { line: f.clone(), put: attach::written(f), over: range.clone() });
            let agents = attach::agents(&self.info, query).into_iter();
            let agents = agents.map(|(name, about)| Pick {
                line: format!("{name}   {about}"),
                put: format!("@{name}"),
                over: range.clone(),
            });
            // A file with just that name comes first, else what was typed looks like an agent.
            return if query.to_lowercase().starts_with("agent") {
                agents.chain(files).collect()
            } else {
                files.chain(agents).collect()
            };
        }
        let Some(typed) = self.input.strip_prefix('/').filter(|t| !t.contains(char::is_whitespace)) else {
            return Vec::new();
        };
        let typed = typed.to_lowercase();
        let all = self.info["commands"].as_array().into_iter().flatten();
        let mut found: Vec<_> = all.filter(|c| lower(&c["name"]).contains(&typed)).collect();
        found.sort_by_key(|c| !lower(&c["name"]).starts_with(&typed));
        let pick = |c: &Value| {
            let text = |key: &str| c[key].as_str().unwrap_or_default();
            let about = text("description").lines().next().unwrap_or_default();
            Pick {
                line: format!("/{} {}   {about}", text("name"), text("argumentHint")),
                put: format!("/{}", text("name")),
                over: 0..self.input.len(),
            }
        };
        found.into_iter().map(pick).collect()
    }

    fn bottom(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        if let Some(ask) = self.chat.asks.first() {
            let id = ask.request_id.clone();
            if let Some(reply) = view::ask(ui, &mut self.cache.md, ask, &mut self.draft) {
                if let Some(s) = &self.session {
                    s.send(reply);
                }
                self.chat.answered(&id);
            }
        }
        if let Some(r) = &self.rewind
            && let Some(choice) = rewind::panel(ui, r, self.chat.tasks.len())
        {
            self.choose_rewind(choice);
        }
        if let Some(id) = rewind::tasks(ui, &self.chat.tasks) {
            self.session.as_ref().map(|s| s.stop_task(&id));
            self.chat.tasks.iter_mut().filter(|t| t.id == id).for_each(|t| t.stopping = true);
        }
        self.take_given(ui);
        self.shell_status(ui);
        self.status(ui);
        let field = ui.make_persistent_id("message");
        let focused = ui.memory(|m| m.has_focus(field));
        let cursor = egui::TextEdit::load_state(ui.ctx(), field).and_then(|s| s.cursor.char_range());
        let mut menu = self.menu(cursor.map(|c| c.primary.index.into()));
        self.menu_off &= !menu.is_empty();
        // Escape has already taken the focus from the field.
        if !menu.is_empty() && !self.menu_off && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.menu_off = true;
            self.want_focus = true;
        }
        if self.menu_off {
            menu.clear();
        }
        self.menu_pick = self.menu_pick.min(menu.len().saturating_sub(1));
        let mut pick = None;
        let mut send = false;
        if focused && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
            self.next_mode();
        }
        if focused {
            let key = |k| ui.input_mut(|i| i.modifiers.is_none() && i.consume_key(Modifiers::NONE, k));
            if !menu.is_empty() {
                if key(Key::ArrowDown) {
                    self.menu_pick = (self.menu_pick + 1) % menu.len();
                }
                if key(Key::ArrowUp) {
                    self.menu_pick = (self.menu_pick + menu.len() - 1) % menu.len();
                }
                if key(Key::Tab) {
                    pick = Some(self.menu_pick);
                }
            }
            if menu.is_empty() {
                if key(Key::Tab) {
                    ui.memory_mut(|m| m.move_focus(egui::FocusDirection::Next));
                }
                // Up in an empty field brings back earlier messages, as in the terminal.
                let ours = self.chat.items.iter().rev().filter_map(|i| match i {
                    Item::User { text, .. } if !text.is_empty() => Some(text.clone()),
                    Item::Shell(s) => Some(format!("!{}", s.command)),
                    _ => None,
                });
                let ours: Vec<String> = ours.collect();
                let recalled = self.recalled.checked_sub(1).and_then(|n| ours.get(n));
                if recalled.is_none_or(|t| *t != self.input) {
                    self.recalled = 0;
                }
                if self.input.is_empty() || self.recalled > 0 {
                    let before = self.recalled;
                    if self.recalled < ours.len() && key(Key::ArrowUp) {
                        self.recalled += 1;
                    } else if self.recalled > 0 && key(Key::ArrowDown) {
                        self.recalled -= 1;
                    }
                    if self.recalled != before {
                        let text = self.recalled.checked_sub(1).map(|n| ours[n].clone());
                        self.input = text.unwrap_or_default();
                        self.cursor_to = Some(usize::MAX);
                    }
                }
            }
            if key(Key::Enter) {
                let whole = menu.get(self.menu_pick).is_none_or(|p| self.input[p.over.clone()] == p.put);
                if whole {
                    send = true;
                } else {
                    pick = Some(self.menu_pick);
                }
            }
        }
        if !menu.is_empty() {
            ScrollArea::vertical().id_salt("menu").max_height(200.0).show(ui, |ui| {
                for (i, entry) in menu.iter().enumerate() {
                    let on = i == self.menu_pick;
                    let r = ui.add(egui::Button::selectable(on, &entry.line).truncate());
                    if on && focused {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() {
                        pick = Some(i);
                    }
                }
            });
        }
        if let Some(p) = pick.and_then(|p| menu.get(p)) {
            let rest = &self.input[p.over.end..];
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            let start = format!("{}{} ", &self.input[..p.over.start], p.put);
            self.cursor_to = Some(start.chars().count());
            self.input = start + rest;
            self.menu_pick = 0;
        }
        if let Some(to) = self.cursor_to.take() {
            let mut state = egui::TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
            let end = egui::text::CCursor::new(to.min(self.input.chars().count()));
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), field);
            self.want_focus = true;
        }
        self.attached(ui);
        let rows = self.input.lines().count().clamp(2, 10);
        let edit = egui::TextEdit::multiline(&mut self.input)
            .id(field)
            .hint_text(if self.chat.busy {
                "Add something. Claude reads it after the current step"
            } else {
                "Message Claude. Enter sends, Shift+Enter makes a new line, / shows commands, @ files, ! runs a command"
            })
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
            .lock_focus(true)
            .desired_rows(rows)
            .desired_width(f32::INFINITY);
        ScrollArea::vertical().id_salt("input").max_height(220.0).show(ui, |ui| ui.add(edit));
        // Behind the field: it gives the focus away when the click was on something else, like the menu.
        if std::mem::take(&mut self.want_focus) {
            ui.memory_mut(|m| m.request_focus(field));
        }
        ui.horizontal(|ui| {
            self.pickers(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                send |= ui.button(RichText::new("Send").color(theme::ACCENT)).clicked();
                let about = "Send a picture along or mention a file. You can also drop it here, or paste a picture";
                if ui.button("Add file").on_hover_text(about).clicked() {
                    let (tx, ctx, from) = (self.tx.clone(), self.ctx.clone(), self.start.cwd.clone());
                    thread::spawn(move || {
                        if let Some(files) = rfd::FileDialog::new().set_directory(from).pick_files() {
                            let _ = tx.send(Msg::Add(files));
                            ctx.request_repaint();
                        }
                    });
                }
                if self.chat.busy {
                    let stop = ui.button(RichText::new("Stop").color(theme::BAD)).on_hover_text("Esc").clicked();
                    if stop || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                        self.session.as_ref().map(Session::interrupt);
                        self.want_focus = true;
                    }
                }
            });
        });
        if (send || self.send_then) && self.loading > 0 {
            self.send_then = true;
        } else if send || self.send_then {
            self.send_then = false;
            let text = self.input.trim().to_owned();
            if !text.is_empty() || !self.pictures.is_empty() {
                self.input.clear();
                self.to_end = true;
                let pictures = std::mem::take(&mut self.pictures);
                self.tell(text, pictures);
            }
        }
        ui.add_space(4.0);
    }

    fn conversation(&mut self, ui: &mut Ui) {
        if self.chat.items.is_empty() && !self.chat.busy {
            view::column(ui, |ui| self.welcome(ui));
            return;
        }
        let units = self.chat.units(self.start.detail);
        let area = ScrollArea::vertical().id_salt(self.generation).auto_shrink(false).stick_to_bottom(true);
        let shown = area.show(ui, |ui| {
            view::column(ui, |ui| self.items(ui, &units));
            if std::mem::take(&mut self.to_end) {
                ui.scroll_to_cursor_animation(Some(Align::BOTTOM), egui::style::ScrollAnimation::none());
            }
        });
        let below = shown.content_size.y - shown.state.clamped_offset().y - shown.inner_rect.height();
        if below > 60.0 {
            let place = shown.inner_rect.center_bottom() - egui::vec2(0.0, 22.0);
            let latest = egui::Button::new(RichText::new("Latest").color(theme::ACCENT));
            let rect = egui::Rect::from_center_size(place, egui::vec2(84.0, 28.0));
            if ui.put(rect, latest).on_hover_text("Ctrl+End").clicked() {
                self.to_end = true;
                ui.ctx().request_repaint();
            }
        }
    }

    fn items(&mut self, ui: &mut Ui, units: &[std::ops::Range<usize>]) {
        let width = ui.available_width();
        if width != self.width {
            self.width = width;
            self.heights.clear();
        }
        let mut back = None;
        for unit in units {
            let top = ui.cursor().top();
            if let Some(h) = self.heights.get(&unit.start)
                && !ui.clip_rect().y_range().intersects(egui::Rangef::new(top, top + h))
            {
                ui.allocate_space(egui::vec2(width, *h));
                continue;
            }
            let items = &self.chat.items[unit.clone()];
            let r = ui.push_id(unit.start, |ui| view::unit(ui, &mut self.cache, items, self.start.detail)).response;
            self.heights.insert(unit.start, r.rect.height());
            if ui.rect_contains_pointer(r.rect) && self.switching.is_none() && self.chat.way_back(unit.start).is_some()
            {
                let size = egui::vec2(120.0, 24.0);
                let place = egui::Rect::from_min_size(r.rect.right_top() + egui::vec2(-size.x - 5.0, 5.0), size);
                // On top of the card, so nothing moves when the mouse passes.
                let mut over = ui.new_child(egui::UiBuilder::new().id_salt(("back", unit.start)).max_rect(place));
                let button = egui::Button::new(RichText::new("Go back to here").small().color(theme::ACCENT));
                let about = "Undo what came after: the conversation, the files or both. You choose next";
                if over.put(place, button).on_hover_text(about).clicked() {
                    back = Some(unit.start);
                }
            }
        }
        if let Some(index) = back {
            self.ask_rewind(index);
        }
        if !self.chat.live_thinking.is_empty() && self.start.detail != Detail::Normal {
            let tail: Vec<&str> = self.chat.live_thinking.lines().rev().take(4).collect();
            let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            ui.label(RichText::new(tail).color(theme::DIM));
        }
        if !self.chat.live_text.is_empty() {
            ui.push_id("live", |ui| view::markdown(ui, &mut self.cache.md, &self.chat.live_text));
        }
    }

    /// An empty conversation: where we are, and the ways to go on.
    fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space((ui.available_height() * 0.3).min(220.0));
        let folder = self.start.cwd.file_name().unwrap_or(self.start.cwd.as_os_str()).to_string_lossy();
        ui.label(RichText::new(format!("What should Claude do in {folder}?")).heading());
        ui.label(RichText::new(self.start.cwd.to_string_lossy()).small().color(theme::DIM));
        ui.add_space(8.0);
        let last = self.sessions.iter().find(|s| !s.open_elsewhere);
        let last =
            last.map(|s| (s.id.clone(), s.file.clone(), format!("Go on with: {} ({})", s.title, ago(s.changed))));
        if let Some((id, file, text)) = last
            && ui.add(egui::Button::new(text).truncate()).clicked()
        {
            self.resume(id, file);
        }
        ui.label(RichText::new("/ or Ctrl+Shift+P for commands, Ctrl+/ for all keys").small().color(theme::DIM));
    }

    /// The title tells it in the taskbar, without a sound or taking the focus.
    fn set_title(&mut self, ctx: &egui::Context) {
        let all = || std::iter::once(&self.chat).chain(self.parked.iter().map(|p| &p.chat));
        let title = match () {
            () if all().any(|c| !c.asks.is_empty()) => "Asks you - Claude HUD",
            () if all().any(|c| c.busy) => "Working - Claude HUD",
            () => "Claude HUD",
        };
        if self.title != title {
            self.title = title.into();
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.into()));
        }
    }

    fn shell_status(&mut self, ui: &mut Ui) {
        if self.shell.is_some() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new("Your command is running").color(theme::DIM));
                if ui.button(RichText::new("Stop command").color(theme::BAD)).clicked() {
                    self.stop_shell();
                }
            });
        } else if self.input.starts_with('!') {
            let about = "Runs in PowerShell. Claude gets the result with your next message";
            ui.label(RichText::new(about).small().color(theme::ACCENT));
        }
    }

    /// What Claude is doing and for how long.
    fn status(&mut self, ui: &mut Ui) {
        if !self.chat.busy {
            self.busy_since = None;
            return;
        }
        let s = self.busy_since.get_or_insert_with(Instant::now).elapsed().as_secs();
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(14.0));
            ui.label(RichText::new(format!("{}:{:02}", s / 60, s % 60)).monospace().color(theme::DIM));
            ui.add(egui::Label::new(RichText::new(self.chat.doing()).color(theme::DIM)).truncate());
        });
    }

    fn show_detail(&mut self, detail: Detail) {
        self.start.detail = detail;
        self.heights.clear();
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        // A terminal that has the focus gets every key.
        if !matches!(self.tab, Tab::Closed) || self.terminal_open && self.terminal.as_ref().is_some_and(|t| t.focused) {
            return;
        }
        let ctrl = Modifiers::CTRL;
        let both = ctrl | Modifiers::SHIFT;
        let key = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        if key(both, Key::P) {
            self.start.commands = !self.start.commands;
        }
        if key(ctrl, Key::Slash) || self.keys && key(Modifiers::NONE, Key::Escape) {
            self.keys = !self.keys;
            self.want_focus = true;
        }
        if key(ctrl, Key::O) {
            self.show_detail(self.start.detail.next());
        }
        if key(ctrl, Key::L) {
            self.want_focus = true;
        }
        let changes = key(ctrl, Key::D);
        if key(ctrl, Key::End) {
            self.to_end = true;
        }
        // The longer one first: a pattern without Shift also takes the key with it.
        let step = if key(both, Key::Tab) { -1 } else { key(ctrl, Key::Tab).into() };
        let new = key(ctrl, Key::N);
        if changes {
            self.toggle_changes();
        }
        if new {
            self.new_chat();
        } else if step != 0 {
            let open: Vec<&Saved> = self.sessions.iter().filter(|s| !s.open_elsewhere || self.is_ours(s)).collect();
            let at = open.iter().position(|s| self.is_here(s));
            let to = match at {
                Some(at) => (at as i32 + step).rem_euclid(open.len() as i32) as usize,
                None => 0,
            };
            if let Some(s) = open.get(to).filter(|_| at != Some(to)) {
                let (id, file) = (s.id.clone(), s.file.clone());
                self.resume(id, file);
            }
        }
    }

    /// On screen, or at work in this window.
    fn is_ours(&self, s: &Saved) -> bool {
        self.is_here(s) || self.parked.iter().any(|p| p.is(&s.id))
    }

    fn is_here(&self, s: &Saved) -> bool {
        self.chat.session_id.as_ref() == Some(&s.id)
    }

    /// The next of the everyday permission modes, as Shift+Tab does in the terminal. Never one that asks nothing.
    fn next_mode(&mut self) {
        let same = |a: &str, b: &str| a == b || [a, b].iter().all(|m| ["manual", "default"].contains(m));
        let safe = |m: &&String| ["manual", "default", "acceptEdits", "plan"].contains(&m.as_str());
        let modes: Vec<&String> = self.modes.iter().filter(safe).collect();
        let now = self.chat.mode.as_deref().unwrap_or("default");
        let at = modes.iter().position(|m| same(m, now)).map_or(0, |at| at + 1);
        if let (Some(s), false) = (&self.session, modes.is_empty()) {
            s.set_permission_mode(modes[at % modes.len()]);
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        if self.settings && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.settings = false;
            self.want_focus = true;
        }
        let window = egui::Window::new("Settings of the app").open(&mut self.settings).collapsible(false);
        window.resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            self.start.notify.settings(ui);
            ui.separator();
            ui.checkbox(&mut self.start.intro, "Animation at the start");
        });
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
            ("Ctrl+O", "More or less detail"),
            ("Ctrl+D", "Changes in the project"),
            ("Ctrl+N", "New chat"),
            ("Ctrl+Tab", "Next conversation, with Shift the one before"),
            ("Ctrl+L", "To the message field"),
            ("Ctrl+End", "To the end of the conversation"),
            ("Ctrl+Shift+P", "Commands"),
            ("Ctrl+`", "Terminal"),
            ("Ctrl+Plus / Minus / 0", "Larger, smaller, normal size"),
            ("Ctrl+/", "This list"),
        ];
        let window = egui::Window::new("Keys").open(&mut self.keys).collapsible(false).resizable(false);
        window.anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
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
    fn shoot(&mut self, ui: &Ui) {
        let Some(path) = &self.start.shot else { return };
        ui.ctx().request_repaint_after(Duration::from_millis(30));
        let settled =
            matches!(self.tab, Tab::Open(_)) || !self.info.is_null() && (!self.chat.busy || !self.chat.asks.is_empty());
        if settled && self.frames_until_shot > 0 {
            self.frames_until_shot -= 1;
            if self.frames_until_shot == 0 {
                let (path, ctx) = (path.clone(), ui.ctx().clone());
                ui.ctx().request_screenshot(move |image| {
                    if let Err(e) = save_png(&path, &image) {
                        eprintln!("no picture: {e}");
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
    }
}

impl eframe::App for App {
    /// Runs also while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        self.move_over();
        self.set_title(ctx);
        if std::mem::take(&mut self.alert) {
            self.start.notify.give(ctx);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if let Some(since) = self.intro {
            if intro::show(ui, since) {
                return;
            }
            self.intro = None;
            // What ended it may be the start of a message: the field gets its first letters only now.
            let typed = |e: &egui::Event| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None };
            self.input.extend(ui.input(|i| i.events.iter().filter_map(typed).collect::<Vec<_>>()));
            self.cursor_to = Some(usize::MAX);
        }
        Panel::left("side").default_size(230.0).size_range(160.0..=420.0).show(ui, |ui| self.side(ui));
        if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Backtick)) {
            self.toggle_terminal();
        }
        self.shortcuts(ui);
        self.key_list(ui);
        self.settings(ui);
        self.refused(ui);
        self.commands(ui);
        // Before the message field, which would take Escape to stop Claude.
        self.terminal(ui);
        if !self.tab(ui) {
            Panel::bottom("bottom").show(ui, |ui| view::column(ui, |ui| self.bottom(ui)));
            egui::CentralPanel::default().show(ui, |ui| {
                if !self.show_changes(ui) {
                    self.conversation(ui);
                }
            });
        }
        self.shoot(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.keep_commands();
        storage.set_string("folder", self.start.cwd.to_string_lossy().into_owned());
        storage.set_string("detail", self.start.detail.name().into());
        storage.set_string("notify", self.start.notify.written());
        storage.set_string("intro", self.start.intro.to_string());
        storage.set_string("commands", self.start.commands.to_string());
        storage.set_string("terminal_commands", self.start.terminal_commands.join(" "));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop_shell();
        for p in std::mem::take(&mut self.parked) {
            self.end(p.session);
        }
        if let Some(s) = self.session.take() {
            s.close(Duration::from_secs(5));
        }
        for t in self.closing.drain(..) {
            let _ = t.join();
        }
    }
}

/// A random UUID (version 4).
fn new_uuid() -> String {
    use std::hash::{BuildHasher, RandomState};
    // Each `RandomState` has its own random keys.
    let random = || RandomState::new().hash_one(Instant::now());
    let (a, b) = (random(), random());
    let (c, d) = (a & 0xfff, b >> 48 & 0x3fff | 0x8000);
    format!("{:08x}-{:04x}-4{c:03x}-{d:04x}-{:012x}", a >> 32, a >> 16 & 0xffff, b & 0xffff_ffff_ffff)
}

fn lower(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_lowercase()
}

/// Dropdowns have no label on screen; screen readers and tests need one.
fn named(r: &egui::Response, name: &str) {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
}

/// The same for a narrow list.
fn short_ago(t: std::time::SystemTime) -> String {
    ago(t).replace("just now", "now").replace(" days ago", "d").replace(" min ago", "m").replace(" h ago", "h")
}

fn ago(t: std::time::SystemTime) -> String {
    let s = t.elapsed().unwrap_or_default().as_secs();
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

fn save_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut png = png::Encoder::new(file, image.width() as u32, image.height() as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
    png.write_header()?.write_image_data(&bytes)?;
    Ok(())
}
