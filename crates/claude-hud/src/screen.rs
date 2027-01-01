//! The settings screen: what counts for all projects, or for one of them. A menu of groups at the left, parts that fold, and a
//! search over all of them. What is in a part is drawn by the window (`Window::settings`) and by `settings.rs`.

use crate::{
    settings::{self, Part},
    theme,
};
use eframe::egui::{self, Align, ComboBox, Layout, RichText, ScrollArea, Ui, vec2};

/// An entry of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Look,
    Signs,
    Start,
    Chats,
    ClaudeChat,
    Updates,
    Secure,
    Phone,
    Assets,
    Queue,
    /// What a project can choose for itself too.
    Part(Part),
}

impl Group {
    fn name(self, project: bool) -> &'static str {
        match self {
            Group::Look => "Appearance",
            Group::Signs => "Notifications",
            Group::Start => "Start and close",
            Group::Chats => "Conversations",
            Group::ClaudeChat => "Claude Chat",
            Group::Updates => "Updates",
            Group::Secure => "Secure Chat",
            Group::Phone => "Phone",
            Group::Assets => "Asset generation",
            Group::Queue => "Live Queue",
            Group::Part(p) => p.name(project),
        }
    }
}

/// A part that folds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum One {
    Theme,
    Drawing,
    Signs,
    Plays,
    Opens,
    Closes,
    Helps,
    Select,
    Memory,
    Spelling,
    Updates,
    Secure,
    Phone,
    Assets,
    Queue,
    Part(Part),
}

/// A part, where it stands, its title, and the words the search knows it by: the names of all that is in it, and what else one may type.
pub struct Card {
    pub group: Group,
    pub one: One,
    pub title: &'static str,
    words: &'static str,
}

const fn card(group: Group, one: One, title: &'static str, words: &'static str) -> Card {
    Card { group, one, title, words }
}

const GLOBAL: [Card; 15] = [
    card(
        Group::Look,
        One::Theme,
        "THEME",
        "look colors JARVIS J.A.R.V.I.S. Claude terminal Night City Animation at the start intro Jarvis in 3D Clawd in 3D Cyber in 3D 2D flat",
    ),
    card(
        Group::Look,
        One::Drawing,
        "DRAWING",
        "Draw with Direct3D 12 instead of OpenGL white window graphics remote desktop",
    ),
    card(
        Group::Signs,
        One::Signs,
        "WHEN CLAUDE NEEDS YOU",
        "sign asks something is done and nothing goes on by itself Flash in the taskbar Sound beep",
    ),
    card(
        Group::Signs,
        One::Plays,
        "PLAY-TESTS",
        "Show a large notice on top of all windows until I click it or the test is over Flash in the taskbar until I use the window \
         Play a sound Chime Bell Alarm volume alert game Try it",
    ),
    card(
        Group::Start,
        One::Opens,
        "WHEN THE APP STARTS",
        "open No projects open The projects of last time, with new chats The projects of last time and their conversations",
    ),
    card(
        Group::Start,
        One::Closes,
        "WHEN A WINDOW CLOSES",
        "Keep Claude running when a window or the app closes background",
    ),
    card(
        Group::Chats,
        One::Helps,
        "HELP WHILE YOU WORK",
        "Send messages \"When idle\" interrupt Suggest the next message suggestion Show what happened while you were away",
    ),
    card(
        Group::Chats,
        One::Select,
        "READING AND SELECTING",
        "Hold the conversation still while you select text Copy selected text by itself clipboard \
         Show marks for your messages beside the conversation strip Show the project's TODO list in the side panel reminders Haiku cost tokens Show \"Working on\" above the chat tasks hide",
    ),
    card(Group::Chats, One::Memory, "MEMORY", "Keep in memory of each conversation Messages Pictures compaction older"),
    card(
        Group::ClaudeChat,
        One::Spelling,
        "SPELLING",
        "Check spelling in the message field spell checker misspelled words dictionary Hold back a message with misspelled words Enter",
    ),
    card(
        Group::Updates,
        One::Updates,
        "NEW VERSIONS OF THE APP",
        "Show What's new in the side panel notes features Look for new versions of the app Check now Get new versions of the app by itself GitHub release \
         Let Claude check each new version, and build it on this PC safe source \
         Restart by itself when a new version of the app is there",
    ),
    card(
        Group::Secure,
        One::Secure,
        "SECURE CHAT",
        "Show Secure Chat at the top requests friend person Global Chat public everybody",
    ),
    card(
        Group::Phone,
        One::Phone,
        "PHONE",
        "Let my phone connect Android app pair code Tailscale home network Add a phone Remove",
    ),
    card(
        Group::Assets,
        One::Assets,
        "ASSET GENERATION",
        "Let Claude make assets on this PC pictures images videos 3D models sound effects music ComfyUI graphics card hardware license",
    ),
    card(
        Group::Queue,
        One::Queue,
        "LIVE QUEUE",
        "Show Live Queue Show when empty Times Queue order place in line longest wait least hardware time Tests at the same time Play-Tests go first Run Play-Tests as Resource Heavy Normal builds take a turn Packaged builds take a turn Packaged builds are Resource Heavy Work while waiting \
         Longest turn Longest test Close a Play-Test without you away Priority Resource Heavy taking turns",
    ),
];

