//! Several chats beside each other, each with another person or another PC of the same one. Each is a `Secure` of its own, with its own
//! keys, file and folder, and knows nothing of the others. Only the port they wait at is shared, so a router needs one rule for all.

use super::{Back, Place, Secure, Side, Task, hash, small};
use crate::theme;
use claude_line::{Port, port_of};
use eframe::egui::{self, Panel, RichText, ScrollArea, Sense, Ui, vec2};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, Weak},
};

/// More than anybody should need: each costs a line and a file.
const MOST: usize = 12;

type Open = HashMap<(IpAddr, u16), Weak<Port>>;

/// The ports that are open now, for all chats that wait at them.
#[derive(Clone, Default)]
pub struct Doors(Arc<Mutex<Open>>);

impl Doors {
    /// It is closed when the last one who holds it lets go.
    pub fn at(&self, address: &str) -> Option<Arc<Port>> {
        let port = port_of(address)?;
        // Two apps on the same PC need nobody from outside.
        let own = address.starts_with("127.0.0.1:");
        let place = IpAddr::V4(if own { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED });
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = all.get(&(place, port)).and_then(Weak::upgrade) {
            return Some(open);
        }
        let new = Arc::new(Port::open(&[place], port));
        all.insert((place, port), Arc::downgrade(&new));
        Some(new)
    }
}

impl Chats {
    /// Lets go of the ports, for the end of the app.
    pub fn shut(&mut self) {
        self.all.iter_mut().for_each(Secure::shut);
    }
}

/// All chats. What is asked of it that is not here is asked of the one on screen.
pub struct Chats {
    ctx: egui::Context,
    folder: Option<PathBuf>,
    doors: Doors,
    /// The first is always there. One that has ended stays as an empty place for the next: files that came have their day left.
    all: Vec<Secure>,
    at: usize,
}

impl Deref for Chats {
    type Target = Secure;
    fn deref(&self) -> &Secure {
        &self.all[self.at]
    }
}

impl DerefMut for Chats {
    fn deref_mut(&mut self) -> &mut Secure {
        &mut self.all[self.at]
    }
}

/// The first chat is where the only one was before there were several.
fn place(folder: &Path, at: usize) -> PathBuf {
    if at == 0 { folder.to_path_buf() } else { folder.join("Secure Chats").join(at.to_string()) }
}

impl Chats {
    pub fn new(ctx: &egui::Context, folder: Option<&Path>, never: &str, at: usize) -> Chats {
        let mut chats = Chats {
            ctx: ctx.clone(),
            folder: folder.map(Path::to_path_buf),
            doors: Doors::default(),
            all: Vec::new(),
            at: 0,
        };
        chats.add(never);
        let last = (1..MOST).rfind(|n| folder.is_some_and(|f| place(f, *n).is_dir())).unwrap_or(0);
        (0..last).for_each(|_| chats.add(never));
        if chats.all.get(at).is_some_and(|c| c.side != Side::Nobody) {
            chats.at = at;
        }
        chats
    }

    fn add(&mut self, never: &str) {
        let at = self.all.len();
        let folder = self.folder.as_ref().map(|f| place(f, at));
        let mut new = Secure::new(&self.ctx, folder.as_deref(), never.to_owned());
        (new.slot, new.doors) = (at, self.doors.clone());
        self.all.push(new);
    }

    /// Which one is on screen, for the next start.
    pub fn shown(&self) -> usize {
        self.at
    }

    /// Those in the list: somebody is there, or on the way, or the owner is about to begin.
    fn listed(&self) -> Vec<usize> {
        (0..self.all.len()).filter(|n| *n == self.at || self.all[*n].side != Side::Nobody).collect()
    }

    fn go_to(&mut self, at: usize) {
        self.at = at;
        self.all[at].want_focus = true;
    }

    /// An empty place, with the address of this PC that was typed before.
    pub(super) fn begin(&mut self) {
        let free = self.all.iter().position(|c| c.side == Side::Nobody);
        let at = free.unwrap_or(self.all.len());
        if at >= MOST {
            return;
        }
        if at == self.all.len() {
            let never = self.never.clone();
            self.add(&never);
        }
        let known = self.all.iter().find(|c| !c.address.is_empty()).map(|c| (c.address.clone(), c.port.clone()));
        if let Some((address, port)) = known.filter(|_| self.all[at].address.is_empty()) {
            (self.all[at].address, self.all[at].port) = (address, port);
        }
        self.go_to(at);
    }

