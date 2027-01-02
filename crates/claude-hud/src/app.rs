//! One open project: session list on the left, conversation in the middle, input below. `window.rs` holds the open ones.

mod phone;
mod tabs;
pub use tabs::ChatTab;

use crate::{
    attach::{self, Pick, Picture},
    autorun::{self, Auto, Moment},
    away::{self, Seen},
    changes::{self, Click},
    chat::{self, Chat, Detail, Do, Item, Shell, Waiting},
    checks, clawd, cleanup,
    commands::{self, Action},
    find::{self, Find, Scope},
    gauges,
    history::{self, Hit, Saved},
    jarvis::{self, Mood},
    marks,
    notify::Notify,
    options,
    parked::{self, Base, Parked},
    plain, queue,
    rewind::{self, Choice, Files, Rewind},
    rules::{Kind, Rules},
    select,
    servers::{self, Ask, Server},
    settings::{self, Advice, Choices, Known, MODE, Page, Skill, Store},
    shell,
    terminal::Terminal,
    theme,
    timed::{self, Choosing, Timed},
    todos, turns, view,
    watch::{self, Watch},
    whatsnew,
};
use claude_link::{
    Event, Host, Kept, KeptConsole, Options, Session, State, Updater, dotted, is_remote, keep::Keep, parse_version,
    request,
};
use claude_media::{Attachment, Heard, Problem, Take, Voice, Whisper};
use eframe::egui::{self, Align, Key, KeyboardShortcut, Layout, Modifiers, Panel, RichText, ScrollArea, Ui};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// A window lower than this shows the options only if they fit beside the buttons.
const LOW: f32 = 420.0;
const HELPERS: &str = "Get it done!";
/// The room above a line of buttons for what warns about one of them.
const WARNING: f32 = 13.0;
/// The buttons with a warning above them, of how long Claude goes on or what it costs.
const WARNS: [(usize, &str); 4] = [
    (MODES, "Stops After Task!"),
    (MODES + 1, "Stops On Error!"),
    (MODES + 2, "Never Stops!"),
    (STOP - 1, "Burns Tokens!"),
];
/// The warnings are this much smaller than the buttons.
const SMALLER: f32 = 0.85;
/// Between the bars and the message field beside them.
const GAP: f32 = 16.0;
/// The least width of the field beside them.
const FIELD: f32 = 290.0;

/// Space held this long is to talk; shorter, it types a space.
const HOLD: Duration = Duration::from_millis(300);

/// Space is down, with hold-to-talk on.
struct Space {
    since: Instant,
    /// The message field from before the key typed into it.
    input: String,
    cursor: Option<usize>,
    /// The recording, once it was held long enough.
    take: Option<Take>,
}

/// How wide the card with the bars is beside the message field, in this width. It gets wider only when the field has enough.
fn card(all: f32) -> f32 {
    (all - GAP - view::COLUMN).clamp(gauges::WIDTH, gauges::WIDE)
}

/// Height of all buttons under the message field.
const TALL: f32 = 24.0;
/// Between two of them, and to the line between two groups, in both looks.
const SPACE: f32 = 6.0;
/// What that line takes itself.
const APART: f32 = 2.0;
/// The place of "Stop" among the buttons, and of "Continue".
const STOP: usize = MODES + autorun::Mode::CHOICES.len() + 1;
/// The place of the first mode: left of them are "Compact" and "Cleanup".
const MODES: usize = 2;
/// The place of "Cleanup". "Compact" is the first.
const CLEANUP: usize = 1;
const COMPACT: &str = "Compact";
const COMPACT_COMMAND: &str = "/compact";

/// From the line above the message field down to the buttons: the same in both looks, so that all beside it is too.
fn above_buttons(rows: &[gauges::Row], short: bool) -> f32 {
    WARNING + if short { 86.0 } else { gauges::height(rows) + 2.0 * SPACE }
}

/// The buttons under the message field: of one height, and with the same room around each text and between them.
struct Buttons {
    font: egui::FontId,
    /// "Compact", "Cleanup", the modes, "Get it done", "Stop", the timer, the microphone, "Add file", "Send".
    places: Vec<egui::Rect>,
    /// Where a line is between two groups: "Compact" and "Cleanup", the modes, "Get it done", and what belongs to the message.
    apart: Vec<egui::Pos2>,
}

impl Buttons {
    /// From `at` over the whole width of `room`, in one line if there is any way. `many`: in more if not. `stop`: what
    /// is in the place of "Stop".
    fn new(ui: &Ui, at: egui::Pos2, room: f32, many: bool, stop: &str) -> Buttons {
        let modes = autorun::Mode::CHOICES.iter().map(|m| m.name());
        let names: Vec<&str> = [COMPACT, cleanup::NAME]
            .into_iter()
            .chain(modes)
            .chain([HELPERS, stop, "⏰", "🎤", "Add file", "Send"])
            .collect();
        let small = egui::TextStyle::Small.resolve(ui.style());
        let sized = |scale: f32| {
            let font = egui::FontId::new(small.size * scale, small.family.clone());
            let wide = |t: &str| ui.painter().layout_no_wrap(t.into(), font.clone(), theme::text()).size().x;
            let mut all: Vec<f32> = names.iter().map(|t| wide(t)).collect();
            // A button is nearly as wide as what stands above it, so that two warnings never run into each other: what
            // stands out is at most the least room inside the button, and the room between two buttons stays between them.
            for (n, warning) in WARNS {
                all[n] = all[n].max(wide(warning) * SMALLER - 2.0 * LEAST);
            }
            (all, font.clone())
        };
        // Left of it is a line.
        let first = |n: usize| [MODES, STOP - 1, STOP].contains(&n);
        // The room left and right of each text, if these stand in one line.
        let pad = |wide: &[f32], some: &std::ops::Range<usize>| {
            let lines = some.clone().skip(1).filter(|n| first(*n)).count() as f32;
            let gaps = (some.len() - 1) as f32 * SPACE + lines * (APART + SPACE);
            (room - gaps - wide[some.clone()].iter().sum::<f32>()) / (2 * some.len()) as f32
        };
        let all = 0..names.len();
        let one = [1.0, 0.95, 0.9].map(sized).into_iter().find(|(wide, _)| pad(wide, &all) >= LEAST);
        let (wide, font, rows) = match one {
            Some((wide, font)) => (wide, font, vec![all]),
            None => {
                let (wide, font) = sized(1.0);
                let mut rows: Vec<_> = std::iter::once(STOP..names.len()).collect();
                let mut from = 0;
                for n in 1..=if many { STOP } else { 0 } {
                    if n == STOP || pad(&wide, &(from..n + 1)) < LEAST {
                        rows.push(from..n);
                        from = n;
                    }
                }
                (wide, font, rows)
            }
        };
        let mut new = Buttons { font, places: vec![egui::Rect::NOTHING; names.len()], apart: Vec::new() };
        let mut down = at.y;
        for some in rows {
            let pad = pad(&wide, &some);
            if WARNS.iter().any(|(n, _)| some.contains(n)) {
                down += WARNING;
            }
            let (mut x, y) = (at.x, down);
            down += TALL + SPACE;
            for n in some.clone() {
                if n > some.start && first(n) {
                    new.apart.push(egui::pos2(x + APART / 2.0, y + TALL / 2.0));
                    x += APART + SPACE;
                }
                new.places[n] = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(wide[n] + 2.0 * pad, TALL));
                x += wide[n] + 2.0 * pad + SPACE;
            }
        }
        new
    }

    /// How wide they are in one line with ample room, if that much is there.
    fn fit(ui: &Ui, room: f32) -> Option<f32> {
        let new = Buttons::new(ui, egui::Pos2::ZERO, room, true, "Continue");
        let small = egui::TextStyle::Small.resolve(ui.style());
        let text = ui.painter().layout_no_wrap(COMPACT.into(), small.clone(), theme::text()).size().x;
        let spare = new.places[0].width() - text - 18.0;
        // Rather a text a little smaller than buttons that spread over the whole window.
        let fits = new.font.size >= small.size * 0.95 && new.places[STOP].top() == new.places[0].top();
        // Each of them has as much to spare. With less than ample room they take all of it, and stay beside the bars.
        fits.then(|| (room - spare.max(0.0) * new.places.len() as f32).ceil())
    }

    fn lines(&self, ui: &mut Ui) {
        for at in &self.apart {
            let place = egui::Rect::from_center_size(*at, egui::vec2(APART + SPACE, TALL));
            let mut own = ui.new_child(egui::UiBuilder::new().id_salt(("apart", at.x as i32)).max_rect(place));
            let line = own.allocate_rect(place, egui::Sense::hover());
            line.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, "|"));
            let line = egui::Stroke::new(1.0, theme::dim());
            own.painter().vline(at.x, place.y_range().shrink(4.0), line);
        }
    }

    fn show(&self, ui: &mut Ui, n: usize, text: &str, color: Option<egui::Color32>, on: bool) -> egui::Response {
        // By name, and without taking space of its own.
        let place = self.places[n];
        let mut own = ui.new_child(egui::UiBuilder::new().id_salt(("button", text)).max_rect(place));
        own.spacing_mut().button_padding = egui::Vec2::ZERO;
        own.spacing_mut().interact_size.y = TALL;
        let mut text = RichText::new(text).font(self.font.clone());
        if let Some(color) = color {
            text = text.color(color);
        }
        own.put(place, egui::Button::new(text).selected(on).wrap_mode(egui::TextWrapMode::Extend))
    }
}

/// The least room left and right of the text of a button.
const LEAST: f32 = 4.0;

const MODE_AND_MODEL: &str =
    "The model, and what Claude may do without asking. Shift+Tab in the message field changes it here";

/// What background threads tell the window. The number says which session it is about; old ones are dropped.
enum Msg {
    /// One more for `--add-dir`.
    MoreRoom(PathBuf),
    Worktree(Result<PathBuf, String>),
    Claude(u64, Box<Event>),
    Loaded(u64, String, std::io::Result<Box<Chat>>),
    /// The same for one that only waits in the list.
    Waits(u64, String, std::io::Result<Box<Chat>>),
    Sessions(PathBuf, Vec<Saved>),
    /// The same of all projects.
    Everywhere(Vec<(PathBuf, Saved)>),
    /// A saved conversation with what was searched for; `None`: all were looked through.
    Found(u64, Option<Hit>),
    Modes(Vec<String>),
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
    /// What can be chosen in this project, and which skills a small Claude would keep.
    Known(Result<Known, String>),
    Advice(Result<BTreeMap<String, Advice>, String>),
    /// The MCP servers in this folder, from a look of its own.
    Servers(PathBuf, Result<Vec<Server>, String>),
    /// A conversation the keeper held is ours again; what was said in it follows. Or why not.
    Attached(u64, Box<Result<Attached, String>>),
    /// The microphone that was opened as this one.
    Heard(u64, Heard),
    /// A `!command` has ended.
    Shell(u64, shell::Output),
    /// Who tests or builds, and who waits for it.
    Queue(turns::Queue),
    /// Something of this conversation that was not in memory.
    Older(u64, std::io::Result<Older>),
    /// The project's TODO list as it is kept, the open projects then, and how many lists had been written.
    Todos(Vec<PathBuf>, u64, todos::Shown),
    /// A Claude for it has ended. `false`: there was nothing to do for it.
    Listed(todos::Why, Result<bool, String>),
}

enum Older {
    /// What came before the part with so many compactions, and whether there is more before that.
    Items(Vec<Item>, bool, usize),
    Pictures(HashMap<String, Vec<String>>),
}

/// The list of files for `@` is read again after this.
const FILES: Duration = Duration::from_secs(10);
/// So long a copied reply says so.
const COPIED: Duration = Duration::from_millis(1500);
/// So long it says how much of the conversation was copied.
const COPIED_TEXT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Start {
    pub exe: PathBuf,
    pub cwd: PathBuf,
    /// This conversation instead of a new one.
    pub resume: Option<String>,
    /// The app went over into a new version, and the keeper did not hold this conversation: Auto-Run goes on in it by itself.
    pub went_over: bool,
    /// From the command line. It counts until a model is chosen in the app.
    pub model: Option<String>,
    /// First message, sent at once.
    pub say: Option<String>,
    /// Put in the message field: pictures are attached, others mentioned.
    pub files: Vec<PathBuf>,
    /// Saves a picture of the window here once Claude is done or asks something, then quits. For checking the look.
    pub shot: Option<PathBuf>,
    pub extra_args: Vec<String>,
    /// Remote Control, where nothing was chosen.
    pub remote: bool,
    /// Our own tools for Claude, as `--mcp-config` takes them.
    pub tools: Option<String>,
    /// Opens the terminal section and runs this in it.
    pub terminal: Option<String>,
    /// Commands that work only in the terminal, from the last run: Claude names them only after the first message.
    pub terminal_commands: Vec<String>,
    /// The settings of the project are open.
    pub page: bool,
    /// Shows the settings of the app at once.
    pub settings: bool,
    /// Look whether Claude is there and somebody signed in (`setup.rs`). `Some(true)`: show the page anyway.
    pub setup: Option<bool>,
    /// The command panel is open.
    pub commands: bool,
    /// The conversations of the project are listed in the side panel.
    pub chat_list: bool,
    /// Jarvis shows all he can.
    pub demo: bool,
    /// Jarvis is in the side panel.
    pub jarvis: bool,
    /// The side panel is collapsed.
    pub narrow: bool,
    /// The panel with the pictures is open.
    pub assets: bool,
    /// Context, limits and pace are one line.
    /// The list "Working on" above the conversation. Off in tests that look for a message by its words.
    pub work_list: bool,
    pub short: bool,
    /// "Secure Chat" is at the top, and whether it is open. `None`: it is not there.
    pub secure: Option<bool>,
    /// "Global Chat": `Some(false)` its button is switched off, `Some(true)` it was on screen.
    pub global: Option<bool>,
    /// The relay of "Global Chat", as it stands in Settings. Empty: the one of the app.
    pub global_relay: String,
    /// What the owner never sends there.
    pub never_send: String,
    /// Which chat of Secure Chat was on screen.
    pub secure_at: usize,
    pub look: crate::theme::Look,
    /// Jarvis as flat shapes instead of in 3D.
    pub flat_jarvis: bool,
    /// Clawd flat, as in the terminal, instead of in 3D.
    pub flat_clawd: bool,
    /// The woman of "Night City" flat instead of in 3D.
    pub flat_cyber: bool,
    /// The animation at the start.
    pub intro: bool,
    pub skip_intro: bool,
    /// For pictures: the ring of the start stands still on its way into the place of Jarvis, 0 to 1.
    pub landing: Option<f32>,
    pub notify: Notify,
    /// What counts now, from the project's settings.
    pub detail: Detail,
    /// For what a project does not choose itself.
    pub defaults: Choices,
    pub store: Store,
    /// Chosen for the next start: `Store::direct3d`.
    pub direct3d: bool,
    /// Where the last new project was made.
    pub place: Option<PathBuf>,
    /// Claude ends with the window that has it, instead of going on in the keeper.
    pub stop_on_close: bool,
    /// Claude does not guess the next message.
    pub no_suggestions: bool,
    /// Who comes back is not told what happened.
    pub no_away: bool,
    /// What is sent while Claude works goes to it at once, not once it is idle.
    pub no_idle_send: bool,
    /// The conversation goes on to its end also while text in it is being selected.
    pub no_hold: bool,
    /// What is selected in the conversation is only copied with Ctrl+C.
    pub no_copy: bool,
    /// No strip with the messages of the owner beside the conversation.
    pub no_marks: bool,
    /// No TODO list under the name of the project.
    pub no_todos: bool,
    /// No "What's new" in the side panel.
    pub no_news: bool,
    /// The list "Working on" is hidden.
    pub no_list: bool,
    /// whisper.cpp on this PC. With it the microphone is a switch, and Space is held to talk.
    pub whisper: Option<Whisper>,
    /// That switch is on.
    pub talk: bool,
    /// The message field marks misspelled words. Off until switched on.
    pub spelling: bool,
    /// A message with misspelled words goes at once.
    pub no_spell_hold: bool,
    /// A small Claude may be started for that list. Only the app itself says so: no test spends tokens.
    pub makes_todos: bool,
    /// How much of a conversation stays in memory.
    pub keep: Keep,
    /// Holds the conversations, so that they outlive the window. Without it they end with it.
    pub host: Option<Host>,
    /// The one with admin rights, for projects the owner opens that way. `None`: there is nothing to switch.
    pub admin: Option<Host>,
    /// What it holds of this project from before.
    pub kept: Vec<Kept>,
    /// The programs in terminals it holds of this project.
    pub consoles: Vec<KeptConsole>,
    /// Were at work behind the one on screen when nothing could go on, as after a restart of the computer.
    pub waiting: Vec<String>,
    /// Finds, checks and installs new versions. Without it the app stays on `exe`.
    pub updater: Option<Updater>,
    /// Our exe where it was started from: another one there is a new version of the app. `None`: nobody looks.
    pub own: Option<PathBuf>,
    /// Ask GitHub for new releases.
    pub news: bool,
    /// Get a new release without a click.
    pub self_update: bool,
    /// Making pictures, videos, 3D models and sounds on this PC. Off until the owner switches it on.
    pub make_assets: bool,
    /// All that is needed for it, once it is switched on and set up. The projects get it from the window.
    pub studio: Option<PathBuf>,
    /// Where its setup put ComfyUI and the models.
    pub assets_folder: Option<PathBuf>,
    /// How often it is asked whether there is one, in minutes: `release::EVERY`.
    pub news_every: u64,
    /// The app goes over into a new version by itself.
    pub renew: bool,
    /// Where the source is that our exe was built from; there `release.rs` asks for newer versions.
    pub source: Option<PathBuf>,
    /// The owner does not want to hear of this version of the app any more.
    pub hidden_release: String,
    /// It has just done so: all is as it was before.
    pub again: Option<Again>,
    /// Where the window says at its end that a new one follows, and with what.
    pub next: Arc<Mutex<Option<Again>>>,
}

/// How the app was when it went over into a new version.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Again {
    /// Its window had the focus. Only then the new one may take it.
    pub front: bool,
    pub minimized: bool,
    /// What was written and not sent, by folder.
    pub drafts: Vec<(PathBuf, String)>,
}

impl Start {
    /// The start of one project. What was given for the first one is used up.
    pub fn project(&mut self, cwd: PathBuf, resume: Option<String>) -> Start {
        Start {
            exe: self.exe.clone(),
            cwd,
            resume,
            model: self.model.clone(),
            say: self.say.take(),
            files: std::mem::take(&mut self.files),
            extra_args: self.extra_args.clone(),
            remote: self.remote,
            tools: self.tools.clone(),
            studio: self.studio.clone(),
            terminal: self.terminal.take(),
            demo: std::mem::take(&mut self.demo),
            terminal_commands: self.terminal_commands.clone(),
            commands: self.commands,
            chat_list: self.chat_list,
            notify: self.notify,
            stop_on_close: self.stop_on_close,
            no_suggestions: self.no_suggestions,
            no_away: self.no_away,
            no_hold: self.no_hold,
            no_copy: self.no_copy,
            no_marks: self.no_marks,
            no_todos: self.no_todos,
            no_news: self.no_news,
            no_list: self.no_list,
            whisper: self.whisper.clone(),
            talk: self.talk,
            spelling: self.spelling,
            no_spell_hold: self.no_spell_hold,
            makes_todos: self.makes_todos,
            work_list: self.work_list,
            keep: self.keep,
            defaults: self.defaults.clone(),
            store: self.store.clone(),
            host: self.host.clone(),
            ..Start::default()
        }
    }
}

struct Attached {
    session: Session,
    chat: Chat,
    kept: Kept,
}

/// Before the folder with ComfyUI and the models: see `--look-server` in `main.rs`.
const ASSETS: &str = "--assets";

/// What counts in all projects.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shared {
    pub notify: Notify,
    pub defaults: Choices,
    pub commands: bool,
    pub chat_list: bool,
    pub stop_on_close: bool,
    pub no_suggestions: bool,
    pub no_away: bool,
    /// What is sent while Claude works goes to it at once, not once it is idle.
    pub no_idle_send: bool,
    pub no_hold: bool,
    pub no_copy: bool,
    /// No strip with the messages of the owner beside the conversation.
    pub no_marks: bool,
    /// No TODO list under the name of the project.
    pub no_todos: bool,
    pub no_news: bool,
    /// The list "Working on" is hidden.
    pub no_list: bool,
    /// The message field marks misspelled words.
    pub spelling: bool,
    /// A message with misspelled words goes at once.
    pub no_spell_hold: bool,
    pub keep: Keep,
    pub hide_refused: bool,
    /// The folder of the asset generation, if it can be used.
    pub studio: Option<PathBuf>,
    /// The refused version the owner chose anyway; it stays until the app closes.
    pub trying: Option<PathBuf>,
}

/// What a project shows on its tab, the most urgent last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sign {
    Quiet,
    /// Claude is done, but a command still runs.
    Shell,
    /// Only waits for its turn to test or build: goes on by itself.
    Queued,
    /// A test of the project is at work now, as the live queue tells it.
    Testing,
    /// Something ended since the project was last on screen.
    Done,
    /// Goes on by itself once the usage limit has reset.
    Limit,
    Working,
    /// Claude is compacting a conversation.
    Compacting,
    /// Nothing goes on without the owner: a question is open, or Claude said that it waits for them.
    Asks,
}

/// The same conversation in the real `claude`. A session is never open in both: one process ends before the other starts.
#[derive(Default)]
pub enum Tab {
    #[default]
    Closed,
    Moving,
    Open(Box<Terminal>),
}

