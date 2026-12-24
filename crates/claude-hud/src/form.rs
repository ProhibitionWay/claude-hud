//! Questions of an MCP server (elicitation): a form it describes with a small JSON schema, or a page to open in the browser.

use crate::{theme, view};
use claude_link::{Ask, request};
use eframe::egui::{self, RichText, ScrollArea, TextEdit, Ui};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// The shortest and the longest text.
    Text(u64, u64),
    /// Smallest, largest, and only whole ones.
    Number(f64, f64, bool),
    Yes,
    /// Value and name of each choice; the fewest and the most of them.
    Choice(Vec<(String, String)>, usize, usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    name: String,
    title: String,
    about: String,
    needed: bool,
    /// Several may be chosen, and the answer is a list.
    many: bool,
    kind: Kind,
    text: String,
    yes: bool,
    picks: Vec<bool>,
}

/// In the order of the server, which only Claude's list keeps.
pub fn fields(asked: &Value) -> Vec<Field> {
    let schema = &asked["requested_schema"];
    let Some(all) = schema["properties"].as_object() else { return Vec::new() };
    let mut names: Vec<&String> = all.keys().collect();
    let order: Vec<&str> = asked["property_order"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    names.sort_by_key(|n| order.iter().position(|o| o == n).unwrap_or(usize::MAX));
    let needed = |n: &str| schema["required"].as_array().is_some_and(|r| r.iter().any(|r| r == n));
    names.into_iter().map(|n| field(n, &all[n], needed(n))).collect()
}

fn field(name: &str, s: &Value, needed: bool) -> Field {
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    let many = s["type"] == "array";
    let from = if many { &s["items"] } else { s };
    let titled = from["oneOf"].as_array().or(from["anyOf"].as_array());
    let choices: Option<Vec<(String, String)>> = match (titled, from["enum"].as_array()) {
        (Some(all), _) => {
            Some(all.iter().map(|c| (text(&c["const"]), text(c.get("title").unwrap_or(&c["const"])))).collect())
        }
        (None, Some(all)) => {
            let names = |i: usize, v: &Value| from["enumNames"].get(i).map_or_else(|| text(v), &text);
            Some(all.iter().enumerate().map(|(i, v)| (text(v), names(i, v))).collect())
        }
        _ => None,
    };
    let size = |key: &str, or: u64| s[key].as_u64().unwrap_or(or);
    let kind = match (choices, s["type"].as_str()) {
        (Some(all), _) if many => {
            let (least, most) = (size("minItems", 0) as usize, size("maxItems", u64::from(u32::MAX)) as usize);
            Kind::Choice(all, least, most)
        }
        (Some(all), _) => Kind::Choice(all, 0, 1),
        (_, Some("boolean")) => Kind::Yes,
        (_, Some(n @ ("integer" | "number"))) => Kind::Number(
            s["minimum"].as_f64().unwrap_or(f64::NEG_INFINITY),
            s["maximum"].as_f64().unwrap_or(f64::INFINITY),
            n == "integer",
        ),
        _ => Kind::Text(size("minLength", 0), size("maxLength", u64::MAX)),
    };
    let given = &s["default"];
    let picks = match &kind {
        Kind::Choice(all, ..) => {
            let on = |v: &str| given.as_str() == Some(v) || given.as_array().is_some_and(|g| g.iter().any(|g| g == v));
            all.iter().map(|c| on(&c.0)).collect()
        }
        _ => Vec::new(),
    };
    let about = [s["description"].as_str(), s["format"].as_str()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    Field {
        name: name.to_owned(),
        title: s["title"].as_str().unwrap_or(name).to_owned(),
        about,
        needed,
        many,
        kind,
        text: if given.is_null() || !picks.is_empty() { String::new() } else { text(given) },
        yes: given == true,
        picks,
    }
}

impl Field {
    /// `None`: left out. An error says what is wrong with it.
    fn value(&self) -> Result<Option<Value>, String> {
        let text = self.text.trim();
        let missing = || if self.needed { Err("is needed".to_owned()) } else { Ok(None) };
        match &self.kind {
            Kind::Yes => Ok(Some(json!(self.yes))),
            Kind::Choice(all, least, most) => {
                let chosen: Vec<&str> = all.iter().zip(&self.picks).filter(|c| *c.1).map(|c| c.0.0.as_str()).collect();
                match chosen.as_slice() {
                    [] => missing(),
                    [one] if !self.many => Ok(Some(json!(one))),
                    c if c.len() < *least => Err(format!("needs at least {least}")),
                    c if c.len() > *most => Err(format!("takes at most {most}")),
                    c => Ok(Some(json!(c))),
                }
            }
            _ if text.is_empty() => missing(),
            Kind::Text(least, most) => match text.chars().count() as u64 {
                n if n < *least => Err(format!("needs at least {least} characters")),
                n if n > *most => Err(format!("takes at most {most} characters")),
                _ => Ok(Some(json!(text))),
            },
            Kind::Number(least, most, whole) => {
                let n = text.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or("has to be a number")?;
                match n {
                    n if n < *least => Err(format!("has to be at least {least}")),
                    n if n > *most => Err(format!("has to be at most {most}")),
                    // A whole number goes as one: 3, not 3.0.
                    _ if *whole => text.parse::<i64>().map(|n| Some(json!(n))).map_err(|_| "has to be whole".into()),
                    n => Ok(Some(json!(n))),
                }
            }
        }
    }

    /// Whether the arrow down, and whether Enter was pressed in its text field.
    fn show(&mut self, ui: &mut Ui) -> (bool, bool) {
        let mut keys = (false, false);
        let title = if self.needed { self.title.clone() } else { format!("{} (optional)", self.title) };
        if self.kind == Kind::Yes {
            ui.checkbox(&mut self.yes, &self.title);
        } else {
            ui.label(RichText::new(&title).color(theme::accent()));
        }
        if !self.about.is_empty() {
            ui.label(RichText::new(&self.about).small().color(theme::dim()));
        }
        match &self.kind {
            Kind::Yes => {}
            Kind::Choice(all, ..) => {
                for (i, (_, name)) in all.iter().enumerate() {
                    if self.many {
                        ui.checkbox(&mut self.picks[i], name);
                    } else if ui.radio(self.picks[i], name).clicked() {
                        // A second click takes it back: an optional one can be left out.
                        let on = !self.picks[i];
                        self.picks.fill(false);
                        self.picks[i] = on;
                    }
                }
            }
            _ => {
                let r = ui.add(TextEdit::singleline(&mut self.text).desired_width(360.0));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &title));
                keys = (view::down(ui, &r), view::enter(ui, &r));
                if keys.1 {
                    // If something is still missing, one goes on writing here.
                    r.request_focus();
                }
            }
        }
        ui.add_space(6.0);
        keys
    }
}

