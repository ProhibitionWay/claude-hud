//! Requests between two owners: asked, approved, approved with conditions, or denied. Only the rules, without a page or a line.
//! What comes from the other side is never believed: what it may say depends on what was said before, and all else is refused.

use super::{MOST, clean, files};
use crate::global::store::is_emoji;
use crate::timed::now;
use serde_json::{Value, json};

/// The longest conditions of one round, in bytes.
pub const MOST_CONDITIONS: usize = 2 * 1024;
/// So many conditions can be agreed on for one request.
const ROUNDS: usize = 20;
/// So many requests of one side can be open at the same time.
const OPEN: usize = 50;
/// So many are kept. The oldest that are finished go first.
const KEPT: usize = 300;
/// So many of those are still there after a restart of the app.
const SAVED: usize = 50;
/// So long, in seconds, all is kept after it was sent. The owner can't change that: both have to be able to rely on it.
pub const DAY: u64 = 86_400;
/// So many reactions of one side can be on one message.
const REACTIONS: usize = 12;

/// A file that belongs to a message or a result: what the other side is told of it. It is fetched later, piece by piece.
#[derive(Debug, Clone, PartialEq)]
pub struct Gift {
    pub name: String,
    pub size: u64,
    /// SHA-256, in hex.
    pub hash: String,
}

fn listed(files: &[Gift]) -> Value {
    files.iter().map(|f| json!({"name": f.name, "size": f.size, "hash": f.hash})).collect()
}

/// `None` if one of them is not as it has to be. No list at all is an empty one: apps from before files say nothing of them.
fn gifts(v: &Value) -> Option<Vec<Gift>> {
    if v.is_null() {
        return Some(Vec::new());
    }
    let one = |v: &Value| {
        let hash =
            v["hash"].as_str().filter(|h| h.len() == 64 && h.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')))?;
        let size = v["size"].as_u64().filter(|s| *s > 0)?;
        Some(Gift { name: v["name"].as_str()?.into(), size, hash: hash.into() })
    };
    let all: Vec<_> = v.as_array()?.iter().map(one).collect::<Option<_>>()?;
    files::set(all.iter().map(|f| (f.name.as_str(), f.size))).ok().map(|()| all)
}

/// What goes over the line. A number of a request belongs to the side that asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Wire {
    /// A new request, or a new version of one. `agreed`: all the conditions its sender has accepted.
    Ask {
        id: u64,
        rev: u32,
        text: String,
        agreed: Vec<String>,
    },
    Conditions {
        id: u64,
        rev: u32,
        text: String,
    },
    Approved {
        id: u64,
        rev: u32,
    },
    Denied {
        id: u64,
        rev: u32,
    },
    Withdrawn {
        id: u64,
    },
    /// Only for the other owner to read: nothing is approved, and no Claude gets it.
    Say {
        id: u64,
        text: String,
        files: Vec<Gift>,
    },
    /// Approved by the owner, but the locked Claude there did not let it start. It stays open.
    Stopped {
        id: u64,
        rev: u32,
        why: String,
    },
    /// What came out of an approved request.
    Result {
        id: u64,
        rev: u32,
        text: String,
        files: Vec<Gift>,
    },
    /// A message of the sender that its owner has deleted.
    Delete {
        id: u64,
    },
    /// An emoji put on a message, or taken off again. `mine`: whether the message is one of the sender.
    React {
        id: u64,
        mine: bool,
        emoji: String,
        on: bool,
    },
}

impl Wire {
    pub fn written(&self) -> Value {
        let mut all = self.words();
        if let Wire::Say { files, .. } | Wire::Result { files, .. } = self
            && !files.is_empty()
        {
            all["files"] = listed(files);
        }
        all
    }

    fn words(&self) -> Value {
        match self {
            Wire::Ask { id, rev, text, agreed } => {
                json!({"is": "ask", "id": id, "rev": rev, "text": text, "agreed": agreed})
            }
            Wire::Conditions { id, rev, text } => json!({"is": "conditions", "id": id, "rev": rev, "text": text}),
            Wire::Approved { id, rev } => json!({"is": "approved", "id": id, "rev": rev}),
            Wire::Denied { id, rev } => json!({"is": "denied", "id": id, "rev": rev}),
            Wire::Withdrawn { id } => json!({"is": "withdrawn", "id": id}),
            Wire::Say { id, text, .. } => json!({"is": "say", "id": id, "text": text}),
            Wire::Stopped { id, rev, why } => json!({"is": "stopped", "id": id, "rev": rev, "text": why}),
            Wire::Result { id, rev, text, .. } => json!({"is": "result", "id": id, "rev": rev, "text": text}),
            Wire::Delete { id } => json!({"is": "delete", "id": id}),
            Wire::React { id, mine, emoji, on } => {
                json!({"is": "react", "id": id, "mine": mine, "text": emoji, "on": on})
            }
        }
    }