pub struct App {
    ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub start: Start,
    pub session: Option<Session>,
    /// The keeper is still telling what was said in it before.
    coming_back: bool,
    /// Written on a new tab: starts a conversation as soon as nothing is on its way back.
    first: Option<String>,
    base: Base,
    /// Bring conversations back from the keeper.
    fetching: Vec<JoinHandle<()>>,
    /// The project is closed: what these still bring has to end.
    over: Arc<AtomicBool>,
    /// The conversation on screen, for messages from threads. Each number is used once.
    generation: u64,
    last_generation: u64,
    /// Apart from all other open projects, for what egui remembers about our widgets.
    key: u64,
    /// Something ended; the window takes it back while the project is on screen.
    pub news: bool,
    /// Not on screen: at work, or with a tab of its own.
    pub parked: Vec<Parked>,
    /// Where the tab of the conversation on screen stands, and the last place given.
    place: u64,
    places: u64,
    /// The conversation on screen came with a tab of its own, which stays also while nothing is said in it.
    opened: bool,
    /// Its turn ended, not only one behind it.
    news_here: bool,
    closing: Vec<JoinHandle<()>>,
    pub chat: Chat,
    foot: Foot,
    /// Where the line above the message field is, in the look of the terminal.
    rule_at: Option<f32>,
    /// The line above the lower part of the side panel, and the one beside it above the message field.
    pub lines: (f32, f32),
    /// In the other look: how much room what waits and the pictures take above that line.
    raised: f32,
    /// Claude's answer to `initialize`: commands, models, ...
    info: Value,
    pub modes: Vec<String>,
    /// The settings of this project.
    pub mine: Choices,
    /// They are on screen, in the settings of the window.
    pub page: Option<Page>,
    /// The skills there are, once the settings were on screen.
    pub skills: Vec<Skill>,
    context_id: Option<String>,
    /// The question which rules Claude took, and the conversation it was asked in.
    pub rules_id: Option<(u64, String)>,
    pub refused_rules: Vec<String>,
    /// The last question how the MCP servers are doing: the conversation, the request and when.
    servers_id: Option<(u64, String, Instant)>,
    /// Servers that are being connected again.
    reconnects: Vec<(u64, String)>,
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
    /// When the last message was queued: the Enter that did it must not send it at once too.
    queued: Option<Instant>,
    /// The message field gets the focus on the next frame.
    want_focus: bool,
    /// The app wrote in the message field: the cursor goes here, in characters.
    cursor_to: Option<usize>,
    spell: crate::spell::Spelling,
    /// Somebody is speaking a message, and what Windows makes of the last words so far.
    voice: Option<Voice>,
    pub voice_id: u64,
    /// Messages that are sent at a set time, the next one first.
    pub timed: Vec<Timed>,
    timed_id: u64,
    /// The time for the one in the message field is being chosen.
    pub timing: Option<Choosing>,
    /// When one that is due was last tried.
    timed_tried: Option<Instant>,
    /// Since when nothing goes on in the conversations that a message waits for, by their numbers. `true`: for what came through
    /// Secure Chat, which does not wait for a server that stays open or for a turn in the queue.
    pub at_rest: HashMap<(u64, bool), Instant>,
    /// The saved conversation that is being read for the screen, and those read to go on behind it.
    opening: Option<String>,
    reading: Vec<String>,
    pub guess: String,
    pub voice_problem: Option<Problem>,
    command_search: String,
    /// Something happened that is worth a sign.
    alert: bool,
    busy_since: Option<Instant>,
    /// How long the last turn took, and in which conversation.
    pub worked: Option<(u64, Duration)>,
    /// How many of our messages back the message field shows.
    recalled: usize,
    /// The next frame shows the end of the conversation.
    to_end: bool,
    /// Where the conversation is on the screen.
    pub shown_at: egui::Rect,
    pub(crate) draft: view::Draft,
    /// Which question for later is open to be answered, and what is picked and written there.
    later_at: Option<usize>,
    later_draft: view::Draft,
    pub cache: view::Cache,
    /// Height of each unit as in `drawn`, by its first item, so what is out of sight needs no drawing.
    pub heights: HashMap<usize, f32>,
    /// The width, and whether it is the look of the terminal.
    drawn: (f32, bool),
    /// The text the owner has selected in the conversation.
    pub select: select::Select,
    /// Text is being selected: where the conversation stood when that began, and whether that was its end.
    held: Option<(f32, bool)>,
    /// The messages of the owner, each with its place in the conversation, and the one to go to.
    marks: Vec<(usize, f32)>,
    to_mark: Option<usize>,
    /// The last line of the conversation was in sight.
    at_end: bool,
    /// Older parts of the conversation with this number are being read.
    older: Option<u64>,
    /// The item whose pictures the owner wants to see.
    pictures_at: Option<usize>,
    /// The reply that was copied just now, by its first item.
    copied: Option<(usize, Instant)>,
    pub sessions: Vec<Saved>,
    /// Those of all projects, with their folders. Read once the list shows them.
    pub everywhere: Vec<(PathBuf, Saved)>,
    everywhere_read: bool,
    pub terminal: Option<Terminal>,
    /// Hidden, the shell goes on.
    terminal_open: bool,
    /// When a terminal that did not start is tried again, and how often it was.
    terminal_again: Option<Instant>,
    terminal_tries: u8,
    /// Jarvis is on. The window tells it and looks after drawing whether it was changed: each has its own choice.
    pub jarvis_on: bool,
    /// Upper edge of the buttons under the message field.
    buttons_at: f32,
    /// The owner is asked whether to switch "Get it done" on.
    sure: bool,
    /// The owner is asked whether Claude should look for what can go.
    cleaning: bool,
    /// Left edge of these.
    buttons_left: f32,
    /// Lower edge of these.
    buttons_end: f32,
    /// The side panel is only a narrow button. As with Jarvis, each window has its own choice.
    pub narrow: bool,
    /// The panel at the right with the pictures of the conversation is open, else it is a narrow button. Each window has its own choice.
    pub assets: bool,
    /// Context, limits and pace are one line. As with Jarvis, each window has its own choice.
    pub short: bool,
    /// Hold-to-talk is on. Each window has its own choice.
    pub talk: bool,
    space: Option<Space>,
    /// whisper.cpp writes down what was just said.
    writing: bool,
    draft_options: options::Draft,
    /// To be opened as a project, by the window.
    pub wants_folder: Option<PathBuf>,
    /// The last sign of the owner in this project, and what they are told when they are back.
    pub seen: Option<Seen>,
    pub away: Option<Vec<away::Line>>,
    /// The work in the background that is looked at, and in which conversation.
    pub watch: Option<(u64, Watch)>,
    /// The search, while it is open.
    pub find: Option<Find>,
    /// A conversation from the search that is to be shown, wherever it is.
    /// With the text that is searched for. Empty: it was in the list of chats.
    pub wants_hit: Option<(Hit, String)>,
    /// The permission rules are to be on screen. The window has the settings.
    pub wants_rules: bool,
    /// There is no Claude to start: the window helps to get one.
    pub wants_claude: bool,
    /// He is on screen: a low window has no room for him.
    queue: turns::Queue,
    /// When the queue was looked at last, and whether that still goes on.
    queue_read: Option<Instant>,
    queue_reads: bool,
    /// A test of this project is at work now. The window sets it from the queue looked at last.
    pub testing: bool,
    /// The queue has this project waiting for its turn. Set like `testing`.
    pub in_line: bool,
    pub todos: todos::Shown,
    /// When they were last read. `true`: they are being read.
    todos_read: Option<(Instant, bool)>,
    /// Claude has done something since: the files of the list may say something else.
    todos_touched: bool,
    /// A "Tidy" or "Qidy" is being worked on: the list is brought up to date when that turn ends.
    tidying: bool,
    /// The number of the last dismissed note of "What's new", and when it was read.
    news_seen: Option<(Instant, u32)>,
    /// `todos::ended` at that time.
    todos_ended: u64,
    /// The list is to be brought up to date once this project is on screen.
    pub todos_due: Option<todos::Why>,
    /// How that went, if there is something to say. `true`: it failed.
    pub todos_note: Option<(String, bool)>,
    /// The folders of all open projects.
    open_now: Vec<PathBuf>,
    jarvis_shown: bool,
    /// Where his orb was drawn, if it was.
    pub jarvis_at: Option<egui::Rect>,
    /// How bright he is. The window tells it: less than 1 only while the ring of the start lands in his place.
    pub jarvis_light: f32,
    demo_since: Option<Instant>,
    pub tab: Tab,
    tab_checked: Option<Instant>,
    pub tab_busy: bool,
    /// Claude in the tab is done, but a command it started still runs.
    tab_shell: bool,
    /// Another version than `start.exe`, for the terminal tab only.
    tab_exe: Option<PathBuf>,
    pub versions: State,
    hide_refused: bool,
    trying: Option<PathBuf>,
    /// The version the open conversation runs in.
    session_exe: PathBuf,
    /// The open conversation still runs in the old version.
    pub outdated: bool,
    /// The old process is ending; messages wait here for the new one.
    pub(crate) switching: Option<Vec<Value>>,
    pub rewind: Option<Rewind>,
    /// The list of changes is in place of the conversation.
    pub changes: Option<changes::View>,
    /// The `!command` that runs now: its number, and how to stop it.
    shell: Option<(u64, Arc<AtomicBool>)>,
    shells: u64,
    /// Claude goes on from this line of the saved file. It counts until something new is said: only that makes the new branch.
    resume_at: Option<String>,
    /// Saved conversations that do a task of somebody else, with its number.
    for_others: HashMap<String, u64>,
    /// The next conversation does this one.
    task: Option<u64>,
    /// What Claude says came out of such tasks.
    pub results: Vec<(u64, String)>,
    /// What came through Secure Chat and waited here: whether Claude has it now, or the owner took it out.
    pub moved: Vec<((bool, u64), bool)>,
    /// Claude may write requests for the other person in Secure Chat, and has written these.
    pub may_ask: bool,
    pub requests: Vec<String>,
}

const FOR_ANOTHER: &str = "This conversation does a task that came through Secure Chat. So Claude asks here before each change and does \
    not go on by itself, whatever is chosen for the project.";

fn end_attached(msg: Msg) {
    if let Msg::Attached(_, a) = msg
        && let Ok(a) = *a
    {
        a.session.close(Duration::from_secs(5));
    }
}

/// What Claude has for the other person, if this ends a task of theirs.
fn result_of(chat: &Chat, event: &Event) -> Option<(u64, String)> {
    match event {
        // In a chat with other work it may come long before the end.
        Event::Assistant { blocks, parent: None, .. } => blocks.iter().rev().find_map(|b| match b {
            claude_link::Block::Text(text) => crate::secure::numbered_result(text),
            _ => None,
        }),
        Event::TurnEnd(t) => Some((chat.task?, crate::secure::result_in(t.text.as_ref().filter(|_| !t.is_error)?)?)),
        _ => None,
    }
}

/// What Claude wants to ask the other person's Claude. Never from a conversation that works for that person.
fn request_of(chat: &Chat, event: &Event) -> Option<String> {
    match event {
        Event::Assistant { blocks, parent: None, .. } if chat.task.is_none() => blocks.iter().find_map(|b| match b {
            claude_link::Block::Text(text) => crate::secure::request_in(text),
            _ => None,
        }),
        _ => None,
    }
}

/// What was in the conversation before its process started.
fn before(cwd: &std::path::Path, about: &Value, keep: Keep) -> Chat {
    let file = about["id"].as_str().and_then(|id| history::file_of(cwd, id));
    let bytes = about["bytes"].as_u64().unwrap_or_default();
    let chat = file.and_then(|f| history::load_until(&f, bytes, about["resume_at"].as_str(), keep).ok());
    let mut chat = Chat { busy: false, ..chat.unwrap_or_default() };
    chat.session_id = about["id"].as_str().map(str::to_owned);
    chat.read_waiting(&about["waiting"]);
    // A keeper from before v0.49, see `Mode::read`.
    if about["took_over"] == true {
        chat.note("A fresh conversation took over. The old one is in the chat list (Ctrl+F).", false);
    }
    chat
}

/// All that was said before is there.
pub fn caught_up(chat: &mut Chat, busy: bool, base: &Base) {
    chat.busy = busy;
    if chat.earlier {
        // The keeper may have dropped it.
        chat.first = base.told["title"].as_str().map(str::to_owned).or(chat.first.take());
    }
    let (tokens, window) = (chat.auto.tokens, chat.auto.window);
    chat.auto = Auto::back(&base.told);
    chat.auto.tokens = tokens.or(chat.auto.tokens);
    chat.auto.window = window.or(chat.auto.window);
}

/// All of them each time, see [`Rules::written`]. Gives back the id of the question which ones Claude took.
fn give_rules(s: &Session, rules: &Rules) -> String {
    s.control("apply_flag_settings", json!({"settings": {"permissions": rules.written()}}));
    s.control("get_settings", json!({}))
}

/// Where the part below the conversation was in the last frame, measured from its lower edge. The buttons at the side
/// keep to it, so that lines and edges meet.
/// A second Enter this soon after a message was queued is a slip, not the wish to send it now.
const TWICE: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, Copy, PartialEq)]
struct Foot {
    height: f32,
    /// Upper and lower edge of the card with the bars, or of the buttons if the card is not beside the field.
    top: f32,
    bottom: f32,
}

impl Default for Foot {
    fn default() -> Foot {
        Foot { height: 80.0, top: 100.0, bottom: 38.0 }
    }
}