/// The answers, or the first thing that is wrong.
pub fn answers(fields: &[Field]) -> Result<Value, String> {
    let mut all = Map::new();
    for f in fields {
        if let Some(v) = f.value().map_err(|e| format!("{} {e}", f.title))? {
            all.insert(f.name.clone(), v);
        }
    }
    Ok(Value::Object(all))
}

/// Draws the question. Gives the reply once the user has decided.
pub fn show(ui: &mut Ui, ask: &Ask, form: &mut Option<Vec<Field>>) -> Option<Value> {
    let asked = &ask.input;
    let server = asked["mcp_server_name"].as_str().unwrap_or("?");
    ui.label(RichText::new(format!("{server} asks")).heading().color(theme::warn()));
    ui.label(asked["message"].as_str().unwrap_or_default());
    if let Some(url) = asked["url"].as_str().filter(|_| asked["mode"] == "url") {
        return page(ui, ask, url);
    }
    let fields = form.get_or_insert_with(|| fields(asked));
    let room = (ui.ctx().content_rect().height() * 0.4).max(120.0);
    let (mut down, mut enter) = (false, false);
    ScrollArea::vertical().id_salt("form").max_height(room).show(ui, |ui| {
        for (i, f) in fields.iter_mut().enumerate() {
            let keys = ui.push_id(i, |ui| f.show(ui)).inner;
            down |= keys.0;
            enter |= keys.1;
        }
    });
    let ready = answers(fields);
    let mut reply = None;
    ui.horizontal_wrapped(|ui| {
        let send = egui::Button::new(RichText::new("Answer").color(theme::good()));
        let send = ui.add_enabled(ready.is_ok(), send).on_hover_text(format!("Goes to the MCP server {server}"));
        if down && ready.is_ok() {
            send.request_focus();
        }
        if send.clicked() || enter {
            reply = ready.as_ref().ok().map(|a| request::elicited(ask, "accept", Some(a)));
        }
        reply = reply.take().or_else(|| decline(ui, ask));
        if let Err(e) = &ready {
            ui.label(RichText::new(e).small().color(theme::dim()));
        }
    });
    reply
}

