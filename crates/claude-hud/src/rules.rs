//! Permission rules: what Claude may always do, must ask about, or may never do. Ours are kept with the other choices and
//! given to Claude when it runs; those in Claude's own settings files are only shown.

use crate::theme;
use eframe::egui::{self, Align, Color32, Layout, RichText, Ui};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Allow,
    Ask,
    Deny,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Allow, Kind::Ask, Kind::Deny];

    fn key(self) -> &'static str {
        ["allow", "ask", "deny"][self as usize]
    }

    fn name(self) -> &'static str {
        ["Always allow", "Always ask", "Never allow"][self as usize]
    }

    fn color(self) -> Color32 {
        [theme::good(), theme::warn(), theme::bad()][self as usize]
    }
}

/// The rules as Claude writes them, like `Bash(git push:*)`, for each [`Kind`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules([Vec<String>; 3]);

impl Rules {
    /// From a `permissions` object, ours or Claude's.
    pub fn read(v: &Value) -> Rules {
        let list = |k: Kind| v[k.key()].as_array().into_iter().flatten().filter_map(Value::as_str);
        Rules(Kind::ALL.map(|k| list(k).map(str::to_owned).collect()))
    }

    /// Always all three lists: Claude replaces the whole object, and forgets a list that is not named.
    pub fn written(&self) -> Value {
        json!({"allow": self.0[0], "ask": self.0[1], "deny": self.0[2]})
    }

    pub fn len(&self) -> usize {
        Kind::ALL.iter().map(|k| self.of(*k).len()).sum()
    }

    pub fn of(&self, kind: Kind) -> &[String] {
        &self.0[kind as usize]
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Vec::is_empty)
    }

    /// Both together. If they disagree, Claude takes the strictest.
    pub fn and(&self, more: &Rules) -> Rules {
        let mut all = self.clone();
        for (to, from) in all.0.iter_mut().zip(&more.0) {
            let new: Vec<_> = from.iter().filter(|r| !to.contains(r)).cloned().collect();
            to.extend(new);
        }
        all
    }

    /// The same without anything that is allowed beforehand, and with these to ask for.
    pub fn asking(&self, tools: &[&str]) -> Rules {
        let ask = Rules([Vec::new(), tools.iter().map(|t| (*t).to_owned()).collect(), Vec::new()]);
        Rules([Vec::new(), self.0[1].clone(), self.0[2].clone()]).and(&ask)
    }

    /// A rule is only once in here: a second choice moves it.
    pub fn set(&mut self, rule: &str, kind: Option<Kind>) {
        self.0.iter_mut().for_each(|list| list.retain(|r| r != rule));
        if let Some(k) = kind {
            self.0[k as usize].push(rule.to_owned());
        }
    }

    /// Those that are not among the ones Claude says it has. It drops what it can't read without a word.
    /// `None`: the answer does not tell.
    pub fn dropped(&self, settings: &Value) -> Option<Vec<String>> {
        let from_us = settings["sources"].as_array()?.iter().find(|s| s["source"] == "flagSettings");
        let has = Rules::read(from_us.map_or(&Value::Null, |s| &s["settings"]["permissions"]));
        let pairs = self.0.iter().zip(&has.0);
        Some(pairs.flat_map(|(ours, has)| ours.iter().filter(|r| !has.contains(r))).cloned().collect())
    }
}

/// The rules in Claude's own settings files, from its answer to `get_settings`: where they are from, and the rules.
pub fn in_files(settings: &Value) -> Vec<(String, Rules)> {
    let sources = settings["sources"].as_array().into_iter().flatten();
    let one = |s: &Value| {
        let from = match s["source"].as_str()? {
            "flagSettings" => return None,
            "userSettings" => "your Claude settings",
            "projectSettings" => "the project's .claude/settings.json",
            "localSettings" => "the project's .claude/settings.local.json",
            "policySettings" => "your organization",
            other => other,
        };
        let rules = Rules::read(&s["settings"]["permissions"]);
        (!rules.is_empty()).then(|| (from.to_owned(), rules))
    };
    sources.filter_map(one).collect()
}

/// A rule Claude offers when it asks: as it is written, and in plain words.
#[derive(Debug, PartialEq)]
pub struct Offer {
    pub rules: Vec<String>,
    pub plain: String,
}

/// `None`: this suggestion is something else than rules that allow.
pub fn offer(suggestion: &Value) -> Option<Offer> {
    if suggestion["type"] != "addRules" || suggestion["behavior"] != "allow" {
        return None;
    }
    let (mut rules, mut plain) = (Vec::new(), Vec::new());
    for r in suggestion["rules"].as_array()? {
        let tool = r["toolName"].as_str()?;
        let content = r["ruleContent"].as_str();
        rules.push(content.map_or_else(|| tool.to_owned(), |c| format!("{tool}({c})")));
        plain.push(spoken(tool, content));
    }
    (!rules.is_empty()).then(|| Offer { rules, plain: plain.join(" and ") })
}

