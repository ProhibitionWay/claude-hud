//! "Where does it go?": what uses the limits of the plan, and what fills the context. Both are answers of Claude Code to questions that
//! start no turn (`get_usage`, `get_context_usage`), so they cost no tokens. The first also keeps the bars right while nothing runs.
//! Anthropic calls `get_usage` experimental: whatever is missing or new in it is left out, and the bars then live from
//! `rate_limit_event` alone, as before.

use crate::{autorun, chat::Limit, gauges, season, theme};
use eframe::egui::{self, Align2, Color32, CornerRadius, Key, Modifiers, RichText, ScrollArea, Sense, Ui, vec2};
use serde_json::Value;
use std::time::{Duration, Instant};

/// So often the limits are asked for while the project is on screen.
const EVERY: Duration = Duration::from_secs(300);
/// The windows that the bars show. Others count only for some models, so they must not hold up Auto-Run.
const BARS: [&str; 2] = ["five_hour", "seven_day"];
/// Lines of one list.
const MOST: usize = 8;

#[derive(Default)]
pub struct Usage {
    /// The page is on screen.
    pub open: bool,
    /// The last question, and the conversation it was asked in.
    asked: Option<(u64, String, Instant)>,
    /// The conversation whose Claude does not know the question.
    refused: Option<u64>,
    /// The last answer. It is about the account, so it holds for all conversations.
    report: Option<Value>,
    /// How the context of a conversation is filled.
    context: Option<(u64, Value)>,
    /// The page shows the last day, not the week.
    day: bool,
}

impl Usage {
    pub fn new(open: bool) -> Usage {
        Usage { open, ..Default::default() }
    }

    /// Whether it is time to ask. `now`: the owner opened the page.
    pub fn due(&self, conversation: u64, now: bool) -> bool {
        self.refused != Some(conversation) && (now || self.asked.as_ref().is_none_or(|a| a.2.elapsed() >= EVERY))
    }

    pub fn asks(&mut self, conversation: u64, request: String) {
        self.asked = Some((conversation, request, Instant::now()));
    }

    pub fn is_answer(&self, conversation: u64, request: &str) -> bool {
        self.asked.as_ref().is_some_and(|a| a.0 == conversation && a.1 == request)
    }

    /// Puts the new numbers into the limits that the bars show.
    pub fn answer(&mut self, conversation: u64, result: &Result<Value, String>, limits: &mut Vec<Limit>) {
        let Ok(v) = result else {
            self.refused = Some(conversation);
            return;
        };
        for new in windows(v).into_iter().filter(|l| BARS.contains(&l.name.as_str())) {
            limits.retain(|l| l.name != new.name);
            limits.push(new);
        }
        self.report = Some(v.clone());
    }

    pub fn fills(&mut self, conversation: u64, v: &Value) {
        self.context = Some((conversation, v.clone()));
    }