    fn has_room(&self) -> bool {
        self.all.len() < MOST || self.all.iter().any(|c| c.side == Side::Nobody)
    }

    pub fn waiting(&self) -> usize {
        self.all.iter().map(Secure::waiting).sum()
    }

    /// Something new came in one of them.
    pub fn is_unseen(&self) -> bool {
        self.all.iter().any(|c| c.unseen)
    }

    pub fn take_sign(&mut self) -> bool {
        self.all.iter_mut().fold(false, |any, c| std::mem::take(&mut c.sign) | any)
    }

    pub fn save(&mut self) {
        self.all.iter_mut().for_each(Secure::save);
    }

    pub fn switch(&mut self, on: bool) {
        self.all.iter_mut().for_each(|c| c.switch(on));
    }

    pub fn tick(&mut self) {
        // A result finds its request by its number: no two chats may use the same.
        let marks: Vec<Vec<u64>> = self.all.iter().map(|c| c.runs.iter().map(|r| r.mark).collect()).collect();
        for (n, c) in self.all.iter_mut().enumerate() {
            c.taken = marks.iter().enumerate().filter(|m| m.0 != n).flat_map(|m| m.1.clone()).collect();
            c.tick();
        }
    }

    pub fn looked(&mut self) -> bool {
        self.all.iter_mut().fold(false, |any, c| c.looked() | any)
    }

    pub fn has_chat(&self) -> bool {
        self.all.iter().any(|c| c.chat.is_some())
    }

    pub fn open_now(&mut self, places: &[Place]) {
        self.all.iter_mut().for_each(|c| c.open_now(places));
    }

    pub fn send_results(&mut self, exe: &Path) {
        self.all.iter_mut().for_each(|c| c.send_results(exe));
    }

    pub fn result(&mut self, mark: u64, text: String) {
        if let Some(c) = self.all.iter_mut().find(|c| c.runs.iter().any(|r| r.mark == mark)) {
            c.result(mark, text);
        }
    }

    pub fn moved(&mut self, key: super::Key, sent: bool) {
        let has = |c: &&mut Secure| match key {
            (true, id) => c.asked.iter().any(|a| a.id == id),
            _ => c.runs.iter().any(|r| r.key == key && r.waits),
        };
        if let Some(c) = self.all.iter_mut().find(has) {
            c.moved(key, sent);
        }
    }

    pub fn may_ask(&self) -> bool {
        self.all.iter().any(Secure::may_ask)
    }

    /// The draft waits in the chat on screen if it may, else in the first that may. The owner reads there who would get it.
    pub fn wants_to_ask(&mut self, name: String, folder: PathBuf, text: String) {
        let id = hash(super::clean(&text).0.trim());
        if self.all.iter().any(|c| c.seen.contains(&id)) {
            return;
        }
        // While Claude works there for one person, nothing it writes may go to another one either: that chat throws it away.
        let works = self.all.iter().position(|c| c.works_in(&folder));
        let shown = Some(self.at).filter(|n| self.all[*n].may_ask());
        let to = works.or(shown).or_else(|| self.all.iter().position(Secure::may_ask));
        if let Some(to) = to {
            self.all[to].wants_to_ask(name, folder, text);
        }
    }

    /// One to start, and which chat it is of.
    pub fn task(&mut self) -> Option<(usize, Task)> {
        self.all.iter_mut().enumerate().find_map(|(n, c)| Some((n, c.task()?)))
    }

    pub fn started(&mut self, (at, task): &(usize, Task), result: Result<String, String>) {
        self.all[*at].started(task, result);
    }

    pub fn back(&mut self) -> Option<(usize, Back)> {
        self.all.iter_mut().enumerate().find_map(|(n, c)| Some((n, c.back()?)))
    }

    pub fn gave_back(&mut self, (at, back): &(usize, Back), result: Result<(), String>) {
        self.all[*at].gave_back(back, result);
    }