impl App {
    pub fn new(ctx: &egui::Context, key: u64, start: Start) -> App {
        let (tx, rx) = channel();
        let mut app = App {
            ctx: ctx.clone(),
            tx,
            rx,
            session: None,
            coming_back: false,
            base: Base::default(),
            fetching: Vec::new(),
            over: Arc::default(),
            generation: 0,
            last_generation: 0,
            key,
            news: false,
            parked: Vec::new(),
            place: 0,
            places: 0,
            opened: false,
            news_here: false,
            closing: Vec::new(),
            chat: Chat::default(),
            foot: Foot::default(),
            rule_at: None,
            lines: (0.0, 0.0),
            raised: 0.0,
            info: Value::Null,
            modes: Vec::new(),
            mine: start.store.project(&start.cwd),
            page: None,
            skills: Vec::new(),
            context_id: None,
            rules_id: None,
            refused_rules: Vec::new(),
            servers_id: None,
            reconnects: Vec::new(),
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
            queued: None,
            want_focus: true,
            cursor_to: None,
            spell: Default::default(),
            voice: None,
            voice_id: 0,
            timed: timed::read(&start.store, &start.cwd),
            timed_id: 1 << 32,
            timing: None,
            timed_tried: None,
            at_rest: HashMap::new(),
            opening: None,
            reading: Vec::new(),
            guess: String::new(),
            voice_problem: None,
            command_search: String::new(),
            alert: false,
            busy_since: None,
            worked: None,
            recalled: 0,
            to_end: false,
            shown_at: egui::Rect::NOTHING,
            draft: view::Draft::default(),
            later_at: None,
            later_draft: view::Draft::default(),
            cache: view::Cache::default(),
            heights: HashMap::new(),
            drawn: (0.0, false),
            select: select::Select::default(),
            held: None,
            marks: Vec::new(),
            to_mark: None,
            at_end: true,
            older: None,
            pictures_at: None,
            copied: None,
            sessions: Vec::new(),
            everywhere: Vec::new(),
            everywhere_read: false,
            terminal: None,
            terminal_open: false,
            terminal_again: None,
            terminal_tries: 0,
            jarvis_on: false,
            buttons_at: 0.0,
            sure: false,
            cleaning: false,
            buttons_left: 0.0,
            buttons_end: 0.0,
            narrow: false,
            assets: false,
            short: false,
            talk: false,
            space: None,
            writing: false,
            first: None,
            draft_options: options::Draft::default(),
            wants_folder: None,
            seen: None,
            away: None,
            watch: None,
            find: None,
            wants_hit: None,
            wants_rules: false,
            wants_claude: false,
            queue: turns::Queue::default(),
            queue_read: None,
            queue_reads: false,
            testing: false,
            in_line: false,
            todos: todos::Shown::default(),
            todos_read: None,
            todos_touched: false,
            tidying: false,
            news_seen: None,
            todos_ended: 0,
            todos_due: None,
            todos_note: None,
            open_now: Vec::new(),
            jarvis_shown: false,
            jarvis_at: None,
            jarvis_light: 1.0,
            demo_since: None,
            tab: Tab::Closed,
            tab_checked: None,
            tab_busy: false,
            tab_shell: false,
            tab_exe: None,
            versions: State::default(),
            hide_refused: false,
            trying: None,
            session_exe: PathBuf::new(),
            outdated: false,
            switching: None,
            rewind: None,
            changes: None,
            shell: None,
            shells: 0,
            resume_at: None,
            for_others: start.store.for_others(),
            task: None,
            results: Vec::new(),
            moved: Vec::new(),
            may_ask: false,
            requests: Vec::new(),
            start,
        };
        app.start.detail = app.wants().detail.unwrap_or_default();
        app.read_modes();
        app.terminals_back();
        if !app.start.kept.is_empty() || matches!(app.tab, Tab::Open(_)) {
            app.come_back();
        } else {
            match app.start.resume.take().and_then(|id| Some((history::file_of(&app.start.cwd, &id)?, id))) {
                Some((_, id)) if history::is_open(&id) => {
                    app.new_chat();
                    app.chat.note("The last conversation is open in another window, so this is a new one.", false);
                }
                Some((file, id)) => {
                    app.resume(id, file);
                    app.list_sessions();
                }
                None => app.new_chat(),
            }
            app.wait_again();
        }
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

    /// New sessions use the good version at once, the open one moves over when it is idle.
    pub fn update(&mut self, now: State) {
        if now.refused != self.versions.refused {
            self.hide_refused = false;
        }
        if let Some(good) = &now.good
            && good.exe != self.start.exe
            && self.trying.is_none()
        {
            self.use_version(good.exe.clone());
        }
        self.versions = now;
    }

    /// Our own tools for Claude, as `--mcp-config` takes them: with those that make assets where the owner wants them.
    pub fn given_tools(&self, task: Option<u64>) -> Option<String> {
        let plain = self.start.tools.clone()?;
        let Some(root) = self.start.studio.as_ref().filter(|_| self.wants_in(task).assets) else { return Some(plain) };
        let Ok(mut all) = serde_json::from_str::<Value>(&plain) else { return Some(plain) };
        let hud = &mut all["mcpServers"]["hud"];
        let Some(args) = hud["args"].as_array_mut() else { return Some(plain) };
        args.extend([ASSETS.into(), root.to_string_lossy().into()]);
        // A video takes minutes. Claude's own limit is for tools that answer quickly.
        hud["timeout"] = (2 * 60 * 60 * 1000).into();
        Some(all.to_string())
    }

    /// Claude hears of other tools only when it starts: the conversations go on in a new process once they are idle.
    fn new_tools(&mut self) {
        self.outdated |= self.session.is_some() && !self.chat.ended;
        self.parked.iter_mut().for_each(|p| p.exe = PathBuf::new());
    }

    fn use_version(&mut self, exe: PathBuf) {
        self.start.exe = exe;
        self.outdated = self.session.is_some() || matches!(self.tab, Tab::Moving);
        self.read_modes();
    }

    /// Ends the old version's process once nothing would be lost by it.
    fn move_over(&mut self) {
        // Until all is told again, one at work looks idle.
        if self.coming_back {
            return;
        }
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
        self.chat.auto.went_back();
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
    pub fn saved(&self) -> Option<String> {
        self.chat.session_id.clone().filter(|id| history::file_of(&self.start.cwd, id).is_some())
    }

    /// A new version failed the check: say so and let the owner choose.
    fn refused(&mut self, ui: &mut Ui) {
        let Some((bad, why)) = self.versions.refused.clone().filter(|_| !self.hide_refused && self.trying.is_none())
        else {
            return;
        };
        Panel::top("refused").show(ui, |ui| {
            let new = dotted(bad.version);
            ui.label(RichText::new(format!("Claude {new} failed the check: {why}")).color(theme::warn()));
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("The app stays on {}.", self.version())).color(theme::dim()));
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
                    self.trying = Some(bad.exe.clone());
                    self.use_version(bad.exe.clone());
                }
                if ui.button("Hide").on_hover_text("Shows again at the next start").clicked() {
                    self.hide_refused = true;
                }
            });
        });
    }

    pub fn shared(&self) -> Shared {
        Shared {
            notify: self.start.notify,
            defaults: self.start.defaults.clone(),
            commands: self.start.commands,
            chat_list: self.start.chat_list,
            stop_on_close: self.start.stop_on_close,
            no_suggestions: self.start.no_suggestions,
            no_away: self.start.no_away,
            no_idle_send: self.start.no_idle_send,
            no_hold: self.start.no_hold,
            no_copy: self.start.no_copy,
            no_marks: self.start.no_marks,
            no_todos: self.start.no_todos,
            no_news: self.start.no_news,
            no_list: self.start.no_list,
            spelling: self.start.spelling,
            no_spell_hold: self.start.no_spell_hold,
            keep: self.start.keep,
            hide_refused: self.hide_refused,
            studio: self.start.studio.clone(),
            trying: self.trying.clone(),
        }
    }

    pub fn share(&mut self, now: &Shared) {
        self.start.notify = now.notify;
        self.start.commands = now.commands;
        self.start.chat_list = now.chat_list;
        self.start.stop_on_close = now.stop_on_close;
        if self.start.no_suggestions != now.no_suggestions {
            self.start.no_suggestions = now.no_suggestions;
            // Claude hears it only at its start: the conversation goes on in a new process once it is idle.
            self.outdated |= self.session.is_some() && !self.chat.ended;
        }
        (self.start.no_hold, self.start.no_copy) = (now.no_hold, now.no_copy);
        (self.start.no_marks, self.start.keep) = (now.no_marks, now.keep);
        self.start.no_todos = now.no_todos;
        self.start.no_news = now.no_news;
        self.start.no_list = now.no_list;
        (self.start.spelling, self.start.no_spell_hold) = (now.spelling, now.no_spell_hold);
        self.start.no_away = now.no_away;
        self.start.no_idle_send = now.no_idle_send;
        if now.no_away {
            self.away = None;
        }
        self.hide_refused = now.hide_refused;
        if self.start.studio != now.studio {
            self.start.studio.clone_from(&now.studio);
            if self.mine.assets {
                self.new_tools();
            }
        }
        if self.start.defaults != now.defaults {
            let was = self.wants();
            self.start.defaults.clone_from(&now.defaults);
            self.apply(&was);
        }
        if self.trying != now.trying {
            self.trying.clone_from(&now.trying);
            if let Some(exe) = now.trying.clone().filter(|exe| *exe != self.start.exe) {
                self.use_version(exe);
            }
        }
    }

    pub fn sign(&self) -> Sign {
        let in_tab = matches!(self.tab, Tab::Open(_));
        let all = || std::iter::once(&self.chat).chain(self.parked.iter().map(|p| &p.chat));
        match () {
            () if all().any(Chat::needs_owner) => Sign::Asks,
            () if all().any(|c| c.compacting) => Sign::Compacting,
            () if all().any(|c| c.busy || c.helpers()) || self.tab_busy && in_tab => Sign::Working,
            () if all().any(|c| c.auto.waits().is_some()) => Sign::Limit,
            () if self.queued() => Sign::Queued,
            // First: with a server or a watcher running, the owner would never see that Claude is done.
            () if self.news => Sign::Done,
            () if self.command_runs() => Sign::Shell,
            () => Sign::Quiet,
        }
    }

    /// Something still runs in the background, whatever else the sign tells.
    pub fn command_runs(&self) -> bool {
        let mut all = std::iter::once(&self.chat).chain(self.parked.iter().map(|p| &p.chat));
        all.any(|c| !c.tasks.is_empty()) || self.shell.is_some() || self.tab_shell && matches!(self.tab, Tab::Open(_))
    }

    /// When the queue was looked at, the projects that test now or have a game open to try, and those that wait.
    pub fn tested(&self) -> (Option<Instant>, Vec<String>, Vec<String>) {
        let tests = |r: &&turns::Row| matches!(r.kind, Some(turns::Kind::Auto | turns::Kind::Play));
        let testing = self.queue.at_work.iter().filter(tests).map(|r| r.project.clone()).collect();
        (self.queue_read, testing, self.queue.waiting.iter().map(|r| r.project.clone()).collect())
    }

    /// The sign a tab shows: a test that is at work tells more than all but a question and a compaction.
    pub fn or_testing(&self, sign: Sign) -> Sign {
        if self.testing && sign < Sign::Compacting { Sign::Testing } else { sign }
    }

    /// All that runs in the background is the wait for a turn.
    pub fn queued(&self) -> bool {
        let chats = || std::iter::once(&self.chat).chain(self.parked.iter().map(|p| &p.chat));
        let only = self.shell.is_none() && !(self.tab_shell && matches!(self.tab, Tab::Open(_)));
        let named = chats().any(Chat::queued) && chats().all(|c| c.tasks.is_empty() || c.queued());
        let lone = chats().map(|c| c.tasks.len()).sum::<usize>() == 1 && chats().any(|c| c.lines_up(self.in_line));
        only && (named || lone)
    }

    /// What going over into a new version of the app would lose now.
    pub fn in_the_way(&self) -> Option<&'static str> {
        match () {
            () if self.shell.is_some() => Some("a command you started with ! still runs"),
            () if self.loading > 0
                || self.coming_back
                || matches!(self.tab, Tab::Moving)
                || self.switching.is_some() =>
            {
                Some("a conversation is being opened")
            }
            () if !self.pictures.is_empty() => Some("a picture is attached that was not sent"),
            () if self.parked.iter().any(|p| !p.draft.0.is_empty() || !p.draft.1.is_empty()) => {
                Some("something written in another tab was not sent")
            }
            () => None,
        }
    }

    /// Closing its window now would stop something: all but what goes on in the keeper.
    pub fn ends_with_window(&self) -> bool {
        if self.start.host.is_none() || self.start.stop_on_close {
            return self.at_work();
        }
        self.shell.is_some() || self.loading > 0 || matches!(self.tab, Tab::Moving)
    }

    /// Closing the project now would stop something.
    pub fn at_work(&self) -> bool {
        let shell = self.terminal.as_ref().and_then(|t| t.pid);
        self.sign() >= Sign::Working
            || self.coming_back
            || self.parked.iter().any(|p| p.coming_back)
            || self.shell.is_some()
            || self.loading > 0
            || matches!(self.tab, Tab::Moving)
            || std::iter::once(&self.chat).chain(self.parked.iter().map(|p| &p.chat)).any(|c| !c.ended && !c.idle())
            || shell.is_some_and(|pid| !claude_link::children(pid).is_empty())
    }

    /// The project is on screen again: the keys go where they went before.
    pub fn shown(&mut self) {
        match (&mut self.tab, &mut self.terminal) {
            (Tab::Open(t), _) => t.focus(),
            (_, Some(t)) if self.terminal_open && t.focused => t.focus(),
            _ => self.want_focus = true,
        }
    }

    /// The real `claude` is in the place of the chat.
    pub fn claude_in_terminal(&self) -> bool {
        !matches!(self.tab, Tab::Closed)
    }

    /// A terminal has the focus and gets every key.
    pub fn in_terminal(&self) -> bool {
        !matches!(self.tab, Tab::Closed) || self.terminal_open && self.terminal.as_ref().is_some_and(|t| t.focused)
    }

    pub fn write(&mut self, text: &str) {
        self.input += text;
        self.cursor_to = Some(usize::MAX);
    }

    /// There is something to look at, for `--shot`.
    pub fn settled(&self) -> bool {
        if self.page.as_ref().is_some_and(|p| p.known.is_none()) {
            return false;
        }
        // Without Claude nothing more comes.
        let failed = self.chat.ended && self.session.is_none();
        failed
            || matches!(self.tab, Tab::Open(_))
            || !self.info.is_null() && (!self.chat.busy || !self.chat.asks.is_empty())
    }

    /// Ends all that runs here. The threads end once Claude has.
    pub fn finish(mut self) -> Vec<JoinHandle<()>> {
        self.over.store(true, Ordering::Relaxed);
        let fetching = std::mem::take(&mut self.fetching);
        let rx = std::mem::replace(&mut self.rx, channel().1);
        let mut ending = self.end_all();
        if fetching.is_empty() {
            // Else a tab that is opened again at once would wait for nothing.
            return ending;
        }
        ending.push(thread::spawn(move || {
            while !fetching.iter().all(JoinHandle::is_finished) {
                rx.recv_timeout(Duration::from_millis(50)).into_iter().for_each(end_attached);
            }
            rx.try_iter().for_each(end_attached);
        }));
        ending
    }

    fn end_all(mut self) -> Vec<JoinHandle<()>> {
        self.stop_shell();
        for p in std::mem::take(&mut self.parked) {
            self.end(p.session);
        }
        let last = self.session.take();
        self.end(last);
        std::mem::take(&mut self.closing)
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
            self.terminal_tries = 0;
            self.start_shell();
        } else {
            self.focus_terminal();
        }
    }

    fn focus_terminal(&mut self) {
        if let Some(t) = &mut self.terminal {
            t.focus();
            self.want_focus = false;
        }
    }

    fn start_shell(&mut self) {
        let made = Terminal::shell(&self.ctx, self.start.host.as_ref(), &self.start.cwd);
        self.shell_made(made);
    }

    /// One that Windows refused only for the moment is tried again without a word.
    pub fn shell_made(&mut self, made: std::io::Result<Terminal>) {
        self.terminal_again = None;
        match made {
            Ok(t) => {
                self.terminal = Some(t);
                self.focus_terminal();
            }
            Err(e) if shell::passes(&e) && self.terminal_tries < shell::TRIES => {
                self.terminal_tries += 1;
                self.terminal_again = Some(Instant::now() + shell::AGAIN);
                self.ctx.request_repaint_after(shell::AGAIN);
            }
            Err(e) => {
                self.terminal_open = false;
                self.chat.note(format!("The terminal did not start: {e}"), true);
            }
        }
    }

    fn shell_again(&mut self) {
        let Some(at) = self.terminal_again else { return };
        if !self.terminal_open || self.terminal.is_some() {
            self.terminal_again = None; // closed in the meantime
        } else if Instant::now() >= at {
            self.start_shell();
        } else {
            self.ctx.request_repaint_after(at - Instant::now());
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
                        ui.label(RichText::new("TERMINAL").color(theme::accent()));
                        let started = RichText::new(t.cwd.to_string_lossy()).color(theme::dim());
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

    /// Opens the search above the conversation, or goes back to its field.
    pub fn search(&mut self) {
        self.find.get_or_insert_default().open();
    }

    /// The row of the search, if it is open.
    fn search_bar(&mut self, ui: &mut Ui) {
        let Some(find) = &mut self.find else { return };
        find.read(&self.chat.items, self.generation);
        let list = self.start.chat_list;
        let earlier = self.chat.earlier && self.older.is_none();
        match Panel::top("search").resizable(false).show(ui, |ui| find.bar(ui, list, earlier)).inner {
            Some(find::Do::Earlier) => self.load_earlier(0),
            Some(find::Do::List) => self.start.chat_list = !list,
            Some(find::Do::Close) => {
                self.find = None;
                self.want_focus = true;
            }
            Some(find::Do::Look) => {
                let (id, stop) = find.start();
                let (text, tx, ctx) = (find.text.trim().to_owned(), self.tx.clone(), self.ctx.clone());
                let project = (find.scope == Scope::Project).then(|| self.start.cwd.clone());
                thread::spawn(move || {
                    let tell = |hit| {
                        let _ = tx.send(Msg::Found(id, hit));
                        ctx.request_repaint();
                    };
                    find::look(&text, project.as_deref(), &stop, |hit| tell(Some(hit)));
                    tell(None);
                });
            }
            None => {}
        }
    }

    /// The tasks of the project in this conversation, and what Claude is at. It folds away, and stays so.
    /// Only while it is open is Haiku asked for the list. Its lower edge can be dragged, and the cross hides it.
    fn work_list(&mut self, ui: &mut Ui) {
        use egui::collapsing_header::CollapsingState;
        if !self.start.work_list || self.start.no_list || !self.chat.work.any() {
            return;
        }
        let project = self.name();
        let (exe, home) = (&self.start.exe, self.start.store.0.as_deref());
        let chat = &mut self.chat;
        let at_work = chat.busy || !chat.asks.is_empty();
        let line = |ui: &mut Ui, mark: &str, color: egui::Color32, text: &str| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(mark).color(color));
                ui.add(egui::Label::new(text).truncate());
            });
        };
        let id = egui::Id::unique("working on");
        let open = || CollapsingState::load_with_default_open(ui.ctx(), id, true);
        // Folded it is as low as its title, and the height that was dragged to is kept for when it is open.
        let panel = if open().is_open() {
            let most = (ui.available_height() * 0.6).max(60.0);
            Panel::top("working").resizable(true).default_size(130.0).size_range(50.0..=most)
        } else {
            Panel::top("working folded").resizable(false)
        };
        let (mut fold, mut hide) = (false, false);
        panel.show(ui, |ui| {
            CollapsingState::load_with_default_open(ui.ctx(), id, true)
                .show_header(ui, |ui| {
                    let title = RichText::new("Working on").color(theme::accent());
                    fold = ui.add(egui::Label::new(title).sense(egui::Sense::click())).clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cross = ui.add(egui::Button::new("✕").frame(false));
                        let name = "Hide this list";
                        cross.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                        hide = cross.on_hover_text("Hide this list. Settings shows it again.").clicked();
                    });
                })
                .body(|ui| {
                    // Without it the list stays three lines high while the edge is dragged further up.
                    let area = ScrollArea::vertical().id_salt("working").min_scrolled_height(0.0);
                    area.auto_shrink(false).show(ui, |ui| {
                        let (weak, accent) = (ui.visuals().weak_text_color(), theme::accent());
                        let session = chat.session_id.as_deref();
                        let asking = chat.work.update(chat.busy, exe, home, &project, session);
                        if asking {
                            ui.ctx().request_repaint_after(Duration::from_millis(500));
                        }
                        let list = chat.work.list();
                        // The one Claude is at: the newest that is not done.
                        let now = list.iter().rposition(|t| !t.done).filter(|_| at_work);
                        let steps = |ui: &mut Ui| {
                            for step in chat.work.steps() {
                                ui.indent("step", |ui| {
                                    ui.add(egui::Label::new(RichText::new(step).color(weak)).truncate());
                                });
                            }
                        };
                        // Claude's steps stand under the task it is at, or above all if it is at none of them.
                        if at_work && now.is_none() {
                            steps(ui);
                        }
                        // The newest on top.
                        for (n, task) in list.iter().enumerate().rev() {
                            let (mark, color) = match (task.done, now == Some(n)) {
                                (true, _) => ("✔", weak),
                                (_, true) => ("▶", accent),
                                _ => ("•", weak),
                            };
                            line(ui, mark, color, &task.text);
                            if now == Some(n) {
                                steps(ui);
                            }
                        }
                        if list.is_empty() {
                            let none = if asking { "Reading the chat…" } else { "No tasks yet" };
                            ui.label(RichText::new(none).color(weak));
                        }
                    });
                });
        });
        if fold {
            let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
            state.toggle(ui);
            state.store(ui.ctx());
        }
        self.start.no_list |= hide;
    }

    /// The conversations that were found, in the place of the one on screen.
    fn show_found(&mut self, ui: &mut Ui) -> bool {
        // With nothing to search for the conversation stays in sight.
        let searches = |f: &&Find| f.scope != Scope::Chat && !f.text.trim().is_empty();
        let Some(find) = self.find.as_ref().filter(searches) else { return false };
        if let Some(hit) = view::column(ui, |ui| find.list(ui)) {
            self.wants_hit = Some((hit, find.text.trim().to_owned()));
        }
        true
    }

    /// Takes the old part of each conversation out of memory. On screen only when nobody looks at it.
    fn keep_short(&mut self) {
        let keep = self.start.keep;
        for p in self.parked.iter_mut().filter(|p| p.chat.too_long(keep)) {
            p.chat.trim(keep);
        }
        let looks = !self.at_end || self.select.any() || self.cache.is_large() || self.find.is_some();
        let moves = self.rewind.is_some() || self.switching.is_some() || self.older.is_some();
        if (looks || moves) && !self.coming_back || !self.chat.too_long(keep) {
            return;
        }
        let gone = self.chat.trim(keep);
        self.seen.iter_mut().for_each(|s| s.moved(-(gone as isize)));
        self.renumbered();
        self.to_end = true;
    }

    /// The items stand at other places now, so nothing that is known by their place counts any more.
    fn renumbered(&mut self) {
        self.heights.clear();
        self.marks.clear();
        self.select.forget();
        (self.to_mark, self.copied) = (None, None);
        self.cache = view::Cache::default();
    }

    /// Reads what is not in memory from the file of the conversation.
    fn read_older(&mut self, read: impl FnOnce(&Path, Option<&str>) -> std::io::Result<Older> + Send + 'static) {
        if self.older.is_some() || self.switching.is_some() || self.coming_back {
            return;
        }
        let file = self.chat.session_id.as_ref().and_then(|id| history::file_of(&self.start.cwd, id));
        let Some(file) = file else {
            return self.chat.note("The file of this conversation is not there, so nothing older can be shown", true);
        };
        self.older = Some(self.generation);
        let (generation, leaf) = (self.generation, self.resume_at.clone());
        self.background(move || Msg::Older(generation, read(&file, leaf.as_deref())));
    }

    /// `more`: so many compactions further back, 0: all.
    pub fn load_earlier(&mut self, more: usize) {
        let shown = self.chat.compactions().len();
        self.read_older(move |file, leaf| {
            history::before_that(file, leaf, shown, more).map(|(items, more)| Older::Items(items, more, shown))
        });
    }

    pub fn load_pictures(&mut self) {
        let wanted = self.chat.not_loaded();
        self.read_older(move |file, _| history::pictures(file, &wanted).map(Older::Pictures));
    }

    fn older_there(&mut self, older: std::io::Result<Older>) {
        self.older = None;
        match older {
            Err(e) => self.chat.note(format!("The older part could not be read: {e}"), true),
            // Going back in the conversation counts in items.
            Ok(_) if self.rewind.is_some() || self.switching.is_some() => {}
            Ok(Older::Items(items, more, shown)) => {
                // Claude has compacted it meanwhile.
                if shown != self.chat.compactions().len() {
                    return self.load_earlier(self.start.keep.text);
                }
                let new = items.len();
                self.chat.put_before(items, more);
                self.seen.iter_mut().for_each(|s| s.moved(new as isize));
                self.renumbered();
                match &mut self.find {
                    Some(find) => find.again(),
                    // What the owner had before them stays there.
                    None => (self.to_mark, self.to_end) = (Some(new), false),
                }
            }
            Ok(Older::Pictures(found)) => {
                self.chat.fill(found);
                let at = self.pictures_at.take();
                self.renumbered();
                (self.to_mark, self.to_end) = (at, at.is_none() && self.at_end);
            }
        }
    }

    /// Whether this conversation is open here: on screen or in the background.
    pub fn has(&self, id: &str) -> bool {
        self.chat.session_id.as_deref() == Some(id) || self.parked.iter().any(|p| p.is(id))
    }

    /// Shows a conversation from the search, at the place that has the text. `comes`: it is being opened already.
    pub fn show_hit(&mut self, hit: Hit, text: String, comes: bool) {
        self.changes = None;
        if !(comes && !self.coming_back) && self.chat.session_id.as_deref() != Some(&hit.id) {
            self.resume(hit.id, hit.file);
        }
        if !text.is_empty() {
            self.find.get_or_insert_default().go_in(text);
        }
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

    pub fn new_chat(&mut self) {
        self.todos_due = Some(todos::Why::Fresh);
        self.show(Chat::default());
        self.launch(None);
        self.list_sessions();
    }

    /// Starts a new conversation with this. One that is here already is kept.
    pub fn begin(&mut self, text: String) {
        self.first = Some(text);
        self.begin_now();
    }

    /// The same for a task from somebody else, always in a conversation of its own: whatever is chosen for this project, Claude
    /// asks there before each change and does not go on by itself. Also after a restart.
    pub fn begin_for_another(&mut self, text: String, task: u64) {
        self.task = Some(task);
        self.begin(text);
    }

    fn begin_now(&mut self) {
        if self.coming_back {
            return;
        }
        let Some(text) = self.first.take() else { return };
        let empty = self.chat.items.is_empty() && self.loading == 0 && matches!(self.tab, Tab::Closed);
        if let Some(task) = self.task.take() {
            self.show(Chat { task: Some(task), ..Chat::default() });
            self.launch(None);
            self.list_sessions();
        } else if !empty && !(self.chat.ended && self.session.is_none()) {
            self.new_chat();
        }
        self.say(text);
    }

    #[cfg(test)]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    fn renumber(&mut self) {
        self.last_generation += 1;
        self.generation = self.last_generation;
    }

    /// The conversation on screen goes on in the background if it has something to do, or if `keep`: it has a tab.
    fn park(&mut self, keep: bool) {
        // Whether one that is coming back is at work shows only later.
        let done = self.chat.idle() || self.chat.ended;
        let tabbed = keep && (self.opened || self.chat.begun()) && self.opening.is_none();
        let nothing = done && !self.coming_back || self.session.is_none();
        if !tabbed && nothing || !matches!(self.tab, Tab::Closed) {
            return;
        }
        let session = self.session.take();
        self.keep_commands();
        // Nobody looks at the older parts now.
        self.chat.opened = 0;
        self.parked.push(Parked {
            generation: self.generation,
            exe: self.session_exe.clone(),
            session,
            place: self.place,
            news: false,
            draft: Default::default(),
            chat: std::mem::take(&mut self.chat),
            context: self.context,
            resume_at: self.resume_at.take(),
            busy_since: self.busy_since.take(),
            worked: None,
            coming_back: std::mem::take(&mut self.coming_back),
            base: std::mem::take(&mut self.base),
        });
        self.place = self.new_place();
    }

    /// Brings one back on screen, as it is now. The one there keeps its tab, with what is written in its field.
    pub fn unpark(&mut self, index: usize) {
        if !self.may_switch() {
            return;
        }
        let draft = (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures));
        let before = self.parked.len();
        self.park(true);
        let kept = self.parked.len() > before;
        match kept {
            true => self.parked[before].draft = draft,
            false => (self.input, self.pictures) = draft,
        }
        let p = self.parked.remove(index);
        self.show(Chat::default());
        (self.place, self.opened) = (p.place, true);
        if kept || !p.draft.0.is_empty() || !p.draft.1.is_empty() {
            (self.input, self.pictures) = p.draft;
        }
        self.generation = p.generation;
        self.outdated = p.exe != self.start.exe;
        self.session_exe = p.exe;
        self.session = p.session;
        self.chat = p.chat;
        self.context = p.context;
        self.resume_at = p.resume_at;
        self.busy_since = p.busy_since;
        self.worked = p.worked.map(|time| (p.generation, time));
        self.coming_back = p.coming_back;
        self.base = p.base;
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
        self.park(false);
        self.opened = false;
        self.renumber();
        self.want_focus = true;
        self.tab = Tab::Closed;
        self.switching = None;
        self.opening = None;
        self.rewind = None;
        self.stop_shell();
        self.resume_at = None;
        self.keep_commands();
        self.chat = chat;
        self.wants_in(self.chat.task).tune(&mut self.chat.auto);
        self.renumbered();
        (self.older, self.pictures_at, self.at_end) = (None, None, true);
        self.context = None;
        self.coming_back = false;
        self.base = Base::default();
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
        let wants = self.wants_in(self.chat.task);
        let skills = wants.all_settings().map(|s| s.to_string());
        let mode = self.chat.mode.clone().filter(|_| self.chat.task.is_none()).or(wants.mode);
        let tools = self.given_tools(self.chat.task);
        let mut args = Vec::new();
        for (flag, value) in [
            // First: it takes every word up to the next option, so also the command at the end.
            ("--mcp-config", &tools),
            ("--resume", &saved),
            ("--model", &wants.model),
            ("--effort", &wants.effort),
            ("--permission-mode", &mode),
            ("--settings", &skills),
        ] {
            if let Some(v) = value {
                args.extend([flag, v]);
            }
        }
        let mut chosen = wants.options.args();
        if wants.remote.unwrap_or(self.start.remote) {
            chosen.push(format!("--remote-control={}", self.name()));
        }
        args.extend(chosen.iter().map(String::as_str));
        args.extend(self.start.extra_args.iter().map(String::as_str));
        if let Some(c) = command {
            args.extend(["--", c]);
        }
        let env = [("DISABLE_AUTOUPDATER", "1")];
        match Terminal::start(&self.ctx, self.start.host.as_ref(), &exe, &args, &self.start.cwd, &env) {
            Ok(t) => self.tab = Tab::Open(Box::new(t)),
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

    /// `/clear` or `/resume` in the terminal changes the session, so keep looking which one it is.
    fn look_at_tab(&mut self) {
        let Tab::Open(t) = &self.tab else { return };
        if self.tab_checked.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
            self.tab_checked = Some(Instant::now());
            let now = t.pid.and_then(history::running);
            let is = |status| now.as_ref().is_some_and(|n| n.1 == status);
            let busy = is("busy");
            self.tab_shell = is("shell");
            self.news |= self.tab_busy && !busy;
            self.tab_busy = busy;
            if let Some((id, _)) = now {
                self.chat.session_id = Some(id);
            }
        }
        self.ctx.request_repaint_after(Duration::from_secs(1));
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
        let mut back = t.ended();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("CLAUDE IN THE TERMINAL").color(theme::accent()));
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
        self.opening = Some(id.clone());
        let (generation, keep) = (self.generation, self.start.keep);
        self.background(move || {
            Msg::Loaded(generation, id, history::load_until(&file, u64::MAX, None, keep).map(Box::new))
        });
    }

    fn launch(&mut self, resume: Option<String>) {
        self.outdated = false;
        // Installed since the app was opened?
        if self.start.exe == Path::new(NO_CLAUDE)
            && let Some(new) = claude_link::newest()
        {
            self.start.exe = new.exe;
            self.read_modes();
        }
        self.session_exe.clone_from(&self.start.exe);
        if let Some(task) = self.task_of(resume.as_deref()).filter(|_| self.chat.task.is_none()) {
            self.chat.task = Some(task);
            self.wants_in(Some(task)).tune(&mut self.chat.auto);
        }
        self.chat.tasks.clear();
        self.chat.remote = None;
        let resume_at = self.resume_at.clone().filter(|_| resume.is_some());
        self.base = self.base_of(resume.clone(), resume_at.clone());
        match self.start_claude(self.generation, resume, resume_at, self.chat.mode.clone(), self.chat.task) {
            Ok(session) => self.session = Some(session),
            Err(e) => {
                self.chat.ended = true;
                self.wants_claude = self.start.exe == Path::new(NO_CLAUDE) && self.start.cwd.is_dir();
                self.chat.note(no_start(&self.start.exe, &self.start.cwd, &e), true);
            }
        }
    }

    fn base_of(&self, id: Option<String>, resume_at: Option<String>) -> Base {
        let file = id.as_ref().and_then(|id| history::file_of(&self.start.cwd, id));
        let bytes = file.and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        Base { id, bytes, resume_at, told: Value::Null }
    }

    /// Its events come with this number.
    fn start_claude(
        &mut self,
        generation: u64,
        resume: Option<String>,
        resume_at: Option<String>,
        mode: Option<String>,
        task: Option<u64>,
    ) -> std::io::Result<Session> {
        let wants = self.wants_in(task);
        let mode = mode.filter(|_| task.is_none());
        let tools = self.given_tools(task).into_iter().flat_map(|t| ["--mcp-config".to_owned(), t]);
        // The rules for a task of somebody else have to count from the first step on, and for good.
        let settings = if task.is_some() { wants.all_settings() } else { wants.start_settings() };
        let skills = settings.into_iter().flat_map(|s| ["--settings".to_owned(), s.to_string()]);
        let options = Options {
            exe: self.start.exe.clone(),
            cwd: self.start.cwd.clone(),
            resume_at,
            resume,
            model: wants.model,
            permission_mode: mode.or(wants.mode),
            effort: wants.effort,
            suggest: !self.start.no_suggestions,
            checks: checks::about(&self.start.store, &self.start.cwd),
            extra_args: tools
                .chain(skills)
                .chain(wants.options.args())
                .chain(self.start.extra_args.iter().cloned())
                .collect(),
            ..Options::default()
        };
        let (session, events) = match &self.start.host {
            Some(host) => host.start(&new_uuid(), &options, &Value::Null)?,
            None => Session::start(&options)?,
        };
        // A request, not an option: a Claude that no longer knows the mode says no, but starts.
        let given = options.extra_args.iter().any(|a| a == "--permission-mode");
        if options.permission_mode.is_none() && !given {
            session.set_permission_mode(MODE);
        }
        if wants.remote.unwrap_or(self.start.remote) {
            session.remote(Some(&self.name()));
        }
        // Not with `--settings`: Claude would not let go of them when they are removed here.
        if !wants.rules.is_empty() {
            let id = give_rules(&session, &wants.rules);
            if generation == self.generation {
                self.rules_id = Some((generation, id));
            }
        }
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        thread::spawn(move || {
            for e in events {
                let _ = tx.send(Msg::Claude(generation, Box::new(e)));
                ctx.request_repaint();
            }
        });
        Ok(session)
    }

    #[cfg(test)]
    pub fn coming_back(&self) -> bool {
        self.coming_back
    }

    fn terminals_back(&mut self) {
        let Some(host) = self.start.host.clone() else { return };
        for k in std::mem::take(&mut self.start.consoles) {
            // It may have ended just now.
            let Ok(t) = Terminal::attach(&self.ctx, &host, &k) else { continue };
            if k.about["kind"] == "claude" {
                self.chat.session_id = k.about["session"].as_str().map(str::to_owned);
                self.tab = Tab::Open(Box::new(t));
            } else {
                self.terminal = Some(t);
                self.terminal_open = k.about["open"] == true;
            }
        }
    }

    /// Takes back what the keeper held of this project. Until all of it was told, nothing is decided here.
    fn come_back(&mut self) {
        let Some(host) = self.start.host.clone() else { return };
        let kept = std::mem::take(&mut self.start.kept);
        // Claude in the terminal is in the place of the conversation on screen.
        let shown = matches!(self.tab, Tab::Closed)
            .then(|| kept.iter().position(|k| k.about["shown"] == true).unwrap_or_default());
        let places = kept.iter().filter_map(|k| k.about["place"].as_u64());
        self.places = places.fold(self.places, u64::max);
        if let Some(place) = shown.and_then(|i| kept.get(i)?.about["place"].as_u64()) {
            self.place = place;
        }
        if shown.is_some() {
            self.show(Chat::default());
            self.chat.note("Loading…", false);
            self.coming_back = true;
        }
        for (i, k) in kept.into_iter().enumerate() {
            let generation = if Some(i) == shown {
                self.generation
            } else {
                self.last_generation += 1;
                self.last_generation
            };
            let (tx, ctx, host, cwd) = (self.tx.clone(), self.ctx.clone(), host.clone(), self.start.cwd.clone());
            let (over, keep) = (self.over.clone(), self.start.keep);
            self.fetching.push(thread::spawn(move || {
                let told = match host.attach(&k.key) {
                    Ok((session, events, kept)) => {
                        let chat = before(&cwd, &kept.about, keep);
                        let all = Msg::Attached(generation, Box::new(Ok(Attached { session, chat, kept })));
                        if let Err(back) = tx.send(all) {
                            if over.load(Ordering::Relaxed) {
                                end_attached(back.0);
                            }
                            return;
                        }
                        events
                    }
                    Err(e) => {
                        let _ = tx.send(Msg::Attached(generation, Box::new(Err(e.to_string()))));
                        ctx.request_repaint();
                        return;
                    }
                };
                for e in told {
                    if tx.send(Msg::Claude(generation, Box::new(e))).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            }));
        }
        self.list_sessions();
    }

    /// Conversations that were at work are in that list again, but go on only when the owner says so.
    fn wait_again(&mut self) {
        for id in std::mem::take(&mut self.start.waiting) {
            let Some(file) = history::file_of(&self.start.cwd, &id).filter(|_| !history::is_open(&id)) else {
                continue;
            };
            self.read_behind(id, file);
        }
    }

    /// Puts a saved conversation in the list of those at work. It has no process yet.
    fn read_behind(&mut self, id: String, file: PathBuf) {
        self.reading.push(id.clone());
        self.last_generation += 1;
        let (generation, keep) = (self.last_generation, self.start.keep);
        self.background(move || {
            Msg::Waits(generation, id, history::load_until(&file, u64::MAX, None, keep).map(Box::new))
        });
    }

    /// The conversations at work behind the one on screen, for the next start.
    pub fn behind(&self) -> Vec<String> {
        let ids = self.parked.iter().filter(|p| !p.chat.ended).filter_map(|p| p.chat.session_id.clone());
        ids.filter(|id| history::file_of(&self.start.cwd, id).is_some()).collect()
    }

    fn taken_back(&mut self, generation: u64, a: Attached) {
        let about = &a.kept.about;
        let text = |key: &str| about[key].as_str().map(str::to_owned);
        let base = Base {
            id: text("id"),
            bytes: about["bytes"].as_u64().unwrap_or_default(),
            resume_at: text("resume_at"),
            told: a.kept.about.clone(),
        };
        let makes = a.kept.options.extra_args.iter().any(|t| t.contains(ASSETS));
        let (exe, suggests) = (a.kept.options.exe, a.kept.options.suggest);
        if generation == self.generation {
            self.heights.clear();
            let wanted = self.start.studio.is_some() && self.wants_in(a.chat.task).assets;
            self.outdated = exe != self.start.exe || suggests && self.start.no_suggestions || makes != wanted;
            self.session_exe = exe;
            self.session = Some(a.session);
            self.chat = a.chat;
            self.base = base;
            self.coming_back = true;
            self.to_end = true;
            return;
        }
        let place = a.kept.about["place"].as_u64().unwrap_or_else(|| self.new_place());
        self.parked.push(Parked {
            generation,
            exe,
            place,
            news: false,
            draft: Default::default(),
            session: Some(a.session),
            chat: a.chat,
            context: None,
            resume_at: None,
            busy_since: None,
            worked: None,
            coming_back: true,
            base,
        });
    }

    /// Tells the keeper what it needs to go on alone, whenever that has changed.
    fn tell_keeper(&mut self) {
        if self.start.host.is_none() {
            return;
        }
        // The keeper ends it then also if we crash.
        let ends = self.start.stop_on_close;
        if let Some(t) = &mut self.terminal {
            t.about(json!({"kind": "shell", "open": self.terminal_open, "ends": ends}));
        }
        if let Tab::Open(t) = &mut self.tab {
            t.about(json!({"kind": "claude", "session": self.chat.session_id, "ends": ends}));
        }
        let here = (!self.coming_back).then_some((&self.session, &self.chat, &mut self.base, true, self.place));
        let parked = self.parked.iter_mut().filter(|p| !p.coming_back);
        let parked = parked.map(|p| (&p.session, &p.chat, &mut p.base, false, p.place));
        for (session, chat, base, shown, place) in here.into_iter().chain(parked) {
            let Some(s) = session else { continue };
            let now = json!({"auto": chat.auto.written(), "questions": chat.auto.beside(), "shown": shown, "id": base.id, "bytes": base.bytes,
                "resume_at": base.resume_at, "ends": ends, "waiting": chat.waiting_written(),
                "keep": self.start.keep.written(), "title": chat.said_first(), "place": place});
            if base.told != now {
                s.about(&now);
                base.told = now;
            }
        }
    }

    /// Its window closes. What the owner chose decides whether Claude goes on.
    pub fn leave(self) -> Vec<JoinHandle<()>> {
        if self.start.stop_on_close { self.finish() } else { self.let_go() }
    }

    /// What the keeper holds goes on without us. A conversation in which nothing was said is not worth it.
    fn let_go(mut self) -> Vec<JoinHandle<()>> {
        self.tell_keeper();
        if self.start.host.is_some() {
            let said = |c: &Chat| !c.ended && c.begun();
            self.parked.retain(|p| !p.coming_back && !said(&p.chat));
            if self.coming_back || said(&self.chat) {
                self.session = None;
            }
            self.terminal.take().into_iter().for_each(Terminal::let_go);
            if let Tab::Open(t) = std::mem::take(&mut self.tab) {
                t.let_go();
            }
        }
        self.end_all()
    }

    /// Conversations that the usage limit stopped go on once it has reset, and Claude looks after what runs in the background.
    fn after_reset(&mut self) {
        let mut due = Vec::new();
        let here = self.session.as_ref().map(|_| (self.generation, &mut self.chat));
        let parked = self.parked.iter_mut().filter(|p| p.session.is_some()).map(|p| (p.generation, &mut p.chat));
        for (generation, chat) in here.into_iter().chain(parked) {
            if let Some(left) = chat.auto.waits().or(chat.auto.next_look().filter(|_| !chat.busy)) {
                // Not in one go: the computer may sleep in between.
                self.ctx.request_repaint_after(left.clamp(Duration::from_secs(1), Duration::from_secs(60)));
            }
            if chat.auto.rests() && !chat.busy {
                self.ctx.request_repaint_after(Duration::from_secs(60));
            }
            let what = chat.after_reset().or_else(|| chat.look()).or_else(|| chat.owner_left());
            due.extend(what.or_else(|| chat.idle_asks()).map(|what| (generation, what)));
            if chat.auto.asks_when_idle() && !chat.busy {
                self.ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        for (generation, what) in due {
            self.act(generation, what);
        }
    }

    /// How the auto mode of the conversation on screen stands, for its tab.
    pub fn auto_state(&self) -> String {
        let a = &self.chat.auto;
        let more = match (a.waits(), a.tokens) {
            (Some(left), _) => format!(", goes on in {}", autorun::time(left)),
            _ if a.stands() => ", waits for Continue".into(),
            (_, Some(now)) => format!(", {} of {}", autorun::short(now), autorun::short(a.limit())),
            _ => String::new(),
        };
        format!("{}{more}", a.mode.name())
    }

    /// Conversations at work, or going on by themselves later.
    pub fn working(&self) -> usize {
        std::iter::once(&self.chat).chain(self.parked.iter().map(|p| &p.chat)).filter(|c| !c.ended && !c.idle()).count()
    }

    /// Says something to a conversation without the owner: to this one, or else to that on screen. An open question to the owner would
    /// hold it up, so it is closed. False: it can't hear it now.
    pub fn tell_by_itself(&mut self, session: &str, text: &str) -> bool {
        let parked = self.parked.iter().position(|p| p.chat.session_id.as_deref() == Some(session));
        let (chat, runs, generation) = match parked {
            Some(i) => {
                let p = &mut self.parked[i];
                (&mut p.chat, p.session.is_some() && !p.coming_back, p.generation)
            }
            None => (&mut self.chat, self.session.is_some() && !self.coming_back, self.generation),
        };
        // Not at 95 percent, as for extra work: closing a game must still get through.
        let now = crate::timed::now();
        let empty = chat.limits.iter().any(|l| l.used >= 1.0 && l.resets.is_none_or(|at| at > now));
        if !runs || self.switching.is_some() || chat.ended || empty {
            return false;
        }
        let what = match chat.asks.iter().find(|a| a.tool == "AskUserQuestion").cloned() {
            Some(ask) => {
                chat.answered(&ask.request_id);
                Do::Reply(text.to_owned(), claude_link::request::deny(&ask, crate::autorun::CLOSED))
            }
            None => Do::Send(text.to_owned()),
        };
        chat.busy = true;
        self.act(generation, what);
        true
    }

    /// Does what the auto mode of this conversation wants, on screen or not.
    fn act(&mut self, generation: u64, what: Do) {
        let parked = self.parked.iter().position(|p| p.generation == generation);
        match what {
            Do::Send(text) => {
                let session = parked.map_or(self.session.as_ref(), |i| self.parked[i].session.as_ref());
                session.inspect(|s| s.say(&text));
            }
            Do::Reply(why, reply) => {
                let session = parked.map_or(self.session.as_ref(), |i| self.parked[i].session.as_ref());
                session.inspect(|s| {
                    s.say(&why);
                    s.send(reply);
                });
            }
        }
    }

    fn receive(&mut self) {
        self.begin_now();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::MoreRoom(folder) => {
                    let folder = folder.to_string_lossy().into_owned();
                    let mut mine = self.mine.clone();
                    if !mine.options.folders.contains(&folder) {
                        mine.options.folders.push(folder);
                        self.choose(mine);
                    }
                }
                Msg::Worktree(Ok(folder)) => self.wants_folder = Some(folder),
                Msg::Found(id, hit) => {
                    if let Some(find) = &mut self.find {
                        find.take(id, hit);
                    }
                }
                Msg::Worktree(Err(e)) => self.chat.note(format!("There is no new worktree: {e}"), true),
                Msg::Claude(g, event) if g == self.generation => self.event(*event),
                Msg::Claude(g, event) if self.parked.iter().any(|p| p.generation == g) => {
                    let (wanted, turn_end) = (self.start.notify.wants(&event), matches!(*event, Event::TurnEnd(_)));
                    let parked = self.parked.iter_mut().find(|p| p.generation == g);
                    if let Some(p) = &parked {
                        self.results.extend(result_of(&p.chat, &event));
                        self.requests.extend(request_of(&p.chat, &event).filter(|_| self.may_ask));
                    }
                    let (what, stopped) = parked.map_or((None, true), |p| (p.apply(*event), p.chat.stopped()));
                    let goes_on = what.is_some();
                    if let Some(p) = self.parked.iter_mut().find(|p| p.generation == g) {
                        p.news |= turn_end && !goes_on;
                    }
                    if let Some(what) = what {
                        self.act(g, what);
                    }
                    self.alert |= wanted && !goes_on && (stopped || !turn_end);
                    if turn_end {
                        self.news |= !goes_on;
                        self.list_sessions();
                    }
                }
                Msg::Attached(g, a) => match *a {
                    Ok(a) => self.taken_back(g, a),
                    Err(e) if g == self.generation => {
                        self.new_chat();
                        self.chat.note(format!("The conversation could not be taken back: {e}"), true);
                    }
                    Err(_) => {}
                },
                Msg::Loaded(g, id, chat) if g == self.generation => {
                    self.opening = None;
                    self.heights.clear();
                    match chat {
                        Ok(chat) => {
                            self.chat = Chat { busy: false, session_id: Some(id.clone()), ..*chat };
                            self.chat.read_pause();
                            self.wants_in(self.chat.task).tune(&mut self.chat.auto);
                            self.chat.auto.reopened = true;
                            self.launch(Some(id));
                            if std::mem::take(&mut self.start.went_over)
                                && self.chat.was_at_work()
                                && self.chat.auto.waits().is_none()
                                && let Some(s) = &self.session
                            {
                                s.say(&self.chat.auto.went_over());
                            }
                        }
                        Err(e) => self.chat.note(format!("Could not read the session: {e}"), true),
                    }
                }
                Msg::Waits(generation, id, chat) => {
                    self.reading.retain(|r| *r != id);
                    // The owner may have opened it meanwhile.
                    let open = self.opening.as_ref() == Some(&id) || self.has(&id);
                    let chat = match chat {
                        Ok(chat) if !open => chat,
                        Ok(_) => continue,
                        Err(e) => {
                            let now = timed::now();
                            for m in self.timed.iter_mut().filter(|m| m.to.as_ref() == Some(&id) && m.at <= now) {
                                m.problem = Some(format!("Its conversation could not be read: {e}"));
                            }
                            continue;
                        }
                    };
                    let mut chat = Chat { busy: false, session_id: Some(id), ..*chat };
                    chat.read_pause();
                    chat.task = self.task_of(chat.session_id.as_deref());
                    self.wants_in(chat.task).tune(&mut chat.auto);
                    chat.auto.reopened = true;
                    let exe = self.start.exe.clone();
                    let place = self.new_place();
                    self.parked.push(Parked { generation, exe, chat, place, ..Parked::default() });
                }
                Msg::Moved(g, command) if g == self.generation => self.start_tab(command.as_deref()),
                Msg::Back(g, id, ended) if g == self.generation => self.back(id, ended),
                Msg::Switched(g) if g == self.generation => self.switched(),
                Msg::Rewound(g, index, to) if g == self.generation => self.rewound(index, to),
                Msg::Older(g, older) if g == self.generation => self.older_there(older),
                Msg::Claude(..)
                | Msg::Loaded(..)
                | Msg::Moved(..)
                | Msg::Back(..)
                | Msg::Switched(..)
                | Msg::Rewound(..)
                | Msg::Older(..) => {}
                Msg::Changes(cwd, files) => {
                    if let Some(c) = self.changes.as_mut().filter(|_| cwd == self.start.cwd) {
                        c.fill(files);
                    }
                }
                Msg::Known(known) => {
                    if let Ok(k) = &known {
                        self.skills.clone_from(&k.skills);
                    }
                    if let Some(page) = &mut self.page {
                        page.known = Some(known);
                    }
                }
                Msg::Advice(advice) => {
                    if let Some(page) = &mut self.page {
                        page.asking = false;
                        page.advice = Some(advice);
                    }
                }
                Msg::Servers(cwd, list) => {
                    // The conversation on screen may have answered meanwhile, and it knows better.
                    if let Some(page) = self.page.as_mut().filter(|p| cwd == self.start.cwd && !p.servers.live) {
                        page.servers.fill(list);
                    }
                }
                Msg::Heard(id, heard) => self.heard(id, heard),
                Msg::Shell(id, output) => {
                    self.read_changes();
                    self.shell.take_if(|s| s.0 == id);
                    self.chat.shell_done(id, output);
                }
                Msg::Sessions(cwd, list) if cwd == self.start.cwd => {
                    self.sessions = list;
                    self.everywhere_read = false;
                }
                Msg::Everywhere(list) => self.everywhere = list,
                Msg::Sessions(..) => {}
                Msg::Modes(modes) => self.modes = modes,
                Msg::Todos(open, ended, list) => {
                    self.todos = list;
                    self.todos_ended = ended;
                    self.todos_read = (open == self.open_now).then(|| (Instant::now(), false));
                }
                Msg::Listed(why, done) => {
                    match done {
                        Ok(true) => self.todos_note = None,
                        // Only who has clicked wants to know. And the look at the start may end after that click.
                        Ok(false) if why != todos::Why::Update => {}
                        Ok(false) => self.todos_note = Some(("Nothing had to be changed".into(), false)),
                        Err(e) => self.todos_note = Some((format!("The list could not be written: {e}"), true)),
                    }
                }
                Msg::Queue(queue) => (self.queue, self.queue_reads) = (queue, false),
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
        if self.coming_back {
            return self.told_before(event);
        }
        let wanted = self.start.notify.wants(&event);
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
            Event::Reply { request_id, result: Ok(v) }
                if self.rules_id.as_ref().is_some_and(|(g, id)| *g == self.generation && id == request_id) =>
            {
                self.rules_id = None;
                self.rules_answer(v);
            }
            Event::Reply { request_id, result }
                if self.servers_id.as_ref().is_some_and(|(g, id, _)| *g == self.generation && id == request_id) =>
            {
                if let Some(page) = &mut self.page {
                    page.servers.fill(result.as_ref().map(servers::read).map_err(Clone::clone));
                }
            }
            // How it went is in the next list.
            Event::Reply { request_id, .. }
                if self.reconnects.iter().any(|(g, id)| *g == self.generation && id == request_id) =>
            {
                self.reconnects.clear();
                self.ask_servers();
            }
            Event::Reply { request_id, result }
                if self.rewind.as_ref().is_some_and(|r| r.request.as_ref() == Some(request_id)) =>
            {
                self.files_answer(result);
            }
            Event::Reply { request_id, result: Err(e) } if request_id.starts_with("hud-") && !is_remote(request_id) => {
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
            self.todos_due = Some(todos::Why::Fresh);
        }
        if matches!(&event, Event::System { subtype, .. } if subtype == "compact_boundary") {
            self.todos_due.get_or_insert(todos::Why::Update);
        }
        // The app sees by itself that a line is gone, but not that what stands there now is something else.
        if matches!(&event, Event::User { blocks, .. } if blocks.iter().any(|b| matches!(b, claude_link::Block::Text(t) if todos::tidies(t))))
        {
            self.tidying = true;
        } else if turn_end && std::mem::take(&mut self.tidying) {
            self.todos_due.get_or_insert(todos::Why::Update);
        }
        // A TODO that Claude has removed goes at once, not with the next look.
        self.todos_touched |= turn_end
            || matches!(&event, Event::User { blocks, .. } if blocks.iter().any(|b| matches!(b, claude_link::Block::ToolResult(_))));
        let moment = Moment::of(&event);
        self.results.extend(result_of(&self.chat, &event));
        self.requests.extend(request_of(&self.chat, &event).filter(|_| self.may_ask));
        self.chat.apply(event);
        // Only with a process there is somebody to tell.
        let what = self.session.is_some().then(|| self.chat.steer(&moment)).flatten();
        let goes_on = what.is_some();
        // Work in the background wakes Claude again: the sign comes when all of it has stopped.
        self.alert |= wanted && !goes_on && (self.chat.stopped() || !turn_end);
        if self.chat.busy {
            self.rewind = None; // Claude began a turn by itself
        }
        if turn_end {
            self.news |= !goes_on;
            self.news_here |= !goes_on;
            self.context_id = self.session.as_ref().map(|s| s.control("get_context_usage", json!({})));
            self.list_sessions();
            self.read_changes();
        }
        if let Some(what) = what {
            self.act(self.generation, what);
        }
    }

    /// Said while no window was there: only to show.
    fn told_before(&mut self, event: Event) {
        match event {
            Event::CaughtUp { busy } => {
                self.coming_back = false;
                caught_up(&mut self.chat, busy, &self.base);
                self.wants_in(self.chat.task).tune(&mut self.chat.auto);
                self.context_id = self.session.as_ref().map(|s| s.control("get_context_usage", json!({})));
                self.list_sessions();
            }
            Event::Reply { request_id, result: Ok(v) } if request_id == "hud-0" => {
                if self.chat.mode.is_none() {
                    self.chat.mode = v["current_permission_mode"].as_str().map(str::to_owned);
                }
                self.info = v;
            }
            event => {
                let dropped = matches!(&event, Event::Unknown(v) if v["type"] == claude_link::keep::DROPPED);
                self.chat.apply(event);
                if dropped {
                    self.renumbered();
                }
            }
        }
    }

    /// Commands that Claude says work only in the terminal.
    pub fn terminal_commands(&self) -> &[String] {
        match self.chat.terminal_commands.as_slice() {
            [] => &self.start.terminal_commands,
            now => now,
        }
    }

    /// The settings that count here: the project's own, then the defaults of the app.
    pub fn wants(&self) -> Choices {
        let mut all = self.mine.over(&self.start.defaults);
        if self.start.model.is_some() {
            all.model.clone_from(&self.start.model);
        }
        all
    }

    /// The same in one conversation: `task` is that of somebody else which it does.
    fn wants_in(&self, task: Option<u64>) -> Choices {
        if task.is_some() { self.wants().for_another() } else { self.wants() }
    }

    fn task_of(&self, id: Option<&str>) -> Option<u64> {
        self.for_others.get(id?).copied()
    }

    /// Conversations that do a task of somebody else are known by their number once Claude has told it, and those that come
    /// back by the list of them.
    fn keep_tasks(&mut self) {
        let mut new = Vec::new();
        for chat in std::iter::once(&mut self.chat).chain(self.parked.iter_mut().map(|p| &mut p.chat)) {
            let Some(id) = &chat.session_id else { continue };
            match (chat.task, self.for_others.get(id)) {
                (Some(task), None) => new.push((id.clone(), task)),
                (None, Some(task)) => chat.task = Some(*task),
                _ => {}
            }
        }
        for (id, task) in new {
            if let Err(e) = self.start.store.keep_for_another(&id, task) {
                let text = format!(
                    "After a restart Claude may ask less in this conversation, which came through Secure Chat: {e}"
                );
                self.chat.note(text, true);
            }
            self.for_others.insert(id, task);
        }
    }

    /// What the tab and the phone call it.
    pub fn name(&self) -> String {
        settings::full_name(self.mine.name.as_deref(), self.mine.titled, name_of(&self.start.cwd))
    }

    /// New settings for this project. They count at once, also in conversations that are open.
    pub fn choose(&mut self, mine: Choices) {
        let was = self.wants();
        let kept = self.start.store.change_project(&self.start.cwd, &self.mine, &mine);
        let mine = kept.unwrap_or_else(|e| {
            self.chat.note(format!("The settings of this project could not be saved: {e}"), true);
            mine
        });
        if mine.model != self.mine.model {
            self.start.model = None;
        }
        self.mine = mine;
        self.apply(&was);
    }

    /// A rule that Claude does not take protects nothing, so that is said aloud.
    fn rules_answer(&mut self, settings: &Value) {
        let Some(gone) = self.wants_in(self.chat.task).rules.dropped(settings) else {
            return self.chat.note("Claude does not say which permission rules it took. They may not count.", true);
        };
        if !gone.is_empty() && gone != self.refused_rules {
            let text = format!("Claude can't read these permission rules, so they do nothing: {}", gone.join(", "));
            self.chat.note(text, true);
        }
        self.refused_rules = gone;
    }

    /// Tells every running Claude of this project what is different from `was`.
    fn apply(&mut self, was: &Choices) {
        let now = self.wants();
        let skills = now.skill_changes(was, &self.skills);
        let here = self.session.iter().map(|s| (s, self.chat.task));
        for (s, task) in here.chain(self.parked.iter().filter_map(|p| Some((p.session.as_ref()?, p.chat.task)))) {
            if now.model != was.model {
                s.set_model(now.model.as_deref().unwrap_or("default"));
            }
            if now.effort != was.effort {
                s.control("apply_flag_settings", json!({"settings": {"effortLevel": now.effort}}));
            }
            if now.mode != was.mode && task.is_none() {
                s.set_permission_mode(now.mode.as_deref().unwrap_or(MODE));
            }
            if now.remote != was.remote {
                let on = now.remote.unwrap_or(self.start.remote);
                s.remote(on.then(|| self.name()).as_deref());
            }
            if let Some(skills) = &skills {
                s.control("apply_flag_settings", json!({"settings": skills}));
            }
        }
        // Claude also keeps it as the title of the conversation, so those behind it keep their own.
        if (&now.name, now.titled) != (&was.name, was.titled)
            && now.remote == was.remote
            && now.remote.unwrap_or(self.start.remote)
            && let Some(s) = &self.session
        {
            s.rename(&self.name());
            // No second session on the phone; the keeper repeats it for a Claude that it starts.
            s.remote(Some(&self.name()));
        }
        if now.rules != was.rules {
            for p in &self.parked {
                p.session.iter().for_each(|s| drop(give_rules(s, &self.wants_in(p.chat.task).rules)));
            }
            let rules = self.wants_in(self.chat.task).rules;
            self.rules_id = self.session.as_ref().map(|s| (self.generation, give_rules(s, &rules)));
        }
        if now.options != was.options || now.off() != was.off() {
            // Claude takes them only when it starts. One that has ended does so with the next message.
            self.outdated |= self.session.is_some() && !self.chat.ended;
            // As if they ran in another version: they start again once they are on screen.
            self.parked.iter_mut().for_each(|p| p.exe = PathBuf::new());
        }
        if now.assets != was.assets && self.start.studio.is_some() {
            self.new_tools();
        }
        if self.session.is_none() && now.mode != was.mode && self.chat.task.is_none() {
            self.chat.mode.clone_from(&now.mode);
        }
        let strict = now.for_another();
        let of = |task: Option<u64>| if task.is_some() { &strict } else { &now };
        of(self.chat.task).tune(&mut self.chat.auto);
        self.parked.iter_mut().for_each(|p| of(p.chat.task).tune(&mut p.chat.auto));
        if now.detail != was.detail {
            self.show_detail(now.detail.unwrap_or_default());
        }
        // Claude names its commands only when it starts.
        if skills.is_some()
            && let Some(commands) = self.info.get_mut("commands").and_then(Value::as_array_mut)
        {
            let skill = |c: &Value| self.skills.iter().find(|s| c["name"] == s.name.as_str());
            let off = |c: &Value| c["name"].as_str().is_some_and(|name| !now.has(name));
            commands.retain(|c| skill(c).map_or_else(|| !off(c), |s| now.on(s)));
            for s in self.skills.iter().filter(|s| now.on(s)) {
                if !commands.iter().any(|c| c["name"] == s.name.as_str()) {
                    commands.push(json!({"name": s.name, "description": s.about, "argumentHint": ""}));
                }
            }
        }
    }

    fn set_model(&mut self, value: String) {
        self.choose(Choices { model: Some(value), ..self.mine.clone() });
    }

    fn set_effort(&mut self, level: String) {
        self.choose(Choices { effort: Some(level), ..self.mine.clone() });
    }

    /// The settings of this project are on screen, or not any more.
    pub fn show_page(&mut self, on: bool) {
        if !on {
            self.page = None;
        } else if self.page.is_none() {
            let looked = checks::Looked::at(&self.start.store, &self.start.cwd);
            self.page = Some(Page::of(looked));
            self.read_known();
        }
    }

    fn read_known(&self) {
        let (exe, cwd) = (self.start.exe.clone(), self.start.cwd.clone());
        self.background(move || Msg::Known(settings::look(&exe, &cwd)));
    }

    /// The conversation on screen says how its servers are doing. Without one, a Claude of its own is asked.
    fn ask_servers(&mut self) {
        let Some(page) = self.page.as_mut().filter(|_| self.switching.is_none()) else { return };
        page.servers.asking = true;
        let session = self.session.as_ref().filter(|_| !self.chat.ended);
        page.servers.live = session.is_some();
        if let Some(s) = session {
            self.servers_id = Some((self.generation, s.control("mcp_status", json!({})), Instant::now()));
            return;
        }
        let (exe, cwd, tools) = (self.start.exe.clone(), self.start.cwd.clone(), self.given_tools(None));
        self.background(move || {
            let list = settings::look_servers(&exe, &cwd, tools.as_deref());
            Msg::Servers(cwd, list)
        });
    }

    /// While the list is on screen: servers that are still connecting, and a Claude that has started again.
    fn watch_servers(&mut self) {
        const PAUSE: Duration = Duration::from_secs(1);
        // Claude is starting again just now.
        if self.switching.is_some() {
            return;
        }
        let Some(page) = self.page.as_ref().filter(|p| p.servers.seen && p.servers.live) else { return };
        let Some((generation, _, asked)) = &self.servers_id else { return };
        let other = *generation != self.generation || self.session.is_none() || self.chat.ended;
        let late = page.servers.asking && asked.elapsed() > 10 * PAUSE;
        if other || late || page.servers.pending() && !page.servers.asking && asked.elapsed() > PAUSE {
            self.ask_servers();
        } else if page.servers.pending() {
            self.ctx.request_repaint_after(PAUSE);
        }
    }

    /// The settings of this project. `draw` gets what is chosen here and the defaults of the app. `true`: they are to be closed, for
    /// Claude's own screen is open now.
    pub fn settings(
        &mut self,
        ui: &mut Ui,
        draw: impl FnOnce(&mut Ui, &mut Page, &mut Choices, &Choices) -> Option<settings::Click>,
    ) -> bool {
        let Some(mut page) = self.page.take() else { return false };
        let (mut look, mut close) = (false, false);
        let mut mine = self.mine.clone();
        // Rules are typed by hand and may protect something: they go one by one.
        let plain = Choices {
            rules: mine.rules.clone(),
            admin: mine.admin,
            name: mine.name.clone(),
            titled: mine.titled,
            ..Choices::default()
        };
        let button = ui.add_enabled(mine != plain, egui::Button::new("Use the app's defaults"));
        if button.on_hover_text("For all of this project. Its permission rules stay").clicked() {
            mine = plain;
        }
        ui.add_space(4.0);
        page.servers.seen = false;
        page.assets = self.start.studio.is_some();
        page.refused.clone_from(&self.refused_rules);
        let click = draw(ui, &mut page, &mut mine, &self.start.defaults);
        match click {
            Some(settings::Click::Look) => {
                page.known = None;
                self.read_known();
            }
            Some(settings::Click::Advise) => {
                let skills = page.known.iter().flatten().flat_map(|k| k.skills.clone()).collect::<Vec<_>>();
                page.asking = true;
                page.advice = None;
                let (exe, cwd) = (self.start.exe.clone(), self.start.cwd.clone());
                self.background(move || Msg::Advice(settings::advise(&exe, &cwd, &skills)));
            }
            Some(settings::Click::Rules) => {
                self.open_tab(Some("/permissions".into()));
                close = true;
            }
            Some(settings::Click::Servers(Ask::Tab)) => {
                self.open_tab(Some("/mcp".into()));
                close = true;
            }
            Some(settings::Click::Servers(Ask::Reconnect(name))) => {
                if let Some(s) = &self.session {
                    let id = s.control("mcp_reconnect", json!({"serverName": name}));
                    self.reconnects.push((self.generation, id));
                    page.servers.connecting(&name);
                }
            }
            Some(settings::Click::Servers(Ask::Look)) => look = true,
            None => {}
        }
        self.page = Some(page);
        if look {
            self.ask_servers();
        }
        self.watch_servers();
        if mine != self.mine {
            self.choose(mine);
        }
        close
    }

    fn commands(&mut self, ui: &mut Ui) {
        if !self.start.commands || !matches!(self.tab, Tab::Closed) {
            return;
        }
        let terminal = self.terminal_commands().to_vec();
        let action = Panel::right("commands")
            .default_size(290.0)
            .size_range(180.0..=520.0)
            .show(ui, |ui| {
                let draft = &mut self.draft_options;
                commands::panel(ui, &self.info, &terminal, &mut self.command_search, &self.mine.options, draft)
            })
            .inner;
        match action {
            Some(Action::Run(text)) => self.say(text),
            Some(Action::Start(options::Click::Set(options))) => self.choose(Choices { options, ..self.mine.clone() }),
            Some(Action::Start(options::Click::Folder)) => {
                let (tx, ctx, from) = (self.tx.clone(), self.ctx.clone(), self.start.cwd.clone());
                thread::spawn(move || {
                    if let Some(folder) = rfd::FileDialog::new().set_directory(from).pick_folder() {
                        let _ = tx.send(Msg::MoreRoom(folder));
                        ctx.request_repaint();
                    }
                });
            }
            Some(Action::Start(options::Click::Worktree(name))) => {
                let cwd = self.start.cwd.clone();
                self.background(move || Msg::Worktree(options::worktree(&cwd, &name)));
            }
            Some(Action::Terminal(text)) if text == "/diff" => self.toggle_changes(),
            Some(Action::Terminal(text)) if text == "/permissions" => self.wants_rules = true,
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

    /// What the owner sends. It waits until Claude is idle if it would reach Claude in the middle of its work, unless that is
    /// switched off.
    fn owner_says(&mut self, text: String, pictures: Vec<Picture>) {
        if self.start.no_idle_send || self.app_only(&text) || !self.would_interrupt() {
            return self.tell(text, pictures);
        }
        let pictures = pictures.into_iter().map(|p| p.data).collect();
        self.when_idle(Timed { text, pictures, ..Timed::default() });
        self.queued = Some(Instant::now());
    }

    /// What makes an item of the TODO list say "Queued": messages that wait, and the "Tidy" ones a Claude is at work on.
    fn queued_todos(&self) -> Vec<&str> {
        let waiting = self.timed.iter().filter(|m| m.idle).map(|m| &m.text);
        let chats = std::iter::once(&self.chat).chain(self.parked.iter().map(|p| &p.chat));
        waiting.chain(chats.flat_map(|c| &c.tidies)).map(String::as_str).collect()
    }

    /// The first message of this conversation that waits for Claude to be idle.
    fn next_idle(&self) -> Option<&Timed> {
        self.timed.iter().find(|m| m.idle && m.here == Some(self.generation) && m.problem.is_none())
    }

    /// Enter on the empty field: that message goes now, also in the middle of Claude's work.
    fn send_next_now(&mut self) {
        let Some(m) = self.next_idle().cloned() else { return };
        if self.send_one(&m) {
            self.keep_timed();
            if !self.chat.waiting.is_empty() {
                self.session.as_ref().map(Session::send_now);
            }
        }
    }

    /// Sends a message that waits, and takes it off the list if it went. Gives whether it did.
    fn send_one(&mut self, m: &Timed) -> bool {
        match self.send_timed(m) {
            Ok(false) => false,
            Ok(true) => {
                // The next one waits until this one is done.
                self.at_rest.retain(|at, _| Some(at.0) != m.here);
                self.moved.extend(m.of.map(|of| (of, true)));
                self.timed.retain(|t| t.id != m.id);
                true
            }
            Err(why) => {
                self.alert = true;
                self.timed.iter_mut().filter(|t| t.id == m.id).for_each(|t| t.problem = Some(why.clone()));
                false
            }
        }
    }

    /// Claude is at work or has a question open, or something waits for it already: that stays first.
    fn would_interrupt(&self) -> bool {
        let chat = &self.chat;
        chat.busy && !chat.ended && self.session.is_some()
            || !chat.asks.is_empty()
            || !chat.waiting.is_empty()
            || self.timed.iter().any(|m| m.idle && m.here == Some(self.generation) && m.problem.is_none())
    }

    /// These do something in the app or its terminal, and Claude never hears of them.
    fn app_only(&self, text: &str) -> bool {
        text.strip_prefix('!').is_some_and(|c| !c.trim().is_empty())
            || ["/diff", "/permissions"].contains(&text)
            || command_of(text).is_some_and(|c| self.in_terminal_only(c))
    }

    fn tell(&mut self, text: String, pictures: Vec<Picture>) {
        if self.coming_back {
            // It takes a moment. The words stay where they were.
            self.input = text;
            self.pictures.extend(pictures);
            return;
        }
        if let Some(command) = text.strip_prefix('!').map(str::trim).filter(|c| !c.is_empty()) {
            self.pictures.extend(pictures);
            return self.run(command.to_owned());
        }
        if text == "/diff" {
            self.pictures.extend(pictures);
            return self.toggle_changes();
        }
        if text == "/permissions" {
            self.pictures.extend(pictures);
            self.wants_rules = true;
            return;
        }
        if command_of(&text).is_some_and(|c| self.in_terminal_only(c)) {
            self.pictures = pictures;
            self.open_tab(Some(text));
            return;
        }
        self.to_end = true;
        self.away = None;
        let waits = self.chat.busy && !self.chat.ended && self.session.is_some() && self.switching.is_none();
        if self.switching.is_none() && (self.chat.ended || self.session.is_none()) {
            // Claude has ended: go on in a new process.
            self.chat.ended = false;
            self.launch(self.chat.session_id.clone());
            if self.session.is_none() || self.chat.ended {
                // Nobody to tell it to. The words stay where they were; a clicked command leaves a draft alone.
                if self.input.is_empty() {
                    self.input = text;
                }
                self.pictures.extend(pictures);
                return;
            }
        }
        self.rewind = None;
        let (first, command) = (self.chat.items.is_empty(), command_of(&text).is_some());
        if todos::tidies(&text) {
            self.chat.tidies.push(text.clone());
        }
        let message = compose(&mut self.chat, text, pictures, waits);
        if waits {
            self.queued = Some(Instant::now());
        }
        if let Some(waiting) = &mut self.switching {
            waiting.push(message);
            return;
        }
        if let Some(s) = &self.session {
            s.send(message);
            // Not before: a chat with something in it no longer shows its welcome.
            if first
                && !waits
                && !command
                && let Some(large) = checks::sizes(&self.start.store, &self.start.cwd, &self.wants().checks)
            {
                self.chat.note(large, false);
            }
        }
    }

    /// A command that `claude -p` does not have.
    fn in_terminal_only(&self, command: &str) -> bool {
        let reported = || self.info["commands"].as_array().is_some_and(|all| all.iter().any(|r| r["name"] == command));
        self.terminal_commands().iter().any(|t| t == command) || commands::is_screen(command) && !reported()
    }

    /// What is in the message field gets its time.
    fn set_timer(&mut self, text: String) {
        let Some(timing) = &mut self.timing else { return };
        let Some(at) = timed::when(&timing.time, timed::now()) else {
            timing.problem = Some(timed::NO_TIME.into());
            timing.focus = true;
            return;
        };
        if self.app_only(&text) {
            let why = "Only what goes to Claude can wait for a time, not a command that the app or the terminal runs";
            self.timing.iter_mut().for_each(|t| t.problem = Some(why.into()));
            return;
        }
        self.timing = None;
        self.input.clear();
        self.want_focus = true;
        self.timed_id += 1;
        self.timed.push(Timed {
            id: self.timed_id,
            at,
            text,
            pictures: std::mem::take(&mut self.pictures).into_iter().map(|p| p.data).collect(),
            to: self.opening.clone().or_else(|| self.chat.session_id.clone()),
            title: if self.chat.items.is_empty() { String::new() } else { self.chat.title() },
            here: Some(self.generation),
            ..Timed::default()
        });
        self.keep_timed();
    }

    /// A task of somebody else for the conversation on screen, as if the owner had written it there "When idle". What they are
    /// writing stays.
    pub fn take_in(&mut self, task: &crate::secure::Task) {
        self.when_idle(Timed {
            text: task.text.clone(),
            of: Some(task.key),
            about: task.about.clone(),
            ends: Some(task.ends),
            ..Timed::default()
        });
    }

    /// For the conversation on screen, once its Claude is idle.
    pub(crate) fn when_idle(&mut self, m: Timed) {
        self.timed_id += 1;
        self.timed.push(Timed {
            id: self.timed_id,
            at: timed::now(),
            idle: true,
            to: self.opening.clone().or_else(|| self.chat.session_id.clone()),
            title: if self.chat.items.is_empty() { String::new() } else { self.chat.title() },
            here: Some(self.generation),
            ..m
        });
        self.timed_tried = None;
        self.keep_timed();
        self.ctx.request_repaint();
    }

    fn keep_timed(&mut self) {
        timed::sort(&mut self.timed);
        if let Err(e) = timed::write(&self.start.store, &self.start.cwd, &self.timed) {
            self.chat.note(format!("The timed messages could not be saved: {e}"), true);
        }
    }

    /// What came through Secure Chat and has had its day.
    pub fn fade_timed(&mut self, now: u64) {
        let was = self.timed.len();
        self.timed.retain(|m| !m.is_over(now));
        if was != self.timed.len() {
            self.keep_timed();
        }
    }

    /// So many wait for their time, and closing would keep them from being sent.
    pub fn waits_for_time(&self) -> usize {
        self.timed.iter().filter(|m| m.problem.is_none()).count()
    }

    /// How many questions the Claudes of this project keep for later.
    pub fn questions(&self) -> usize {
        self.chat.auto.saved().len() + self.parked.iter().map(|p| p.chat.auto.saved().len()).sum::<usize>()
    }

    fn timed_list(&mut self, ui: &mut Ui) {
        let click = timed::list(ui, &self.timed, self.generation);
        if let Some(timed::Click::Move(id, up)) = click {
            timed::shift(&mut self.timed, id, up);
            self.keep_timed();
            return;
        }
        let Some(timed::Click::Now(id) | timed::Click::Edit(id) | timed::Click::Delete(id)) = click else { return };
        let Some(i) = self.timed.iter().position(|m| m.id == id) else { return };
        if let Some(timed::Click::Now(_)) = click {
            (self.timed[i].at, self.timed[i].idle, self.timed[i].problem) = (timed::now(), false, None);
            self.timed_tried = None;
            self.ctx.request_repaint();
        } else {
            let m = self.timed.remove(i);
            self.moved.extend(m.of.map(|of| (of, false)));
            if let Some(timed::Click::Edit(_)) = click {
                let now = timed::now();
                let time = if m.at > now { timed::written(m.at, now) } else { String::new() };
                // A "When idle" message is a message like any other again: Enter sends it as one.
                self.timing = (!m.idle).then(|| Choosing { time, ..Choosing::default() });
                self.chat.given_back.push((m.text, m.pictures));
            }
            self.want_focus = true;
        }
        self.keep_timed();
    }

    /// Sends the messages whose time has come, each into its conversation, on screen or not.
    fn keep_time(&mut self) {
        const AGAIN: Duration = Duration::from_secs(1);
        if self.timed.is_empty() {
            return;
        }
        // A conversation gets its id with its first message, and another one with `/clear`.
        let mut changed = false;
        for m in &mut self.timed {
            let here = std::iter::once((self.generation, &self.chat));
            let open: Vec<_> = here.chain(self.parked.iter().map(|p| (p.generation, &p.chat))).collect();
            let same = open.iter().find(|o| Some(o.0) == m.here);
            let same = same.or_else(|| open.iter().find(|o| m.to.is_some() && o.1.session_id == m.to));
            m.here = same.map(|o| o.0);
            if let Some((_, chat)) = same
                && chat.session_id.is_some()
                && chat.session_id != m.to
            {
                (m.to, m.title) = (chat.session_id.clone(), chat.title());
                changed = true;
            }
        }
        self.see_rest();
        let now = timed::now();
        for m in self.timed.iter_mut().filter(|m| !m.idle && m.at + timed::LATE < now) {
            let why = "The app was closed, the computer slept or the conversation was not free when its time came";
            m.problem.get_or_insert_with(|| why.into());
        }
        let next = self.timed.iter().filter(|m| m.problem.is_none()).map(|m| if m.idle { now } else { m.at }).min();
        if let Some(left) = next.map(|at| at.saturating_sub(now)).filter(|left| *left > 0) {
            // Not in one go: the computer may sleep in between.
            self.ctx.request_repaint_after(Duration::from_secs(left.min(60)));
        } else if next.is_some() {
            self.ctx.request_repaint_after(AGAIN);
            if self.timed_tried.is_none_or(|at| at.elapsed() >= AGAIN) {
                self.timed_tried = Some(Instant::now());
                let due = self.timed.iter().filter(|m| m.at <= now && m.problem.is_none()).cloned();
                for m in due.collect::<Vec<_>>() {
                    if m.idle && !self.rests_for(&m) {
                        continue;
                    }
                    changed |= self.send_one(&m);
                }
            }
        }
        if changed {
            self.keep_timed();
        }
    }

    /// Notes since when nothing goes on where a message waits for that.
    fn see_rest(&mut self) {
        let wanted = self.timed.iter().filter(|m| m.idle).filter_map(|m| Some((m.here?, m.of.is_some())));
        let rests = |(at, secure): &(u64, bool)| {
            let here = std::iter::once((self.generation, &self.chat));
            let mut open = here.chain(self.parked.iter().map(|p| (p.generation, &p.chat)));
            open.any(|o| o.0 == *at && (o.1.free_for_message() || *secure && o.1.free_to_ask()))
        };
        let rests: Vec<_> = wanted.filter(rests).collect();
        self.at_rest.retain(|g, _| rests.contains(g));
        for g in rests {
            self.at_rest.entry(g).or_insert_with(Instant::now);
        }
    }

    /// Long enough, so that it is no gap between two steps. A conversation that is not open has to be opened first.
    fn rests_for(&self, m: &Timed) -> bool {
        const REST: Duration = Duration::from_secs(10);
        let since = |here| self.at_rest.get(&(here, m.of.is_some()));
        m.here.is_none_or(|here| since(here).is_some_and(|since| since.elapsed() >= REST))
    }

    /// `false`: not yet, its conversation is on its way.
    fn send_timed(&mut self, m: &Timed) -> Result<bool, String> {
        let pictures = |ctx: &egui::Context| m.pictures.iter().filter_map(|p| Picture::again(ctx, p.clone())).collect();
        if m.here == Some(self.generation) {
            if self.coming_back || self.opening.is_some() || !matches!(self.tab, Tab::Closed) {
                return Ok(false);
            }
            // The owner may be writing something else or reading further up.
            let draft = (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures));
            let (away, to_end) = (self.away.take(), self.to_end);
            self.tell(m.text.clone(), pictures(&self.ctx));
            // What could not be sent is back in the field.
            let sent = self.input.is_empty() && self.pictures.is_empty();
            (self.input, self.pictures) = draft;
            (self.away, self.to_end) = (away, to_end);
            return if sent { Ok(true) } else { Err("Claude did not start".into()) };
        }
        let at = match (m.here.and_then(|g| self.parked.iter().position(|p| p.generation == g)), &m.to) {
            (Some(at), _) => at,
            (None, Some(id)) => {
                // One whose process is still ending, or that is open elsewhere: two at once would mix up the file.
                if self.opening.as_ref() == Some(id) || self.reading.contains(id) || history::is_open(id) {
                    return Ok(false);
                }
                let file = history::file_of(&self.start.cwd, id).ok_or("Its conversation is gone")?;
                self.read_behind(id.clone(), file);
                return Ok(false);
            }
            (None, None) => {
                self.last_generation += 1;
                let place = self.new_place();
                let mut new = Parked { generation: self.last_generation, place, ..Parked::default() };
                self.wants().tune(&mut new.chat.auto);
                self.parked.push(new);
                self.parked.len() - 1
            }
        };
        let p = &self.parked[at];
        if p.coming_back {
            return Ok(false);
        }
        if p.session.is_none() || p.chat.ended {
            let (generation, id, mode) = (p.generation, p.chat.session_id.clone(), p.chat.mode.clone());
            let task = p.chat.task.or(self.task_of(id.as_deref()));
            let resume_at = p.resume_at.clone().filter(|_| id.is_some());
            let base = self.base_of(id.clone(), resume_at.clone());
            let session = match self.start_claude(generation, id, resume_at, mode, task) {
                Ok(session) => session,
                Err(e) => {
                    if self.parked[at].chat.items.is_empty() {
                        self.parked.remove(at);
                    }
                    return Err(no_start(&self.start.exe, &self.start.cwd, &e));
                }
            };
            let exe = self.start.exe.clone();
            let p = &mut self.parked[at];
            (p.base, p.exe, p.chat.ended) = (base, exe, false);
            p.chat.tasks.clear();
            let old = p.session.replace(session);
            self.end(old);
        }
        let pictures = pictures(&self.ctx);
        let p = &mut self.parked[at];
        let waits = p.chat.busy;
        let message = compose(&mut p.chat, m.text.clone(), pictures, waits);
        p.session.iter().for_each(|s| s.send(message.clone()));
        Ok(true)
    }

    fn run(&mut self, command: String) {
        if self.shell.is_some() {
            self.chat.note("A command is still running. Stop it first, or use the terminal (Ctrl+`).", true);
            self.input = format!("!{command}");
            return;
        }
        self.to_end = true;
        self.shells += 1;
        let (id, stop) = (self.shells, Arc::new(AtomicBool::new(false)));
        self.shell = Some((id, stop.clone()));
        self.chat.items.push(Item::Shell(Shell { id, command: command.clone(), output: None, sent: false }));
        if self.start.host.as_ref().is_some_and(|h| h.admin) {
            self.chat
                .note("Commands with ! run without admin rights. The terminal (Ctrl+`) and Claude have them.", false);
        }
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
                RichText::new("Drop it: a picture is sent along, any other file is mentioned").color(theme::accent()),
            );
        }
    }

    /// The pictures that go with the next message.
    /// Takes back what Claude has not read yet. It comes into the message field once Claude says that it was in time.
    fn take_back(&mut self, at: usize) {
        if let (Some(s), Some(w)) = (&self.session, self.chat.waiting.get_mut(at))
            && w.whole
            && w.back.is_none()
        {
            w.back = Some(s.take_back(&w.uuid));
        }
    }

    fn take_given_back(&mut self, ctx: &egui::Context) {
        // The phone that wanted it is gone: better here than nowhere.
        let late = |t: &mut (Instant, _, _)| t.0.elapsed() > Duration::from_secs(20);
        let left: Vec<_> = self.chat.to_phone.extract_if(.., late).collect();
        self.chat.given_back.extend(left.into_iter().map(|(_, text, pictures)| (text, pictures)));
        for (text, pictures) in std::mem::take(&mut self.chat.given_back).into_iter().rev() {
            self.cursor_to = Some(text.chars().count());
            let between = if self.input.is_empty() || text.is_empty() { "" } else { "\n" };
            self.input = format!("{text}{between}{}", self.input);
            self.pictures.extend(pictures.into_iter().filter_map(|p| Picture::again(ctx, p)));
            self.recalled = 0;
        }
    }

    /// What was sent, but not read yet: grey, above the message field.
    fn waiting(&mut self, ui: &mut Ui) {
        if self.chat.waiting.is_empty() {
            return;
        }
        let (mut edit, mut now) = (None, false);
        let asks = !self.chat.asks.is_empty();
        ScrollArea::vertical().id_salt("waiting").max_height(160.0).show(ui, |ui| {
            for (i, w) in self.chat.waiting.iter().enumerate() {
                view::card(theme::dim().gamma_multiply(0.4)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Not sent yet").small().color(theme::warn()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let about = if asks {
                                "Stops the current step and drops the open question, then Claude reads all that waits"
                            } else {
                                "Stops the current step, then Claude reads all that waits (Enter in the empty field)"
                            };
                            now |= ui.small_button("Send now").on_hover_text(about).clicked();
                            if w.back.is_some() {
                                ui.spinner();
                            } else if w.whole {
                                let about = "Back into the message field (Up in the empty field)";
                                if ui.small_button("Edit").on_hover_text(about).clicked() {
                                    edit = Some(i);
                                }
                            }
                        });
                    });
                    if !w.text.is_empty() {
                        ui.label(RichText::new(&w.text).color(theme::dim()));
                    }
                    if !w.pictures.is_empty() {
                        let count = w.pictures.len();
                        let text = if count == 1 { "1 picture".to_owned() } else { format!("{count} pictures") };
                        ui.label(RichText::new(text).small().color(theme::dim()));
                    }
                });
            }
        });
        if let Some(at) = edit {
            self.take_back(at);
        }
        if now {
            self.session.as_ref().map(Session::send_now);
            self.want_focus = true;
        }
    }

    fn attached(&mut self, ui: &mut Ui) {
        if self.pictures.is_empty() && self.loading == 0 {
            return;
        }
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            for (i, p) in self.pictures.iter().enumerate() {
                let small = egui::Image::new(&p.preview).max_height(44.0).sense(egui::Sense::click());
                let r = ui.add(small).on_hover_cursor(egui::CursorIcon::ZoomIn);
                if r.on_hover_text(format!("{}\nClick to see it large", p.about)).clicked() {
                    let all = self.pictures.iter().map(|p| (view::Source::Data(p.data.clone(), None), None));
                    self.cache.enlarge(ui.ctx(), all.collect(), i);
                }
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

    /// In place of the side panel: one button as high as the window, which brings it back.
    fn expand(&mut self, ui: &mut Ui) {
        // Jarvis is not there to say what Claude does.
        self.jarvis_shown = false;
        self.jarvis_at = None;
        if high_button(ui, "▶", "Show the side panel", None) {
            self.narrow = false;
        }
    }

    /// At the right edge: the pictures and sounds of the conversation, or the narrow button that opens them.
    fn assets(&mut self, ui: &mut Ui) {
        /// The conversation keeps at least this.
        const LEAST: f32 = 400.0;
        let frame = egui::Frame::side_top_panel(ui.style());
        let bar = ui.spacing().scroll.allocated_width();
        let wide = view::SMALL.x + bar + frame.total_margin().sum().x;
        // The commands stand beside it.
        let commands = self.start.commands && matches!(self.tab, Tab::Closed);
        let id = ui.scope_id().with_salt(egui::IdSalt::new("commands"));
        let beside = egui::PanelState::load(ui, id).filter(|_| commands).map_or(0.0, |s| s.size().x);
        let fits = ui.available_width() >= wide + beside + LEAST;
        if !self.assets || !fits {
            self.cache.only_sounds(&[]);
            let no = (!fits).then_some("This window is too narrow for the pictures and sounds");
            // Slim: the bars keep their place beside the message field in a window of 1200 points with the commands.
            let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(2, 3));
            let side = Panel::right("narrow assets").resizable(false).frame(frame);
            if side.exact_size(18.0).show(ui, |ui| high_button(ui, "◀", "Show the pictures and sounds", no)).inner {
                self.assets = true;
            }
            return;
        }
        let all = view::assets(&self.chat.items);
        self.cache.only_sounds(&all);
        let (mut older, mut pictures) = (None, false);
        let side = Panel::right("assets").resizable(false).frame(frame).exact_size(wide);
        let close = side.show(ui, |ui| {
            let foot = Panel::bottom("close assets").resizable(false).show_separator_line(false);
            let close = foot.frame(egui::Frame::NONE.inner_margin(egui::Margin { top: 6, ..Default::default() })).show(
                ui,
                |ui| {
                    ui.spacing_mut().button_padding.y = 0.0;
                    let r = ui.add_sized([ui.available_width(), TALL], egui::Button::new("Collapse ▶"));
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Collapse the pictures and sounds")
                    });
                    r.on_hover_text("Makes this panel a narrow button at the edge").clicked()
                },
            );
            let away = chat::not_loaded(&self.chat.items);
            if (away > 0 || self.chat.earlier) && self.older.is_none() {
                let (text, about) = match away {
                    0 => ("Older ones".to_owned(), "Loads the messages before the first one here, with their pictures"),
                    n => (
                        format!("{n} older"),
                        "Not in memory, to save it. Loads the older pictures of the messages here",
                    ),
                };
                let wide = [ui.available_width(), ui.spacing().interact_size.y];
                if ui.add_sized(wide, egui::Button::new(text)).on_hover_text(about).clicked() {
                    match away {
                        0 => older = Some(self.start.keep.text),
                        _ => pictures = true,
                    }
                }
            }
            if all.is_empty() {
                let text = "The pictures and sounds of this conversation show up here, the newest at the bottom.";
                ui.label(RichText::new(text).small().color(theme::dim()));
            } else {
                self.cache.column(ui, &all, ("assets", self.key, self.generation));
            }
            close.inner
        });
        if close.inner {
            self.assets = false;
        }
        if let Some(more) = older {
            self.load_earlier(more);
        } else if pictures {
            self.load_pictures();
        }
    }

    fn side(&mut self, ui: &mut Ui) {
        // A long question or message must not take the place of the conversations.
        let height = self.foot.height.min(260.0).max(self.foot.top);
        let edge = ui.ctx().content_rect().max.y - ui.max_rect().max.y;
        let tools = Panel::bottom("tools").resizable(false).frame(egui::Frame::NONE).exact_size(height - edge);
        // In a low window the conversations need the place.
        let room = ui.available_height() - height > jarvis::HEIGHT + 165.0;
        self.lines.0 = tools.show(ui, |ui| self.tools(ui, room)).response.rect.min.y;
        self.jarvis_shown = self.jarvis_on && room;
        self.jarvis_at = None;
        if self.jarvis_shown {
            let jarvis = Panel::bottom("jarvis").resizable(false).frame(egui::Frame::NONE);
            jarvis.exact_size(jarvis::HEIGHT).show(ui, |ui| self.jarvis(ui));
        }
        self.queue(ui);
        self.news(ui);
        ui.add_space(6.0);
        let name = RichText::new(name_of(&self.start.cwd)).heading().strong().color(theme::accent());
        ui.add(egui::Label::new(name).truncate()).on_hover_text(self.start.cwd.to_string_lossy());
        fading_line(ui);
        let at_work = parked::list(ui, &self.parked);
        self.todo_list(ui);
        match at_work {
            Some(parked::Click::Open(i)) => self.unpark(i),
            Some(parked::Click::End(i)) => {
                let p = self.parked.remove(i);
                self.end(p.session);
            }
            None => {}
        }
        let open = if self.start.chat_list { self.chat_list(ui) } else { None };
        let Some((cwd, id, file)) = open else { return };
        // What is searched for would cover it.
        self.find.iter_mut().for_each(|f| f.text.clear());
        if crate::window::same(&cwd, &self.start.cwd) {
            return self.resume(id, file);
        }
        let hit = |s: &Saved| Hit {
            cwd: cwd.clone(),
            id: s.id.clone(),
            file: s.file.clone(),
            title: s.title.clone(),
            changed: s.changed,
            count: 0,
            before: String::new(),
            hit: String::new(),
            after: String::new(),
        };
        let found = self.everywhere.iter().find(|s| s.1.id == id).map(|s| hit(&s.1));
        self.wants_hit = found.map(|h| (h, String::new()));
    }

    /// What the project has open. A small Claude writes the list, only of a project that is on screen.
    fn todo_list(&mut self, ui: &mut Ui) {
        // The folders of the app itself are no projects.
        if self.start.no_todos || self.start.store.0.as_ref().is_some_and(|d| self.start.cwd.starts_with(d)) {
            return;
        }
        let old = |at: Instant| at.elapsed() >= todos::EVERY || self.todos_ended != todos::ended();
        let reading = self.todos_read.is_some_and(|r| r.1);
        if !reading && (self.todos_touched || self.todos_read.is_none_or(|(at, _)| old(at))) {
            self.todos_touched = false;
            self.todos_read = Some((Instant::now(), true));
            let (cwd, open, store) = (self.start.cwd.clone(), self.open_now.clone(), self.start.store.clone());
            self.background(move || {
                let ended = todos::ended();
                let list = todos::load(&store, &cwd, &open);
                Msg::Todos(open, ended, list)
            });
        }
        // Not before it is known what is there. Nor while it is written: that one has not seen the newest files, and this one would be lost.
        if self.start.makes_todos
            && !self.todos.key.is_empty()
            && !todos::at_work(&self.todos.key)
            && let Some(why) = self.todos_due.take()
        {
            self.write_todos(why);
        }
        let room = ui.available_height() - ui.spacing().interact_size.y - 8.0;
        // The conversations below it need their place.
        let high = if self.start.chat_list { room / 2.0 } else { room };
        let queued = self.queued_todos();
        let look = todos::Look {
            key: self.key,
            high: high.max(60.0),
            cwd: &self.start.cwd,
            queued: &queued,
            makes: self.start.makes_todos,
            note: self.todos_note.as_ref(),
        };
        match todos::show(ui, &self.todos, &look) {
            Some(todos::Click::Send(texts)) => {
                texts.into_iter().for_each(|text| self.when_idle(Timed { text, ..Timed::default() }));
            }
            Some(todos::Click::Make(why)) => self.write_todos(why),
            None => {}
        }
    }

    fn write_todos(&mut self, why: todos::Why) {
        self.todos_note = None;
        let (store, exe, cwd) = (self.start.store.clone(), self.start.exe.clone(), self.start.cwd.clone());
        let open = self.open_now.clone();
        self.background(move || Msg::Listed(why, todos::work(&store, &exe, &cwd, &open, why)));
    }

    /// Projects were opened or closed: another copy of this one may be among them.
    pub fn open_with(&mut self, open: Vec<PathBuf>) {
        if self.open_now != open {
            self.open_now = open;
            self.todos_read = self.todos_read.filter(|r| r.1);
        }
    }

    /// The saved conversations, newest first: of this project, or of all while the search is about all. Returns the one that was clicked.
    fn chat_list(&mut self, ui: &mut Ui) -> Option<(PathBuf, String, PathBuf)> {
        let all = self.find.as_ref().is_some_and(|f| f.scope == Scope::All);
        if all && !std::mem::replace(&mut self.everywhere_read, true) {
            self.background(|| Msg::Everywhere(history::all_sessions()));
        }
        if all && self.everywhere.is_empty() {
            ui.spinner();
            return None;
        }
        let cwd = &self.start.cwd;
        // Those at work are above.
        let above = |s: &Saved| self.parked.iter().any(|p| p.is(&s.id));
        let rows: Vec<(&Path, &Saved)> = if all {
            self.everywhere.iter().map(|s| (s.0.as_path(), &s.1)).filter(|s| !above(s.1)).collect()
        } else {
            self.sessions.iter().map(|s| (cwd.as_path(), s)).filter(|s| !above(s.1)).collect()
        };
        let (mut open, high) = (None, ui.spacing().interact_size.y);
        let area = ScrollArea::vertical().id_salt(("chats", all)).auto_shrink(false);
        area.show_rows(ui, high, rows.len(), |ui, seen| {
            for (cwd, s) in &rows[seen] {
                let here = self.chat.session_id.as_ref() == Some(&s.id);
                let refused = self.find.as_ref().is_some_and(|f| f.refused(&s.id));
                // One of another project may be in one of our tabs; the window looks for it there.
                let elsewhere = s.open_elsewhere && !self.is_ours(s) && crate::window::same(cwd, &self.start.cwd);
                let elsewhere = elsewhere || refused && !here;
                let name = if all { format!("{}: {}", history::short_name(cwd), s.title) } else { s.title.clone() };
                // Titles repeat; the age tells them apart.
                let size = egui::vec2(ui.available_width(), high);
                let row = ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(short_ago(s.changed)).small().color(theme::dim()));
                    ui.with_layout(Layout::left_to_right(Align::Center).with_main_justify(true), |ui| {
                        let title = egui::Button::selectable(here, (&name, egui::Atom::grow())).truncate();
                        ui.add_enabled(!elsewhere, title)
                    })
                    .inner
                });
                let r = row.inner.on_disabled_hover_text("Open in another window");
                if r.on_hover_text(format!("{name}\n{}", ago(s.changed))).clicked() && !here {
                    open = Some((cwd.to_path_buf(), s.id.clone(), s.file.clone()));
                }
            }
        });
        open
    }

    /// What was not sent yet, to be given to the one that takes our place.
    pub fn take_draft(&mut self) -> (String, Vec<Picture>) {
        (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures))
    }

    pub fn give_draft(&mut self, (text, pictures): (String, Vec<Picture>)) {
        self.write(&text);
        self.pictures.extend(pictures);
    }

    /// Above the queue: what is new, until it is dismissed. Without a folder of settings that could not be kept.
    fn news(&mut self, ui: &mut Ui) {
        if self.start.no_news || self.start.store.0.is_none() {
            return;
        }
        // Another tab or window may have dismissed it.
        if self.news_seen.is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(5)) {
            self.news_seen = Some((Instant::now(), whatsnew::seen(&self.start.store)));
        }
        let seen = self.news_seen.map_or(0, |s| s.1);
        let new: Vec<_> = whatsnew::notes().into_iter().filter(|n| n.number > seen).collect();
        let height = (ui.available_height() - 165.0).min(whatsnew::HIGH);
        if new.is_empty() || height < whatsnew::LOW {
            return;
        }
        let panel = Panel::bottom("news").resizable(false).frame(egui::Frame::NONE).exact_size(height);
        if panel.show(ui, |ui| whatsnew::show(ui, &new)).inner {
            self.news_seen = Some((Instant::now(), whatsnew::dismiss(&self.start.store)));
        }
    }

    /// Above that: who tests or builds, and who waits for it. Only while there is somebody, and room for the conversations.
    fn queue(&mut self, ui: &mut Ui) {
        if self.wants().checks.turns != Some(true) {
            self.queue = turns::Queue::default();
            return;
        }
        if !self.queue_reads && self.queue_read.is_none_or(|at| at.elapsed() >= queue::EVERY) {
            (self.queue_read, self.queue_reads) = (Some(Instant::now()), true);
            let store = self.start.store.clone();
            self.background(move || Msg::Queue(turns::look(&store)));
        }
        ui.ctx().request_repaint_after(queue::EVERY);
        let here = crate::window::plain(&self.start.cwd);
        let Some(height) = queue::height(&self.queue, ui.available_height() - 165.0) else { return };
        let panel = Panel::bottom("queue").resizable(false).frame(egui::Frame::NONE).exact_size(height);
        let Some(act) = panel.show(ui, |ui| queue::show(ui, &self.queue, &here)).inner else { return };
        queue::apply(&mut self.queue, &act);
        let live = queue::ranked(&self.queue.live, &act);
        self.queue_reads = true;
        let store = self.start.store.clone();
        self.background(move || {
            if let queue::Act::Put(project, before) = &act {
                turns::put(&store, project, before.as_deref());
            }
            // If that fails, the list shows it: all is as before.
            if let queue::Act::Start(project, instead) = &act {
                let _ = turns::start_now(&store, project, instead.as_deref());
            }
            // If it can't be kept, the list shows the old order again.
            live.iter().for_each(|live| drop(turns::choose(&store, live)));
            Msg::Queue(turns::look(&store))
        });
    }

    /// What Claude does right now, as a picture.
    fn jarvis(&mut self, ui: &mut Ui) {
        let show = if theme::terminal() { clawd::show } else { jarvis::show };
        if self.start.demo {
            let since = self.demo_since.get_or_insert_with(Instant::now).elapsed();
            if let Some((mood, n)) = jarvis::demo(since) {
                ui.ctx().request_repaint_after(Duration::from_millis(60));
                let more = format!("Demo {n} of {}", Mood::ALL.len());
                self.jarvis_at = Some(show(ui, mood, &more, self.jarvis_light));
                return;
            }
            self.start.demo = false;
        }
        let mood = match self.tab {
            Tab::Closed => self.chat.mood(),
            // There only the terminal knows more.
            _ if self.tab_busy => Mood::Working,
            _ => Mood::Idle,
        };
        let clock = |s: u64| format!("{}:{:02}", s / 60, s % 60);
        let more = match (mood, self.busy_since, self.chat.auto.waits()) {
            (Mood::Limit, _, Some(left)) => format!("{} left", autorun::time(left)),
            (Mood::Background, ..) => format!("{} running", self.chat.tasks.len()),
            (Mood::Idle | Mood::Offline, ..) => String::new(),
            // Of this action, not of the whole turn.
            (_, Some(_), _) if matches!(self.tab, Tab::Closed) => clock(self.chat.action_time().as_secs()),
            (_, Some(since), _) => clock(since.elapsed().as_secs()),
            _ => String::new(),
        };
        self.jarvis_at = Some(show(ui, mood, &more, self.jarvis_light));
    }

    /// Below the conversations: what else can be on screen.
    fn tools(&mut self, ui: &mut Ui, room: bool) {
        let (all, low) = (ui.max_rect(), ui.ctx().content_rect().max.y);
        let buttons = egui::Rect::from_x_y_ranges(all.x_range(), low - self.foot.top..=low - self.foot.bottom);
        let gap = ui.spacing().item_spacing.y;
        let line = egui::vec2(all.width(), TALL);
        let mut version = egui::Rect::from_min_size(buttons.left_bottom() + egui::vec2(0.0, gap), line);
        // Under the button of Jarvis, and as wide.
        let mut collapse = version;
        collapse.min.x = version.center().x + 3.0;
        version.max.x = version.center().x - 3.0;
        let chat = matches!(self.tab, Tab::Closed);
        let (mut terminal, mut changes) = (false, false);
        ui.scope_builder(egui::UiBuilder::new().max_rect(buttons), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            let size = (buttons.size() - egui::vec2(6.0, 6.0)) / 2.0;
            let switch = |ui: &mut Ui, usable, on, name: &str, about: &str| {
                let button = egui::Button::new(name).selected(on).truncate();
                let r = ui.add_enabled_ui(usable, |ui| ui.add_sized(size, button)).inner;
                r.on_hover_text(about).on_disabled_hover_text(about).clicked()
            };
            ui.horizontal(|ui| {
                let about = "PowerShell in this folder (Ctrl+`)";
                terminal = switch(ui, true, self.terminal_open, "Terminal", about);
                let about = "All changed files since the last commit (Ctrl+D)";
                changes = switch(ui, chat, self.changes.is_some(), "Changes", about);
            });
            ui.horizontal(|ui| {
                let about = "Every command of Claude, by a click (Ctrl+Shift+P)";
                if switch(ui, chat, self.start.commands, "Commands", about) {
                    self.start.commands = !self.start.commands;
                }
                let about =
                    if room { "Shows what Claude does, in this window" } else { "This window is too low for it" };
                if switch(ui, room, self.jarvis_on, theme::jarvis(), about) {
                    self.jarvis_on = !self.jarvis_on;
                }
            });
        });
        ui.spacing_mut().interact_size.y = TALL;
        ui.spacing_mut().button_padding.y = 0.0;
        let r = ui.put(collapse, egui::Button::new("◀ Collapse").truncate());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Collapse"));
        if r.on_hover_text("Makes this panel a narrow button at the edge").clicked() {
            self.narrow = true;
        }
        if terminal {
            self.toggle_terminal();
        }
        if changes {
            self.toggle_changes();
        }
        let about = match &self.versions {
            State { unclear: Some(why), .. } => format!("A newer version could not be checked yet: {why}"),
            State { good: None, .. } => "Not checked yet".into(),
            _ => "New versions are checked before the app uses them".into(),
        };
        let text = RichText::new(format!("Claude {}", self.version())).small().color(theme::dim());
        let line = egui::UiBuilder::new().max_rect(version).layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(line, |ui| ui.add(egui::Label::new(text).truncate()).on_hover_text(about));
    }

    #[cfg(test)]
    pub fn queue_names(&self) -> Vec<&str> {
        self.queue.waiting.iter().map(|r| r.name.as_str()).collect()
    }

    /// This queue, and no look at the real one.
    #[cfg(test)]
    pub fn show_queue(&mut self, queue: turns::Queue) {
        (self.queue, self.queue_reads) = (queue, true);
    }

    #[cfg(test)]
    pub fn command_names(&self) -> Vec<String> {
        self.info["commands"].as_array().into_iter().flatten().map(|c| lower(&c["name"])).collect()
    }

    /// The bars and the message field, together as wide as the conversation: the bars left of the field, or above it if there is no room.
    /// Gives the place of the card if it is beside the field.
    fn below(&mut self, ui: &mut Ui) -> Option<egui::Rect> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let auto = &self.chat.auto;
        let rows = gauges::rows(auto.tokens, auto.limit(), self.context, &self.chat.limits, now);
        ui.ctx().request_repaint_after(Duration::from_secs(30));

        if theme::terminal() || self.short {
            return view::column(ui, |ui| self.below_plain(ui, &rows));
        }
        let all = ui.available_rect_before_wrap();
        // The margin of the conversation, or less if the bars would lose their place beside the field.
        let spare = all.width() - gauges::WIDTH - GAP - FIELD;
        let margin = if spare < 0.0 { view::MARGIN } else { (spare / 2.0).floor().min(view::MARGIN) };
        let all = all.shrink2(egui::vec2(margin, 0.0));
        let mut field = all;
        if spare >= 0.0 {
            field.min.x += card(all.width()) + GAP;
        } else {
            ui.scope_builder(egui::UiBuilder::new().max_rect(all), |ui| {
                ui.add_space(4.0);
                let size = egui::vec2(all.width(), gauges::height(&rows));
                let place = egui::Rect::from_min_size(ui.cursor().min, size);
                ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| gauges::show(ui, &rows));
                self.shorten(ui, place.left(), place.top() + 7.0);
                self.bottom(ui, 0.0, all.min.x, None);
                self.state_line(ui, all.min.x);
                self.raised = 0.0; // the bars are above the field, and the line above them
            });
            return None;
        }
        // The card is as high as the field. Below both is the room for the warnings above the buttons, over the whole width.
        let tall = gauges::height(&rows);
        let shown =
            ui.scope_builder(egui::UiBuilder::new().max_rect(field), |ui| self.bottom(ui, tall, all.min.x, None)).inner;
        let width = field.min.x - all.min.x - GAP;
        let corner = egui::pos2(field.min.x - GAP - width, shown.max.y - tall);
        let place = egui::Rect::from_min_size(corner, egui::vec2(width, tall));
        ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| gauges::show(ui, &rows));
        self.shorten(ui, place.left(), place.top() + 7.0);
        self.state_line(ui, all.min.x);
        Some(place)
    }

    /// The button left of "Context", in what is free there: nothing else moves for it.
    fn shorten(&mut self, ui: &mut Ui, right: f32, top: f32) {
        let room = (right - ui.clip_rect().left()).clamp(0.0, 20.0);
        // Without a margin it is on the free edge of the card.
        let (left, right) = if room >= 14.0 { (right - room, right - 2.0) } else { (right, right + 10.0) };
        let place = egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, top + 20.0));
        let (mark, name) = if self.short { ("▶", "Show the bars") } else { ("▼", "Shorten to one line") };
        let mut own = ui.new_child(egui::UiBuilder::new().id_salt("shorten").max_rect(place));
        own.spacing_mut().button_padding = egui::Vec2::ZERO;
        let button = egui::Button::new(RichText::new(mark).small().color(theme::accent())).frame(false);
        let r = own.put(place, button);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if r.on_hover_text(name).clicked() {
            self.short = !self.short;
            self.want_focus = true;
        }
    }

    /// As in a terminal: the bars under the message field, and the buttons below them. Also for the one line. Gives
    /// the place of the buttons in the side panel: where they are in the other look too.
    fn below_plain(&mut self, ui: &mut Ui, rows: &[gauges::Row]) -> Option<egui::Rect> {
        let all = ui.max_rect();
        // Two lines in the look of Jarvis, as without the bars in one line.
        let tall = if theme::terminal() { 0.0 } else { 48.0 };
        self.bottom(ui, tall, all.min.x, Some(rows));
        self.state_line(ui, all.min.x + plain::indent(ui));
        // With the bars, it ends where the card does in the other look: above the room for the warnings.
        let under = if self.short { 0.0 } else { WARNING };
        let low = self.buttons_at - SPACE - under;
        let tall = above_buttons(rows, self.short) - 2.0 * SPACE - under;
        let place = egui::Rect::from_x_y_ranges(all.x_range(), low - tall..=low);
        (all.width() >= gauges::WIDTH + GAP + FIELD).then_some(place)
    }

    /// The model and the mode: beside the buttons, or below if they need the whole line. Of one height in both looks.
    fn state_line(&mut self, ui: &mut Ui, left: f32) {
        let place = if self.buttons_left > left + GAP {
            let right = self.buttons_left - GAP;
            egui::Rect::from_min_max(egui::pos2(left, self.buttons_at), egui::pos2(right, self.buttons_at + TALL))
        } else {
            let top = self.buttons_end + 2.0;
            egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(ui.max_rect().right(), top + 20.0))
        };
        let line = egui::UiBuilder::new().id_salt("state").max_rect(place);
        let mut own = ui.new_child(line.layout(Layout::left_to_right(Align::Center)));
        if theme::terminal() {
            self.state_plain(&mut own)
        } else {
            self.state(&mut own)
        }
        ui.expand_to_include_rect(place);
        ui.advance_cursor_after_rect(place);
    }

    /// Whether Claude may be given more freedom here. If not, that is said.
    fn may_change(&mut self) -> bool {
        if self.chat.task.is_some() {
            self.chat.note(FOR_ANOTHER, false);
        }
        self.chat.task.is_none()
    }

    /// How Claude works by itself in this project: the modes and "Get it done". Only their defaults are in the settings.
    fn by_itself(&mut self, ui: &mut Ui, look: &Buttons) {
        let now = self.wants_in(self.chat.task);
        let (was, helpers) = (now.auto.unwrap_or_default(), now.agents.unwrap_or_default());
        let (mut mode, mut agents) = (was, helpers);
        for n in MODES..STOP {
            let Some(one) = autorun::Mode::CHOICES.get(n - MODES).copied() else {
                let about = "Warning: burns tokens. Claude starts as many helper agents as the work allows, each with its own context, \
                             so your 5-hour and weekly limits can run out much sooner";
                let r = look.show(ui, n, HELPERS, None, helpers);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, helpers, HELPERS));
                if r.on_hover_text(about).clicked() && self.may_change() {
                    // Off at once; on only after a question.
                    agents = false;
                    self.sure = !helpers;
                }
                continue;
            };
            let on = one == was;
            let r = look.show(ui, n, one.name(), None, on);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, one.name()));
            if r.on_hover_text(one.about()).clicked() && self.may_change() {
                mode = one;
            }
        }
        if mode != was {
            // What the app has as its default is no choice of the project.
            let auto = Some(mode).filter(|m| *m != self.start.defaults.auto.unwrap_or_default());
            self.choose(Choices { auto, ..self.mine.clone() });
            self.want_focus = true;
        }
        if agents != helpers {
            self.use_helpers(agents);
        }
    }

    /// The buttons under the message field, in one line if there is any way: right under the field, or from `from`,
    /// under what is left of the field too. No wider than half the conversation, if they fit in that. `true`: send.
    fn buttons(&mut self, ui: &mut Ui, from: f32) -> bool {
        let (top, right) = (ui.cursor().top(), ui.max_rect().right());
        let all = right - from;
        let field = all - GAP - card(all);
        let left = Buttons::fit(ui, field).map_or(from, |least| right - (all / 2.0).max(least).min(field));
        // In a very low window the conversation needs the place of more lines.
        let many = ui.ctx().content_rect().height() >= LOW;
        let goes_on = !self.chat.busy && self.session.is_some() && self.chat.auto.stands();
        let stop = if goes_on { "Continue" } else { "Stop" };
        let look = Buttons::new(ui, egui::pos2(left, top), right - left, many, stop);
        self.buttons_left = left;
        look.lines(ui);
        for (n, warning) in WARNS {
            let place = look.places[n];
            if place.is_positive() {
                let above = egui::Rect::from_min_max(place.left_top() - egui::vec2(0.0, WARNING), place.right_top());
                let text = RichText::new(warning).size(look.font.size * SMALLER).color(theme::warn());
                ui.new_child(egui::UiBuilder::new().id_salt(("warning", n)).max_rect(above))
                    .put(above, egui::Label::new(text).extend());
            }
        }
        // Beside the line of "Send" stands the model, and above it the bars end.
        self.buttons_at = look.places[STOP + 4].top();
        let send = look.show(ui, STOP + 4, "Send", Some(theme::accent()), false).clicked();
        let about = "Send a picture along or mention a file. You can also drop it here, or paste a picture";
        if look.show(ui, STOP + 3, "Add file", None, false).on_hover_text(about).clicked() {
            let (tx, ctx, from) = (self.tx.clone(), self.ctx.clone(), self.start.cwd.clone());
            thread::spawn(move || {
                if let Some(files) = rfd::FileDialog::new().set_directory(from).pick_files() {
                    let _ = tx.send(Msg::Add(files));
                    ctx.request_repaint();
                }
            });
        }
        let (name, about, color) = match self.voice {
            None if self.start.whisper.is_some() && self.talk => {
                let about = "Hold-to-talk is on: hold Space to speak, let go to stop. Click to switch it off";
                ("Speak", about, theme::good())
            }
            None if self.start.whisper.is_some() => {
                let about =
                    "Hold-to-talk: switch it on, then hold Space and speak. whisper.cpp writes it down on this PC";
                ("Speak", about, theme::dim())
            }
            Some(_) => ("Stop listening", "Stop listening (Esc)", theme::bad()),
            None => {
                let about = "Speak your message. Windows writes it down with Microsoft's speech service";
                ("Speak", about, theme::dim())
            }
        };
        let switched = self.start.whisper.is_some() && self.talk;
        let r = look.show(ui, STOP + 2, "🎤", Some(color), switched);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if r.on_hover_text(about).clicked() {
            match &self.voice {
                Some(v) => v.stop(),
                None if self.start.whisper.is_some() => {
                    self.talk = !self.talk;
                    self.want_focus = true;
                }
                None => self.listen(),
            }
        }
        let color = if self.timing.is_some() || !self.timed.is_empty() { theme::accent() } else { theme::dim() };
        let r = look.show(ui, STOP + 1, "⏰", Some(color), self.timing.is_some());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Timer"));
        let about = "Send this message at a set time, or once Claude is idle. The app waits, not Claude, so that costs no tokens";
        if r.on_hover_text(about).clicked() {
            // Without a message that comes first.
            let focus = !self.input.trim().is_empty() || !self.pictures.is_empty();
            self.want_focus = self.timing.is_some() || !focus;
            self.timing = self.timing.is_none().then(|| Choosing { focus, ..Choosing::default() });
        }
        // One of the two is always there, so that nothing jumps when Claude starts.
        if self.chat.busy {
            let about = if self.chat.waiting.is_empty() { "Esc" } else { "Esc. Claude then reads what waits" };
            let r = look.show(ui, STOP, "Stop", Some(theme::bad()), false).on_hover_text(about);
            if r.clicked() || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.session.as_ref().map(Session::interrupt);
                self.want_focus = true;
            }
        } else if let Some(s) = self.session.as_ref().filter(|_| goes_on) {
            let about = "Auto-Run stands still here. This lets it go on with the next step";
            if look.show(ui, STOP, "Continue", Some(theme::accent()), false).on_hover_text(about).clicked() {
                s.say(&self.chat.auto.go_on());
                self.chat.busy = true;
                self.to_end = true;
            }
        } else {
            let still = ui.add_enabled_ui(false, |ui| look.show(ui, STOP, "Stop", None, false)).inner;
            still.on_disabled_hover_text("Claude is not at work");
        }
        if look.places[0].is_positive() {
            self.compact_button(ui, &look);
            if look.show(ui, CLEANUP, cleanup::NAME, None, false).on_hover_text(cleanup::ABOUT).clicked() {
                self.cleaning = true;
            }
            self.by_itself(ui, &look);
        }
        let bottom = look.places.iter().filter(|p| p.is_positive()).map(|p| p.bottom()).fold(top + TALL, f32::max);
        self.buttons_end = bottom;
        let all = egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom));
        ui.expand_to_include_rect(all);
        ui.advance_cursor_after_rect(all);
        send
    }

    /// The compact message of the AC modes, sent by hand. It waits like any message of the owner, and one is enough.
    /// One "Compact" of this conversation waits for Claude to be idle.
    fn compact_waits(&self) -> bool {
        self.timed.iter().any(|m| m.idle && m.here == Some(self.generation) && m.text == COMPACT_COMMAND)
    }

    fn can_compact(&self) -> bool {
        self.chat.begun() && !self.compact_waits()
    }

    fn compact_button(&mut self, ui: &mut Ui, look: &Buttons) {
        let (waits, can) = (self.compact_waits(), self.can_compact());
        let r = ui.add_enabled_ui(can, |ui| look.show(ui, 0, COMPACT, None, false)).inner;
        let r = r.on_disabled_hover_text(if waits { "It goes once Claude is idle" } else { "Nothing to compact yet" });
        let about = "Compact this conversation now. It sends /compact with the instructions the AC modes use, so the summary keeps your task, \
                     your words, the decisions, the facts and where Claude stopped. If Claude is at work, it waits";
        if r.on_hover_text(about).clicked() {
            self.owner_says(COMPACT_COMMAND.into(), Vec::new());
        }
    }

    fn use_helpers(&mut self, on: bool) {
        let agents = Some(on).filter(|a| *a != self.start.defaults.agents.unwrap_or_default());
        self.choose(Choices { agents, ..self.mine.clone() });
        self.want_focus = true;
    }

    /// Before "Get it done" is switched on beside the message field.
    fn ask_if_sure(&mut self, ui: &mut Ui) {
        if !self.sure {
            return;
        }
        let mut no = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut yes = false;
        let window = egui::Window::new("Are you sure?").collapsible(false).resizable(false);
        window.anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            let answer = settings::sure(ui, "It stays on in this project until you switch it off.");
            (yes, no) = (answer.0, no | answer.1);
        });
        if yes {
            self.use_helpers(true);
        }
        if yes || no {
            self.sure = false;
            self.want_focus = true;
        }
    }

    /// Before Claude is sent to look for what can go.
    fn ask_to_clean(&mut self, ui: &mut Ui) {
        if !self.cleaning {
            return;
        }
        let mut no = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut yes = false;
        let window = egui::Window::new("Clean up this project?").collapsible(false).resizable(false);
        window.anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.set_max_width(420.0);
            ui.label(
                "Claude looks for unused assets, temporary leftovers, build output, dead code and outdated docs in this \
                 project, and shows you a list. Only what you tick there is deleted.",
            );
            let hard = "It is deleted for good. What is not in git can't be brought back.";
            ui.label(RichText::new(hard).color(theme::warn()));
            ui.label("In a large project the search can use a good part of your plan.");
            ui.horizontal(|ui| {
                yes = ui.button("Look for files").clicked();
                no |= ui.button("Cancel").clicked();
            });
        });
        if yes || no {
            self.cleaning = false;
            self.want_focus = true;
        }
        if yes {
            self.say(cleanup::SAID.into());
        }
    }

    fn state_plain(&self, ui: &mut Ui) {
        if self.voice.is_some() || self.talking().is_some() {
            return self.hears(ui);
        }
        ui.horizontal(|ui| {
            self.remote(ui);
            let mut parts: Vec<(String, egui::Color32)> = self.chat.mode.iter().map(|m| plain::mode(m)).collect();
            parts.extend(self.shells_told().map(|t| (t, theme::ansi(14))));
            if self.chat.busy {
                parts.push(("esc to interrupt".into(), theme::dim()));
            }
            let model = self.chat.model.as_deref().map(|m| m.trim_start_matches("claude-").to_owned());
            parts.extend(model.map(|m| (m, theme::dim())));
            let mut job = egui::text::LayoutJob::default();
            let font = egui::TextStyle::Small.resolve(ui.style());
            for (n, (text, color)) in parts.iter().enumerate() {
                let dot = if n > 0 { " · " } else { "" };
                job.append(dot, 0.0, egui::TextFormat::simple(font.clone(), theme::dim()));
                job.append(text, 0.0, egui::TextFormat::simple(font.clone(), *color));
            }
            ui.add(egui::Label::new(job).truncate()).on_hover_text(MODE_AND_MODEL);
        });
    }

    /// Commands that run in the background.
    fn shells_told(&self) -> Option<String> {
        let shells = self.chat.tasks.iter().filter(|t| !t.kind.contains("agent")).count();
        (shells > 0).then(|| format!("{shells} shell{}", if shells == 1 { "" } else { "s" }))
    }

    /// What was understood so far, in place of the state.
    fn hears(&self, ui: &mut Ui) {
        let heard = if self.guess.is_empty() { "Listening…" } else { &self.guess };
        let text = self.talking().unwrap_or(heard);
        ui.add(egui::Label::new(RichText::new(text).color(theme::dim())).truncate());
    }

    /// Only to read: the settings are on their own page.
    fn state(&self, ui: &mut Ui) {
        if self.voice.is_some() || self.talking().is_some() {
            return self.hears(ui);
        }
        ui.horizontal(|ui| {
            self.remote(ui);
            self.model_and_mode(ui);
        });
    }

    /// Whether the phone can answer here.
    fn remote(&self, ui: &mut Ui) {
        let on = self.wants().remote.unwrap_or(self.start.remote);
        let Some((state, why)) = self.chat.remote.as_ref().filter(|_| on) else { return };
        let (text, color) = match state.as_str() {
            "connected" => ("phone: on".to_owned(), theme::accent()),
            "failed" | "disconnected" => (format!("phone: {state}"), theme::warn()),
            _ => (format!("phone: {state}"), theme::dim()),
        };
        let about = "Remote Control: this conversation is in the Claude app on your phone, under Code. \
                     On and off: Project settings (Ctrl+,)";
        let about = if why.is_empty() { about.to_owned() } else { format!("{about}\n{why}") };
        ui.label(RichText::new(text).small().color(color)).on_hover_text(about);
    }

    fn model_and_mode(&self, ui: &mut Ui) {
        let model = self.chat.model.as_deref().map(|m| m.trim_start_matches("claude-").to_owned());
        let mode = self.chat.mode.as_ref().map(|m| format!("permissions: {m}"));
        let stop = self.chat.busy.then(|| "esc to interrupt".to_owned());
        let text = [model, mode, self.shells_told(), stop].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
        let r = ui.add(egui::Label::new(RichText::new(text).small().color(theme::dim())).truncate());
        r.on_hover_text(MODE_AND_MODEL);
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

    /// Not only while the project is on screen: a turn ends when it ends, not when the owner looks.
    fn time(&mut self) {
        self.chat.tick();
        if let Some(time) = parked::time(self.chat.busy, &mut self.busy_since) {
            self.worked = Some((self.generation, time));
        }
    }

    /// What comes and goes with the work: questions, tasks, what Claude does. It has a place of its own above the message
    /// field, so nothing else moves with it.
    fn passing(&mut self, ui: &mut Ui) {
        self.time();
        // Jarvis says it already.
        let status = self.chat.busy && !self.jarvis_shown;
        let quiet = self.chat.asks.is_empty() && self.rewind.is_none() && self.chat.tasks.is_empty();
        let quiet = quiet && self.chat.auto.saved().is_empty() && self.away.is_none();
        if quiet && !status && self.shell.is_none() && !self.input.starts_with('!') {
            return;
        }
        let panel = Panel::bottom("passing").resizable(false).show_separator_line(false);
        panel.show(ui, |ui| view::column(ui, |ui| self.passing_lines(ui, status)));
    }

    fn passing_lines(&mut self, ui: &mut Ui, status: bool) {
        ui.add_space(4.0);
        if self.away.as_ref().is_some_and(|lines| away::show(ui, lines)) {
            self.away = None;
            self.want_focus = true;
        }
        if let Some(ask) = self.chat.asks.first() {
            let id = ask.request_id.clone();
            let speller = self.start.spelling.then_some(view::Speller {
                base: &self.spell,
                home: self.start.store.0.as_deref(),
                hold: !self.start.no_spell_hold,
            });
            if let Some(reply) = view::ask(ui, &mut self.cache.md, ask, &mut self.draft, speller.as_ref()) {
                if let Some(s) = &self.session {
                    s.send(reply);
                }
                self.chat.answered(&id);
                let keep = std::mem::take(&mut self.draft.keep);
                if !keep.is_empty() {
                    let mut mine = self.mine.clone();
                    keep.iter().for_each(|rule| mine.rules.set(rule, Some(Kind::Allow)));
                    self.choose(mine);
                }
            }
        }
        if let Some(r) = &self.rewind
            && let Some(choice) = rewind::panel(ui, r, self.chat.tasks.len())
        {
            self.choose_rewind(choice);
        }
        match rewind::tasks(ui, &self.chat.tasks) {
            Some(rewind::Click::Stop(id)) => self.stop_task(&id),
            Some(rewind::Click::Show(id)) => {
                self.watch = self.chat.tasks.iter().find(|t| t.id == id).map(|t| (self.generation, Watch::new(t)));
            }
            None => {}
        }
        self.saved_questions(ui);
        self.shell_status(ui);
        if status {
            self.status(ui);
        }
    }

    fn stop_task(&mut self, id: &str) {
        self.session.as_ref().map(|s| s.stop_task(id));
        self.chat.tasks.iter_mut().filter(|t| t.id == id).for_each(|t| t.stopping = true);
    }

    /// What a command or an agent in the background does, on top of the conversation.
    fn watch(&mut self, ui: &mut Ui) {
        let Some((_, mut watch)) = self.watch.take().filter(|w| w.0 == self.generation) else { return };
        watch.read(&self.start.cwd, self.chat.session_id.as_deref());
        let task = self.chat.tasks.iter().find(|t| t.id == watch.id);
        match watch.show(ui, task.is_some(), task.is_some_and(|t| t.stopping)) {
            Some(watch::Click::Close) => {
                self.want_focus = true;
                return;
            }
            Some(watch::Click::Stop) => self.stop_task(&watch.id),
            None => {}
        }
        self.watch = Some((self.generation, watch));
    }

    /// One question for later, to be answered before Claude asks it.
    fn later_card(&mut self, ui: &mut Ui) {
        let Some(at) = self.later_at else { return };
        let Some(question) = self.chat.auto.saved().get(at).cloned() else {
            self.later_at = None;
            return;
        };
        let ask = claude_link::Ask {
            request_id: format!("later:{question}"),
            tool: "AskUserQuestion".into(),
            input: serde_json::json!({"questions": [autorun::form(&question)]}),
            description: None,
            suggestions: Vec::new(),
            raw: Value::Null,
        };
        let speller = self.start.spelling.then_some(view::Speller {
            base: &self.spell,
            home: self.start.store.0.as_deref(),
            hold: !self.start.no_spell_hold,
        });
        let Some(reply) = view::ask(ui, &mut self.cache.md, &ask, &mut self.later_draft, speller.as_ref()) else {
            return;
        };
        let answers = reply.pointer("/response/response/updatedInput/answers").and_then(Value::as_object);
        match answers.and_then(|a| a.values().next()?.as_str()) {
            Some(answer) => self.answer_later(&question, answer),
            // Skip: the next one, after the last the card goes away.
            None => self.later_at = Some(at + 1),
        }
    }

    /// Claude gets it as a "When idle" message, the first of those that wait. More answers go into the one that still waits.
    fn answer_later(&mut self, question: &str, answer: &str) {
        let answer = answer.split_whitespace().collect::<Vec<_>>().join(" ");
        if answer.is_empty() || !self.chat.auto.answer_later(question) {
            return;
        }
        let line = format!("\n- {question}{}{answer}", autorun::GIVEN);
        let here = Some(self.generation);
        let waits = self
            .timed
            .iter_mut()
            .find(|m| m.idle && m.here == here && m.problem.is_none() && m.text.starts_with(autorun::ANSWERS));
        let id = match waits {
            Some(m) => {
                m.text.push_str(&line);
                m.id
            }
            None => {
                self.when_idle(Timed { text: format!("{}{line}", autorun::ANSWERS), ..Timed::default() });
                self.timed_id
            }
        };
        // Claude may be waiting on an answer to go on, so it goes before what else waits.
        let first = self.timed.iter().position(|m| m.idle);
        if let (Some(first), Some(at)) = (first, self.timed.iter().position(|m| m.id == id)) {
            self.timed[first..=at].rotate_right(1);
        }
        self.keep_timed();
    }

    /// What Claude wants to ask when there is time.
    fn saved_questions(&mut self, ui: &mut Ui) {
        self.later_card(ui);
        let saved = self.chat.auto.saved();
        if saved.is_empty() {
            return;
        }
        let waits =
            if saved.len() == 1 { "1 question for later" } else { &format!("{} questions for later", saved.len()) };
        let mut open = false;
        let all = saved.iter().map(|q| format!("- {q}")).collect::<Vec<_>>().join("\n");
        let now = ui.horizontal(|ui| {
            ui.label(RichText::new(waits).color(theme::dim())).on_hover_text(&all);
            let ready =
                self.session.is_some() && !self.chat.ended && self.chat.asks.is_empty() && self.switching.is_none();
            // Opens them here to answer, so Claude is not interrupted.
            let r = ui.button(RichText::new("Ask me now").color(theme::accent()));
            open = r.on_hover_text(format!("Answer them now; Claude gets the answers when idle:\n{all}")).clicked();
            let waits = self.chat.auto.asks_when_idle();
            // Pressed it has the text color of pressed buttons: the accent can't be read on it in every look.
            let text = RichText::new("Ask me when idle");
            let button = egui::Button::new(if waits { text } else { text.color(theme::accent()) }).selected(waits);
            let r = ui.add_enabled(self.session.is_some() && !self.chat.ended, button);
            let about = if waits {
                "Claude asks them once it is idle. Click again to take that back"
            } else {
                "Claude asks them together once it has finished everything: nothing it works on or runs in the background \
                 (waiting for its turn in the queue does not count), no open question, no message that waits, no timer of its own, for 10 seconds"
            };
            if r.on_hover_text(about).clicked() {
                self.chat.auto.ask_when_idle(!waits);
                // It is idle already: the owner is here and does not have to wait.
                return !waits && ready && self.chat.free_to_ask();
            }
            false
        });
        if open {
            self.later_at = if self.later_at.is_some() { None } else { Some(0) };
        }
        if now.inner
            && let Some(text) = self.chat.auto.ask_now()
        {
            self.act(self.generation, Do::Send(text));
            self.chat.busy = true;
            self.to_end = true;
        }
    }

    fn listen(&mut self) {
        self.voice_problem = None;
        self.voice_id += 1;
        let (tx, ctx, id) = (self.tx.clone(), self.ctx.clone(), self.voice_id);
        self.voice = Some(Voice::start(move |heard| {
            let _ = tx.send(Msg::Heard(id, heard));
            ctx.request_repaint();
        }));
        self.want_focus = true;
    }

    /// Something was said, or the microphone is closed. What comes after sending belongs to no message any more.
    pub fn heard(&mut self, id: u64, heard: Heard) {
        if id != self.voice_id {
            return;
        }
        match heard {
            Heard::Listening => {}
            Heard::Guess(text) => self.guess = text,
            Heard::Text(text) => {
                self.guess.clear();
                self.put_spoken(&text);
            }
            Heard::Ended(problem) => {
                self.voice = None;
                self.writing = false;
                self.guess.clear();
                self.voice_problem = problem;
            }
        }
    }

    /// With the switch on: Space held records, let go writes it down. A short tap stays a space, and so does a space
    /// between words that are typed fast. `field`: of the message.
    fn talk_keys(&mut self, ui: &mut Ui, field: egui::Id, cursor: Option<usize>) {
        let Some(whisper) = self.start.whisper.clone().filter(|_| self.talk) else {
            self.space = None;
            return;
        };
        let (pressed, other, down, free) = ui.input(|i| {
            let (mut pressed, mut other) = (false, false);
            for e in &i.events {
                match e {
                    egui::Event::Key { key: Key::Space, pressed: true, repeat: false, modifiers, .. } => {
                        pressed |= modifiers.is_none();
                    }
                    egui::Event::Key { key, pressed: true, .. } => other |= *key != Key::Space,
                    egui::Event::Text(t) => other |= t != " ",
                    egui::Event::Paste(_) => other = true,
                    _ => {}
                }
            }
            (pressed, other, i.keys_down.contains(&Key::Space), i.focused)
        });
        let Some(space) = &mut self.space else {
            // Not while another field or a button has the keyboard.
            let here = ui.memory(|m| m.focused().is_none_or(|f| f == field));
            if pressed && here && !other && !self.writing && self.voice.is_none() {
                self.space = Some(Space { since: Instant::now(), input: self.input.clone(), cursor, take: None });
                ui.ctx().request_repaint_after(HOLD);
            }
            return;
        };
        let recording = space.take.is_some();
        if recording && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.space = None;
        } else if !down || !free {
            if let Some(take) = self.space.take().and_then(|s| s.take) {
                take.finish();
                self.writing = true;
            }
        } else if !recording && other {
            self.space = None;
        } else if !recording && space.since.elapsed() >= HOLD {
            // What the key typed until now goes again.
            self.input.clone_from(&space.input);
            self.cursor_to = space.cursor;
            self.voice_problem = None;
            self.voice_id += 1;
            let (tx, ctx, id) = (self.tx.clone(), self.ctx.clone(), self.voice_id);
            space.take = Some(whisper.record(move |heard| {
                let _ = tx.send(Msg::Heard(id, heard));
                ctx.request_repaint();
            }));
        } else if let Some(take) = &space.take {
            take.go_on();
            ui.ctx().request_repaint_after(HOLD);
        } else {
            ui.ctx().request_repaint_after(HOLD.saturating_sub(space.since.elapsed()));
        }
        // While it records, the key types nothing.
        if recording || self.space.as_ref().is_some_and(|s| s.take.is_some()) {
            ui.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(e, egui::Event::Key { key: Key::Space, .. })
                        && !matches!(e, egui::Event::Text(t) if t == " ")
                });
            });
        }
    }

    /// What stands in place of the state while somebody talks.
    fn talking(&self) -> Option<&str> {
        if self.space.as_ref().is_some_and(|s| s.take.is_some()) {
            return Some("Recording… let go of Space to stop, Esc throws it away");
        }
        self.writing.then_some("Writing it down…")
    }

    /// Puts it where the cursor is.
    fn put_spoken(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let field = egui::Id::unique(("message", self.key));
        let cursor = egui::TextEdit::load_state(&self.ctx, field).and_then(|s| s.cursor.char_range());
        let count = self.input.chars().count();
        let at = self.cursor_to.or(cursor.map(|c| c.primary.index.into())).unwrap_or(count).min(count);
        let byte = self.input.char_indices().nth(at).map_or(self.input.len(), |c| c.0);
        let (before, after) = self.input.split_at(byte);
        let space = |need: bool| if need { " " } else { "" };
        let first = space(before.chars().next_back().is_some_and(|c| !c.is_whitespace()));
        let last = space(after.chars().next().is_some_and(|c| !c.is_whitespace()));
        let start = format!("{before}{first}{text}");
        self.cursor_to = Some(start.chars().count());
        self.input = start + last + after;
    }

    /// `tall`: the least height of the message field; `from`: where the line of the buttons may start; `bars`: drawn
    /// between the two as in a terminal. Gives the place of the field.
    fn bottom(&mut self, ui: &mut Ui, tall: f32, from: f32, bars: Option<&[gauges::Row]>) -> egui::Rect {
        let start = ui.cursor().top();
        ui.add_space(4.0);
        self.take_given(ui);
        self.take_given_back(ui.ctx());
        let field = egui::Id::unique(("message", self.key));
        let focused = ui.memory(|m| m.has_focus(field));
        let cursor = egui::TextEdit::load_state(ui.ctx(), field).and_then(|s| s.cursor.char_range());
        self.talk_keys(ui, field, cursor.map(|c| c.primary.index.into()));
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
        let suggestion = self
            .chat
            .suggestion
            .clone()
            .filter(|_| !self.start.no_suggestions && self.input.is_empty() && !self.chat.busy);
        let mut pick = None;
        let mut send = false;
        let mut by_key = false;
        // Before Claude hears of it.
        if self.spell.held() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.spell.let_go();
            self.want_focus = true;
        }
        // Windows repeats a key that is held.
        let fresh =
            |e: &egui::Event| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, repeat: false, .. });
        let pressed = ui.input(|i| i.events.iter().any(fresh));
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
                if let Some(s) = &suggestion
                    && (key(Key::Tab) || key(Key::ArrowRight))
                {
                    self.input.clone_from(s);
                    self.cursor_to = Some(usize::MAX);
                }
                if key(Key::Tab) {
                    ui.memory_mut(|m| m.move_focus(egui::FocusDirection::Next));
                }
                // What Claude has not read yet comes first.
                if self.input.is_empty() && !self.chat.waiting.is_empty() && key(Key::ArrowUp) {
                    let last = self.chat.waiting.iter().rposition(|w| w.whole && w.back.is_none());
                    last.into_iter().for_each(|at| self.take_back(at));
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
                    (send, by_key) = (true, true);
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
        self.waiting(ui);
        crate::timers::list(ui, &mut self.chat.timers);
        self.timed_list(ui);
        let chosen = self.timing.as_mut().and_then(|t| timed::choose(ui, t));
        match chosen {
            Some(timed::Chosen::Set) => send = true,
            Some(timed::Chosen::Cancel) => {
                self.timing = None;
                self.want_focus = true;
            }
            None => {}
        }
        self.attached(ui);
        let look = theme::terminal();
        let rows = self.input.lines().count().clamp(if look { 1 } else { 2 }, 10);
        let suggested = suggestion.is_some();
        let hint = match suggestion {
            Some(s) => s,
            None if !self.chat.waiting.is_empty() && self.chat.asks.is_empty() => {
                "Enter sends the waiting message now, Up edits it".into()
            }
            None if self.next_idle().is_some() && self.chat.asks.is_empty() => {
                "Add something, or press Enter to send the next waiting message now".into()
            }
            None if self.chat.busy && !self.start.no_idle_send => "Add something. Claude gets it when idle".into(),
            None if self.chat.busy => "Add something. Claude reads it after the current step".into(),
            None => {
                "Message Claude. Enter sends, Shift+Enter makes a new line, / shows commands, @ files, ! runs a command"
                    .into()
            }
        };
        self.raised = 0.0;
        if !look && ui.cursor().top() > start + 1.0 {
            ui.add_space(8.0);
            // The line is as far above the field as the buttons are below, with the 2 of the panel's margin.
            self.raised = ui.cursor().top() - start - SPACE + 2.0;
        }
        self.rule_at = look.then(|| plain::rule(ui, Some(&self.name())));
        let before = plain::indent(ui);
        // The field keeps its height whatever stands in it before one types: the lines beside it would move.
        let wide = ui.available_width() - if look { 1.5 * before } else { 2.0 * ui.spacing().button_padding.x } - 2.0;
        let whole = hint;
        let hint = shortened(ui, &whole, if suggested { "   (Tab)" } else { "" }, wide, rows);
        let more = suggested && !hint.starts_with(&whole);
        let first = hint.chars().next();
        let mut edit = egui::TextEdit::multiline(&mut self.input)
            .id(field)
            .hint_text(hint)
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
            .lock_focus(true)
            .desired_rows(rows)
            .min_size(egui::vec2(0.0, tall))
            .desired_width(f32::INFINITY);
        if look {
            // At the right there is room for the cursor behind a full line.
            let margin = egui::Margin { left: before as i8, right: (before / 2.0).ceil() as i8, ..egui::Margin::ZERO };
            edit = edit.frame(egui::Frame::NONE.inner_margin(margin));
        }
        let area =
            ScrollArea::vertical().id_salt("input").max_height(220.0).show(ui, |ui| view::typing_at(ui, edit, first));
        let (response, galley, origin) = area.inner;
        // A long text is cut off by the area, and the area knows its size only before it shrinks.
        let shown = response.rect.intersect(area.inner_rect);
        if self.start.spelling {
            let cursor = egui::TextEdit::load_state(ui.ctx(), field).and_then(|s| s.cursor.char_range());
            let cursor = cursor.filter(|_| response.has_focus()).map(|c| c.primary.index.into());
            let drawn = crate::spell::Field { response: &response, galley: &galley, origin, shown, cursor };
            if let Some(to) = self.spell.show(ui, &drawn, &mut self.input, self.start.store.0.as_deref()) {
                self.cursor_to = Some(to);
                ui.ctx().request_repaint();
            }
        }
        if more && self.input.is_empty() {
            response.on_hover_text(whole);
        }
        if look {
            let font = egui::TextStyle::Body.resolve(ui.style());
            ui.painter().text(shown.min, egui::Align2::LEFT_TOP, "❯", font, theme::text());
            plain::rule(ui, None);
        }
        // Behind the field: it gives the focus away when the click was on something else, like the menu.
        if std::mem::take(&mut self.want_focus) {
            ui.memory_mut(|m| m.request_focus(field));
        }
        if let Some(problem) = self.voice_problem.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(problem.text()).color(theme::warn()));
                if let Some(page) = problem.page()
                    && ui.button("Open Windows settings").clicked()
                {
                    let _ = std::process::Command::new("explorer.exe").arg(page).spawn();
                    self.voice_problem = None;
                }
                if ui.button("Close").clicked() {
                    self.voice_problem = None;
                }
            });
        }
        // Before Claude hears of it.
        if self.voice.is_some() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.voice.iter().for_each(Voice::stop);
            self.want_focus = true;
        }
        if let Some(rows) = bars {
            // What is over is above and below the bars.
            let lines = if self.short { 1.0 } else { rows.len() as f32 };
            let row = ui.text_style_height(&egui::TextStyle::Body);
            let bars = if self.short { row.max(20.0) } else { lines * row + (lines - 1.0) } + SPACE;
            // From the line above to here while nothing is written: the two lines with the field between them, or the field.
            let head = if look { 1.5 * plain::RULE + 3.0 * SPACE + row.max(20.0) } else { tall + 2.0 * SPACE };
            // Short of room for the warnings above the buttons, they take the gap under the bars.
            let over = (above_buttons(rows, self.short) - WARNING - head - bars).round().max(-SPACE - 1.0);
            let before = (over / 2.0).floor().max(0.0);
            ui.add_space(before);
            // As near to the line above as to the buttons.
            let up = if look { 1.0 } else { 0.0 };
            let (left, top) = (from + plain::indent(ui), ui.cursor().top() - up);
            let place = egui::Rect::from_min_max(egui::pos2(left, top), ui.max_rect().max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                if self.short { gauges::line(ui, rows) } else { plain::gauges(ui, rows) }
            });
            self.shorten(ui, left, top);
            ui.add_space(over - before + up);
        }
        send |= self.buttons(ui, from);
        if send && self.voice.take().is_some() {
            // The last words go along, as far as they were understood.
            let guess = std::mem::take(&mut self.guess);
            self.put_spoken(&guess);
            self.cursor_to = None;
            self.voice_id += 1;
        }
        if (send || self.send_then) && self.loading > 0 {
            self.send_then = true;
        } else if send || self.send_then {
            self.send_then = false;
            let text = self.input.trim().to_owned();
            let empty = text.is_empty() && self.pictures.is_empty();
            let checks = self.start.spelling && !self.start.no_spell_hold && !empty;
            // A key that is held down does not count as the second Enter.
            let home = self.start.store.0.as_deref();
            if checks && (self.spell.held() && by_key && !pressed || self.spell.holds(&self.input, home)) {
                self.want_focus = true;
            } else if let Some(timing) = &mut self.timing {
                if empty {
                    timing.problem = Some("Write the message first".into());
                    self.want_focus = true;
                } else {
                    self.set_timer(text);
                }
            } else if !empty {
                self.input.clear();
                self.spell.let_go();
                let pictures = std::mem::take(&mut self.pictures);
                self.owner_says(text, pictures);
            } else if self.chat.asks.is_empty() && pressed && self.queued.is_none_or(|at| at.elapsed() > TWICE) {
                if self.chat.waiting.is_empty() {
                    self.send_next_now();
                } else {
                    self.session.as_ref().map(Session::send_now);
                }
            }
        }
        ui.add_space(4.0);
        shown
    }

    fn conversation(&mut self, ui: &mut Ui) {
        if self.chat.items.is_empty() && !self.chat.busy {
            view::column(ui, |ui| self.welcome(ui));
            return;
        }
        let units = self.chat.units(self.start.detail);
        // It would run away under the mouse.
        let holds = self.select.dragging() && !self.start.no_hold;
        let area =
            ScrollArea::vertical().id_salt((self.key, self.generation)).auto_shrink(false).stick_to_bottom(!holds);
        let to_end = std::mem::take(&mut self.to_end);
        let (mut room, mut strip) = (ui.available_rect_before_wrap(), ui.available_rect_before_wrap());
        if !self.start.no_marks {
            room.max.x -= marks::WIDTH;
        }
        strip.min.x = room.max.x;
        let mut beside = ui.new_child(egui::UiBuilder::new().max_rect(room));
        let shown = area.show(&mut beside, |ui| {
            let top = ui.min_rect().top();
            view::column(ui, |ui| self.items(ui, &units));
            // The last line keeps its distance from what Claude does.
            ui.add_space(8.0);
            if to_end {
                // Past the end, so that it stops exactly there: only then does it stay there.
                let past = egui::Rect::from_pos(ui.cursor().min + egui::vec2(0.0, 100.0));
                ui.scroll_to_rect_animation(past, Some(Align::BOTTOM), egui::style::ScrollAnimation::none());
            }
            top
        });
        // New text moves the end only after it is drawn: what Claude does would cover it until the next picture.
        let (drawn, now) = (shown.inner_rect.top() - shown.inner, shown.state.clamped_offset().y);
        let end = shown.content_size.y - shown.inner_rect.height();
        // The end moves on while it goes there, as what Claude does takes its place.
        self.to_end |= to_end && now < end;
        if self.to_end || now - drawn > 0.5 && now > end - 1.0 {
            ui.ctx().request_discard("the conversation has grown");
            ui.ctx().request_repaint();
        }
        match self.held {
            None if self.select.dragging() && !self.start.no_hold => self.held = Some((now, now > end - 1.0)),
            Some((at, was_end)) if !self.select.dragging() => {
                self.held = None;
                // Unless the owner has moved it since.
                if was_end && (now - at).abs() < 1.0 {
                    self.to_end = true;
                    ui.ctx().request_repaint();
                }
            }
            _ => {}
        }
        self.at_end = now > end - 1.0;
        self.shown_at = shown.inner_rect;
        if !self.start.no_marks {
            let sight = marks::Sight { top: now, height: shown.inner_rect.height(), all: shown.content_size.y };
            let text = |unit: usize| match self.chat.items.get(unit) {
                Some(Item::User { text, .. }) => text.as_str(),
                _ => "",
            };
            if let Some(unit) = marks::show(ui, strip, &self.marks, &sight, text) {
                (self.to_mark, self.to_end) = (Some(unit), false);
                ui.ctx().request_repaint();
            }
        }
        let below = shown.content_size.y - shown.state.clamped_offset().y - shown.inner_rect.height();
        if below > 60.0 {
            let place = shown.inner_rect.center_bottom() - egui::vec2(0.0, 22.0);
            let latest = egui::Button::new(RichText::new("Latest").color(theme::accent()));
            let rect = egui::Rect::from_center_size(place, egui::vec2(84.0, 28.0));
            if ui.put(rect, latest).on_hover_text("Ctrl+End").clicked() {
                self.to_end = true;
                ui.ctx().request_repaint();
            }
        }
        // As Claude in a terminal says it. On top, so that nothing moves.
        if let Some((n, at)) = self.select.copied {
            let left = COPIED_TEXT.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.select.copied = None;
                return;
            }
            let text = format!("copied {n} {} to clipboard", if n == 1 { "char" } else { "chars" });
            let size = egui::vec2(260.0, 24.0);
            let place = egui::Rect::from_min_size(shown.inner_rect.right_bottom() - size - egui::vec2(8.0, 4.0), size);
            let mut over = ui.new_child(
                egui::UiBuilder::new().id_salt("copied").max_rect(place).layout(Layout::right_to_left(Align::Center)),
            );
            egui::Frame::new().fill(theme::card()).inner_margin(egui::Margin::symmetric(6, 2)).show(&mut over, |ui| {
                ui.add(egui::Label::new(RichText::new(text).small().color(theme::good())).selectable(false));
            });
            ui.ctx().request_repaint_after(left);
        }
    }

    fn items(&mut self, ui: &mut Ui, units: &[std::ops::Range<usize>]) {
        let width = ui.available_width();
        let drawn = (width, theme::terminal());
        if drawn != self.drawn {
            self.drawn = drawn;
            self.heights.clear();
        }
        self.select.begin(ui, self.generation);
        if self.chat.live_text.is_empty()
            && let Some(done) = units.iter().rfind(|u| matches!(self.chat.items[u.start], Item::Text(_)))
        {
            self.select.settle(done.start);
        }
        let first = select::next(ui);
        let here = self.find.as_ref().filter(|f| f.scope == Scope::Chat);
        let (current, wanted) = (here.and_then(Find::current), here.map(|f| f.text.trim().to_owned()));
        let jump = self.find.as_mut().and_then(Find::take_jump);
        let (to_mark, origin) = (self.to_mark.take(), ui.cursor().top());
        self.marks.clear();
        self.earlier(ui);
        let (mut back, mut wants) = (None, false);
        for unit in units {
            let top = ui.cursor().top();
            if matches!(self.chat.items[unit.start], Item::User { .. }) {
                self.marks.push((unit.start, top - origin));
            }
            if to_mark.is_some_and(|m| unit.contains(&m)) {
                let place = egui::Rect::from_pos(egui::pos2(ui.cursor().left(), top - 2.0));
                ui.scroll_to_rect_animation(place, Some(Align::TOP), egui::style::ScrollAnimation::none());
            }
            let go = |ui: &Ui, high: f32| {
                if let Some((_, part)) = jump.filter(|j| unit.contains(&j.0)) {
                    let place = egui::pos2(ui.cursor().left(), top + high * part);
                    let none = egui::style::ScrollAnimation::none();
                    ui.scroll_to_rect_animation(egui::Rect::from_pos(place), Some(Align::Center), none);
                }
            };
            if let Some(h) = self.heights.get(&unit.start)
                && !ui.clip_rect().y_range().intersects(egui::Rangef::new(top, top + h))
            {
                go(ui, *h);
                ui.allocate_space(egui::vec2(width, *h));
                continue;
            }
            let items = &self.chat.items[unit.clone()];
            // Apart from the others: one that is too wide must not make the rest wrap outside the window.
            let room = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(width, ui.available_height()));
            let mut own = ui.new_child(egui::UiBuilder::new().id_salt(("unit", unit.start)).max_rect(room));
            let start = select::next(ui);
            view::unit(&mut own, &mut self.cache, items, self.start.detail);
            if std::mem::take(&mut self.cache.wants) {
                (wants, self.pictures_at) = (true, Some(unit.start));
            }
            self.select.unit(ui, unit.start, start, room.min);
            let size = egui::vec2(width, own.min_rect().height());
            go(ui, size.y);
            let rect = ui.allocate_space(size).1;
            self.heights.insert(unit.start, size.y);
            if current.is_some_and(|c| unit.contains(&c.0)) {
                let x = rect.left() - view::MARGIN / 2.0;
                ui.painter().vline(x, rect.y_range(), egui::Stroke::new(2.0, theme::warn()));
            }
            // In the free margin, so it covers no text. It stays while the mouse is on its way there.
            let row = egui::Rect::from_min_max(rect.min, rect.max + egui::vec2(view::MARGIN, 0.0));
            if let [Item::Text(text)] = &self.chat.items[unit.clone()]
                && ui.rect_contains_pointer(row)
            {
                let done = self.copied.is_some_and(|c| c.0 == unit.start && c.1.elapsed() < COPIED);
                let place = egui::Rect::from_min_size(rect.right_top() + egui::vec2(1.0, 0.0), egui::vec2(18.0, 18.0));
                let mut over = ui.new_child(egui::UiBuilder::new().id_salt(("copy", unit.start)).max_rect(place));
                let (mark, color) = if done { ("✔", theme::good()) } else { ("🗐", theme::dim()) };
                let r = over.put(place, egui::Button::new(RichText::new(mark).small().color(color)).frame(false));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Copy this reply"));
                if r.on_hover_text(if done { "Copied" } else { "Copy this reply" }).clicked() {
                    ui.ctx().copy_text(text.clone());
                    self.copied = Some((unit.start, Instant::now()));
                    ui.ctx().request_repaint_after(COPIED);
                }
            }
            if ui.rect_contains_pointer(rect) && self.switching.is_none() && self.chat.way_back(unit.start).is_some() {
                let size = egui::vec2(120.0, 24.0);
                let place = egui::Rect::from_min_size(rect.right_top() + egui::vec2(-size.x - 5.0, 5.0), size);
                // On top of the card, so nothing moves when the mouse passes.
                let mut over = ui.new_child(egui::UiBuilder::new().id_salt(("back", unit.start)).max_rect(place));
                let button = egui::Button::new(RichText::new("Go back to here").small().color(theme::accent()));
                let about = "Undo what came after: the conversation, the files or both. You choose next";
                if over.put(place, button).on_hover_text(about).clicked() {
                    back = Some(unit.start);
                }
            }
        }
        if wants {
            self.load_pictures();
        }
        if let Some(index) = back {
            self.ask_rewind(index);
        }
        if let Some(wanted) = wanted {
            select::mark(ui, first, &wanted);
        }
        let (start, top) = (select::next(ui), ui.cursor().min);
        if !self.chat.live_thinking.is_empty() && self.start.detail != Detail::Normal {
            let tail: Vec<&str> = self.chat.live_thinking.lines().rev().take(4).collect();
            let tail = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            ui.label(RichText::new(tail).color(theme::dim()));
        }
        if theme::terminal() {
            if !self.chat.live_text.is_empty() {
                ui.add_space(plain::LINE);
                ui.push_id("live", |ui| plain::reply(ui, &mut self.cache, &self.chat.live_text));
            }
        } else if !self.chat.live_text.is_empty() {
            ui.push_id("live", |ui| view::markdown(ui, &mut self.cache.md, &self.chat.live_text));
        }
        if let Some((_, time)) = self.worked.filter(|w| w.0 == self.generation && !self.chat.busy) {
            plain::worked(ui, time);
        }
        self.select.unit(ui, select::LIVE, start, top);
        let all = &self.chat.items;
        self.select.end(ui, !self.start.no_copy, |unit| match all.get(unit)? {
            Item::Text(text) | Item::User { text, .. } => Some(text.clone()),
            _ => None,
        });
    }

    /// Above the first item: there is more in the file.
    fn earlier(&mut self, ui: &mut Ui) {
        if !self.chat.earlier {
            return;
        }
        let loads = self.older.is_some();
        let text = if loads { "Loading older messages…" } else { "Show earlier messages" };
        let about =
            "They are not in memory, to save it. A click reads the part before this from the file of the conversation";
        if ui.add_enabled(!loads, egui::Button::new(text)).on_hover_text(about).clicked() {
            self.load_earlier(self.start.keep.text);
        }
        ui.add_space(8.0);
    }

    /// An empty conversation: where we are, and the ways to go on.
    fn welcome(&mut self, ui: &mut Ui) {
        ui.add_space((ui.available_height() * 0.3).min(220.0));
        let folder = name_of(&self.start.cwd);
        ui.label(RichText::new(format!("What should Claude do in {folder}?")).heading());
        ui.label(RichText::new(self.start.cwd.to_string_lossy()).small().color(theme::dim()));
        ui.add_space(8.0);
        let last = self.sessions.iter().find(|s| !s.open_elsewhere);
        let last =
            last.map(|s| (s.id.clone(), s.file.clone(), format!("Go on with: {} ({})", s.title, ago(s.changed))));
        if let Some((id, file, text)) = last
            && ui.add(egui::Button::new(text).truncate()).clicked()
        {
            self.resume(id, file);
        }
        ui.label(RichText::new("/ or Ctrl+Shift+P for commands, Ctrl+/ for all keys").small().color(theme::dim()));
    }

    fn shell_status(&mut self, ui: &mut Ui) {
        if self.shell.is_some() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                ui.label(RichText::new("Your command is running").color(theme::dim()));
                if ui.button(RichText::new("Stop command").color(theme::bad())).clicked() {
                    self.stop_shell();
                }
            });
        } else if self.input.starts_with('!') {
            let about = "Runs in PowerShell. Claude gets the result with your next message";
            ui.label(RichText::new(about).small().color(theme::accent()));
        }
    }

    /// What Claude is doing and for how long.
    fn status(&mut self, ui: &mut Ui) {
        if theme::terminal() {
            let time = self.busy_since.map_or(Duration::ZERO, |t| t.elapsed());
            return plain::status(ui, &self.chat.doing(), time);
        }
        let s = self.busy_since.map_or(0, |t| t.elapsed().as_secs());
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(14.0));
            ui.label(RichText::new(format!("{}:{:02}", s / 60, s % 60)).monospace().color(theme::dim()));
            ui.add(egui::Label::new(RichText::new(self.chat.doing()).color(theme::dim())).truncate());
        });
    }

    fn show_detail(&mut self, detail: Detail) {
        self.start.detail = detail;
        self.heights.clear();
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        if self.in_terminal() {
            return;
        }
        let ctrl = Modifiers::CTRL;
        let both = ctrl | Modifiers::SHIFT;
        let key = |m, k| ui.input_mut(|i| i.consume_key(m, k));
        if key(both, Key::P) {
            self.start.commands = !self.start.commands;
        }
        if key(ctrl, Key::O) {
            let detail = Some(self.start.detail.next());
            self.choose(Choices { detail, ..self.mine.clone() });
        }
        if key(ctrl, Key::F) {
            self.search();
        }
        if key(ctrl, Key::L) {
            self.want_focus = true;
        }
        let changes = key(ctrl, Key::D);
        if key(ctrl, Key::End) {
            self.to_end = true;
        }
        let step = if key(Modifiers::ALT, Key::ArrowUp) { -1 } else { key(Modifiers::ALT, Key::ArrowDown).into() };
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

    /// The next of the everyday permission modes, as Shift+Tab does in the terminal. Never one that checks nothing.
    fn next_mode(&mut self) {
        if self.chat.task.is_some() {
            return self.chat.note(FOR_ANOTHER, false);
        }
        let same = |a: &str, b: &str| a == b || [a, b].iter().all(|m| ["manual", "default"].contains(m));
        let safe = |m: &&String| ["manual", "default", "acceptEdits", "plan", MODE].contains(&m.as_str());
        let modes: Vec<&String> = self.modes.iter().filter(safe).collect();
        let now = self.chat.mode.as_deref().unwrap_or("default");
        let at = modes.iter().position(|m| same(m, now)).map_or(0, |at| at + 1);
        if let (Some(s), false) = (&self.session, modes.is_empty()) {
            s.set_permission_mode(modes[at % modes.len()]);
        }
    }
}