    /// `false`: it was closed. `now`: seconds since 1970. `bars`: what the bars show, which can be newer than the last answer.
    pub fn show(&mut self, ui: &mut Ui, conversation: u64, now: u64, bars: &[Limit]) -> bool {
        let mut open = true;
        let room = ui.ctx().content_rect().size();
        let window = egui::Window::new("Where does it go?").open(&mut open).collapsible(false).resizable(false);
        window.anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ui.ctx(), |ui| {
            ui.set_width((room.x * 0.8).min(620.0));
            // As tall as there is room for: else the last part is out of sight, and nothing says so.
            let high = (room.y * 0.75).min(860.0);
            let area = ScrollArea::vertical().id_salt("usage").max_height(high).min_scrolled_height(high);
            area.show(ui, |ui| {
                self.limits(ui, conversation, now, bars);
                self.uses(ui);
                self.fill(ui, conversation);
            });
        });
        open && !ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    }

    fn limits(&self, ui: &mut Ui, conversation: u64, now: u64, bars: &[Limit]) {
        title(ui, "LIMITS OF YOUR PLAN");
        let all = self.report.as_ref().map(windows).unwrap_or_default();
        for l in &all {
            let l = bars.iter().find(|b| b.name == l.name).unwrap_or(l);
            let used = l.used_at(now);
            let left = l.resets.and_then(|r| r.checked_sub(now)).filter(|s| *s > 0);
            let left = left.map(|s| format!(", resets in {}", gauges::span(s))).unwrap_or_default();
            row(ui, &name(l), used, &format!("{:.0}%{left}", used * 100.0), "");
        }
        if all.is_empty() {
            let why = if self.refused == Some(conversation) {
                "This version of Claude does not tell them. The bars show what comes with its answers"
            } else if self.report.is_some() {
                "Claude tells no limits for this account"
            } else {
                "Claude has not told them yet"
            };
            quiet(ui, why);
        }
    }

    fn uses(&mut self, ui: &mut Ui) {
        let Some(behaviors) = self.report.as_ref().map(|r| &r["behaviors"]).filter(|b| b.is_object()) else { return };
        title(ui, "WHAT USES THEM");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.day, true, "Last day");
            ui.selectable_value(&mut self.day, false, "Last 7 days");
        });
        let part = &behaviors[if self.day { "day" } else { "week" }];
        let mut any = false;
        for (key, what) in LISTS {
            let shares = shares(&part[key]);
            any |= !shares.is_empty();
            for (name, share) in shares {
                row(ui, &name, share, &format!("{:.0}%", share * 100.0), what);
            }
        }
        if !any {
            quiet(ui, "Nothing yet");
        }
        let tips = tips(&part["recommendations"]);
        if !tips.is_empty() {
            ui.add_space(4.0);
            quiet(ui, "What Claude suggests, and the share it is about. The shares overlap");
            for (share, tip) in tips {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{:>3.0}%", share * 100.0)).monospace().color(theme::accent()));
                    ui.label(tip);
                });
            }
        }
    }

    fn fill(&self, ui: &mut Ui, conversation: u64) {
        title(ui, "WHAT FILLS THIS CONVERSATION");
        let Some((_, v)) = self.context.as_ref().filter(|c| c.0 == conversation) else {
            quiet(ui, "Claude has not told it yet");
            return;
        };
        let fill = Fill::read(v);
        let of = |t: u64| t as f64 / fill.total.max(1) as f64;
        let most = v["maxTokens"].as_u64().map(|m| format!(" of at most {}", short(m)));
        quiet(ui, &format!("{} tokens{}", short(fill.total), most.unwrap_or_default()));
        for (name, tokens) in &fill.parts {
            row(ui, name, of(*tokens), &format!("{} ({:.0}%)", short(*tokens), of(*tokens) * 100.0), "");
        }
        for (what, list) in &fill.lists {
            ui.add_space(4.0);
            quiet(ui, what);
            for (name, tokens) in list.iter().take(MOST) {
                row(ui, name, of(*tokens), &short(*tokens), "");
            }
            if list.len() > MOST {
                quiet(ui, &format!("and {} smaller ones", list.len() - MOST));
            }
        }
    }
}

const LISTS: [(&str, &str); 5] = [
    ("models", "model"),
    ("agents", "agent"),
    ("skills", "skill"),
    ("plugins", "plugin"),
    ("mcp_servers", "MCP server"),
];

/// Limits with a number, those of the bars first. Claude also names many that this account does not have.
fn windows(v: &Value) -> Vec<Limit> {
    let all = v["rate_limits"].as_object().into_iter().flatten();
    let one = |(name, w): (&String, &Value)| {
        if !["five_", "seven_"].iter().any(|k| name.starts_with(k)) {
            return None;
        }
        let whole = w["utilization"].as_f64()?;
        // Whether it is reached stands only in the whole number: the exact one can stay just below.
        let used = w["utilization_precise"].as_f64().filter(|_| whole < 100.0).unwrap_or(whole) / 100.0;
        Some(Limit { name: name.clone(), used, resets: w["resets_at"].as_str().and_then(moment) })
    };
    let mut all: Vec<Limit> = all.filter_map(one).collect();
    all.sort_by_key(|l| BARS.iter().position(|b| *b == l.name).unwrap_or(BARS.len()));
    all
}

/// `2026-12-29T00:10:00+00:00`, also with parts of a second, as seconds since 1970.
fn moment(text: &str) -> Option<u64> {
    let utc = text.ends_with('Z') || text.ends_with("+00:00");
    season::seconds(&format!("{}Z", text.get(..19).filter(|_| utc)?))
}

fn name(l: &Limit) -> String {
    match l.name.as_str() {
        "five_hour" => "5 hours".into(),
        "seven_day" => "Week".into(),
        other => match other.strip_prefix("seven_day_") {
            Some(of) => format!("Week, {}", of.replace('_', " ")),
            None => l.title(),
        },
    }
}

fn shares(list: &Value) -> Vec<(String, f64)> {
    let one = |v: &Value| Some((v["name"].as_str()?.to_owned(), v["pct"].as_f64()? / 100.0));
    list.as_array().into_iter().flatten().filter_map(one).take(MOST).collect()
}

fn tips(list: &Value) -> Vec<(f64, String)> {
    let one = |v: &Value| {
        let detail = v["detail"].as_str().filter(|d| !d.is_empty()).map(|d| format!(": {d}")).unwrap_or_default();
        Some((v["pct"].as_f64()? / 100.0, format!("{}{detail}", v["title"].as_str()?)))
    };
    list.as_array().into_iter().flatten().filter_map(one).take(MOST).collect()
}