    /// The list, if there is more than one, and the page of the one on screen.
    pub fn ui(&mut self, ui: &mut Ui, exe: &Path, places: &[Place]) {
        let listed = self.listed();
        let list = listed.len() > 1;
        if list {
            let mut to = None;
            Panel::left("secure chats").resizable(true).default_size(200.0).size_range(140.0..=340.0).show(ui, |ui| {
                ui.add_space(6.0);
                ui.label(small("CHATS").color(theme::accent()));
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    for n in &listed {
                        if row(ui, &self.all[*n], *n == self.at).clicked() {
                            to = Some(*n);
                        }
                    }
                    ui.add_space(6.0);
                    if self.side != Side::Nobody && self.has_room() && ui.button("New chat").clicked() {
                        to = Some(usize::MAX);
                    }
                });
            });
            match to {
                Some(usize::MAX) => self.begin(),
                Some(n) => self.go_to(n),
                None => {}
            }
        }
        let (at, room) = (self.at, self.has_room());
        let chat = &mut self.all[at];
        chat.can_begin = !list && room;
        // What was typed and can be undone is kept by the name of the field: in another chat it has another one.
        let begins = ui.push_id(("secure chat", at), |ui| chat.ui(ui, exe, places)).inner;
        let never = chat.never.clone();
        self.all.iter_mut().filter(|c| c.never != never).for_each(|c| c.never.clone_from(&never));
        if begins {
            self.begin();
        }
    }
}

/// One in the list: its name, whether they are there, and what waits.
fn row(ui: &mut Ui, chat: &Secure, on: bool) -> egui::Response {
    let empty = chat.side == Side::Nobody;
    let name = if empty { "New chat" } else { chat.name() };
    let waits = chat.waiting();
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let state = match &chat.side {
        Side::Person if chat.there => "connected",
        Side::Person => "not there",
        Side::Practice => "practice",
        _ => "not connected yet",
    };
    let new = if waits > 0 {
        format!(", {waits} new")
    } else if chat.unseen {
        ", new".into()
    } else {
        String::new()
    };
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{name}, {state}{new}")));
    let paint = ui.painter().with_clip_rect(rect);
    if on || r.hovered() {
        let fill = if on { ui.visuals().selection.bg_fill } else { ui.visuals().widgets.hovered.bg_fill };
        paint.rect_filled(rect, 4.0, fill);
    }
    let color = if chat.there || chat.side == Side::Practice { theme::good() } else { theme::dim() };
    paint.circle_filled(rect.left_center() + vec2(12.0, 0.0), 4.0, color);
    let color = if waits > 0 || chat.unseen { theme::warn() } else { theme::text() };
    let text = |ui: &Ui, t: String, wide: f32| {
        let text = egui::WidgetText::from(RichText::new(t).color(color));
        text.into_galley(ui, Some(egui::TextWrapMode::Truncate), wide, egui::TextStyle::Body)
    };
    let count = text(
        ui,
        if waits > 0 {
            waits.to_string()
        } else if chat.unseen {
            "•".into()
        } else {
            String::new()
        },
        40.0,
    );
    let wide = rect.width() - 24.0 - count.size().x - 16.0;
    let name = text(ui, name.to_owned(), wide);
    paint.galley(rect.left_center() + vec2(24.0, -name.size().y / 2.0), name, color);
    paint.galley(rect.right_center() + vec2(-8.0 - count.size().x, -count.size().y / 2.0), count, color);
    r.on_hover_text(state)
}

#[cfg(test)]
mod tests {
    use super::{super::deal::State, *};
    use std::time::{Duration, Instant};

    fn app(dir: &Path) -> Chats {
        Chats::new(&egui::Context::default(), Some(dir), "", 0)
    }