impl App {
    /// The TODO command for the chats that work by themselves, and one AutoPilot per folder: the chat that was told first keeps it.
    fn one_pilot(&mut self) {
        if !self.chat.auto.mode.runs() {
            return;
        }
        let called = crate::tidy::called(&self.start.store, &self.start.cwd);
        if self.chat.auto.mode != autorun::Mode::Pilot {
            self.chat.auto.pilot_todo = called;
            return;
        }
        let chats = std::iter::once(&mut self.chat).chain(self.parked.iter_mut().map(|p| &mut p.chat));
        let mut chats: Vec<_> = chats.filter(|c| c.task.is_none()).collect();
        let holder = chats.iter().position(|c| !c.ended && c.auto.is_pilot());
        // None yet: the one on screen.
        let holder = holder.unwrap_or_default();
        for (n, chat) in chats.iter_mut().enumerate() {
            chat.auto.pilot_taken = n != holder;
            chat.auto.pilot_todo.clone_from(&called);
        }
    }

    /// Runs also while the project or the window is not on screen.
    pub fn logic(&mut self, ctx: &egui::Context, window: egui::ViewportId) {
        // The window takes `news` back once the project is on screen.
        self.news_here &= self.news;
        self.chat.auto.requests = self.may_ask && self.chat.task.is_none();
        self.one_pilot();
        self.receive();
        self.shell_again();
        self.time();
        self.move_over();
        self.look_at_tab();
        self.keep_tasks();
        self.after_reset();
        self.keep_time();
        self.keep_short();
        self.tell_keeper();
        if std::mem::take(&mut self.alert) {
            self.start.notify.give(ctx, window);
        }
    }