fn spoken(tool: &str, content: Option<&str>) -> String {
    let Some(content) = content else {
        let mcp = tool.strip_prefix("mcp__").and_then(|t| t.split_once("__"));
        return mcp.map_or_else(|| format!("the tool {tool}"), |(server, tool)| format!("{tool} from {server}"));
    };
    match tool {
        "Bash" | "PowerShell" => match content.strip_suffix(":*").or(content.strip_suffix(" *")) {
            Some(start) if !start.contains('*') => format!("commands that start with \"{start}\""),
            _ => format!("\"{content}\""),
        },
        "WebFetch" => match content.strip_prefix("domain:") {
            Some(site) => format!("reading pages of {site}"),
            None => format!("{tool} for {content}"),
        },
        _ => format!("{tool} for {content}"),
    }
}

/// What is plainly wrong. The rest is up to Claude, see [`Rules::dropped`].
fn wrong(rule: &str) -> Option<&'static str> {
    let (tool, inner) = rule.split_once('(').map_or((rule, None), |(tool, rest)| (tool, Some(rest)));
    if tool.is_empty() || tool.contains(|c: char| c.is_whitespace() || c == ')') {
        return Some("A rule starts with the name of a tool, like Bash or Edit");
    }
    match inner.map(|i| i.strip_suffix(')')) {
        Some(None) => Some("The bracket at the end is missing"),
        Some(Some(i)) if i.trim().is_empty() => Some("Nothing is in the brackets. For the whole tool, leave them out"),
        _ => None,
    }
}

/// What is being typed, and what went wrong with it.
#[derive(Default)]
pub struct Draft {
    pub rule: String,
    error: Option<&'static str>,
}

/// Draws all rules. `others`: from the defaults and from Claude's files, only to read. `true`: open Claude's own screen.
pub fn show(
    ui: &mut Ui,
    draft: &mut Draft,
    mine: &mut Rules,
    others: &[(String, Rules)],
    refused: &[String],
    in_project: bool,
) -> bool {
    let about = "For single tools and commands. Never allow wins over Always ask, and that \
                 over Always allow. The easy way: when Claude asks in the chat, press \"Always allow\" there.";
    ui.label(RichText::new(about).color(theme::dim()));
    let mut change = None;
    ui.horizontal(|ui| {
        let name = ui.label("New rule").id;
        let field = egui::TextEdit::singleline(&mut draft.rule).desired_width(280.0);
        let tip = "A tool, or a tool with what it works on:\n\nEdit\nBash(git push:*)\nRead(./secrets/**)\n\
                   WebFetch(domain:example.com)\nmcp__server__tool";
        if ui.add(field.hint_text("Rule, like Bash(git push:*)")).labelled_by(name).on_hover_text(tip).changed() {
            draft.error = None;
        }
        for kind in Kind::ALL {
            let rule = draft.rule.trim().to_owned();
            let button = egui::Button::new(RichText::new(kind.name()).color(kind.color()));
            if ui.add_enabled(!rule.is_empty(), button).clicked() {
                draft.error = wrong(&rule);
                if draft.error.is_none() {
                    draft.rule.clear();
                    change = Some((rule, Some(kind)));
                }
            }
        }
    });
    if let Some(e) = draft.error {
        ui.label(RichText::new(e).color(theme::bad()));
    }
    for kind in Kind::ALL {
        for rule in mine.of(kind) {
            row(ui, kind, rule, |ui| {
                if ui.small_button("Remove").on_hover_text(rule).clicked() {
                    change = Some((rule.clone(), None));
                }
                if refused.contains(rule) {
                    let text = "Claude can't read this rule, so it does nothing";
                    ui.label(RichText::new(text).small().color(theme::bad()));
                }
            });
        }
        for (from, rules) in others {
            for rule in rules.of(kind) {
                row(ui, kind, rule, |ui| {
                    ui.label(RichText::new(format!("from {from}")).small().color(theme::dim()));
                });
            }
        }
    }
    if let Some((rule, kind)) = change {
        mine.set(&rule, kind);
    }
    let tip = "Opens /permissions in the claude tab. The app itself never changes Claude's settings files";
    in_project && ui.button("Change the rules in Claude's files").on_hover_text(tip).clicked()
}

fn row(ui: &mut Ui, kind: Kind, rule: &str, rest: impl FnOnce(&mut Ui)) {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        let name = egui::Label::new(RichText::new(kind.name()).small().color(kind.color()));
        ui.add_sized([90.0, size.y], name);
        // A long rule must not push away what is behind it.
        ui.scope(|ui| {
            ui.set_max_width((size.x - 400.0).max(150.0));
            ui.add(egui::Label::new(RichText::new(rule).monospace()).truncate()).on_hover_text(rule);
        });
        rest(ui);
    });
}