    fn until(all: &mut [&mut Chats], so: impl Fn(&[&mut Chats]) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !so(all) {
            let why: Vec<_> = all.iter().flat_map(|c| c.all.iter().map(|c| c.trouble.clone())).collect();
            assert!(Instant::now() < end, "{why:?}");
            for c in all.iter_mut() {
                c.switch(true);
                c.tick();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// `a` invites `b` in the chat that is on screen in both.
    fn meet(a: &mut Chats, b: &mut Chats, name: &str) {
        a.invite();
        let Side::Invites(code, _) = a.side.clone() else { panic!("no invitation: {:?}", a.trouble) };
        std::thread::sleep(Duration::from_millis(200));
        b.accept(&code);
        until(&mut [a, b], |all| all.iter().all(|c| matches!(c.side, Side::Agree(..))));
        a.who = name.into();
        a.agree();
        b.agree();
        until(&mut [a, b], |all| all.iter().all(|c| c.there));
    }

    fn texts(c: &Secure) -> Vec<&str> {
        c.deals.all.iter().map(|d| d.text.as_str()).collect()
    }

    #[test]
    fn two_people_at_one_port_and_nothing_goes_to_the_wrong_one() {
        let dirs = [(); 3].map(|()| tempfile::tempdir().unwrap());
        let [mut home, mut pc, mut laptop] = [0, 1, 2].map(|n: usize| app(dirs[n].path()));
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        (home.address, home.port) = ("127.0.0.1".into(), port.to_string());
        meet(&mut home, &mut pc, "PC");
        home.begin();
        assert_eq!((home.at, home.port.clone()), (1, port.to_string()), "the address is there already");
        meet(&mut home, &mut laptop, "laptop");
        assert!(home.all[0].there, "the first one was not disturbed");

        home.say("for the laptop");
        home.go_to(0);
        home.say("for the PC");
        laptop.say("from the laptop");
        until(&mut [&mut home, &mut pc, &mut laptop], |all| {
            all[1].deals.all.len() == 1 && all[2].deals.all.len() == 2 && all[0].all[1].deals.all.len() == 2
        });
        assert_eq!(texts(&pc), ["for the PC"]);
        assert_eq!(texts(&home.all[0]), ["for the PC"]);
        assert!(texts(&home.all[1]).contains(&"from the laptop") && texts(&laptop).contains(&"for the laptop"));
        assert_eq!(
            (home.unseen, home.is_unseen(), home.waiting()),
            (false, true, 1),
            "told, though it is not on screen"
        );

        // After a restart both come back by themselves, at the same port.
        home.save();
        drop(home);
        let mut home = app(dirs[0].path());
        assert_eq!(home.all.iter().map(|c| c.who.as_str()).collect::<Vec<_>>(), ["PC", "laptop"]);
        until(&mut [&mut home, &mut pc, &mut laptop], |all| all[0].all.iter().all(|c| c.there));

        // One ends, the other one stays. Its place is free for the next.
        home.end();
        until(&mut [&mut home, &mut pc, &mut laptop], |all| all[1].side == Side::Nobody);
        assert!(home.all[1].there && laptop.there && !texts(&home.all[1]).is_empty());
        home.go_to(1);
        assert_eq!(home.listed(), [1]);
        home.begin();
        assert_eq!((home.at, home.all.len()), (0, 2));
    }

    #[test]
    fn a_port_that_is_not_free_is_told_and_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut home = app(dir.path());
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        (home.address, home.port) = ("127.0.0.1".into(), taken.local_addr().unwrap().port().to_string());
        home.invite();
        until(&mut [&mut home], |all| all[0].side == Side::Nobody);
        assert!(home.trouble.as_ref().unwrap().contains("can't be used on this PC"));
    }

    #[test]
    fn what_claude_writes_while_it_works_for_one_person_goes_to_no_other() {
        let mut chats = Chats::new(&egui::Context::default(), None, "", 0);
        chats.begin();
        assert_eq!(chats.all.len(), 1, "an empty one is used first");
        chats.connected();
        chats.begin();
        chats.connected();
        chats.all.iter_mut().for_each(|c| c.claude_asks = true);
        let folder = PathBuf::from("project");
        chats.wants_to_ask("project".into(), folder.clone(), "a picture".into());
        assert_eq!((chats.all[0].drafts.len(), chats.all[1].drafts.len()), (0, 1), "it waits where the owner looks");
        chats.go_to(0);
        chats.wants_to_ask("project".into(), folder.clone(), "a picture".into());
        assert!(chats.all[0].drafts.is_empty(), "the same one is not shown again elsewhere");

        // The first chat has a request at work in that project.
        let ask = super::super::Wire::Ask { id: 1, rev: 1, text: "task".into(), agreed: Vec::new() };
        chats.deals.take(ask).unwrap();
        let task = Task { practice: false, open: true, folder: Some(folder.clone()), ..Task::of("task") };
        chats.started(&(0, task), Ok("project".into()));
        assert_eq!(chats.deals.all[0].state, State::Approved);
        chats.runs[0].waits = false;
        chats.go_to(1);
        chats.wants_to_ask("project".into(), folder, "a sound".into());
        assert_eq!((chats.all[0].drafts.len(), chats.all[1].drafts.len()), (0, 1), "thrown away");

        // The numbers of results are known to each other.
        let mark = chats.all[0].runs[0].mark;
        chats.tick();
        assert!(chats.all[1].taken.contains(&mark) && !chats.all[0].taken.contains(&mark));
        chats.result(mark, "done".into());
        assert!(chats.all[0].runs[0].ready);
    }
}