/// What is in the context, the largest first.
#[derive(Default, Debug, PartialEq)]
struct Fill {
    total: u64,
    parts: Vec<(String, u64)>,
    lists: Vec<(&'static str, Vec<(String, u64)>)>,
}

impl Fill {
    fn read(v: &Value) -> Fill {
        let sorted = |mut all: Vec<(String, u64)>| {
            all.retain(|p| p.1 > 0);
            all.sort_by_key(|p| std::cmp::Reverse(p.1));
            all
        };
        let each = |key: &str| v[key].as_array().into_iter().flatten();
        let named = |v: &Value, key: &str| Some((v[key].as_str()?.to_owned(), v["tokens"].as_u64()?));
        // The rest is free, kept for the compaction, or not loaded.
        let parts =
            sorted(each("categories").filter(|c| c["kind"] == "used").filter_map(|c| named(c, "name")).collect());
        let said = |(key, what): (&str, &str)| Some((what.to_owned(), v["messageBreakdown"][key].as_u64()?));
        let messages = [
            ("toolResultTokens", "Results of tools"),
            ("toolCallTokens", "Calls of tools"),
            ("assistantMessageTokens", "What Claude wrote"),
            ("userMessageTokens", "What you wrote"),
            ("attachmentTokens", "Attachments"),
        ];
        let mut servers: Vec<(String, u64)> = Vec::new();
        for t in each("mcpTools").filter(|t| t["isLoaded"] != false) {
            let Some((name, tokens)) = named(t, "serverName") else { continue };
            match servers.iter_mut().find(|s| s.0 == name) {
                Some(s) => s.1 += tokens,
                None => servers.push((name, tokens)),
            }
        }
        let lists = [
            ("In the messages", messages.into_iter().filter_map(said).collect()),
            ("Files in every conversation", each("memoryFiles").filter_map(|f| named(f, "path")).collect()),
            ("Tools of MCP servers", servers),
        ];
        let lists = lists.map(|(what, list)| (what, sorted(list))).into_iter().filter(|l| !l.1.is_empty()).collect();
        let total = v["totalTokens"].as_u64().unwrap_or_else(|| parts.iter().map(|p| p.1).sum());
        Fill { total, parts, lists }
    }
}

/// 340, 1.5k, 15k, 1M
fn short(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..10_000 => format!("{:.1}k", tokens as f64 / 1000.0),
        1_000_000.. if tokens.is_multiple_of(1_000_000) => format!("{}M", tokens / 1_000_000),
        _ => autorun::short(tokens),
    }
}

fn title(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).small().color(theme::accent()));
}

fn quiet(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(theme::dim()));
}

/// A name, a bar and a number. `what`: which kind of thing it is.
fn row(ui: &mut Ui, name: &str, share: f64, said: &str, what: &str) {
    const HIGH: f32 = 20.0;
    let wide = ui.available_width();
    let (names, bar) = ((wide * 0.42).floor(), (wide * 0.25).floor());
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(vec2(names, HIGH), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_width(names);
            let kind = if what.is_empty() { String::new() } else { format!("  {what}") };
            let mut text = egui::text::LayoutJob::default();
            let font = egui::TextStyle::Body.resolve(ui.style());
            text.append(name, 0.0, egui::TextFormat::simple(font, theme::text()));
            text.append(&kind, 0.0, egui::TextFormat::simple(egui::TextStyle::Small.resolve(ui.style()), theme::dim()));
            ui.add(egui::Label::new(text).truncate());
        });
        let (rect, _) = ui.allocate_exact_size(vec2(bar, 8.0), Sense::hover());
        let round = CornerRadius::same(3);
        ui.painter().rect_filled(rect, round, theme::deep());
        let full = rect.with_max_x(rect.min.x + rect.width() * share.clamp(0.0, 1.0) as f32);
        ui.painter().rect_filled(full, round, color(share));
        ui.label(said);
    });
}

