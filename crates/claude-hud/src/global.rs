//! "Global Chat": short messages between everybody who has Claude HUD (`docs/GLOBAL-CHAT.md`). They are public, are passed on
//! from PC to PC and are gone after a day. No Claude gets them: nothing here knows of a conversation.

mod net;
mod page;
pub use page::ABOUT;
pub(crate) use page::react_menu;
mod phone;
pub mod store;

use crate::timed::now;
use claude_link::secret;
use ed25519_dalek::SigningKey;
use net::News;
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};
use store::{Id, Me, Store, Who};

const FILE: &str = "global.bin";
const ME: &str = "global-me.bin";
/// The relay of Settings, for all windows.
const OWN_RELAY: &str = "global-relay.txt";
/// So often a window looks whether another one has changed it.
const SHARE: Duration = Duration::from_secs(2);
/// So often it is looked what has had its day.
const LOOK: Duration = Duration::from_secs(10);
/// A change is written this long after it at the latest.
const SAVE: Duration = Duration::from_secs(2);

const RECORD: u8 = b'R';
const WANT: &[u8] = b"W";

pub struct Global {
    ctx: eframe::egui::Context,
    folder: Option<PathBuf>,
    relay: String,
    /// What this window and the file last agreed on, and when the file was read.
    shared: Option<String>,
    read: Instant,
    /// Nothing is connected or written in a run that only takes a picture.
    live: bool,
    on: bool,
    me: Option<Me>,
    store: Store,
    news: Option<Receiver<News>>,
    line: Option<Sender<(u32, Vec<u8>)>>,
    others: u32,
    trouble: Option<&'static str>,
    /// Who was given all, and when.
    answered: VecDeque<(u32, Instant)>,
    changed: Option<Instant>,
    looked: Instant,
    /// Something came that was not looked at.
    unseen: bool,
    on_screen: bool,
    pub page: page::Page,
}

/// The relay for everybody. A run from the source can be sent to another one, to try things; a test never reaches it.
fn relay() -> String {
    if cfg!(test) {
        return "127.0.0.1:1".into();
    }
    let other = cfg!(debug_assertions).then(|| std::env::var("CLAUDE_HUD_GLOBAL_RELAY").ok()).flatten();
    other.unwrap_or_else(|| crate::phone::RELAY.to_owned())
}

/// The relay to call for what stands in Settings: empty for the one of the app, and without a port for the usual one.
fn address(own: &str) -> String {
    match own.trim() {
        "" => relay(),
        name if name.contains(':') => name.to_owned(),
        name => format!("{name}:47831"),
    }
}

fn read_me(folder: &Path) -> Option<Me> {
    let all = secret::show(&fs::read(folder.join(ME)).ok()?)?;
    let (seed, name) = all.split_first_chunk::<32>()?;
    Some(Me { key: SigningKey::from_bytes(seed), name: String::from_utf8(name.to_vec()).ok()? })
}

/// Whole or not at all, and for this Windows user only.
fn keep(folder: &Path, file: &str, data: &[u8]) {
    let Some(hidden) = secret::hide(data) else { return };
    let new = folder.join(format!("{file}.new"));
    if fs::create_dir_all(folder).and_then(|()| fs::write(&new, hidden)).is_ok() {
        let _ = fs::rename(new, folder.join(file));
    }
}

impl Global {
    pub fn new(ctx: &eframe::egui::Context, folder: Option<&Path>, live: bool) -> Global {
        Global::at(ctx, folder, live, relay())
    }

    fn at(ctx: &eframe::egui::Context, folder: Option<&Path>, live: bool, relay: String) -> Global {
        let kept = folder.and_then(|f| secret::show(&fs::read(f.join(FILE)).ok()?));
        Global {
            ctx: ctx.clone(),
            folder: folder.map(Path::to_path_buf),
            relay,
            shared: None,
            read: Instant::now(),
            live,
            on: false,
            me: folder.and_then(read_me),
            store: kept.map_or_else(Store::default, |all| Store::read(&all, now())),
            news: None,
            line: None,
            others: 0,
            trouble: None,
            answered: VecDeque::new(),
            // What has had its day since leaves the file too.
            changed: Some(Instant::now()),
            looked: Instant::now(),
            unseen: false,
            on_screen: false,
            page: page::Page::default(),
        }
    }