    /// Only what is exactly as it has to be.
    pub fn read(v: &Value) -> Option<Wire> {
        let id = v["id"].as_u64()?;
        let rev = || v["rev"].as_u64().and_then(|r| u32::try_from(r).ok());
        let text = || v["text"].as_str().map(str::to_owned);
        Some(match v["is"].as_str()? {
            "ask" => {
                let agreed = v["agreed"].as_array()?.iter().map(|a| a.as_str().map(str::to_owned));
                Wire::Ask { id, rev: rev()?, text: text()?, agreed: agreed.collect::<Option<_>>()? }
            }
            "conditions" => Wire::Conditions { id, rev: rev()?, text: text()? },
            "approved" => Wire::Approved { id, rev: rev()? },
            "denied" => Wire::Denied { id, rev: rev()? },
            "withdrawn" => Wire::Withdrawn { id },
            "say" => Wire::Say { id, text: text()?, files: gifts(&v["files"])? },
            "stopped" => Wire::Stopped { id, rev: rev()?, why: text()? },
            "result" => Wire::Result { id, rev: rev()?, text: text()?, files: gifts(&v["files"])? },
            "delete" => Wire::Delete { id },
            "react" => Wire::React { id, mine: v["mine"].as_bool()?, emoji: text()?, on: v["on"].as_bool()? },
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum State {
    /// The owner at this PC has to say something.
    Here,
    /// The other owner has to.
    There,
    Approved,
    Denied,
    Withdrawn,
    /// One of the apps was closed: it knows nothing of it any more.
    Over,
    /// No request at all: a message from one owner to the other.
    Said,
}

/// Which request: whether it was asked here, and its number.
pub type Key = (bool, u64);

#[derive(Debug, Clone, PartialEq)]
pub struct Deal {
    pub key: Key,
    /// Counts up with each new version. An answer is for one version only.
    pub rev: u32,
    pub text: String,
    pub agreed: Vec<String>,
    /// Conditions nobody has answered yet.
    pub open: Option<String>,
    pub state: State,
    /// The text of the version before, if this one has another.
    pub before: Option<String>,
    /// Whether this version came with the last conditions accepted.
    pub accepted: bool,
    /// So many hidden characters were taken out of what came last.
    pub hidden: usize,
    /// What came out of it: from the side that did it, once.
    pub result: Option<String>,
    /// Why the locked Claude of the asked side stopped this version, once the asking side was told.
    pub stopped: Option<String>,
    /// The files that came or went with the message or the result.
    pub files: Vec<Gift>,
    /// One bit for each: it is here and checked, or the other side has said that it has it.
    pub arrived: u32,
    /// The emoji on a message, and for each whether the owner here put it.
    pub reactions: Vec<(bool, String)>,
    /// When this version or its conditions were sent, in seconds.
    pub at: u64,
    /// The same for the result.
    pub came: u64,
}

impl Deal {
    /// When its text goes.
    pub fn ends(&self) -> u64 {
        self.at + DAY
    }

    /// When its files go: with the message or the result they belong to.
    pub fn files_end(&self) -> u64 {
        if self.result.is_some() { self.came + DAY } else { self.ends() }
    }

    /// Its text is gone, and the rest is there because of the result.
    pub fn faded(&self) -> bool {
        self.text.is_empty()
    }

    /// When nothing is left of it. A result may still come of what was approved, but not for ever.
    fn over(&self) -> u64 {
        match self.result {
            Some(_) => self.came + DAY,
            None if self.state == State::Approved => self.at + 2 * DAY,
            None => self.at + DAY,
        }
    }

    pub fn finished(&self) -> bool {
        !matches!(self.state, State::Here | State::There)
    }

    /// Its files go from here to the other side.
    pub fn sends(&self) -> bool {
        (self.state == State::Said) == self.key.0
    }

    pub fn has(&self, file: usize) -> bool {
        self.arrived >> file & 1 == 1
    }

    /// Finished, and nothing comes after it. A result may still come of what was approved.
    fn past(&self) -> bool {
        self.finished() && !(self.state == State::Approved && self.result.is_none())
    }

    fn new(key: Key, text: String, state: State, hidden: usize) -> Deal {
        Deal {
            key,
            rev: 1,
            text,
            agreed: Vec::new(),
            open: None,
            state,
            before: None,
            accepted: false,
            hidden,
            result: None,
            stopped: None,
            files: Vec::new(),
            arrived: 0,
            reactions: Vec::new(),
            at: now(),
            came: 0,
        }
    }

    fn written(&self) -> Value {
        let state = match self.state {
            State::Here => "here",
            State::There => "there",
            State::Approved => "approved",
            State::Denied => "denied",
            State::Withdrawn => "withdrawn",
            State::Over => "over",
            State::Said => "said",
        };
        json!({"mine": self.key.0, "id": self.key.1, "rev": self.rev, "text": self.text, "agreed": self.agreed, "open": self.open,
            "state": state, "before": self.before, "accepted": self.accepted, "hidden": self.hidden, "result": self.result,
            "stopped": self.stopped, "files": listed(&self.files), "arrived": self.arrived,
            "reactions": self.reactions, "at": self.at, "came": self.came})
    }

    fn read(v: &Value) -> Option<Deal> {
        let text = |name: &str| v[name].as_str().map(str::to_owned);
        Some(Deal {
            key: (v["mine"].as_bool()?, v["id"].as_u64()?),
            rev: u32::try_from(v["rev"].as_u64()?).ok()?,
            text: text("text")?,
            agreed: v["agreed"].as_array()?.iter().map(|a| a.as_str().map(str::to_owned)).collect::<Option<_>>()?,
            open: text("open"),
            state: match v["state"].as_str()? {
                "here" => State::Here,
                "there" => State::There,
                "approved" => State::Approved,
                "denied" => State::Denied,
                "withdrawn" => State::Withdrawn,
                "over" => State::Over,
                "said" => State::Said,
                _ => return None,
            },
            before: text("before"),
            accepted: v["accepted"].as_bool()?,
            hidden: usize::try_from(v["hidden"].as_u64()?).ok()?,
            result: text("result"),
            stopped: text("stopped"),
            files: match v["files"].as_array() {
                Some(all) if !all.is_empty() => gifts(&v["files"])?,
                _ => Vec::new(),
            },
            arrived: v["arrived"].as_u64().and_then(|a| u32::try_from(a).ok()).unwrap_or_default(),
            reactions: v["reactions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| Some((r[0].as_bool()?, r[1].as_str().filter(|e| is_emoji(e))?.to_owned())))
                .collect(),
            // From before there was a time: it begins now.
            at: v["at"].as_u64().unwrap_or_else(now),
            came: v["came"].as_u64().unwrap_or_else(now),
        })
    }

    fn next(&mut self, text: String, accept: bool) {
        self.rev += 1;
        self.at = now();
        self.stopped = None;
        let open = self.open.take();
        self.accepted = accept && open.is_some();
        self.agreed.extend(open.filter(|_| accept));
        self.before = (text != self.text).then(|| std::mem::replace(&mut self.text, text));
    }

    fn ask(&self) -> Wire {
        Wire::Ask { id: self.key.1, rev: self.rev, text: self.text.clone(), agreed: self.agreed.clone() }
    }
}

/// One end of the line.
#[derive(Default)]
pub struct Deals {
    pub all: Vec<Deal>,
    last: u64,
}

/// What can be sent: only what is seen, and not too much of it.
fn fit(text: &str, most: usize) -> Option<String> {
    let text = clean(text).0.trim().to_owned();
    (!text.is_empty() && text.len() <= most).then_some(text)
}

impl Deals {
    /// Its numbers go on from here, so that those of an app that was started again are new ones.
    pub fn from(last: u64) -> Deals {
        Deals { all: Vec::new(), last }
    }

    /// For the next start of the app: all that is open, and the last ones that are finished.
    pub fn written(&self) -> Value {
        let old = self.all.iter().filter(|d| d.past()).count().saturating_sub(SAVED);
        let mut finished = 0;
        let kept = self.all.iter().filter(|d| {
            finished += usize::from(d.past());
            !d.past() || finished > old
        });
        json!({"last": self.last, "all": kept.map(Deal::written).collect::<Vec<_>>()})
    }

    pub fn read(v: &Value) -> Option<Deals> {
        let all = v["all"].as_array()?.iter().map(Deal::read).collect::<Option<_>>()?;
        Some(Deals { all, last: v["last"].as_u64()? })
    }

    /// Takes out what was sent more than a day ago. Gives what is gone as a whole, and what has lost only its text.
    pub fn fade(&mut self, now: u64) -> (Vec<Key>, Vec<Key>) {
        // The clock was set back: nothing stays longer because of that.
        self.all.iter_mut().for_each(|d| (d.at, d.came) = (d.at.min(now), d.came.min(now)));
        let gone: Vec<_> = self.all.iter().filter(|d| d.over() <= now).map(|d| d.key).collect();
        self.all.retain(|d| !gone.contains(&d.key));
        let mut bare = Vec::new();
        for d in self.all.iter_mut().filter(|d| d.ends() <= now && !d.faded()) {
            (d.text, d.agreed, d.open) = (String::new(), Vec::new(), None);
            (d.before, d.stopped) = (None, None);
            bare.push(d.key);
        }
        (gone, bare)
    }

    pub fn remove(&mut self, key: Key) {
        self.all.retain(|d| d.key != key);
    }

    /// Takes a message out. A request stays: it is withdrawn or denied, not deleted.
    pub fn delete(&mut self, key: Key) -> bool {
        let is = self.get(key).is_some_and(|d| d.state == State::Said);
        if is {
            self.remove(key);
        }
        is
    }

    /// Puts an emoji of one side on a message, or takes it off. Whether anything is new.
    fn mark(&mut self, key: Key, here: bool, emoji: &str, on: bool) -> bool {
        let found = self.all.iter_mut().find(|d| d.key == key && d.state == State::Said);
        let Some(d) = found.filter(|_| is_emoji(emoji)) else { return false };
        let at = d.reactions.iter().position(|r| r.0 == here && r.1 == emoji);
        match at {
            Some(at) if !on => drop(d.reactions.remove(at)),
            None if on && d.reactions.iter().filter(|r| r.0 == here).count() < REACTIONS => {
                d.reactions.push((here, emoji.to_owned()));
            }
            _ => return false,
        }
        true
    }

    /// The owner here clicked an emoji on a message: it goes on, or off again.
    pub fn react(&mut self, key: Key, emoji: &str) -> Option<Wire> {
        let on = !self.get(key)?.reactions.iter().any(|r| r.0 && r.1 == emoji);
        let emoji = emoji.to_owned();
        self.mark(key, true, &emoji, on).then_some(Wire::React { id: key.1, mine: key.0, emoji, on })
    }

    /// When the next of it goes.
    pub fn next_end(&self) -> Option<u64> {
        self.all.iter().map(|d| if d.faded() { d.over() } else { d.over().min(d.ends()) }).min()
    }

    /// Nothing that is open can go on.
    pub fn over(&mut self) {
        self.all.iter_mut().filter(|d| !d.finished()).for_each(|d| d.state = State::Over);
    }

    pub fn get(&self, key: Key) -> Option<&Deal> {
        self.all.iter().find(|d| d.key == key)
    }

    /// The request, if it is this version and waits for the owner here.
    fn here(&mut self, key: Key, rev: u32) -> Option<&mut Deal> {
        self.all.iter_mut().find(|d| d.key == key && d.rev == rev && d.state == State::Here)
    }

    fn open(&self, mine: bool) -> usize {
        self.all.iter().filter(|d| d.key.0 == mine && !d.finished()).count()
    }

    fn put(&mut self, deal: Deal) {
        if self.all.len() >= KEPT
            && let Some(at) = self.all.iter().position(Deal::past).or_else(|| self.all.iter().position(Deal::finished))
        {
            self.all.remove(at);
        }
        self.all.push(deal);
    }

    /// A new request from here.
    pub fn ask(&mut self, text: &str) -> Option<Wire> {
        let text = fit(text, MOST).filter(|_| self.open(true) < OPEN)?;
        self.last += 1;
        self.put(Deal::new((true, self.last), text, State::There, 0));
        self.all.last().map(Deal::ask)
    }

    /// A message for the other owner.
    pub fn say(&mut self, text: &str, files: Vec<Gift>) -> Option<Wire> {
        let text = fit(text, MOST)?;
        self.last += 1;
        self.put(Deal { files: files.clone(), ..Deal::new((true, self.last), text.clone(), State::Said, 0) });
        Some(Wire::Say { id: self.last, text, files })
    }

    /// The conditions of the other side are fine: the same text with them goes back.
    pub fn accept(&mut self, id: u64, rev: u32) -> Option<Wire> {
        let d = self.here((true, id), rev)?;
        d.next(d.text.clone(), true);
        d.state = State::There;
        Some(d.ask())
    }

    /// Another text in answer to the conditions, which are then not agreed on.
    pub fn change(&mut self, id: u64, rev: u32, text: &str) -> Option<Wire> {
        let text = fit(text, MOST)?;
        let d = self.here((true, id), rev).filter(|d| d.text != text)?;
        d.next(text, false);
        d.state = State::There;
        Some(d.ask())
    }

    pub fn withdraw(&mut self, id: u64) -> Option<Wire> {
        let d = self.all.iter_mut().find(|d| d.key == (true, id) && !d.finished())?;
        d.state = State::Withdrawn;
        Some(Wire::Withdrawn { id })
    }

    pub fn conditions(&mut self, id: u64, rev: u32, text: &str) -> Option<Wire> {
        let text = fit(text, MOST_CONDITIONS)?;
        let d = self.here((false, id), rev).filter(|d| d.agreed.len() < ROUNDS)?;
        (d.open, d.state, d.at) = (Some(text.clone()), State::There, now());
        Some(Wire::Conditions { id, rev, text })
    }

    pub fn approve(&mut self, id: u64, rev: u32) -> Option<Wire> {
        self.here((false, id), rev)?.state = State::Approved;
        Some(Wire::Approved { id, rev })
    }

    pub fn deny(&mut self, id: u64, rev: u32) -> Option<Wire> {
        self.here((false, id), rev)?.state = State::Denied;
        Some(Wire::Denied { id, rev })
    }

    /// The locked Claude here did not let it start. The owner can still answer it.
    pub fn stopped(&mut self, id: u64, rev: u32, why: &str) -> Option<Wire> {
        let mut why = clean(why).0.trim().to_owned();
        why.truncate(why.floor_char_boundary(MOST_CONDITIONS));
        let why = fit(&why, MOST_CONDITIONS)?;
        self.here((false, id), rev)?.stopped = Some(why.clone());
        Some(Wire::Stopped { id, rev, why })
    }

    /// What came out of a request of the other side. Once, and only if it was approved here.
    pub fn result(&mut self, id: u64, rev: u32, text: &str, files: Vec<Gift>) -> Option<Wire> {
        let text = fit(text, MOST)?;
        let d = self.done((false, id), rev)?;
        (d.result, d.files, d.came) = (Some(text.clone()), files.clone(), now());
        Some(Wire::Result { id, rev, text, files })
    }

    /// A file is where it belongs. Whether that is new.
    pub fn arrived(&mut self, key: Key, file: usize) -> bool {
        let deal = self.all.iter_mut().find(|d| d.key == key && file < d.files.len() && !d.has(file));
        deal.map(|d| d.arrived |= 1 << file).is_some()
    }

    fn done(&mut self, key: Key, rev: u32) -> Option<&mut Deal> {
        let mut all = self.all.iter_mut();
        all.find(|d| d.key == key && d.rev == rev && d.state == State::Approved && d.result.is_none())
    }

    /// The same as `take`, for something that was sent so many seconds ago: it does not begin anew because it came late.
    pub fn take_late(&mut self, wire: Wire, age: u64) -> Result<Key, &'static str> {
        let (result, sent) = (matches!(wire, Wire::Result { .. }), now().saturating_sub(age));
        let has_time = matches!(wire, Wire::Ask { .. } | Wire::Conditions { .. } | Wire::Say { .. });
        let key = self.take(wire)?;
        for d in self.all.iter_mut().filter(|d| d.key == key) {
            if result {
                d.came = sent;
            } else if has_time {
                d.at = sent;
            }
        }
        Ok(key)
    }

    /// Something from the other side. An error: it can't say that now, and nothing has changed.
    pub fn take(&mut self, wire: Wire) -> Result<Key, &'static str> {
        match wire {
            Wire::Ask { id, rev, text, agreed } => self.asked(id, rev, &text, &agreed),
            Wire::Conditions { id, rev, text } => {
                let hidden = clean(&text).1;
                let text = fit(&text, MOST_CONDITIONS).filter(|_| text.len() <= MOST).ok_or("Conditions of no use")?;
                let d = self.waiting(id, rev)?;
                (d.open, d.state, d.hidden, d.at) = (Some(text), State::Here, hidden, now());
                Ok(d.key)
            }
            Wire::Approved { id, rev } => {
                // It may have been approved before the other side heard that it was withdrawn: then it does run there.
                let mut mine = self.all.iter_mut().filter(|d| d.key == (true, id) && d.rev == rev && d.open.is_none());
                let d =
                    mine.find(|d| matches!(d.state, State::There | State::Withdrawn)).ok_or("Nothing to approve")?;
                d.state = State::Approved;
                Ok(d.key)
            }
            Wire::Denied { id, rev } => {
                let d = self.waiting(id, rev)?;
                d.state = State::Denied;
                Ok(d.key)
            }
            Wire::Say { id, text, files } => {
                let hidden = clean(&text).1;
                let text = fit(&text, MOST).filter(|_| text.len() <= 2 * MOST).ok_or("A message of no use")?;
                let key = (false, id);
                if self.get(key).is_some() {
                    return Err("A message with the number of something else");
                }
                self.put(Deal { files, ..Deal::new(key, text, State::Said, hidden) });
                Ok(key)
            }
            Wire::Stopped { id, rev, why } => {
                let text = fit(&why, MOST_CONDITIONS).filter(|_| why.len() <= MOST).ok_or("A reason of no use")?;
                let d = self.waiting(id, rev)?;
                d.stopped = Some(text);
                Ok(d.key)
            }
            Wire::Result { id, rev, text, files } => {
                let hidden = clean(&text).1;
                let text = fit(&text, MOST).filter(|_| text.len() <= 2 * MOST).ok_or("A result of no use")?;
                let d = self.done((true, id), rev).ok_or("A result of nothing")?;
                (d.result, d.hidden, d.files, d.came) = (Some(text), hidden, files, now());
                Ok(d.key)
            }
            // Only a message of theirs: nothing of this side can be taken out from over there.
            Wire::Delete { id } => {
                self.delete((false, id)).then_some((false, id)).ok_or("Nothing to delete")
            }
            Wire::React { id, mine, emoji, on } => {
                // Whose message it is, seen from here, is the other way round.
                let key = (!mine, id);
                self.mark(key, false, &emoji, on).then_some(key).ok_or("A reaction on nothing")
            }
            Wire::Withdrawn { id } => {
                let d = self.all.iter_mut().find(|d| d.key == (false, id) && !d.finished());
                let d = d.ok_or("Nothing to withdraw")?;
                d.state = State::Withdrawn;
                Ok(d.key)
            }
        }
    }

    /// A request from here whose answer is awaited, in this version.
    fn waiting(&mut self, id: u64, rev: u32) -> Result<&mut Deal, &'static str> {
        let d = self.all.iter_mut().find(|d| d.key == (true, id) && d.rev == rev && d.state == State::There);
        d.ok_or("An answer to nothing")
    }

    fn asked(&mut self, id: u64, rev: u32, text: &str, agreed: &[String]) -> Result<Key, &'static str> {
        let (long, hidden) = (text.len() > 2 * MOST, clean(text).1);
        let text = fit(text, MOST).filter(|_| !long).ok_or("A request that is empty or too long")?;
        let key = (false, id);
        let Some(d) = self.all.iter_mut().find(|d| d.key == key) else {
            if rev != 1 || !agreed.is_empty() {
                return Err("A new request that says something was agreed on before");
            }
            if self.open(false) >= OPEN {
                return Err("Too many open requests");
            }
            self.put(Deal::new(key, text, State::Here, hidden));
            return Ok(key);
        };
        // A new version only comes in answer to conditions from here.
        let Some(open) = d.open.as_ref().filter(|_| d.state == State::There && d.rev.checked_add(1) == Some(rev))
        else {
            return Err("A new version nobody asked for");
        };
        let accept = match agreed.strip_prefix(d.agreed.as_slice()) {
            Some([]) => false,
            Some([one]) if one == open => true,
            _ => return Err("Conditions that were not agreed on"),
        };
        if !accept && text == d.text {
            return Err("The same again, without the conditions");
        }
        d.next(text, accept);
        (d.state, d.hidden) = (State::Here, hidden);
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both ends, with one request from `a` that `b` has.
    fn two() -> (Deals, Deals) {
        let (mut a, mut b) = (Deals::default(), Deals::default());
        assert_eq!(b.take(a.ask("  make a\u{200b} file ").unwrap()), Ok((false, 1)));
        assert_eq!(b.all[0].text, "make a file");
        (a, b)
    }

    fn states(a: &Deals, b: &Deals) -> (State, State) {
        (a.all[0].state, b.all[0].state)
    }

    #[test]
    fn only_messages_are_marked_and_the_other_side_deletes_only_its_own() {
        let (mut a, mut b) = (Deals::default(), Deals::default());
        let said = a.say("hello", Vec::new()).unwrap();
        let mine = b.take(said).unwrap();
        let wire = b.react(mine, "👍").unwrap();
        assert_eq!(Wire::read(&wire.written()), Some(wire.clone()));
        a.take(wire).unwrap();
        assert_eq!(a.all[0].reactions, [(false, "👍".to_owned())]);
        assert_eq!(Deal::read(&a.all[0].written()), Some(a.all[0].clone()));
        // The second click takes it off.
        a.take(b.react(mine, "👍").unwrap()).unwrap();
        assert!(a.all[0].reactions.is_empty());
        assert!(b.react(mine, "words").is_none(), "a reaction can't say things");
        // A message of this side can't be deleted from over there: the number is read as one of theirs.
        assert!(a.take(Wire::Delete { id: 1 }).is_err() && a.all.len() == 1);
        let asked = a.ask("do it").unwrap();
        let key = b.take(asked).unwrap();
        assert!(b.take(Wire::Delete { id: key.1 }).is_err() && b.react(key, "👍").is_none() && !b.delete(key));
        let delete = Wire::Delete { id: 1 };
        assert_eq!(Wire::read(&delete.written()), Some(delete.clone()));
        assert!(b.take(delete).is_ok() && b.get(mine).is_none());
    }

    #[test]
    fn files_are_told_of_only_if_all_of_them_may_go() {
        let gift = |name: &str| Gift { name: name.into(), size: 5, hash: "0a".repeat(32) };
        let (mut a, mut b) = two();
        let say = a.say("look", vec![gift("a.png")]).unwrap();
        assert_eq!(Wire::read(&say.written()), Some(say.clone()));
        let key = b.take(say).unwrap();
        assert!(a.arrived((true, key.1), 0) && !a.arrived((true, key.1), 0) && !a.arrived((true, key.1), 1));
        assert!(a.all[1].sends() && a.all[1].has(0) && !b.all[1].sends() && !b.all[1].has(0));
        a.take(b.approve(1, 1).unwrap()).unwrap();
        a.take(b.result(1, 1, "done", vec![gift("a.png"), gift("b.zip")]).unwrap()).unwrap();
        assert!(b.all[0].sends() && !a.all[0].sends() && a.all[0].files.len() == 2);
        for d in [&a, &b] {
            assert_eq!(Deals::read(&d.written()).unwrap().all, d.all, "also after a restart");
        }
        let with = |files: Value| Wire::read(&json!({"is": "say", "id": 9, "text": "x", "files": files}));
        let good = json!({"name": "a.png", "size": 5, "hash": "0a".repeat(32)});
        assert!(with(json!([good])).is_some() && with(Value::Null).is_some());
        for (what, bad) in [
            ("name", json!("../a.png")),
            ("name", json!("a.exe")),
            ("size", json!(0)),
            ("size", json!(files::BYTES + 1)),
            ("size", json!(-1)),
            ("hash", json!("0a")),
            ("hash", json!("zz".repeat(32))),
        ] {
            let mut one = good.clone();
            one[what] = bad;
            assert!(with(json!([one])).is_none(), "{one}");
        }
        assert!(with(json!([good, good])).is_none() && with(json!([])).is_none() && with(json!("a.png")).is_none());
    }

    #[test]
    fn a_stopped_request_says_why_and_stays_open() {
        let (mut a, mut b) = two();
        let no = b.stopped(1, 1, " It deletes\u{200b} things. ").unwrap();
        assert_eq!(Wire::read(&no.written()), Some(no.clone()));
        assert_eq!(a.take(no.clone()), Ok((true, 1)));
        assert_eq!(states(&a, &b), (State::There, State::Here));
        for d in [&a.all[0], &b.all[0]] {
            assert_eq!(d.stopped.as_deref(), Some("It deletes things."));
        }
        assert_eq!(Deals::read(&a.written()).unwrap().all, a.all, "also after a restart");
        // Too much, nothing, of another version or of what is not known: nothing changes.
        for (rev, why) in [(1, "x".repeat(MOST_CONDITIONS + 1)), (1, " ".into()), (2, "x".into())] {
            assert!(a.take(Wire::Stopped { id: 1, rev, why }).is_err());
        }
        assert!(b.take(no.clone()).is_err(), "only about what one has asked");
        assert!(b.stopped(1, 1, &"\u{e4}".repeat(MOST_CONDITIONS)).unwrap().written().to_string().len() < MOST);

        // Conditions still work, and the next version is not a stopped one.
        a.take(b.conditions(1, 1, "delete nothing").unwrap()).unwrap();
        b.take(a.accept(1, 1).unwrap()).unwrap();
        assert!(a.all[0].stopped.is_none() && b.all[0].stopped.is_none());
        assert!(a.take(no).is_err(), "about the version before");
        a.take(b.deny(1, 2).unwrap()).unwrap();
        assert_eq!(states(&a, &b), (State::Denied, State::Denied));
        assert!(b.stopped(1, 2, "late").is_none());
    }

    #[test]
    fn a_message_is_only_read() {
        let (mut a, mut b) = two();
        let hi = a.say(" hel\u{200b}lo ", vec![]).unwrap();
        assert_eq!(Wire::read(&hi.written()), Some(hi.clone()));
        assert_eq!(b.take(Wire::Say { id: 2, text: "hel\u{200b}lo".into(), files: vec![] }), Ok((false, 2)));
        for (d, hidden) in [(&a.all[1], 0), (&b.all[1], 1)] {
            assert_eq!((d.text.as_str(), d.state, d.hidden), ("hello", State::Said, hidden));
        }
        // It can't be answered like a request, made into one, or take the place of one.
        assert!(b.approve(2, 1).is_none() && b.deny(2, 1).is_none() && b.conditions(2, 1, "x").is_none());
        assert!(a.withdraw(2).is_none() && b.result(2, 1, "x", vec![]).is_none() && b.stopped(2, 1, "x").is_none());
        assert!(b.take(Wire::Ask { id: 2, rev: 2, text: "rm".into(), agreed: Vec::new() }).is_err());
        for (id, text) in [(1, "x".to_owned()), (2, "x".into()), (3, " ".into()), (3, "x".repeat(MOST + 1))] {
            assert!(b.take(Wire::Say { id, text, files: vec![] }).is_err());
        }
        assert!(a.take(Wire::Approved { id: 2, rev: 1 }).is_err());
        assert_eq!((b.all.len(), Deals::read(&b.written()).unwrap().all), (2, b.all.clone()));

        // However much is said: what is open stays, and what may still get a result.
        let mut c = Deals::default();
        for id in 1..=2 {
            c.take(Wire::Ask { id, rev: 1, text: "x".into(), agreed: Vec::new() }).unwrap();
        }
        c.approve(1, 1).unwrap();
        for id in 3..KEPT as u64 * 2 {
            c.take(Wire::Say { id, text: "x".into(), files: vec![] }).unwrap();
        }
        assert_eq!(c.all.len(), KEPT);
        let kept = Deals::read(&c.written()).unwrap().all;
        assert_eq!((kept.len(), kept[0].key, kept[1].key), (SAVED + 2, (false, 1), (false, 2)));
    }

    #[test]
    fn approved_or_denied_at_once() {
        let (mut a, mut b) = two();
        assert_eq!(states(&a, &b), (State::There, State::Here));
        a.take(b.approve(1, 1).unwrap()).unwrap();
        assert_eq!(states(&a, &b), (State::Approved, State::Approved));
        assert!(b.deny(1, 1).is_none() && b.conditions(1, 1, "x").is_none() && a.withdraw(1).is_none());
        let (mut a, mut b) = two();
        a.take(b.deny(1, 1).unwrap()).unwrap();
        assert_eq!(states(&a, &b), (State::Denied, State::Denied));
        assert!(b.approve(1, 1).is_none());
    }

    #[test]
    fn conditions_go_back_and_forth_until_both_agree() {
        let (mut a, mut b) = two();
        a.take(b.conditions(1, 1, "only one file").unwrap()).unwrap();
        assert_eq!(states(&a, &b), (State::Here, State::There));
        assert!(b.approve(1, 1).is_none(), "it is the turn of the other side");
        b.take(a.accept(1, 1).unwrap()).unwrap();
        assert!(b.all[0].accepted && b.all[0].before.is_none());
        a.take(b.conditions(1, 2, "and a short one").unwrap()).unwrap();
        b.take(a.change(1, 2, "make a short file").unwrap()).unwrap();
        for d in [&a.all[0], &b.all[0]] {
            assert_eq!((d.rev, d.text.as_str(), d.accepted), (3, "make a short file", false));
            assert_eq!(
                (d.agreed.as_slice(), d.before.as_deref()),
                (&["only one file".to_owned()][..], Some("make a file"))
            );
        }
        assert!(b.approve(1, 2).is_none(), "an old version is not approved");
        a.take(b.approve(1, 3).unwrap()).unwrap();
        assert_eq!(states(&a, &b), (State::Approved, State::Approved));
    }

    #[test]
    fn a_result_comes_once_and_only_from_the_side_that_did_it() {
        let (mut a, mut b) = two();
        assert!(b.result(1, 1, "done", vec![]).is_none(), "not approved yet");
        assert!(a.take(Wire::Result { id: 1, rev: 1, text: "done".into(), files: vec![] }).is_err());
        a.take(b.approve(1, 1).unwrap()).unwrap();
        assert!(a.result(1, 1, "done", vec![]).is_none(), "it was asked here");
        assert!(b.take(Wire::Result { id: 1, rev: 1, text: "done".into(), files: vec![] }).is_err());
        assert!(a.take(Wire::Result { id: 1, rev: 1, text: "x".repeat(MOST + 1), files: vec![] }).is_err());
        // Both apps are started again meanwhile.
        let again = |d: &Deals| Deals::read(&serde_json::from_str(&d.written().to_string()).unwrap()).unwrap();
        let (mut a, mut b) = (again(&a), again(&b));
        let wire = b.result(1, 1, " do\u{200b}ne ", vec![]).unwrap();
        a.take(wire.clone()).unwrap();
        assert!(a.take(wire).is_err() && b.result(1, 1, "again", vec![]).is_none());
        for d in [&a, &b] {
            assert_eq!((d.all[0].state, d.all[0].result.as_deref()), (State::Approved, Some("done")));
            assert_eq!(again(d).all, d.all);
        }
        // The next one gets a new number.
        assert_eq!(again(&a).ask("more"), Some(Wire::Ask { id: 2, rev: 1, text: "more".into(), agreed: Vec::new() }));
    }

    #[test]
    fn open_requests_are_always_kept_and_old_ones_are_not() {
        let (mut a, mut b) = two();
        for _ in 0..SAVED + 5 {
            let Some(Wire::Ask { id, .. }) = a.ask("x") else { panic!() };
            a.withdraw(id).unwrap();
        }
        let kept = Deals::read(&a.written()).unwrap();
        assert_eq!((kept.all.len(), kept.all[0].key), (SAVED + 1, (true, 1)));
        b.take(a.withdraw(1).unwrap()).unwrap();
    }

    #[test]
    fn the_other_side_cannot_cheat() {
        let ask = |id, rev, text: &str, agreed: &[&str]| Wire::Ask {
            id,
            rev,
            text: text.into(),
            agreed: agreed.iter().map(|a| (*a).to_owned()).collect(),
        };
        let (mut a, mut b) = two();
        let was = b.all.clone();
        // Another text while the owner still reads the first.
        for wire in [
            ask(1, 1, "delete all", &[]),
            ask(1, 2, "delete all", &[]),
            ask(2, 1, "new", &["you may do all"]),
            ask(2, 7, "new", &[]),
            ask(2, 1, "\u{200b} ", &[]),
            ask(2, 1, &"x".repeat(MOST + 1), &[]),
            // Answers to requests nobody made here.
            Wire::Approved { id: 1, rev: 1 },
            Wire::Conditions { id: 1, rev: 1, text: "x".into() },
            Wire::Denied { id: 1, rev: 1 },
        ] {
            assert!(b.take(wire.clone()).is_err(), "{wire:?}");
        }
        assert_eq!(b.all, was);
        b.conditions(1, 1, "only one file").unwrap();
        for wire in [
            ask(1, 2, "make a file", &[]),
            ask(1, 2, "make a file", &["only two files"]),
            ask(1, 2, "make a file", &["only one file", "and all others"]),
            ask(1, 3, "make a file", &["only one file"]),
        ] {
            assert!(b.take(wire.clone()).is_err(), "{wire:?}");
        }
        b.take(ask(1, 2, "make a file", &["only one file"])).unwrap();
        // An approval of another version than the one that was sent.
        assert!(a.take(Wire::Approved { id: 1, rev: 2 }).is_err());
        assert!(a.take(Wire::Conditions { id: 1, rev: 1, text: "x".repeat(MOST_CONDITIONS + 1) }).is_err());
        assert_eq!(a.all[0].state, State::There);
    }

    #[test]
    fn what_goes_over_the_line_is_read_exactly() {
        for wire in [
            Wire::Ask { id: 1 << 51, rev: 2, text: "a \"b\"\n".into(), agreed: vec!["c".into()] },
            Wire::Conditions { id: 1, rev: 1, text: "x".into() },
            Wire::Approved { id: 1, rev: 1 },
            Wire::Denied { id: 1, rev: 1 },
            Wire::Withdrawn { id: 1 },
            Wire::Result { id: 1, rev: 1, text: "x".into(), files: vec![] },
        ] {
            assert_eq!(Wire::read(&serde_json::from_str(&wire.written().to_string()).unwrap()), Some(wire));
        }
        for bad in [
            json!({"is": "ask", "id": 1, "rev": 1, "text": "x"}),
            json!({"is": "ask", "id": 1, "rev": 1, "text": "x", "agreed": [1]}),
            json!({"is": "approved", "id": 1, "rev": 1_u64 << 40}),
            json!({"is": "approved", "id": -1, "rev": 1}),
            json!({"is": "run", "id": 1}),
            json!([]),
        ] {
            assert_eq!(Wire::read(&bad), None, "{bad}");
        }
    }

    #[test]
    fn withdrawn_unless_it_was_approved_before() {
        let (mut a, mut b) = two();
        b.take(a.withdraw(1).unwrap()).unwrap();
        assert_eq!(states(&a, &b), (State::Withdrawn, State::Withdrawn));
        assert!(b.approve(1, 1).is_none());
        // Both at the same moment.
        let (mut a, mut b) = two();
        let (yes, back) = (b.approve(1, 1).unwrap(), a.withdraw(1).unwrap());
        assert!(b.take(back).is_err());
        a.take(yes).unwrap();
        assert_eq!(states(&a, &b), (State::Approved, State::Approved));
    }

    #[test]
    fn a_day_after_it_was_sent_nothing_is_left() {
        let (mut a, mut b) = two();
        let start = a.all[0].at;
        a.say("hi", vec![]).unwrap();
        assert_eq!(a.next_end(), Some(start + DAY));
        assert_eq!(a.fade(start + DAY - 2), (vec![], vec![]));
        assert_eq!(a.fade(start + DAY + 5), (vec![(true, 1), (true, 2)], vec![]));
        assert!(a.all.is_empty() && a.next_end().is_none());

        // Approved: the text goes, and a result can still come. That has a day of its own.
        let (mut a, _) = two();
        a.take(b.approve(1, 1).unwrap()).unwrap();
        for d in [&mut a, &mut b] {
            assert_eq!(d.fade(start + DAY + 5), (vec![], vec![(d.all[0].key)]));
            assert!(d.all[0].faded() && !d.written().to_string().contains("make a file"));
            assert_eq!(d.fade(start + DAY + 5), (vec![], vec![]), "said once");
        }
        a.take(b.result(1, 1, "done", vec![]).unwrap()).unwrap();
        a.all[0].came = start + DAY + 60;
        assert!(a.fade(start + 2 * DAY + 59).0.is_empty());
        assert_eq!(a.fade(start + 2 * DAY + 60).0, [(true, 1)]);
        // None comes.
        let (mut a, mut b) = two();
        a.take(b.approve(1, 1).unwrap()).unwrap();
        assert_eq!(a.fade(start + 2 * DAY + 5).0, [(true, 1)]);

        // The new version of a request is sent anew, and so are conditions.
        let (mut a, mut b) = two();
        (a.all[0].at, b.all[0].at) = (5, 5);
        a.take(b.conditions(1, 1, "short").unwrap()).unwrap();
        assert!(a.all[0].at > 5 && b.all[0].at > 5);
        (a.all[0].at, b.all[0].at) = (5, 5);
        b.take(a.accept(1, 1).unwrap()).unwrap();
        assert!(a.all[0].at > 5 && b.all[0].at > 5);
        // An answer is no new text.
        (a.all[0].at, b.all[0].at) = (5, 5);
        a.take(b.approve(1, 2).unwrap()).unwrap();
        assert_eq!((a.all[0].at, b.all[0].at), (5, 5));
    }

    #[test]
    fn a_late_message_and_a_wrong_clock_do_not_make_it_stay_longer() {
        let mut a = Deals::default();
        a.take_late(Wire::Say { id: 1, text: "x".into(), files: vec![] }, 5000).unwrap();
        let now = now();
        assert!(a.all[0].at.abs_diff(now - 5000) < 5);
        // Set back by a year: a day from then on, and no more.
        let back = now - 365 * DAY;
        assert!(a.fade(back).0.is_empty());
        assert_eq!(a.fade(back + DAY).0, [(false, 1)]);
        // One that was kept before there was a time.
        let mut v = two().0.written();
        v["all"][0].as_object_mut().unwrap().remove("at");
        assert!(Deals::read(&v).unwrap().all[0].at.abs_diff(now) < 5);
    }

    #[test]
    fn nobody_is_flooded() {
        let (mut a, mut b) = (Deals::default(), Deals::default());
        for _ in 0..OPEN {
            b.take(a.ask("x").unwrap()).unwrap();
        }
        assert!(a.ask("x").is_none());
        assert!(b.take(Wire::Ask { id: 999, rev: 1, text: "x".into(), agreed: Vec::new() }).is_err());
        b.deny(1, 1).unwrap();
        assert!(b.take(Wire::Ask { id: 999, rev: 1, text: "x".into(), agreed: Vec::new() }).is_ok());
    }
}
