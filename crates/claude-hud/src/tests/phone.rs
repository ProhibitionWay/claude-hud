//! A phone as the app on it speaks, over the real line, with the window and a small stand-in for Claude.

use super::*;
use claude_line::{Invitation, Line, News, PHONE, Peer};
use serde_json::Value;

struct Phone {
    line: Line,
    tab: Value,
    hub: Value,
    items: Vec<Value>,
    answers: Vec<Value>,
    back: Vec<Value>,
    gone: bool,
    asked: u64,
}

type W = Harness<'static, Window>;

impl Phone {
    fn new(line: Line) -> Phone {
        Phone {
            line,
            tab: json!({}),
            hub: json!({}),
            items: Vec::new(),
            answers: Vec::new(),
            back: Vec::new(),
            gone: false,
            asked: 0,
        }
    }

    /// As `android/lib/pc.dart` takes it.
    fn hear(&mut self) {
        while let Some(news) = self.line.news() {
            let v = match news {
                News::Heard(v) => v,
                News::Gone => {
                    self.gone = true;
                    continue;
                }
                _ => continue,
            };
            let into = |all: &mut Value| {
                for (k, new) in v["set"].as_object().into_iter().flatten() {
                    all[k] = new.clone();
                }
            };
            match v["t"].as_str().unwrap() {
                "hub" => into(&mut self.hub),
                "tab" => into(&mut self.tab),
                "items" => {
                    let at = (v["from"].as_u64().unwrap() - v["first"].as_u64().unwrap()) as usize;
                    self.items.truncate(at);
                    self.items.extend(v["list"].as_array().unwrap().iter().cloned());
                }
                "answer" => self.answers.push(v),
                "back" => self.back.push(v),
                _ => {}
            }
        }
    }

