//! The MCP servers in the settings: which there are, how each is doing, and which are on. Which servers exist is set up in
//! Claude itself. Off here means that Claude does not hear of a server when the app starts it (`deniedMcpServers`): the
//! request to switch one in a running Claude would write to Claude's own files.

use crate::{settings::Choices, theme};
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui};
use serde_json::Value;
use std::{collections::BTreeSet, fmt::Write as _};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Pending,
    Connected,
    Failed,
    SignIn,
    /// Turned off in Claude itself.
    Disabled,
    /// Claude did not name it, because it is off here or was when Claude started.
    Unnamed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    pub name: String,
    pub status: Status,
    /// What went wrong.
    pub error: String,
    /// Where it is set up.
    pub from: String,
    pub tools: Vec<String>,
}

/// What the page knows about them.
#[derive(Default)]
pub struct Pane {
    /// `None`: not asked yet.
    pub list: Option<Result<Vec<Server>, String>>,
    pub asking: bool,
    /// The list is from the conversation on screen, not from a look of its own.
    pub live: bool,
    /// The part was unfolded in the last picture.
    pub seen: bool,
}

pub enum Ask {
    Look,
    Reconnect(String),
    /// Claude's own screen, where servers are added, removed and signed in to.
    Tab,
}

/// Claude's answer to `mcp_status`. Commands and addresses are left out: they can hold passwords.
pub fn read(answer: &Value) -> Vec<Server> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let server = |s: &Value| {
        let name = text(&s["name"]);
        let from = match s["scope"].as_str().unwrap_or_default() {
            "project" => "this project (.mcp.json)",
            "local" => "Claude, for you in this project",
            "user" => "Claude, for you in all projects",
            "claudeai" => "your Claude account",
            "dynamic" if name == "hud" => "this app",
            "dynamic" => "a plugin or an option",
            other => other,
        };
        let status = match s["status"].as_str().unwrap_or_default() {
            "connected" => Status::Connected,
            "needs-auth" => Status::SignIn,
            "disabled" => Status::Disabled,
            "pending" => Status::Pending,
            _ => Status::Failed,
        };
        let tools = list(&s["tools"]).iter().map(|t| text(&t["name"])).collect();
        Server { from: from.into(), status, error: text(&s["error"]), tools, name }
    };
    list(&answer["mcpServers"]).iter().map(server).filter(|s| !s.name.is_empty()).collect()
}

impl Pane {
    pub fn fill(&mut self, new: Result<Vec<Server>, String>) {
        self.asking = false;
        let old = match self.list.take() {
            Some(Ok(old)) => old,
            _ => vec![],
        };
        self.list = Some(new.map(|mut all| {
            // One that was turned off is missing in a later answer, and still has to be there to turn it on.
            let gone = old.into_iter().filter(|o| !all.iter().any(|s| s.name == o.name)).collect::<Vec<_>>();
            all.extend(gone.into_iter().map(|s| Server { status: Status::Unnamed, error: String::new(), ..s }));
            all
        }));
    }

    pub fn connecting(&mut self, name: &str) {
        let all = self.list.iter_mut().flatten().flatten();
        all.filter(|s| s.name == name).for_each(|s| s.status = Status::Pending);
    }

    pub fn pending(&self) -> bool {
        let all = self.list.iter().flatten().flatten();
        self.asking || all.into_iter().any(|s| s.status == Status::Pending)
    }

    /// Those Claude named, and those that only our settings name.
    fn all(&self, choices: &Choices, defaults: Option<&Choices>) -> Vec<Server> {
        let mut all: Vec<Server> = self.list.iter().flatten().flatten().cloned().collect();
        let chosen = choices.servers.keys().chain(defaults.into_iter().flat_map(|d| d.servers.keys()));
        let chosen: BTreeSet<&String> = chosen.filter(|n| !all.iter().any(|s| s.name == **n)).collect();
        let bare = |name: &String| Server {
            name: name.clone(),
            status: Status::Unnamed,
            error: String::new(),
            from: String::new(),
            tools: vec![],
        };
        let bare: Vec<Server> = chosen.into_iter().map(bare).collect();
        all.extend(bare);
        all.sort_by_key(|s| s.name.to_lowercase());
        all
    }
}