    /// The relay of Settings is one for all windows of this user: what is typed in one holds in all of them at once.
    /// `own`: the setting of this window, which takes what another one has written.
    pub fn share_relay(&mut self, own: &mut String) {
        let Some(folder) = self.folder.as_ref().filter(|_| self.live) else { return };
        let file = folder.join(OWN_RELAY);
        if self.shared.as_deref().is_some_and(|was| was != own.trim()) {
            // Changed here.
            let _ = fs::create_dir_all(folder).and_then(|()| fs::write(file, own.trim()));
        } else if self.shared.is_none() || self.read.elapsed() >= SHARE {
            self.read = Instant::now();
            match fs::read_to_string(&file) {
                Ok(there) if there.trim() != own.trim() => there.trim().clone_into(own),
                // The first window after an update of the app: its setting is the one.
                Err(_) if self.shared.is_none() && !own.trim().is_empty() => {
                    let _ = fs::create_dir_all(folder).and_then(|()| fs::write(file, own.trim()));
                }
                _ => {}
            }
        }
        if self.shared.as_deref() != Some(own.trim()) {
            self.shared = Some(own.trim().to_owned());
        }
        self.ctx.request_repaint_after(SHARE);
    }

    /// What stands in Settings. Another address: the line to the old one is dropped, and the next [`Global::tick`] calls.
    pub fn use_relay(&mut self, own: &str) {
        let to = address(own);
        if to != self.relay {
            self.relay = to;
            self.news = None;
            self.line = None;
            self.others = 0;
            self.trouble = None;
        }
    }

    /// Off: nothing connects.
    pub fn switch(&mut self, on: bool) {
        if self.on == on {
            return;
        }
        self.on = on;
        if !on {
            self.news = None;
            self.line = None;
            self.others = 0;
            self.trouble = None;
            self.unseen = false;
        }
    }

    /// Who else is there, or why nobody can be: with the tone it is said in.
    fn state(&self) -> (String, &'static str) {
        match (&self.line, self.trouble) {
            (Some(_), _) => match self.others {
                0 => ("Nobody else is here at the moment".to_owned(), "dim"),
                1 => ("1 other is here".to_owned(), "good"),
                n => (format!("{n} others are here"), "good"),
            },
            (None, Some(why)) => (why.to_owned(), "warn"),
            (None, None) => ("Connecting …".to_owned(), "dim"),
        }
    }

    pub fn is_unseen(&self) -> bool {
        self.unseen
    }

    pub fn name(&self) -> Option<&str> {
        self.me.as_ref().map(|me| me.name.as_str())
    }

    /// Called every frame, whether the page is on screen or not.
    pub fn tick(&mut self) {
        if self.on && self.live && self.me.is_some() && self.news.is_none() {
            let ctx = self.ctx.clone();
            self.news = Some(net::start(self.relay.clone(), move || ctx.request_repaint()));
        }
        // Not all of a large answer in one frame.
        for _ in 0..500 {
            let Some(news) = self.news.as_ref().and_then(|n| n.try_recv().ok()) else { break };
            self.news(news);
        }
        if self.looked.elapsed() >= LOOK {
            self.looked = Instant::now();
            if self.store.prune(now()) {
                self.changed.get_or_insert_with(Instant::now);
            }
        }
        if self.changed.is_some_and(|since| since.elapsed() >= SAVE) {
            self.save();
        } else if self.changed.is_some() {
            self.ctx.request_repaint_after(SAVE);
        }
        self.on_screen = false;
    }

    fn news(&mut self, news: News) {
        match news {
            News::Joined(line) => {
                self.trouble = None;
                // What was written here while apart, then the question for what was written elsewhere.
                if let Some(me) = &self.me {
                    let who = me.who();
                    for r in self.store.records().filter(|r| r.starts_with(&who)) {
                        let _ = line.send((claude_line::relay::EVERYBODY, [&[RECORD], r].concat()));
                    }
                }
                let _ = line.send((claude_line::relay::SOMEBODY, WANT.to_vec()));
                let _ = line.send((claude_line::relay::SOMEBODY, WANT.to_vec()));
                self.line = Some(line);
            }
            News::Others(n) => self.others = n,
            News::Said(from, what) => match what.split_first() {
                Some((&RECORD, record)) => {
                    if self.store.take(record, now()) {
                        self.changed.get_or_insert_with(Instant::now);
                        let from_other = self.store.take_news().is_some_and(|who| !self.is_me(who));
                        self.unseen |= from_other && !self.on_screen;
                    }
                }
                _ if what == WANT => self.answer(from),
                _ => {}
            },
            News::Lost(why) => {
                self.line = None;
                self.others = 0;
                self.trouble = Some(why);
            }
        }
    }