fn page(ui: &mut Ui, ask: &Ask, url: &str) -> Option<Value> {
    ui.label(RichText::new(url).monospace().color(theme::accent()));
    // Anything else could start a program.
    let web = ["https://", "http://"].iter().any(|s| url.to_lowercase().starts_with(s));
    if !web {
        ui.label(RichText::new("This is no web page, so the app does not open it.").color(theme::bad()));
    }
    let mut reply = None;
    ui.horizontal_wrapped(|ui| {
        let open = egui::Button::new(RichText::new("Open in the browser").color(theme::good()));
        if ui.add_enabled(web, open).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            reply = Some(request::elicited(ask, "accept", None));
        }
        reply = reply.take().or_else(|| decline(ui, ask));
    });
    reply
}

fn decline(ui: &mut Ui, ask: &Ask) -> Option<Value> {
    ui.button(RichText::new("Decline").color(theme::bad())).clicked().then(|| request::elicited(ask, "decline", None))
}

#[test]
fn a_form_is_read_and_checked() {
    let asked = json!({"requested_schema": {"required": ["name", "size"], "properties": {
        "many": {"type": "array", "minItems": 2, "items": {"type": "string", "enum": ["x", "y", "z"]}},
        "name": {"type": "string", "title": "Name", "minLength": 2, "default": "demo"},
        "size": {"type": "integer", "minimum": 1, "maximum": 9},
        "ratio": {"type": "number"},
        "fast": {"type": "boolean", "default": true},
        "color": {"type": "string", "enum": ["red", "green"], "enumNames": ["Red one", "Green one"], "default": "green"},
        "pick": {"type": "string", "oneOf": [{"const": "a", "title": "Apple"}, {"const": "b", "title": "Pear"}]}}},
        "property_order": ["name", "size", "ratio", "fast", "color", "pick", "many"]});
    let mut f = fields(&asked);
    let names: Vec<&str> = f.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["name", "size", "ratio", "fast", "color", "pick", "many"]);
    assert_eq!(answers(&f).unwrap_err(), "size is needed");
    for (text, wrong) in
        [("many", "size has to be a number"), ("0", "at least 1"), ("10", "at most 9"), ("2.5", "whole")]
    {
        f[1].text = text.into();
        assert!(answers(&f).unwrap_err().contains(wrong), "{text}");
    }
    f[1].text = " 3 ".into();
    assert_eq!(answers(&f).unwrap(), json!({"name": "demo", "size": 3, "fast": true, "color": "green"}));
    f[0].text = "a".into();
    assert_eq!(answers(&f).unwrap_err(), "Name needs at least 2 characters");
    f[0].text = "ab".into();
    f[2].text = "0.5".into();
    f[5].picks[1] = true;
    f[6].picks[0] = true;
    assert_eq!(answers(&f).unwrap_err(), "many needs at least 2");
    f[6].picks[2] = true;
    let all =
        json!({"name": "ab", "size": 3, "ratio": 0.5, "fast": true, "color": "green", "pick": "b", "many": ["x", "z"]});
    assert_eq!(answers(&f).unwrap(), all);
    assert_eq!(answers(&fields(&json!({}))).unwrap(), json!({}), "only a yes is asked for");
}
