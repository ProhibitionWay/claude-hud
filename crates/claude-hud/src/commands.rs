//! The command panel: everything Claude can be told with a `/`, in groups, by a click.
//!
//! The commands come from Claude itself. The tables here only sort them; one they don't know goes under "Other".

use crate::{
    options::{self, Draft, Options},
    theme,
};
use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Ui};
use serde_json::Value;

/// What a click asks for.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// Send it now.
    Run(String),
    /// Put it in the message field.
    Fill(String),
    /// Open the terminal Claude with it.
    Terminal(String),
    Model(String),
    Effort(String),
    Start(options::Click),
}

struct Group {
    title: &'static str,
    /// Quick and harmless: one click runs them.
    run: &'static [&'static str],
    /// They start work, cost something or need more words: a click only writes them in the message field.
    fill: &'static [&'static str],
}

const GROUPS: &[Group] = &[
    Group {
        title: "Conversation",
        run: &["clear", "compact", "context", "recap", "rename"],
        fill: &["goal", "loop", "send-to-project"],
    },
    Group {
        title: "Model and settings",
        run: &["model", "effort", "fast", "advisor", "output-style", "autocompact", "color", "focus"],
        fill: &["config", "update-config", "auto-mode-setup", "import"],
    },
    Group {
        title: "Code",
        run: &[],
        fill: &[
            "init",
            "run",
            "verify",
            "code-review",
            "security-review",
            "ultrareview",
            "simplify",
            "batch",
            "design-sync",
            "run-skill-generator",
            "team-onboarding",
        ],
    },
    Group {
        title: "Usage and health",
        run: &["usage", "list-agents"],
        fill: &["usage-credits", "insights", "doctor", "skill-doctor", "debug", "heapdump"],
    },
    Group { title: "Tools and plugins", run: &["reload-skills", "reload-plugins"], fill: &["mcp"] },
];

/// Screens of the real `claude`. It does not report them to us, so they are listed here: name, what it does, runs on a click.
/// One that a later version drops only makes `claude` say so.
const SCREENS: &[(&str, &str, bool)] = &[
    ("config", "All settings on one screen", true),
    ("status", "Version, model, account and connection", true),
    ("permissions", "What Claude may do without asking, here in the app", true),
    ("memory", "Edit CLAUDE.md files and automatic memory", true),
    ("hooks", "Show your hooks", true),
    ("mcp", "MCP servers: state, sign in, on and off", true),
    ("plugin", "Find, install and remove plugins", true),
    ("skills", "List skills, turn them on and off", true),
    ("sandbox", "Sandbox for commands", true),
    ("add-dir", "Let Claude work in one more folder", false),
    ("cd", "Move this conversation to another folder", false),
    ("rewind", "Go back to an earlier point, for the conversation, the files or both", true),
    ("branch", "Try another direction in a copy of this conversation", true),
    ("resume", "Pick an earlier conversation", true),
    ("btw", "Ask a side question that stays out of the conversation", false),
    ("diff", "The changes in the project, here in the app (Ctrl+D)", true),
    ("tasks", "Work in the background: look at it, stop it", true),
    ("workflows", "Progress of running workflows", true),
    ("background", "Let this conversation go on in the background", false),
    ("schedule", "Tasks that run in the cloud at set times", false),
    ("artifacts", "Your artifacts: open them, copy links", true),
    ("export", "Save the conversation as text", true),
    ("copy", "Copy Claude's last answer", true),
    ("theme", "Colours of the terminal version", true),
    ("statusline", "Set up the status line of the terminal version", false),
    ("keybindings", "Open your file with keyboard shortcuts", true),
    ("voice", "Dictate instead of typing", true),
    ("remote-control", "Go on from your phone or claude.ai", false),
    ("teleport", "Bring a cloud session here", true),
    ("desktop", "Go on in the Claude desktop app", false),
    ("mobile", "QR code for the phone app", true),
    ("ide", "Connect to your code editor", true),
    ("chrome", "Claude in Chrome", true),
    ("install-github-app", "Set up Claude for a GitHub repository", false),
    ("install-slack-app", "Set up Claude in Slack", false),
    ("login", "Sign in to your account", false),
    ("logout", "Sign out of your account", false),
    ("upgrade", "Change your plan", false),
    ("privacy-settings", "Privacy settings of your account", true),
    ("changelog", "What is new in each version", true),
    ("powerup", "Short lessons about features", true),
    ("feedback", "Send feedback to Anthropic", false),
    ("bug", "Report a bug to Anthropic", false),
    ("help", "Help of the terminal version", true),
];