    /// All there is, for one who asks: not too often, as it is the most that can be asked for.
    fn answer(&mut self, to: u32) {
        self.answered.retain(|a| a.1.elapsed() < Duration::from_secs(60));
        if self.answered.len() >= 6 || self.answered.iter().any(|a| a.0 == to) {
            return;
        }
        self.answered.push_back((to, Instant::now()));
        if let Some(line) = &self.line {
            for r in self.store.records() {
                let _ = line.send((to, [&[RECORD], r].concat()));
            }
        }
    }

    fn is_me(&self, who: Who) -> bool {
        self.me.as_ref().is_some_and(|me| me.who() == who)
    }

    /// A record of this user: kept here, and said to all who are there.
    fn say(&mut self, record: &[u8]) -> bool {
        if !self.store.take(record, now()) {
            return false;
        }
        self.changed.get_or_insert_with(Instant::now);
        if let Some(line) = &self.line {
            let _ = line.send((claude_line::relay::EVERYBODY, [&[RECORD], record].concat()));
        }
        true
    }

    /// Takes the nickname. The key that signs is made with the first one and stays.
    pub fn join(&mut self, name: &str) -> bool {
        let name = store::clean(name, 1);
        if !store::NAME.contains(&name.chars().count()) {
            return false;
        }
        let seed = match &self.me {
            Some(me) => Some(me.key.to_bytes()),
            None => claude_line::random::<32>(),
        };
        let Some(seed) = seed else { return false };
        if let Some(folder) = self.folder.as_ref().filter(|_| self.live) {
            keep(folder, ME, &[seed.as_slice(), name.as_bytes()].concat());
        }
        self.me = Some(Me { key: SigningKey::from_bytes(&seed), name });
        true
    }

    /// A new message. `Err`: why not.
    pub fn post(&mut self, text: &str) -> Result<(), &'static str> {
        let text = store::clean(text, store::LINES);
        if text.is_empty() {
            return Err("There is nothing to send.");
        }
        if text.chars().count() > store::LONGEST {
            return Err("That is longer than 500 characters.");
        }
        let me = self.me.as_ref().ok_or("Choose a nickname first.")?;
        let number = claude_line::random::<8>().map(u64::from_be_bytes).ok_or("Windows gave no random number.")?;
        let record = me.post(number, 1, now(), &text, false);
        if self.say(&record) { Ok(()) } else { Err("10 messages a minute at most. Wait a moment.") }
    }

    /// Another text for a message of this user. Empty: it is deleted.
    pub fn change(&mut self, id: Id, text: &str) -> bool {
        let text = store::clean(text, store::LINES);
        let (Some(me), Some(old)) = (self.me.as_ref().filter(|_| self.is_me(id.0)), self.store.get(id)) else {
            return false;
        };
        let record = me.post(id.1, old.version + 1, old.made, &text, text.is_empty());
        self.say(&record)
    }

    pub fn react(&mut self, id: Id, emoji: &str) -> bool {
        let (Some(me), Some(post)) = (&self.me, self.store.get(id)) else { return false };
        let on = !self.store.reactions(id, Some(me.who())).get(emoji).is_some_and(|r| r.1);
        // Two clicks within one second: the later one must win.
        let at = self.store.clicked(me.who(), id, emoji).map_or(0, |last| last + 1).max(now());
        let record = me.react(id, post.made, emoji, on, at);
        self.say(&record)
    }

    pub fn vote(&mut self, id: Id) -> bool {
        let (Some(me), Some(post)) = (&self.me, self.store.get(id)) else { return false };
        let record = me.vote(id, post.made);
        self.say(&record)
    }

    pub fn save(&mut self) {
        self.changed = None;
        if let Some(folder) = self.folder.as_ref().filter(|_| self.live)
            && (folder.join(FILE).exists() || self.store.records().next().is_some())
        {
            keep(folder, FILE, &self.store.written());
        }
    }

    /// For the end of the app.
    pub fn shut(&mut self) {
        self.save();
        self.switch(false);
    }
}

#[cfg(test)]
mod tests;