/// What the project screen has, in the order of its menu. The defaults have the same.
const PARTS: [Card; 6] = [
    card(
        Group::Part(Part::Claude),
        One::Part(Part::Claude),
        "",
        "Model Effort thinking Permission mode Detail Remote Control phone",
    ),
    card(Group::Part(Part::Alone), One::Part(Part::Alone), "", "Context limit compact tokens Check background jobs"),
    card(
        Group::Part(Part::Checks),
        One::Part(Part::Checks),
        "",
        "Design check Cause check Mistake rules Close test programs One test at a time Large note files Too large from \
         Tidy TODOs TODO is stale after Old TODOs per task Tests and builds Design documents",
    ),
    card(
        Group::Part(Part::Rules),
        One::Part(Part::Rules),
        "",
        "New rule Always allow Always ask Never allow deny tools commands",
    ),
    card(Group::Part(Part::Servers), One::Part(Part::Servers), "", "MCP servers tools Check again Sign in Reconnect"),
    card(Group::Part(Part::Skills), One::Part(Part::Skills), "", "Skills All on Ask Claude which to keep on tokens"),
];

/// What only a project has.
const OWN: [Card; 1] = [card(
    Group::Part(Part::Assets),
    One::Part(Part::Assets),
    "",
    "Let Claude make assets in this project pictures images videos 3D models sound effects music ComfyUI",
)];

/// These have a line of their own only in the defaults: in a project they are at the message field.
const ONLY_DEFAULTS: &str = "Auto mode Stop before weekly limit usage percent week pause reset Get it done! helper agents Hold questions, Restart Hold questions, AutoTODOs Park questions";

/// All parts of one side of the screen.
fn cards(project: bool) -> impl Iterator<Item = &'static Card> {
    let global = GLOBAL.iter().filter(move |_| !project);
    global.chain(&PARTS).chain(OWN.iter().filter(move |_| project))
}

impl Card {
    /// Whether all that was typed is in here.
    fn fits(&self, project: bool, typed: &str) -> bool {
        let more = if !project && self.one == One::Part(Part::Alone) { ONLY_DEFAULTS } else { "" };
        let all = format!("{} {} {} {more}", self.group.name(project), self.title, self.words).to_lowercase();
        typed.to_lowercase().split_whitespace().all(|word| all.contains(word))
    }
}

/// Where the owner is on the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// The settings of one project, not those for all.
    pub project: bool,
    /// The tab of that project.
    pub key: Option<u64>,
    global: Group,
    own: Part,
    pub search: String,
    /// The search gets the keyboard.
    pub focus: bool,
}

impl Default for Place {
    fn default() -> Place {
        Place { project: false, key: None, global: Group::Look, own: Part::Claude, search: String::new(), focus: false }
    }
}

impl Place {
    /// Goes to the settings of a project.
    pub fn open(&mut self, key: Option<u64>, part: Option<Part>) {
        (self.project, self.key) = (true, key);
        self.search.clear();
        self.own = part.unwrap_or(self.own);
    }

    fn group(&self) -> Group {
        if self.project { Group::Part(self.own) } else { self.global }
    }

    /// Goes to a page of the app itself.
    pub fn show(&mut self, group: Group) {
        self.project = false;
        self.go(group);
    }

    pub fn shows(&self, group: Group) -> bool {
        !self.searches() && self.group() == group
    }

    fn go(&mut self, group: Group) {
        self.search.clear();
        match group {
            Group::Part(part) if self.project => self.own = part,
            _ => self.global = group,
        }
    }

    pub fn searches(&self) -> bool {
        !self.search.trim().is_empty()
    }