/// Least width of a command's button.
const TILE: f32 = 115.0;

/// Only the real `claude` has this one, as far as we know.
pub fn is_screen(name: &str) -> bool {
    SCREENS.iter().any(|s| s.0 == name)
}

pub struct Entry {
    pub name: String,
    pub about: String,
    pub hint: String,
    /// What can follow the command: shown, sent, tooltip.
    pub choices: Vec<(String, String, String)>,
    pub run: bool,
    pub terminal: bool,
}

/// Every command, sorted into titled groups. `terminal`: the ones Claude says work only in the terminal.
pub fn groups(info: &Value, terminal: &[String]) -> Vec<(&'static str, Vec<Entry>)> {
    let mut groups: Vec<(&str, Vec<Entry>)> = GROUPS.iter().map(|g| (g.title, Vec::new())).collect();
    let (mut own, mut other) = (Vec::new(), Vec::new());
    for c in info["commands"].as_array().into_iter().flatten() {
        let text = |key: &str| c[key].as_str().unwrap_or_default().to_owned();
        let (name, hint) = (text("name"), text("argumentHint"));
        if name.is_empty() {
            continue;
        }
        let place = GROUPS.iter().position(|g| g.run.contains(&&*name) || g.fill.contains(&&*name));
        let entry = Entry {
            about: c["menuDescription"].as_str().map_or_else(|| text("description"), str::to_owned),
            choices: choices(info, &name, &hint),
            run: place.is_some_and(|i| GROUPS[i].run.contains(&&*name)),
            terminal: terminal.contains(&name),
            name,
            hint,
        };
        match place {
            Some(i) => groups[i].1.push(entry),
            None if c["builtin"] == true => other.push(entry),
            None => own.push(entry),
        }
    }
    // The order of the tables: the most used first.
    for (group, (_, entries)) in GROUPS.iter().zip(&mut groups) {
        entries.sort_by_key(|e| group.run.iter().chain(group.fill).position(|n| *n == e.name));
    }
    groups.push(("Your own and from plugins", own));
    groups.push(("Other", other));
    let screen = |&(name, about, run): &(&str, &str, bool)| Entry {
        name: name.into(),
        about: about.into(),
        hint: String::new(),
        choices: Vec::new(),
        run,
        terminal: true,
    };
    groups.push(("Screens in the terminal", SCREENS.iter().map(screen).collect()));
    groups.retain(|g| !g.1.is_empty());
    groups
}

fn choices(info: &Value, name: &str, hint: &str) -> Vec<(String, String, String)> {
    let same = |s: &str| (s.to_owned(), s.to_owned(), String::new());
    match name {
        "model" => info["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let about = m["description"].as_str().unwrap_or_default();
                Some((m["displayName"].as_str()?.to_owned(), m["value"].as_str()?.to_owned(), about.to_owned()))
            })
            .collect(),
        "output-style" => info["available_output_styles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(same)
            .collect(),
        _ => words(hint).into_iter().map(same).collect(),
    }
}

/// The words of a hint that is one plain choice, like `[on|off]`.
fn words(hint: &str) -> Vec<&str> {
    let inside = |open, close| hint.trim().strip_prefix(open)?.strip_suffix(close);
    match inside('[', ']').or_else(|| inside('<', '>')) {
        Some(list) if list.contains('|') && !list.contains(['[', ']']) => {
            list.split('|').map(str::trim).filter(|w| !w.is_empty() && !w.contains(['<', '>', ' ', '…'])).collect()
        }
        _ => Vec::new(),
    }
}

/// The first sentence, and never a wall of text.
fn short(about: &str) -> String {
    let line = about.lines().next().unwrap_or_default();
    let line = line.split_inclusive(". ").next().unwrap_or_default().trim();
    if line.chars().count() <= 160 { line.to_owned() } else { line.chars().take(159).chain(['…']).collect() }
}