    fn wait(&mut self, w: &mut W, what: &str, done: impl Fn(&Phone) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            w.step();
            self.hear();
            if done(self) {
                return;
            }
            assert!(Instant::now() < end, "{what}: {} {} {:?} {:?}", self.hub, self.tab, self.items, self.answers);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_for(&mut self, w: &mut W, done: impl Fn(&W) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !done(w) {
            assert!(Instant::now() < end, "it did not happen");
            w.step();
            self.hear();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn ask(&mut self, w: &mut W, mut v: Value) -> Result<Value, String> {
        self.asked += 1;
        let n = self.asked;
        v["n"] = n.into();
        assert!(self.line.say(v.clone()));
        self.wait(w, &v.to_string(), |p| p.answers.iter().any(|a| a["n"] == n));
        let a = self.answers.iter().find(|a| a["n"] == n).unwrap();
        a["error"].as_str().map_or_else(|| Ok(a["v"].clone()), |e| Err(e.to_owned()))
    }

    fn said(&self, k: &str) -> Vec<&str> {
        self.items.iter().filter(|i| i["k"] == k).filter_map(|i| i["text"].as_str()).collect()
    }
}

/// Adds a phone as the owner does: a code, the same number on both, yes on both.
fn pair(w: &mut W) -> Peer {
    w.state_mut().phones.start_pairing();
    let invitation = Invitation::read(w.state().phones.code().unwrap()).unwrap();
    let (line, own) = Line::accept_for(PHONE, &invitation, || {}).unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    let mut peer = None;
    loop {
        w.step();
        match line.news() {
            Some(News::Number { number, theirs, secret }) => {
                peer = Some((number, Peer { hosts: false, address: invitation.address.clone(), own, theirs, secret }));
            }
            Some(News::Heard(v)) if v["t"] == "paired" => return peer.unwrap().1,
            Some(News::Failed(e)) => panic!("{e}"),
            _ => {}
        }
        if let Some((number, _)) = &peer
            && w.state().phones.number() == Some(number)
        {
            assert!(w.state().phones.all.len() < 2, "not before both have said yes");
            line.say(json!({"t": "yes", "name": "Pixel"}));
            w.state_mut().phones.same_number();
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn with_phone(start: Start) -> (W, Phone, Peer) {
    let mut w = windows(start, Restart::Nothing, Kept::default(), None);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    w.state_mut().phones.for_test(port);
    w.run_steps(3);
    let peer = pair(&mut w);
    let mut phone = Phone::new(Line::again_for(PHONE, &peer, || {}));
    phone.wait(&mut w, "connected", |p| p.hub["tabs"].is_array());
    (w, phone, peer)
}

#[test]
fn a_phone_chats_without_a_project_and_the_pc_stays_as_it_is() {
    let (dir, [project]) = folders(["project"]);
    let store = Store(Some(dir.path().join("kept")));
    let exe = answering(dir.path());
    let (mut w, mut phone, peer) = with_phone(Start { exe, store: store.clone(), ..Start::default() });
    w.state_mut().open_folder(project.clone());
    w.run_steps(6);
    w.state_mut().input = "half a message".into();

    let key = phone.ask(&mut w, json!({"do": "chat", "text": "hello"})).unwrap();
    phone.ask(&mut w, json!({"do": "see", "key": key})).unwrap();
    phone.wait(&mut w, "answered", |p| p.said("text") == ["answer 1"] && p.tab["busy"] == false);
    assert_eq!(phone.said("user"), ["hello"]);
    assert_eq!(phone.tab["chatting"], true);
    phone.ask(&mut w, json!({"do": "say", "key": key, "text": "and more"})).unwrap();
    phone.wait(&mut w, "second", |p| p.said("text") == ["answer 1", "answer 2"]);
    // Words from the list of projects begin another conversation.
    phone.ask(&mut w, json!({"do": "chat", "text": "something else"})).unwrap();
    phone.wait(&mut w, "another", |p| p.said("user") == ["something else"] && p.said("text") == ["answer 1"]);

    assert_eq!(on_screen(&w), project, "the PC shows what it showed");
    assert_eq!(w.state().input, "half a message");
    let names: Vec<_> = phone.hub["tabs"].as_array().unwrap().iter().map(|t| t["name"].clone()).collect();
    assert_eq!(names, ["project", "Chat"]);

    // It is known again after a restart of the app, and cut off once it is removed.
    let kept = crate::phone::Phones::new(&egui::Context::default(), store.0.clone());
    assert!(kept.on && kept.all.len() == 1 && kept.all[0].name == "Pixel");
    assert!(!std::fs::read(store.0.unwrap().join("phones.dat")).unwrap().windows(5).any(|b| b == b"Pixel"));
    let id = w.state().phones.all[0].id;
    w.state_mut().phones.remove(id);
    phone.wait(&mut w, "cut off", |p| p.gone);
    let again = Line::again_for(PHONE, &peer, || {});
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        w.step();
        assert!(!matches!(again.news(), Some(News::There)));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_phone_answers_but_never_makes_claude_ask_less() {
    let (dir, [project, other]) = folders(["project", "other"]);
    let (exe, store) = (answering(dir.path()), Store(Some(dir.path().join("kept"))));
    let (mut w, mut phone, _) = with_phone(Start { exe, store, ..Start::default() });
    w.state_mut().open_folder(project);
    w.run_steps(6);
    let key = w.state().active().map(|at| w.state().pane.open[at].key).unwrap();
    phone.ask(&mut w, json!({"do": "see", "key": key})).unwrap();
    let ask = |w: &mut W, id: &str, tool: &str, input: Value| {
        let v = json!({"type":"control_request","request_id":id,"request":{"subtype":"can_use_tool","tool_name":tool,"input":input,
            "permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}});
        w.state_mut().event(Event::parse(&v.to_string()));
    };
    let long = format!("echo {}", "x".repeat(5000));
    ask(&mut w, "q1", "Bash", json!({"command": long}));
    phone.wait(&mut w, "asked", |p| p.tab["ask"]["id"] == "q1");
    assert_eq!(phone.tab["ask"]["fields"][0], json!(["command", long]), "all of the command is in sight");
    assert!(!phone.tab["ask"].to_string().contains("acceptEdits"), "nothing is offered for always");
    assert_eq!(phone.hub["tabs"][0]["sign"], "asks");
    assert!(phone.ask(&mut w, json!({"do": "answer", "key": key, "id": "q1", "value": "always"})).is_err());
    assert_eq!(w.state().chat.asks.len(), 1);
    phone.ask(&mut w, json!({"do": "answer", "key": key, "id": "q1", "value": "yes"})).unwrap();
    assert!(w.state().chat.asks.is_empty());
    let late = phone.ask(&mut w, json!({"do": "answer", "key": key, "id": "q1", "value": "yes"}));
    assert!(late.unwrap_err().contains("already"));

    let questions = json!({"questions": [{"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]}]});
    ask(&mut w, "q2", "AskUserQuestion", questions);
    phone.wait(&mut w, "questions", |p| p.tab["ask"]["kind"] == "questions");
    assert!(phone.ask(&mut w, json!({"do": "answer", "key": key, "id": "q2", "value": "yes"})).is_err());
    assert!(
        phone
            .ask(&mut w, json!({"do": "answer", "key": key, "id": "q2", "value": "answers", "answers": [""]}))
            .is_err()
    );
    phone.ask(&mut w, json!({"do": "answer", "key": key, "id": "q2", "value": "answers", "answers": ["B"]})).unwrap();
    assert!(w.state().chat.asks.is_empty());

    // As the fake Claude tells them.
    phone.wait_for(&mut w, |w| w.state().modes.len() == 6);
    w.state_mut().chat.mode = Some("default".into());
    w.state_mut().mine.mode = Some("acceptEdits".into());
    for (mode, may) in [
        ("plan", true),
        ("default", true),
        ("acceptEdits", true),
        ("auto", false),
        ("dontAsk", false),
        ("bypassPermissions", false),
    ] {
        assert_eq!(phone.ask(&mut w, json!({"do": "mode", "key": key, "value": mode})).is_ok(), may, "{mode}");
    }
    for (what, more) in [
        ("say", json!({"text": "!del *"})),
        ("say", json!({"text": "/permissions"})),
        ("say", json!({"text": "/login"})),
        ("timed", json!({"text": "!del *", "idle": true})),
        ("model", json!({"value": "no-such"})),
        ("raw", json!({"line": {"type": "control_request"}})),
        ("open", json!({"folder": other.to_string_lossy()})),
        ("more", json!({"what": "file", "item": 0, "path": "C:/Windows/win.ini"})),
    ] {
        let mut v = json!({"do": what, "key": key});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        assert!(phone.ask(&mut w, v.clone()).is_err(), "{v}");
    }
    // The owner sees at the PC what a phone has asked for.
    let log = std::fs::read_to_string(dir.path().join("kept").join("phones.log")).unwrap();
    assert!(log.contains("Pixel: say project !del *") && log.contains("answer project yes"), "{log}");
}

#[test]
fn a_file_from_a_phone_stays_in_its_folder() {
    let (dir, [project]) = folders(["project"]);
    let (exe, store) = (answering(dir.path()), Store(Some(dir.path().join("kept"))));
    let (mut w, mut phone, _) = with_phone(Start { exe, store: store.clone(), ..Start::default() });
    w.state_mut().open_folder(project);
    w.run_steps(6);
    let key = w.state().pane.open[0].key;
    let v = json!({"do": "upload", "key": key, "name": "..\\..\\evil note.txt", "data": "aGVsbG8="});
    let put = phone.ask(&mut w, v).unwrap()["put"].as_str().unwrap().to_owned();
    let file = PathBuf::from(put.trim_start_matches("@\"").trim_end_matches('"'));
    assert_eq!(file.parent(), crate::phone::inbox(&store).as_deref());
    assert_eq!(std::fs::read_to_string(file).unwrap(), "hello");
    for (name, safe) in
        [("a.txt", "a.txt"), ("..", "file"), ("", "file"), ("nul.txt", "file"), ("C:\\x\\y.png", "C__x_y.png")]
    {
        assert_eq!(crate::window::phone::file_name(name), safe, "{name}");
    }
}

#[test]
fn a_phone_gets_only_what_is_new() {
    let mut v = crate::phone::View::default();
    let item = |n: usize| json!({"i": n});
    assert_eq!(v.from((1, 1), 200), 120, "the end of a long conversation first");
    let all: Vec<Value> = (120..200).map(item).collect();
    let first = v.items(all.clone()).unwrap();
    assert_eq!((first["from"].clone(), first["list"].as_array().unwrap().len()), (json!(120), 80));
    assert_eq!(v.from((1, 1), 201), 120);
    let next = v.items(all.iter().cloned().chain([item(200)]).collect()).unwrap();
    assert_eq!((next["from"].clone(), next["list"].clone()), (json!(200), json!([{"i": 200}])));
    assert!(v.earlier());
    assert_eq!(v.from((1, 1), 201), 40);
    assert!(v.earlier());
    assert_eq!(v.from((1, 1), 201), 0);
    assert!(!v.earlier(), "the rest is only in the file");
    assert_eq!(v.from((1, 2), 3), 0, "another conversation");
    assert_eq!(v.live("ab", "").unwrap()["text"], "ab");
    assert_eq!(v.live("abc", "").unwrap(), json!({"t": "live", "add": true, "text": "c", "thinking": ""}));
    assert!(v.live("abc", "").is_none());
    assert_eq!(v.live("", "").unwrap(), json!({"t": "live", "text": "", "thinking": ""}));
}

#[test]
fn the_phone_button_is_at_the_top_while_it_is_switched_on() {
    let (dir, [project]) = folders(["project"]);
    let store = Store(Some(dir.path().join("kept")));
    let mut w = windows(Start { store, secure: Some(false), ..no_claude() }, Restart::Nothing, Kept::default(), None);
    w.state_mut().open_folder(project);
    w.run_steps(12);
    assert!(w.query_by_label("Phone").is_none(), "it is off at first");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    w.state_mut().phones.for_test(port);
    w.run_steps(12);
    let (phone, chat) = (w.get_by_label("Phone").rect(), w.get_by_label("Secure Chat").rect());
    assert!(phone.right() <= chat.left() && chat.left() - phone.right() < 20.0, "{phone:?} {chat:?}");
    w.get_by_label("Phone").click();
    w.run_steps(12);
    assert!(w.query_by_label("Let my phone connect").is_some());
    assert!(w.query_by_label("How to connect").is_some() && w.query_by_label("Download the phone app").is_some());
    // Again: it closes. In the menu at the left of the page is a "Phone" too.
    w.get_all_by_label("Phone").min_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap().click();
    w.run_steps(12);
    assert!(w.query_by_label("Let my phone connect").is_none());
    w.state_mut().phones.on = false;
    w.run_steps(12);
    assert!(w.query_by_label("Phone").is_none());
}

#[test]
fn a_known_phone_learns_the_relay_and_comes_over_it() {
    let (dir, [project]) = folders(["project"]);
    let store = Store(Some(dir.path().join("kept")));
    let exe = answering(dir.path());
    let (mut w, phone, peer) = with_phone(Start { exe, store: store.clone(), ..Start::default() });
    w.state_mut().open_folder(project);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let relay = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || claude_relay::Relay::new(claude_relay::Limits::default()).serve(&listener));
    w.state_mut().phones.relay_for_test(&relay);
    drop(phone);
    // At home it is told where else this PC is. The addresses of home stay first.
    let mut phone = Phone::new(Line::again_for(PHONE, &peer, || {}));
    phone.wait(&mut w, "the new address", |p| p.hub["address"].as_str().is_some_and(|a| a.contains('/')));
    let address = phone.hub["address"].as_str().unwrap().to_owned();
    let (home, far) = address.split_once(',').unwrap();
    assert!(peer.address == home && far.starts_with(&format!("{relay}/")), "{address}");
    drop(phone);
    // On the way only the relay is left.
    let mut phone = Phone::new(Line::again_for(PHONE, &Peer { address: far.into(), ..peer }, || {}));
    phone.wait(&mut w, "connected over the relay", |p| p.hub["tabs"].is_array());
    let key = phone.ask(&mut w, json!({"do": "chat", "text": "hello"})).unwrap();
    phone.ask(&mut w, json!({"do": "see", "key": key})).unwrap();
    phone.wait(&mut w, "answered", |p| p.said("text") == ["answer 1"]);
    // The room stays the same after a restart: the phone knows it by its name.
    let mut kept = crate::phone::Phones::new(&egui::Context::default(), store.0);
    let id = w.state().phones.all[0].id;
    w.state_mut().phones.remove(id);
    phone.wait(&mut w, "cut off", |p| p.gone);
    kept.relay_for_test(&relay);
    kept.tick();
    assert!(kept.address().ends_with(far.rsplit_once('/').unwrap().1));
}

#[test]
fn a_phone_changes_the_settings_of_a_project_but_not_what_gives_claude_more_power() {
    let (dir, [project]) = folders(["project"]);
    let (exe, store) = (answering(dir.path()), Store(Some(dir.path().join("kept"))));
    let (mut w, mut phone, _) = with_phone(Start { exe, store: store.clone(), ..Start::default() });
    w.state_mut().open_folder(project.clone());
    w.run_steps(6);
    let key = w.state().active().map(|at| w.state().pane.open[at].key).unwrap();
    phone.ask(&mut w, json!({"do": "see", "key": key})).unwrap();
    phone.wait(&mut w, "the page", |p| p.tab["settings"] == true);
    let value = |all: &Value, id: &str| {
        let rows = all["groups"].as_array().unwrap().iter().flat_map(|g| g["rows"].as_array().unwrap());
        rows.clone().find(|r| r["id"] == id).map(|r| r.get("value").unwrap_or(&r["text"]).as_str().unwrap().to_owned())
    };
    let all = phone.ask(&mut w, json!({"do": "settings", "key": key, "look": true})).unwrap();
    assert_eq!((value(&all, "assets").as_deref(), value(&all, "cause").as_deref()), (Some("false"), Some("")));
    assert_eq!(value(&all, "titled"), None, "without a name there is nothing to put it before");
    w.state_mut().skills = vec![crate::settings::Skill {
        name: "one".into(),
        about: "x".into(),
        builtin: false,
        tokens: Some(5),
        on: true,
    }];
    for (id, new) in [
        ("assets", "true"),
        ("name", "Mine"),
        ("titled", "true"),
        ("limit", "200000"),
        ("check", "0"),
        ("cause", "false"),
        ("largest", "20"),
        ("skill:one", "false"),
    ] {
        let all = phone.ask(&mut w, json!({"do": "set", "key": key, "id": id, "value": new})).unwrap();
        assert_eq!(value(&all, id).as_deref(), Some(new), "{id}");
    }
    let kept = store.project(&project);
    assert!(kept == w.state().mine && kept.assets && kept.checks.cause == Some(false) && !kept.skills["one"]);
    assert_eq!((kept.name.as_deref(), kept.limit, kept.check), (Some("Mine"), Some(200_000), Some(0)));
    phone.wait(&mut w, "its name", |p| p.hub["tabs"][0]["name"] == "project: Mine");

    // Back to what the app has for all.
    for id in ["limit", "cause", "name"] {
        phone.ask(&mut w, json!({"do": "set", "key": key, "id": id, "value": ""})).unwrap();
    }
    phone.ask(&mut w, json!({"do": "set", "key": key, "id": "skill:one", "value": "true"})).unwrap();
    let mine = w.state().mine.clone();
    assert!(mine.limit.is_none() && mine.checks.cause.is_none() && mine.skills.is_empty() && !mine.titled);
    for (id, bad) in [
        ("admin", "true"),
        ("mode", "bypassPermissions"),
        ("rules", "x"),
        ("servers", "x"),
        ("remote", "true"),
        ("assets", "maybe"),
        ("limit", "5"),
        ("skill:other", "true"),
    ] {
        assert!(phone.ask(&mut w, json!({"do": "set", "key": key, "id": id, "value": bad})).is_err(), "{id}");
    }
    assert!(w.state().mine == mine);
    let log = std::fs::read_to_string(dir.path().join("kept").join("phones.log")).unwrap();
    assert!(log.contains("set project assets: true"), "{log}");
}

#[test]
fn a_message_goes_back_to_the_phone_that_wants_it_and_not_to_the_pc() {
    let (dir, [project]) = folders(["project"]);
    let (exe, store) = (answering(dir.path()), Store(Some(dir.path().join("kept"))));
    let (mut w, mut phone, _) = with_phone(Start { exe, store, ..Start::default() });
    w.state_mut().open_folder(project);
    w.run_steps(6);
    // On the screen of the PC too, where something is being written.
    let key = w.state().active().map(|at| w.state().pane.open[at].key).unwrap();
    phone.ask(&mut w, json!({"do": "see", "key": key})).unwrap();
    phone.wait_for(&mut w, |w| w.state().session.is_some());
    w.state_mut().input = "of the PC".into();
    let take = |w: &mut W, phone: &mut Phone, uuid: &str| {
        w.state_mut().chat.waiting =
            vec![Waiting { pictures: vec!["aGk=".into()], ..waits(uuid, &format!("text of {uuid}")) }]
                .into_iter()
                .collect();
        phone.ask(w, json!({"do": "take_back", "key": key, "uuid": uuid})).unwrap();
        let id = w.state().chat.waiting[0].back.clone().unwrap();
        let v = json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":{"cancelled":true}}});
        w.state_mut().event(Event::parse(&v.to_string()));
    };
    take(&mut w, &mut phone, "u1");
    phone.wait(&mut w, "the text", |p| !p.back.is_empty());
    w.run_steps(5);
    assert_eq!(phone.back, [json!({"t": "back", "text": "text of u1", "pictures": ["aGk="]})]);
    assert_eq!(w.state().input, "of the PC");
    assert!(w.state().chat.waiting.is_empty() && w.state().chat.to_phone.is_empty());
}

#[test]
fn a_message_from_a_phone_waits_for_its_time_with_its_pictures() {
    let (dir, [project]) = folders(["project"]);
    let (exe, store) = (answering(dir.path()), Store(Some(dir.path().join("kept"))));
    let (mut w, mut phone, _) = with_phone(Start { exe, store, ..Start::default() });
    w.state_mut().open_folder(project);
    w.run_steps(6);
    let key = w.state().active().map(|at| w.state().pane.open[at].key).unwrap();
    phone.ask(&mut w, json!({"do": "see", "key": key})).unwrap();
    let picture = claude_media::attach_pixels(8, 8, [200, 40, 30, 255].repeat(64)).unwrap().base64;
    // With words, and alone.
    for text in ["look at this", ""] {
        let v = json!({"do": "timed", "key": key, "text": text, "when": "2h", "pictures": [picture]});
        phone.ask(&mut w, v).unwrap();
    }
    let kept: Vec<_> = w.state().timed.iter().map(|m| (m.text.as_str(), m.pictures.len())).collect();
    assert_eq!(kept, [("look at this", 1), ("", 1)]);
    phone.wait(&mut w, "listed", |p| p.tab["timed"][1]["pictures"] == 1 && p.tab["timed_pictures"] == true);
    let none = json!({"do": "timed", "key": key, "text": "", "when": "2h", "pictures": ["no picture"]});
    assert!(phone.ask(&mut w, none).is_err());
}

#[test]
fn a_new_chat_from_a_phone_has_a_tab_of_its_own() {
    let (dir, [project]) = folders(["project"]);
    let (exe, store) = (answering(dir.path()), Store(Some(dir.path().join("kept"))));
    let (mut w, mut phone, _) = with_phone(Start { exe, store, ..Start::default() });
    w.state_mut().open_folder(project);
    w.run_steps(6);
    let key = w.state().active().map(|at| w.state().pane.open[at].key).unwrap();
    phone.ask(&mut w, json!({"do": "see", "key": key})).unwrap();
    phone.ask(&mut w, json!({"do": "say", "key": key, "text": "hello"})).unwrap();
    phone.wait(&mut w, "answered", |p| p.said("text") == ["answer 1"] && p.tab["busy"] == false);
    let old = w.state().chat_tabs()[0].generation;

    phone.ask(&mut w, json!({"do": "new_tab", "key": key})).unwrap();
    phone.wait(&mut w, "a new one", |p| p.said("user").is_empty() && p.tab["parked"][0]["at"] == old);
    assert_eq!(w.state().chat_tabs().len(), 2);
    // The first one is as it was.
    w.state_mut().switch_tab(old);
    phone.wait(&mut w, "the old one", |p| p.said("user") == ["hello"] && p.said("text") == ["answer 1"]);
}

#[test]
fn a_phone_gets_small_pictures_and_all_of_one_on_request() {
    let (dir, [project]) = folders(["project"]);
    let (exe, store) = (answering(dir.path()), Store(Some(dir.path().join("kept"))));
    let (mut w, mut phone, _) = with_phone(Start { exe, store, ..Start::default() });
    w.state_mut().open_folder(project);
    w.run_steps(6);
    let key = w.state().active().map(|at| w.state().pane.open[at].key).unwrap();
    let picture = |red: u8| {
        let a = claude_media::attach_pixels(1000, 500, [red, 40, 30, 255].repeat(1000 * 500)).unwrap();
        base64::Engine::decode(&base64::prelude::BASE64_STANDARD, a.base64).unwrap()
    };
    let coded = |bytes: Vec<u8>| base64::Engine::encode(&base64::prelude::BASE64_STANDARD, bytes);
    let blocks: Vec<_> =
        [10, 200].map(|red| json!({"type": "image", "source": {"type": "base64", "data": coded(picture(red))}})).into();
    for v in [
        json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"l1","name":"look","input":{}}]}}),
        json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"l1","content": blocks}]}}),
    ] {
        w.state_mut().event(Event::parse(&v.to_string()));
    }
    let item = w.state().chat.items.iter().position(|i| matches!(i, Item::Tool(t) if t.name == "look")).unwrap();
    let mut more = |nth: u32, small: bool| {
        phone
            .ask(&mut w, json!({"do": "more", "key": key, "what": "picture", "item": item, "nth": nth, "small": small}))
    };
    for (nth, red) in [(0, 10), (1, 200)] {
        assert_eq!(more(nth, false).unwrap()["data"], coded(picture(red)), "all of it");
        let small = more(nth, true).unwrap()["data"].as_str().unwrap().to_owned();
        let (size, rgba) = claude_media::preview(&small, 1000).unwrap();
        assert_eq!(size, [400, 200]);
        assert!(rgba[0].abs_diff(red) < 6, "picture {nth}: {}", rgba[0]);
    }
    assert!(more(2, true).is_err());
}