    /// The parts on screen: those of the group, or what the search finds.
    pub fn cards(&self) -> Vec<&'static Card> {
        let shown = |c: &&Card| match self.searches() {
            true => c.fits(self.project, &self.search),
            false => c.group == self.group(),
        };
        cards(self.project).filter(shown).collect()
    }

    /// The upper line: for all projects or for one, and the search.
    pub fn top(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let about = [
                "For the app and all projects",
                "Only for one project. What it does not choose follows the global settings",
            ];
            for (project, name) in [(false, "Global settings"), (true, "Project settings")] {
                let on = self.project == project;
                let text = RichText::new(name).size(16.0);
                let r = ui.add(egui::Button::selectable(on, text).min_size(vec2(0.0, 30.0)));
                if r.on_hover_text(about[usize::from(project)]).clicked() {
                    self.project = project;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let clear = ui.add_enabled(self.searches(), egui::Button::new("✖"));
                clear.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear the search"));
                if clear.clicked() {
                    self.search.clear();
                }
                let wide = ui.available_width().clamp(60.0, 260.0);
                let field = egui::TextEdit::singleline(&mut self.search).hint_text("Search settings (Ctrl+F)");
                let r = ui.add(field.desired_width(wide));
                if std::mem::take(&mut self.focus) {
                    r.request_focus();
                }
            });
        });
        settings::seek(ui, self.search.trim());
    }

    /// The menu, or a dropdown in its place where there is no room for it.
    pub fn menu(&mut self, ui: &mut Ui, narrow: bool) {
        let (searches, project) = (self.searches(), self.project);
        let mut go = None;
        let mut groups: Vec<Group> = cards(project).map(|c| c.group).collect();
        groups.dedup();
        let entry = |ui: &mut Ui, group: Group, wide: f32| {
            let on = !searches && self.group() == group;
            let found = cards(project).any(|c| c.group == group && c.fits(project, &self.search));
            let text = RichText::new(group.name(project));
            let text = if searches && !found { text.color(theme::dim()) } else { text };
            let button = egui::Button::selectable(on, (text, egui::Atom::grow())).truncate();
            ui.add_sized([wide, 26.0], button).clicked().then_some(group)
        };
        if narrow {
            let name = if searches { "Found" } else { self.group().name(project) };
            let r = ComboBox::from_id_salt("settings group").width(220.0).selected_text(name).show_ui(ui, |ui| {
                for group in groups {
                    go = go.or(entry(ui, group, 210.0));
                }
            });
            r.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Group"));
        } else {
            ScrollArea::vertical().id_salt("settings menu").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let (app, parts): (Vec<Group>, Vec<Group>) =
                    groups.into_iter().partition(|g| !matches!(g, Group::Part(_) | Group::Queue) || project);
                for group in app {
                    go = go.or(entry(ui, group, ui.available_width()));
                }
                if parts.is_empty() {
                    return;
                }
                ui.add_space(8.0);
                let title = RichText::new("DEFAULTS FOR PROJECTS").small().color(theme::accent());
                let head = egui::CollapsingHeader::new(title).id_salt("defaults").default_open(true);
                let r = head.show_unindented(ui, |ui| {
                    // The model first, as in a project; the queue belongs to the checks.
                    let (queue, mut parts): (Vec<Group>, Vec<Group>) =
                        parts.into_iter().partition(|g| *g == Group::Queue);
                    let at = parts.iter().position(|g| *g == Group::Part(Part::Checks)).map_or(0, |i| i + 1);
                    parts.splice(at..at, queue);
                    for group in parts {
                        go = go.or(entry(ui, group, ui.available_width()));
                    }
                });
                let about = "They count where a project has not chosen something else under Project settings";
                r.header_response.on_hover_text(about);
            });
        }
        if let Some(group) = go {
            self.go(group);
        }
    }

    /// Below what the search found, or instead of it.
    pub fn after(&mut self, ui: &mut Ui, found: usize) {
        if !self.searches() {
            return;
        }
        if found == 0 {
            ui.label(RichText::new(format!("Nothing here is called \"{}\".", self.search.trim())).color(theme::dim()));
        }
        let there = cards(!self.project).filter(|c| c.fits(!self.project, &self.search)).count();
        if there > 0 {
            let name = if self.project { "Global settings" } else { "Project settings" };
            if ui.button(format!("Look in the {name} too ({there})")).clicked() {
                self.project = !self.project;
            }
        }
    }
}

/// Draws a part with its title. What a search found is always unfolded.
pub fn part<R>(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    found: bool,
    body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let frame = egui::Frame::new().fill(theme::card()).stroke(egui::Stroke::new(1.0, theme::line()));
    let inner = frame.corner_radius(3).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // Under another id, so that a search does not unfold what the owner has folded.
        let head = egui::CollapsingHeader::new(RichText::new(title).color(theme::accent())).id_salt((id, found));
        head.default_open(true).show_unindented(ui, |ui| {
            ui.add_space(4.0);
            body(ui)
        })
    });
    ui.add_space(4.0);
    inner.inner.body_returned
}

/// A switch, and below it what it does.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str, about: &str) -> egui::Response {
    let r = ui.checkbox(on, settings::name(ui, name));
    explain(ui, about);
    r
}

/// The same for what is kept the other way round.
pub fn switch_off(ui: &mut Ui, off: &mut bool, name: &str, about: &str) {
    let mut on = !*off;
    switch(ui, &mut on, name, about);
    *off = !on;
}

/// A small text that belongs to what is above it.
pub fn explain(ui: &mut Ui, about: &str) {
    ui.horizontal_top(|ui| {
        ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing - ui.spacing().item_spacing.x);
        ui.vertical(|ui| ui.add(egui::Label::new(RichText::new(about).small().color(theme::dim())).wrap()));
    });
    ui.add_space(4.0);
}