/// Buttons of one width, in as many columns as fit.
pub fn tiles<T>(ui: &mut Ui, all: &[T], mut draw: impl FnMut(&mut Ui, &T)) {
    let gap = 6.0;
    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
    let columns = ((ui.available_width() + gap) / (TILE + gap)).floor().max(1.0);
    let size = egui::vec2((ui.available_width() + gap) / columns - gap, 26.0);
    for row in all.chunks(columns as usize) {
        ui.horizontal(|ui| {
            for one in row {
                ui.allocate_ui_with_layout(size, Layout::top_down_justified(Align::Min), |ui| {
                    ui.set_min_size(size);
                    draw(ui, one);
                });
            }
        });
    }
}

pub fn panel(
    ui: &mut Ui,
    info: &Value,
    terminal: &[String],
    search: &mut String,
    start: &Options,
    draft: &mut Draft,
) -> Option<Action> {
    let mut action = None;
    ui.add_space(6.0);
    ui.label(RichText::new("COMMANDS").color(theme::accent()));
    let field = egui::TextEdit::singleline(search).hint_text("Search commands").desired_width(f32::INFINITY);
    ui.add(field);
    let wanted = search.trim().trim_start_matches('/').to_lowercase();
    let fits = |e: &Entry| e.name.to_lowercase().contains(&wanted) || e.about.to_lowercase().contains(&wanted);
    let mut none = true;
    ScrollArea::vertical().id_salt("commands").auto_shrink(false).show(ui, |ui| {
        if info.is_null() {
            ui.label(RichText::new("Claude's own list comes when it has started.").color(theme::dim()));
        }
        let open = (!wanted.is_empty()).then_some(true);
        if options::fits(&wanted) {
            none = false;
            egui::CollapsingHeader::new("Start options").default_open(true).open(open).show(ui, |ui| {
                action = options::show(ui, info, start, draft, &wanted).map(Action::Start);
            });
        }
        for (title, entries) in groups(info, terminal) {
            let shown: Vec<_> = entries.iter().filter(|e| fits(e)).collect();
            if shown.is_empty() {
                continue;
            }
            none = false;
            egui::CollapsingHeader::new(title).default_open(true).open(open).show(ui, |ui| {
                tiles(ui, &shown, |ui, e| {
                    if let Some(a) = tile(ui, e) {
                        action = Some(a);
                    }
                });
            });
        }
        if none {
            ui.label(RichText::new("No command fits.").color(theme::dim()));
        }
    });
    action
}

fn tile(ui: &mut Ui, e: &Entry) -> Option<Action> {
    let command = format!("/{}", e.name);
    let click = match (e.choices.is_empty(), e.run, e.terminal) {
        (false, ..) => "Click: choose",
        (_, true, true) => "Click: opens in the terminal",
        (_, true, false) => "Click: runs now",
        (_, false, _) => "Click: goes to the message field",
    };
    let tip = |ui: &mut Ui| {
        ui.set_max_width(320.0);
        ui.label(RichText::new(&command).strong());
        ui.label(short(&e.about));
        if !e.hint.is_empty() && e.choices.is_empty() {
            ui.label(RichText::new(format!("{command} {}", e.hint)).small().color(theme::dim()));
        }
        ui.label(RichText::new(click).small().color(theme::accent()));
    };
    let button = || egui::Button::new(&command).truncate().min_size(egui::vec2(0.0, 26.0));
    if e.choices.is_empty() {
        let clicked = ui.add(button()).on_hover_ui(tip).clicked();
        return clicked.then_some(match (e.run, e.terminal) {
            (true, true) => Action::Terminal(command),
            (true, false) => Action::Run(command),
            (false, _) => Action::Fill(command),
        });
    }
    let mut action = None;
    let (menu, _) = egui::containers::menu::MenuButton::from_button(button()).ui(ui, |ui| {
        for (shown, value, about) in &e.choices {
            let mut r = ui.button(shown);
            if !about.is_empty() {
                r = r.on_hover_text(about);
            }
            if r.clicked() {
                action = Some(match e.name.as_str() {
                    "model" => Action::Model(value.clone()),
                    // "auto" is no level: only the command knows it.
                    "effort" if value != "auto" => Action::Effort(value.clone()),
                    _ if e.terminal => Action::Terminal(format!("{command} {value}")),
                    _ => Action::Run(format!("{command} {value}")),
                });
                ui.close();
            }
        }
        if ui.button("Type it…").clicked() {
            action = Some(Action::Fill(command.clone()));
            ui.close();
        }
    });
    menu.on_hover_ui(tip);
    action
}