/// How it is doing, in words.
fn state(s: &Server, on: bool, live: bool) -> (String, Color32) {
    let tools = match s.tools.len() {
        1 => "1 tool".into(),
        n => format!("{n} tools"),
    };
    let (text, color) = match (on, s.status) {
        (_, Status::Disabled) => ("off in Claude itself", theme::dim()),
        (false, Status::Unnamed) => ("off", theme::dim()),
        (false, _) if live => ("off once Claude is idle", theme::dim()),
        (false, _) => ("off", theme::dim()),
        (true, Status::Unnamed) if live => ("starts once Claude is idle", theme::dim()),
        (true, Status::Unnamed) => ("not found by Claude here", theme::dim()),
        (true, Status::Pending) => ("connecting…", theme::dim()),
        (true, Status::Connected) => return (format!("connected  ·  {tools}"), theme::good()),
        (true, Status::SignIn) => ("needs you to sign in", theme::warn()),
        (true, Status::Failed) if s.error.is_empty() => ("not connected", theme::bad()),
        (true, Status::Failed) => return (format!("failed: {}", s.error), theme::bad()),
    };
    (text.into(), color)
}

pub fn title(pane: &Pane, choices: &Choices, defaults: Option<&Choices>) -> String {
    if !matches!(pane.list, Some(Ok(_))) {
        return "MCP SERVERS".into();
    }
    let all = pane.all(choices, defaults);
    let now = defaults.map_or_else(|| choices.clone(), |d| choices.over(d));
    let on = all.iter().filter(|s| s.status != Status::Disabled && now.serves(&s.name)).count();
    let mut title = format!("MCP SERVERS  ·  {on} of {} on", all.len());
    let bad = all.iter().filter(|s| now.serves(&s.name) && matches!(s.status, Status::Failed | Status::SignIn)).count();
    if bad > 0 {
        let _ = write!(title, "  ·  {bad} not connected");
    }
    title
}

/// What is inside once it is unfolded. `defaults`: those of the app, if `choices` belong to a project.
pub fn show(ui: &mut Ui, pane: &Pane, choices: &mut Choices, defaults: Option<&Choices>) -> Option<Ask> {
    let mut ask = (pane.list.is_none() && !pane.asking).then_some(Ask::Look);
    let about = "Programs and services that give Claude more tools. For a change Claude starts again \
                 as soon as it is idle, and the conversation goes on.";
    ui.label(RichText::new(about).color(theme::dim()));
    ui.horizontal(|ui| {
        if ui.add_enabled(!pane.asking, egui::Button::new("Check again")).clicked() {
            ask = Some(Ask::Look);
        }
        if defaults.is_some() {
            let about = "Opens /mcp in the claude tab. Your servers are kept in Claude's own files, not in this app";
            if ui.button("Set up in Claude").on_hover_text(about).clicked() {
                ask = Some(Ask::Tab);
            }
        } else {
            let text = "Servers are added and signed in to on the Project settings page of a project.";
            ui.label(RichText::new(text).small().color(theme::dim()));
        }
    });
    match &pane.list {
        Some(Err(e)) => {
            ui.label(RichText::new(format!("The servers could not be read: {e}")).color(theme::bad()));
        }
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Asking Claude which there are…").color(theme::dim()));
            });
        }
        Some(Ok(_)) => {}
    }
    let all = pane.all(choices, defaults);
    if all.is_empty() && matches!(pane.list, Some(Ok(_))) {
        ui.label(RichText::new("Claude has none here.").color(theme::dim()));
    }
    for s in &all {
        let fallback = defaults.is_none_or(|d| d.serves(&s.name));
        let mut on = choices.servers.get(&s.name).copied().unwrap_or(fallback);
        let (text, color) = state(s, on, pane.live);
        let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            if s.status == Status::Disabled {
                let about = "Turned off with /mcp in Claude itself, and it can only be turned on there";
                let mut no = false;
                ui.add_enabled(false, egui::Checkbox::new(&mut no, &s.name)).on_disabled_hover_text(about);
            } else {
                let r = ui.checkbox(&mut on, &s.name);
                let r = if s.from.is_empty() { r } else { r.on_hover_text(format!("From {}", s.from)) };
                if r.changed() {
                    // As with the skills: what is as it would be anyway goes on following the default.
                    if on == fallback {
                        choices.servers.remove(&s.name);
                    } else {
                        choices.servers.insert(s.name.clone(), on);
                    }
                }
            }
            if on && s.status == Status::SignIn && defaults.is_some() {
                let r = ui.button("Sign in").on_hover_text("Opens /mcp in the claude tab");
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Sign in to {}", s.name)));
                if r.clicked() {
                    ask = Some(Ask::Tab);
                }
            }
            if on && s.status == Status::Failed && pane.live {
                let r = ui.button("Reconnect");
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Reconnect {}", s.name)));
                if r.clicked() {
                    ask = Some(Ask::Reconnect(s.name.clone()));
                }
            }
            let r = ui.add(egui::Label::new(RichText::new(text).small().color(color)).truncate());
            if on && !s.tools.is_empty() {
                r.on_hover_text(s.tools.join(", "));
            }
        });
    }
    ask
}