    /// Any move of the mouse or key here is a sign of the owner. The first one after a long time brings the news.
    fn look_for_owner(&mut self, ui: &Ui) {
        let sign = |e: &egui::Event| {
            matches!(e, egui::Event::PointerMoved(_) | egui::Event::Key { .. } | egui::Event::Text(_))
        };
        let here = ui.input(|i| i.events.iter().any(sign));
        if self.seen.is_some() && !here || self.coming_back {
            return;
        }
        if here
            && self.session.is_some()
            && self.switching.is_none()
            && let Some(what) = self.chat.owner_is_back()
        {
            self.act(self.generation, what);
            self.to_end = true;
        }
        let seen = self.seen.as_ref().filter(|_| !self.start.no_away);
        let news = seen.and_then(|s| s.since(self.generation, &self.chat));
        self.away = news.or(self.away.take());
        self.seen = Some(Seen::now(self.generation, &self.chat));
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        self.look_for_owner(ui);
        self.cache.show_large(ui);
        if self.narrow {
            let side = Panel::left("narrow side").resizable(false).frame(egui::Frame::NONE.inner_margin(3));
            side.exact_size(26.0).show(ui, |ui| self.expand(ui));
        } else {
            Panel::left("side").default_size(230.0).size_range(160.0..=420.0).show(ui, |ui| self.side(ui));
        }
        self.assets(ui);
        if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Backtick)) {
            self.toggle_terminal();
        }
        // Before the message field, which would take Escape to stop Claude.
        self.ask_if_sure(ui);
        self.ask_to_clean(ui);
        self.shortcuts(ui);
        self.refused(ui);
        self.commands(ui);
        // Before the message field, which would take Escape to stop Claude.
        self.terminal(ui);
        if !self.tab(ui) {
            // Both before the message field, where Escape stops Claude.
            self.watch(ui);
            self.search_bar(ui);
            self.work_list(ui);
            let shown = Panel::bottom("bottom").show_separator_line(false).show(ui, |ui| self.below(ui));
            let area = shown.response.rect;
            let (top, bottom) = shown.inner.map_or((Foot::default().top, Foot::default().bottom), |card| {
                (area.max.y - card.min.y, area.max.y - card.max.y)
            });
            // A longer message, its pictures and what waits above the field take their place from the conversation only.
            // That of the side panel stays.
            let pictures = !self.pictures.is_empty() || self.loading > 0;
            let empty = self.input.is_empty() && self.voice_problem.is_none();
            let timers = self.timing.is_some() || !self.timed.is_empty() || !self.chat.timers.is_empty();
            let plain = empty && !pictures && !timers && self.chat.waiting.is_empty();
            // The line of the side panel goes on in the one above the field, whichever look draws that.
            let start = self.rule_at.unwrap_or(area.min.y + self.raised);
            if self.rule_at.is_none() {
                let line = ui.visuals().widgets.noninteractive.bg_stroke;
                // As egui draws that of the side panel.
                ui.painter().hline(area.x_range(), start + 0.5 * line.width, line);
            }
            self.lines.1 = start;
            let height = if plain { area.max.y - start } else { self.foot.height - self.foot.top + top };
            let foot = Foot { height, top, bottom };
            // Less than a point is only rounding.
            let same = !plain && (top - self.foot.top).abs() < 1.0;
            if foot != self.foot && !same {
                self.foot = foot;
                ui.ctx().request_repaint();
            }
            self.passing(ui);
            egui::CentralPanel::default().show(ui, |ui| {
                if !self.show_found(ui) && !self.show_changes(ui) {
                    self.conversation(ui);
                }
            });
        }
    }
}

