//! The phones and this window: which projects they see, and what they may do with them.

use super::*;
use crate::{attach, changes, find, phone};
use std::path::Component;

const FILES: usize = 40;
/// The newest notes of "What's new" that a phone gets.
const NEWS: usize = 10;
const HITS: usize = 60;
/// Bytes of a file that comes from a phone.
const BIG: usize = 15_000_000;

fn sign_name(sign: Sign) -> &'static str {
    match sign {
        Sign::Quiet => "quiet",
        Sign::Shell => "shell",
        Sign::Queued => "queued",
        Sign::Testing => "testing",
        Sign::Done => "done",
        Sign::Limit => "limit",
        Sign::Working => "working",
        Sign::Compacting => "compacting",
        Sign::Asks => "asks",
    }
}

fn gone() -> String {
    "This project is not open any more".into()
}

/// The name a file from a phone gets here: only a name, never a way to another folder.
pub fn file_name(name: &str) -> String {
    let name: String =
        name.chars().map(|c| if c.is_control() || "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let name = name.trim_matches([' ', '.']);
    let plain = matches!(Path::new(name).components().collect::<Vec<_>>().as_slice(), [Component::Normal(_)]);
    let tail: String = name.chars().rev().take(80).collect::<Vec<_>>().into_iter().rev().collect();
    let stem = name.split('.').next().unwrap_or_default().trim().to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"));
    if plain && !device { tail } else { "file".into() }
}

impl Window {
    /// Hears the phones and tells them what has changed.
    pub(super) fn serve_phones(&mut self) {
        // A picture is for a check.
        if self.base.shot.is_some() {
            return;
        }
        for (id, v) in self.phones.tick() {
            self.phone_asks(id, &v);
        }
        for id in self.phones.due() {
            self.tell_phone(id);
        }
    }

    /// Its window, and its place among the tabs there.
    fn phone_place(&self, key: u64) -> Option<(Option<usize>, usize)> {
        let here = self.pane.at(key).map(|at| (None, at));
        here.or_else(|| self.others.iter().enumerate().find_map(|(i, p)| Some((Some(i), p.at(key)?))))
    }

    /// The project of this tab. It starts if it has not run yet, and what is on the screen of the PC stays there.
    fn phone_app(&mut self, key: u64) -> Result<&mut App, String> {
        let (pane, at) = self.phone_place(key).ok_or_else(gone)?;
        let start = |w: &mut Window| {
            let p = &w.pane.open[at];
            if p.app.is_none() && !p.blank() && p.raise.is_none() && p.after.iter().all(|t| t.is_finished()) {
                w.start(at);
            }
        };
        match pane {
            None => start(self),
            Some(i) => self.within(i, start),
        }
        let pane = pane.map_or(&mut self.pane, |i| &mut self.others[i]);
        let p = &mut pane.open[at];
        let raise = p.raise.is_some();
        let why = if raise {
            "This project needs admin rights. Windows asks for them on the PC"
        } else {
            "The project is starting"
        };
        p.app.as_mut().ok_or_else(|| why.to_owned())
    }

    pub(crate) fn phone_hub(&self) -> Value {
        let mut tabs = Vec::new();
        for p in self.panes().flat_map(|p| &p.open).filter(|p| !p.blank()) {
            let sign = sign_name(p.app.as_ref().map_or(Sign::Quiet, |a| a.or_testing(a.sign())));
            let chat = self.base.store.chat_folder().is_some_and(|d| same(&d, &p.cwd));
            let name = if chat && p.called().is_none() { "Chat".to_owned() } else { p.name() };
            let questions = p.app.as_ref().map_or(0, App::questions);
            let mut tab = json!({"key": p.key, "name": name, "sign": sign, "admin": p.admin, "chat": chat, "questions": questions});
            // Several conversations of a project have a tab each, as on the PC.
            if let Some(app) = p.app.as_ref().filter(|a| a.has_tabs()) {
                let one = |c: ChatTab| json!({"at": c.generation, "on": c.on, "title": c.title, "sign": sign_name(c.sign), "questions": c.questions});
                tab["chats"] = app.chat_tabs().into_iter().map(one).collect();
            }
            tabs.push(tab);
        }
        let news = if self.shared.no_news { Vec::new() } else { crate::whatsnew::notes() };
        let news: Vec<Value> =
            news.iter().take(NEWS).map(|n| json!({"number": n.number, "title": n.title, "text": n.text})).collect();
        // Null where it is switched off: a phone keeps what it was told until it is told otherwise.
        let global = (self.base.global != Some(false)).then(|| json!({"new": self.global.is_unseen()}));
        json!({"tabs": tabs, "news": news, "look": self.base.look.written(), "version": env!("CARGO_PKG_VERSION"),
            "pc": std::env::var("COMPUTERNAME").unwrap_or_default(), "address": self.phones.address(), "global": global})
    }

    fn tell_phone(&mut self, id: u64) {
        let hub = self.phone_hub();
        let Some(view) = self.phones.view(id) else { return };
        let mut news: Vec<Value> = view.hub(hub).into_iter().collect();
        let key = view.key;
        if let Some(key) = key {
            let place = self.phone_place(key);
            let pane = place.map(|(pane, at)| (pane.map_or(&mut self.pane, |i| &mut self.others[i]), at));
            // The view is borrowed from the phones, the project from the windows.
            let all = &mut self.phones.all;
            let (line, view) =
                all.iter_mut().find(|p| p.id == id).map_or((None, None), |p| (p.line.as_ref(), Some(&mut p.view)));
            match (pane.and_then(|(pane, at)| pane.open.get_mut(at)), view) {
                (Some(p), Some(view)) => {
                    if let Some(app) = &mut p.app {
                        if view.takes && !app.chat.to_phone.is_empty() {
                            view.takes = !app.chat.for_phone.is_empty();
                            let (text, pictures) = app.phone_given_back();
                            // Before all else, and if the phone has gone meanwhile it is not lost.
                            if !line
                                .as_ref()
                                .is_some_and(|l| l.say(json!({"t": "back", "text": text, "pictures": pictures})))
                            {
                                app.chat.given_back.push((text, pictures));
                            }
                        }
                        let (talk, len) = app.phone_talk();
                        let first = view.from(talk, len);
                        news.extend(view.items(app.phone_items(first)));
                        news.extend(view.live(&app.chat.live_text, &app.chat.live_thinking));
                        news.extend(view.tab(app.phone_state()));
                    }
                }
                (None, Some(view)) => {
                    view.see(None);
                    news.push(json!({"t": "closed", "key": key}));
                }
                _ => {}
            }
        }
        self.phones.told(id);
        for v in news {
            // One that does not keep up is cut off, and gets all of it when it comes again.
            if !self.phones.say(id, v) {
                break;
            }
        }
    }

    fn phone_asks(&mut self, id: u64, v: &Value) {
        let (what, key) = (v["do"].as_str().unwrap_or_default().to_owned(), v["key"].as_u64());
        let quiet = ["see", "projects", "files", "assets", "more", "diff", "search", "earlier", "settings", "global", "work"];
        if !quiet.contains(&what.as_str()) {
            // No log has what is said in Global Chat.
            let said = v["text"].as_str().or(v["value"].as_str()).filter(|_| !what.starts_with("global_"));
            let said = said.unwrap_or_default();
            let of = v["id"].as_str().filter(|_| what == "set").map(|id| format!("{id}: ")).unwrap_or_default();
            let place = key.and_then(|k| self.phone_place(k));
            let pane = place.map(|(pane, at)| (pane.map_or(&self.pane, |i| &self.others[i]), at));
            let project = pane.map(|(p, at)| p.open[at].name()).unwrap_or_default();
            self.phones.log(&self.phones.name(id), &format!("{what} {project} {of}{said}"));
        }
        if let Some(answer) = self.phone_does(id, &what, key, v) {
            let answer = match answer {
                Ok(said) => json!({"t": "answer", "n": v["n"], "v": said}),
                Err(e) => json!({"t": "answer", "n": v["n"], "error": e}),
            };
            self.phones.say(id, answer);
        }
        self.ctx.request_repaint();
    }

    /// `None`: the answer comes later, from a thread.
    fn phone_does(&mut self, id: u64, what: &str, key: Option<u64>, v: &Value) -> Option<Result<Value, String>> {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let (tx, ctx, n) = (self.phones.tx.clone(), self.ctx.clone(), v["n"].clone());
        let later = move |work: Box<dyn FnOnce() -> Result<Value, String> + Send>| {
            thread::spawn(move || {
                let answer = match work() {
                    Ok(v) => json!({"t": "answer", "n": n, "v": v}),
                    Err(e) => json!({"t": "answer", "n": n, "error": e}),
                };
                let _ = tx.send((id, answer));
                ctx.request_repaint();
            });
            None
        };
        match what {
            "global" | "global_join" | "global_say" | "global_react" | "global_vote" => {
                Some(if self.base.global == Some(false) {
                    Err("Global Chat is switched off on the PC".into())
                } else {
                    self.global.phone(what, v)
                })
            }
            // The phone installs a new version of its app only after this.
            "check_update" => {
                let Some(review) = self.releases.phone_review(&self.base.exe) else {
                    return Some(Err("This PC has no folder to check it in".into()));
                };
                let (from, to) = (text("from"), text("to"));
                later(Box::new(move || review.phone(&from, &to)))
            }
            "see" => {
                if let Some(key) = key
                    && let Err(e) = self.phone_app(key)
                {
                    return Some(Err(e));
                }
                self.phones.view(id).into_iter().for_each(|view| view.see(key));
                Some(Ok(Value::Null))
            }
            "projects" => {
                let row = |p: &PathBuf| json!({"folder": p.to_string_lossy(), "name": name_of(p)});
                Some(Ok(self.recent.iter().map(row).collect()))
            }
            // Only one of the list: a phone can't open any folder of this PC.
            "open" => {
                let folder = text("folder");
                let Some(cwd) = self.recent.iter().find(|p| p.to_string_lossy() == folder).cloned() else {
                    return Some(Err("This project is not in the list".into()));
                };
                Some(self.phone_opens(cwd))
            }
            // As in a new tab of the PC: Claude without a project.
            "chat" => {
                let made = self.base.store.chat_folder().ok_or_else(|| "There is no folder for settings".to_owned());
                let made = made.and_then(|d| std::fs::create_dir_all(&d).map(|()| d).map_err(|e| e.to_string()));
                let words = text("text").trim().to_owned();
                Some(made.and_then(|cwd| self.phone_opens(cwd)).and_then(|key| {
                    let app = self.phone_app(key.as_u64().unwrap_or_default())?;
                    if words.is_empty() {
                        if !app.chat.items.is_empty() {
                            app.phone_do("new_chat", &Value::Null)?;
                        }
                    } else {
                        app.phone_begins(words)?;
                    }
                    Ok(key)
                }))
            }
            "close" => {
                let Some((pane, at)) = key.and_then(|k| self.phone_place(k)) else { return Some(Err(gone())) };
                let p = &pane.map_or(&self.pane, |i| &self.others[i]).open[at];
                let key = p.key;
                if v["sure"] != true && p.app.as_ref().is_some_and(|a| a.at_work() || a.waits_for_time() > 0) {
                    return Some(Ok(json!({"sure": true})));
                }
                match pane {
                    None => self.close_now(key),
                    Some(i) => self.within(i, |w| w.close_now(key)),
                }
                Some(Ok(Value::Null))
            }
            "files" | "diff" | "search" | "upload" => {
                let folder = match key.map(|k| self.phone_app(k).map(|a| a.phone_folder().to_owned())) {
                    Some(Ok(folder)) => Some(folder),
                    Some(Err(e)) => return Some(Err(e)),
                    None => None,
                };
                let inbox = phone::inbox(&self.base.store);
                let (text, all, name, data) = (text("text"), v["all"] == true, text("name"), text("data"));
                match (what, folder) {
                    ("search", folder) if !text.trim().is_empty() => later(Box::new(move || {
                        let found = std::sync::Mutex::new(Vec::new());
                        let stop = AtomicBool::new(false);
                        let project = folder.as_deref().filter(|_| !all);
                        find::look(text.trim(), project, &stop, |hit| {
                            let mut found = found.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            found.push(hit);
                            if found.len() >= HITS {
                                stop.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        });
                        let mut found = found.into_inner().unwrap_or_default();
                        found.sort_by_key(|h: &Hit| std::cmp::Reverse(h.changed));
                        let row = |h: &Hit| {
                            let own = folder.as_deref().is_some_and(|f| same(f, &h.cwd));
                            json!({"id": h.id, "title": h.title, "own": own, "project": name_of(&h.cwd), "count": h.count,
                                "before": h.before, "hit": h.hit, "after": h.after})
                        };
                        Ok(found.iter().map(row).collect())
                    })),
                    ("files", Some(folder)) => later(Box::new(move || {
                        let mut found = attach::matching(&attach::files(&folder), &text);
                        found.truncate(FILES);
                        Ok(found.into_iter().map(|f| json!({"name": f, "put": attach::written(&f)})).collect())
                    })),
                    ("diff", Some(folder)) => later(Box::new(move || {
                        const LINES: usize = 600;
                        let row = |f: &changes::File| {
                            let lines: Vec<Value> = f
                                .lines
                                .iter()
                                .take(LINES)
                                .map(|l| json!([l.sign.to_string(), l.number, l.text]))
                                .collect();
                            json!({"path": f.path, "kind": format!("{:?}", f.kind), "plus": f.plus, "minus": f.minus,
                                "lines": lines, "more": f.lines.len().saturating_sub(LINES), "note": f.note})
                        };
                        Ok(changes::read(&folder)?.iter().map(row).collect())
                    })),
                    ("upload", Some(_)) => later(Box::new(move || {
                        let bytes = base64::Engine::decode(&base64::prelude::BASE64_STANDARD, data)
                            .map_err(|_| "The file did not arrive whole".to_owned())?;
                        if bytes.len() > BIG {
                            return Err("This file is too big".into());
                        }
                        let inbox = inbox.ok_or("There is no folder for settings")?;
                        std::fs::create_dir_all(&inbox).map_err(|e| e.to_string())?;
                        let file = inbox.join(format!("{}-{}", phone::now(), file_name(&name)));
                        std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
                        Ok(json!({"put": attach::written(&file.to_string_lossy())}))
                    })),
                    _ => Some(Ok(json!([]))),
                }
            }
            "earlier" => {
                if self.phones.view(id).is_some_and(phone::View::earlier) {
                    return Some(Ok(Value::Null));
                }
                Some(
                    key.ok_or_else(gone)
                        .and_then(|k| self.phone_app(k))
                        .and_then(|a| if a.chat.earlier { a.phone_do("earlier", v) } else { Ok(Value::Null) }),
                )
            }
            "idle_send" => {
                self.shared.no_idle_send = v["on"] != true;
                let shared = self.shared.clone();
                self.apps_mut().for_each(|a| a.share(&shared));
                Some(Ok(Value::Null))
            }
            "take_back" => {
                let done = key.ok_or_else(gone).and_then(|k| self.phone_app(k)).and_then(|a| a.phone_do(what, v));
                self.phones.view(id).into_iter().for_each(|view| view.takes |= done.is_ok());
                Some(done)
            }
            "more" => match key.ok_or_else(gone).and_then(|k| self.phone_app(k)).and_then(|a| a.phone_more(v)) {
                Ok(work) => later(work),
                Err(e) => Some(Err(e)),
            },
            _ => Some(key.ok_or_else(gone).and_then(|k| self.phone_app(k)).and_then(|a| a.phone_do(what, v))),
        }
    }

    /// Its tab, or a new one behind the others. Nothing changes on the screen of the PC but the row of tabs.
    fn phone_opens(&mut self, cwd: PathBuf) -> Result<Value, String> {
        let open = self.panes().find_map(|p| p.with(&cwd));
        let key = open.unwrap_or_else(|| self.add(cwd, None));
        self.phone_app(key).map(|_| key.into())
    }
}