fn color(share: f64) -> Color32 {
    if share > 0.0 { theme::fill() } else { theme::deep() }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    /// As Claude 2.1.358 answered on 2026-12-28, shortened.
    pub fn report() -> Value {
        json!({"subscription_type": "pro", "rate_limits_available": true,
            "rate_limits": {
                "five_hour": {"utilization": 18, "utilization_precise": 17.4, "resets_at": "2026-12-29T00:10:00+00:00"},
                "seven_day": {"utilization": 5, "utilization_precise": 5, "resets_at": "2027-01-04T03:00:00.123456+00:00"},
                "seven_day_opus": null, "tangelo": null, "extra_usage": {"is_enabled": false, "utilization": null},
                "limits": [{"kind": "session", "percent": 18}]},
            "behaviors": {
                "day": {"recommendations": [], "agents": [], "models": [{"name": "claude-opus-5-6", "pct": 100}]},
                "week": {
                    "recommendations": [
                        {"key": "long_context", "pct": 66, "title": "Start fresh when you switch tasks", "detail": "run /clear"},
                        {"key": "mcp_server", "pct": 17, "title": "Turn off hud when you don't need it"}],
                    "agents": [{"name": "worker", "pct": 2}], "skills": [], "plugins": [],
                    "mcp_servers": [{"name": "hud", "pct": 17}],
                    "models": [{"name": "claude-opus-5-6", "pct": 93}, {"name": "claude-haiku-5-5", "pct": 5}]}}})
    }

    pub fn context() -> Value {
        json!({"totalTokens": 20_000, "maxTokens": 1_000_000, "percentage": 2,
            "categories": [
                {"id": "system_prompt", "name": "System prompt", "tokens": 2_000, "kind": "used"},
                {"id": "system_tools_deferred", "name": "System tools (deferred)", "tokens": 17_713, "kind": "deferred"},
                {"id": "messages", "name": "Messages", "tokens": 18_000, "kind": "used"},
                {"id": "skills", "name": "Skills", "tokens": 0, "kind": "used"},
                {"id": "free_space", "name": "Free space", "tokens": 900_000, "kind": "free"}],
            "memoryFiles": [{"path": "C:\\x\\CLAUDE.md", "type": "Project", "tokens": 1_500}],
            "mcpTools": [
                {"name": "look", "serverName": "hud", "tokens": 300, "isLoaded": true},
                {"name": "window_do", "serverName": "hud", "tokens": 200},
                {"name": "big", "serverName": "far", "tokens": 9_000, "isLoaded": false}],
            "messageBreakdown": {"toolCallTokens": 0, "toolResultTokens": 15_000, "userMessageTokens": 100, "toolCallsByType": []}})
    }

    #[test]
    fn the_answer_renews_the_bars_and_nothing_else() {
        let old = |name: &str| Limit { name: name.into(), used: 0.9, resets: Some(1) };
        let mut limits = vec![old("five_hour"), old("something")];
        let mut u = Usage::default();
        assert!(u.due(1, false));
        u.asks(1, "a".into());
        assert!(!u.due(1, false) && u.due(1, true));
        assert!(u.is_answer(1, "a") && !u.is_answer(2, "a") && !u.is_answer(1, "b"));

        u.answer(1, &Ok(report()), &mut limits);
        let of = |name: &str| limits.iter().find(|l| l.name == name).unwrap().clone();
        assert_eq!(limits.len(), 3);
        assert_eq!((of("five_hour").used, of("five_hour").resets), (0.174, Some(1_798_503_000)));
        assert_eq!((of("seven_day").used, of("seven_day").resets), (0.05, Some(1_799_031_600)));
        assert_eq!(of("something"), old("something"));

        // A limit of one model is for the page only, or Auto-Run would wait for it.
        let mut opus = report();
        opus["rate_limits"]["seven_day_opus"] =
            json!({"utilization": 100, "utilization_precise": 99.6, "resets_at": null});
        let mut limits = Vec::new();
        u.answer(1, &Ok(opus.clone()), &mut limits);
        assert_eq!(limits.len(), 2);
        let all = windows(&opus);
        assert_eq!((name(&all[2]), all[2].used), ("Week, opus".into(), 1.0));
    }

    #[test]
    fn an_older_claude_or_another_account_changes_nothing() {
        let before = vec![Limit { name: "five_hour".into(), used: 0.5, resets: None }];
        let mut limits = before.clone();
        let mut u = Usage::default();
        for v in [
            json!({}),
            json!(null),
            json!({"rate_limits": null, "behaviors": null}),
            json!({"rate_limits": {"five_hour": "x"}}),
        ] {
            u.answer(1, &Ok(v), &mut limits);
        }
        assert_eq!(limits, before);
        u.answer(1, &Err("Unknown subtype".into()), &mut limits);
        assert_eq!(limits, before);
        assert!(!u.due(1, true) && u.due(2, false), "the next Claude may know it");
    }

    #[test]
    fn the_context_is_told_by_size() {
        let f = Fill::read(&context());
        let own = |all: &[(&str, u64)]| all.iter().map(|p| (p.0.to_owned(), p.1)).collect::<Vec<_>>();
        assert_eq!(f.total, 20_000);
        assert_eq!(f.parts, own(&[("Messages", 18_000), ("System prompt", 2_000)]));
        assert_eq!(f.lists[0], ("In the messages", own(&[("Results of tools", 15_000), ("What you wrote", 100)])));
        assert_eq!(f.lists[1].1, own(&[("C:\\x\\CLAUDE.md", 1_500)]));
        assert_eq!(f.lists[2].1, own(&[("hud", 500)]), "one that is not loaded takes no room");
        assert_eq!(Fill::read(&json!({"percentage": 1})), Fill::default());
        assert_eq!([340, 1_500, 15_400, 1_000_000].map(short), ["340", "1.5k", "15k", "1M"]);
    }
}