/// The hint of the message field in so many lines, with `end` behind it.
fn shortened(ui: &Ui, hint: &str, end: &str, wide: f32, lines: usize) -> String {
    const LONG: &str = "Message Claude. Enter sends, Shift+Enter makes a new line";
    let font = egui::TextStyle::Body.resolve(ui.style());
    let fits = |text: &str| {
        let text = ui.painter().layout(text.to_owned(), font.clone(), egui::Color32::WHITE, wide.max(20.0));
        text.rows.len() <= lines
    };
    let whole = format!("{hint}{end}");
    if fits(&whole) {
        return whole;
    }
    let short = "Message Claude. Shift+Enter new line, / commands, @ files, ! command";
    if hint.starts_with(LONG) && fits(short) {
        return short.to_owned();
    }
    let ends: Vec<usize> = hint.char_indices().map(|c| c.0).collect();
    let cut = |n: usize| format!("{}…{end}", hint[..ends[n]].trim_end());
    let most = ends.partition_point(|at| fits(&format!("{}…{end}", hint[..*at].trim_end())));
    cut(most.saturating_sub(1).min(ends.len() - 1))
}

/// Under the name of the project: a bright line that fades out to the right. A terminal has only plain ones.
fn fading_line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 9.0), egui::Sense::hover());
    let bar = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), 2.0));
    if theme::terminal() {
        ui.painter().rect_filled(bar.with_max_y(bar.min.y + 1.0), 0.0, theme::accent());
        return;
    }
    let (from, to) = (theme::accent(), egui::Color32::TRANSPARENT);
    let mut mesh = egui::Mesh::default();
    for (at, color) in
        [(bar.left_top(), from), (bar.right_top(), to), (bar.right_bottom(), to), (bar.left_bottom(), from)]
    {
        mesh.colored_vertex(at, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}

/// A collapsed panel: one button as high as the window. `no`: why it can't be opened now. Gives whether it was clicked.
fn high_button(ui: &mut Ui, sign: &str, name: &str, no: Option<&str>) -> bool {
    ui.spacing_mut().button_padding.x = 0.0;
    let size = ui.available_size();
    let button = egui::Button::new(RichText::new(sign).color(theme::accent()));
    let r = ui.add_enabled_ui(no.is_none(), |ui| ui.add_sized(size, button)).inner;
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, no.is_none(), name));
    r.on_hover_text(name).on_disabled_hover_text(no.unwrap_or_default()).clicked()
}

/// The name of a folder, for the screen.
pub fn name_of(folder: &std::path::Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

/// The name of the command that this message is. It has to stand alone to be one.
fn command_of(text: &str) -> Option<&str> {
    text.strip_prefix('/').and_then(|t| t.split_whitespace().next())
}

/// Puts a message of the owner in the conversation and gives it as Claude takes it. `waits`: Claude is at work and reads it later.
pub fn compose(chat: &mut Chat, text: String, pictures: Vec<Picture>, waits: bool) -> Value {
    let command = command_of(&text);
    let mut shells = if command.is_some() { Vec::new() } else { chat.take_shells() };
    chat.spoken();
    chat.auto.asks |= text.starts_with(todos::RESOLVE);
    if command.is_none() {
        shells.extend(chat.auto.news());
    }
    let full = match command {
        Some("compact") => autorun::compact(text.strip_prefix("/compact").unwrap_or_default()),
        _ if text == cleanup::SAID => cleanup::task(),
        _ => text.clone(),
    };
    let mut message = request::user_content(attach::content(&full, &pictures, &shells));
    // Claude echoes a message with commands in it only if it has an id from us, and a rewind needs one.
    let uuid = (waits || !shells.is_empty()).then(new_uuid);
    let text = if text.trim_end() == "/compact" { autorun::COMPACTED.to_owned() } else { text };
    if let Some(id) = &uuid {
        message["uuid"] = json!(id);
    }
    let pictures = pictures.into_iter().map(|p| p.data).collect();
    match uuid {
        Some(uuid) if waits => chat.waiting.push(Waiting { uuid, text, pictures, shells, whole: true, back: None }),
        uuid => chat.said(&text, pictures, uuid),
    }
    message
}

/// A random UUID (version 4).
pub fn new_uuid() -> String {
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

/// The same for a narrow list.
fn short_ago(t: std::time::SystemTime) -> String {
    ago(t).replace("just now", "now").replace(" days ago", "d").replace(" min ago", "m").replace(" h ago", "h")
}

pub fn ago(t: std::time::SystemTime) -> String {
    let s = t.elapsed().unwrap_or_default().as_secs();
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

pub fn save_png(path: &std::path::Path, image: &egui::ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut png = png::Encoder::new(file, image.width() as u32, image.height() as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
    png.write_header()?.write_image_data(&bytes)?;
    Ok(())
}

/// What the app starts if no Claude was found: Windows may still know one.
pub const NO_CLAUDE: &str = "claude.exe";

/// Why Claude did not start, and what to do about it.
pub fn no_start(exe: &Path, cwd: &Path, e: &std::io::Error) -> String {
    if !cwd.is_dir() {
        return format!("Claude did not start: the folder {} is gone", cwd.display());
    }
    if exe != Path::new(NO_CLAUDE) {
        return format!("Claude did not start: {e}");
    }
    "Claude Code is not installed, and Claude HUD needs it. To install it, open PowerShell and run:\n\n\
     irm https://claude.ai/install.ps1 | iex\n\n\
     Then run claude there once to sign in. After that, send your message here again; the app finds Claude by itself."
        .to_owned()
}
