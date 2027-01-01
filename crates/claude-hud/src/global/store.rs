//! The records of Global Chat and the rules every PC holds them to, whatever it is sent (`docs/GLOBAL-CHAT.md`).

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub const DAY: u64 = 86_400;
/// So far a clock of another PC may be ahead.
const AHEAD: u64 = 300;
/// Of one message, in letters and in lines.
pub const LONGEST: usize = 500;
pub const LINES: usize = 12;
/// Of a nickname, in letters.
pub const NAME: std::ops::RangeInclusive<usize> = 3..=12;
/// Messages of one writer within one minute of the clock.
pub const PER_MINUTE: usize = 10;
const OF_ONE: usize = 200;
const MOST: usize = 2000;
/// Reactions and votes that are kept, each.
const MARKS: usize = 10_000;
/// Different emoji of one user on one message.
const EMOJI_OF_ONE: usize = 8;
/// So many votes remove a message.
pub const VOTES: usize = 3;
/// The longest record, in bytes.
const RECORD: usize = 4000;
const SIGNED: &[u8] = b"claude-hud global 1";

pub type Who = [u8; 32];
/// Of a message: who wrote it, and the number the writer gave it.
pub type Id = (Who, u64);

/// Characters that can't be seen or that turn the order of a text around. Those that emoji are made of stay.
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}'
        | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1d173}'..='\u{1d17a}')
        || c.is_control() && c != '\n'
}

/// A text as it may stand in a record: at most so many lines.
pub fn clean(text: &str, lines: usize) -> String {
    let text = text.replace('\t', " ");
    let text: String = text.chars().filter(|c| !unseen(*c)).collect();
    let mut all = String::new();
    for (n, line) in text.trim().split('\n').enumerate() {
        if n > 0 {
            all.push(if n < lines { '\n' } else { ' ' });
        }
        all.push_str(line.trim_end());
    }
    all
}

/// Whether it is one emoji, or a few: nothing with letters, so that a reaction can't say things.
pub fn is_emoji(text: &str) -> bool {
    let n = text.chars().count();
    (1..=10).contains(&n)
        && text.chars().next().is_some_and(|c| c >= '\u{2000}' || c == '\u{a9}' || c == '\u{ae}')
        && text
            .chars()
            .all(|c| c == '\u{200d}' || !unseen(c) && !c.is_alphanumeric() && !c.is_whitespace() && c >= '\u{a9}')
}

fn hex(who: &Who) -> String {
    who.iter().map(|b| format!("{b:02x}")).collect()
}

/// Who signs, and under which name.
pub struct Me {
    pub key: SigningKey,
    pub name: String,
}

impl Me {
    pub fn who(&self) -> Who {
        self.key.verifying_key().to_bytes()
    }

    /// The writer, the signature and what is said.
    fn sign(&self, body: &Value) -> Vec<u8> {
        let body = body.to_string().into_bytes();
        let signature = self.key.sign(&[SIGNED, &body].concat());
        [self.who().as_slice(), &signature.to_bytes(), &body].concat()
    }

    pub fn post(&self, number: u64, version: u64, made: u64, text: &str, gone: bool) -> Vec<u8> {
        self.sign(&json!({"t": "post", "id": number, "v": version, "made": made, "name": self.name, "text": text, "del": gone}))
    }

    pub fn react(&self, on_what: Id, made: u64, emoji: &str, on: bool, at: u64) -> Vec<u8> {
        let (post, id) = (hex(&on_what.0), on_what.1);
        self.sign(&json!({"t": "react", "post": post, "id": id, "made": made, "e": emoji, "on": on, "at": at}))
    }

    pub fn vote(&self, on_what: Id, made: u64) -> Vec<u8> {
        self.sign(&json!({"t": "vote", "post": hex(&on_what.0), "id": on_what.1, "made": made}))
    }
}

/// The writer and what is said, if the signature is theirs.
fn open(wire: &[u8]) -> Option<(Who, Value)> {
    if wire.len() > RECORD {
        return None;
    }
    let (who, rest) = wire.split_at_checked(32)?;
    let (signature, body) = rest.split_at_checked(64)?;
    let who: Who = who.try_into().ok()?;
    let signature = Signature::from_slice(signature).ok()?;
    VerifyingKey::from_bytes(&who).ok()?.verify_strict(&[SIGNED, body].concat(), &signature).ok()?;
    Some((who, serde_json::from_slice(body).ok()?))
}

pub struct Post {
    pub version: u64,
    pub made: u64,
    pub name: String,
    pub text: String,
    /// The writer has deleted it. It is kept so that an older copy does not bring it back.
    pub gone: bool,
    wire: Vec<u8>,
}

struct Reaction {
    on: bool,
    at: u64,
    made: u64,
    wire: Vec<u8>,
}

#[derive(Default)]
pub struct Store {
    posts: HashMap<Id, Post>,
    /// On which message, then of whom and which emoji.
    reactions: HashMap<Id, HashMap<(Who, String), Reaction>>,
    /// On which message, and of whom: the time of the message and the record.
    votes: HashMap<Id, HashMap<Who, (u64, Vec<u8>)>>,
    /// Who wrote a message that was not known, until it is asked for.
    news_of: Option<Who>,
}

impl Store {
    /// A record from anywhere. `true`: it was new and has changed something.
    pub fn take(&mut self, wire: &[u8], now: u64) -> bool {
        self.try_take(wire, now).is_some()
    }

    fn try_take(&mut self, wire: &[u8], now: u64) -> Option<()> {
        let (who, v) = open(wire)?;
        let made = v["made"].as_u64().filter(|m| m.saturating_add(DAY) > now && *m <= now + AHEAD)?;
        let number = v["id"].as_u64()?;
        let target = || Some((claude_line::unhex(v["post"].as_str()?)?, number));
        match v["t"].as_str()? {
            "post" => self.post((who, number), made, &v, wire),
            "react" => {
                let on_what = target()?;
                let emoji = v["e"].as_str().filter(|e| is_emoji(e))?;
                let (on, at) = (v["on"].as_bool()?, v["at"].as_u64().filter(|at| *at <= now + AHEAD)?);
                let key = (who, emoji.to_owned());
                match self.clicked(who, on_what, emoji) {
                    Some(last) if last >= at => return None,
                    Some(_) => {}
                    None => {
                        let there = self.reactions.get(&on_what);
                        let of_one = there.map_or(0, |all| all.keys().filter(|k| k.0 == who).count());
                        if of_one >= EMOJI_OF_ONE || self.reactions.values().map(HashMap::len).sum::<usize>() >= MARKS {
                            return None;
                        }
                    }
                }
                self.reactions.entry(on_what).or_default().insert(key, Reaction { on, at, made, wire: wire.to_vec() });
                Some(())
            }
            "vote" => {
                let on_what = target()?;
                // Nobody votes on their own message.
                if who == on_what.0 || self.votes.len() >= MARKS {
                    return None;
                }
                let all = self.votes.entry(on_what).or_default();
                if all.len() >= VOTES || all.contains_key(&who) {
                    return None;
                }
                all.insert(who, (made, wire.to_vec()));
                if all.len() >= VOTES {
                    self.posts.remove(&on_what);
                }
                Some(())
            }
            _ => None,
        }
    }

    fn post(&mut self, id: Id, made: u64, v: &Value, wire: &[u8]) -> Option<()> {
        let version = v["v"].as_u64().filter(|v| (1..=1000).contains(v))?;
        let gone = v["del"].as_bool()?;
        let name = v["name"].as_str().filter(|n| NAME.contains(&n.chars().count()) && clean(n, 1) == *n)?;
        let text = v["text"].as_str().filter(|t| t.chars().count() <= LONGEST && clean(t, LINES) == *t)?;
        if gone != text.is_empty() || self.is_removed(id) {
            return None;
        }
        match self.posts.get(&id) {
            Some(old) if old.gone || version <= old.version || made != old.made => return None,
            Some(_) => {}
            None => {
                let of_writer = || self.posts.iter().filter(|p| p.0.0 == id.0);
                // By the minute of the clock, so that every PC counts the same, in whatever order they come.
                let that_minute = of_writer().filter(|p| p.1.made / 60 == made / 60).count();
                if that_minute >= PER_MINUTE || of_writer().count() >= OF_ONE {
                    return None;
                }
                if self.posts.len() >= MOST {
                    let (oldest, then) = self.posts.iter().map(|p| (*p.0, p.1.made)).min_by_key(|p| p.1)?;
                    if then >= made {
                        return None;
                    }
                    self.posts.remove(&oldest);
                }
            }
        }
        let post = Post { version, made, name: name.into(), text: text.into(), gone, wire: wire.to_vec() };
        if self.posts.insert(id, post).is_none() && !gone {
            self.news_of = Some(id.0);
        }
        Some(())
    }

    /// Who wrote the last message that was new, if one has come since this was asked.
    pub fn take_news(&mut self) -> Option<Who> {
        self.news_of.take()
    }

    /// When this user last set or took off this emoji there.
    pub fn clicked(&self, who: Who, on_what: Id, emoji: &str) -> Option<u64> {
        self.reactions.get(&on_what)?.get(&(who, emoji.to_owned())).map(|r| r.at)
    }

    /// Lets go of all that has had its day. `true`: something went.
    pub fn prune(&mut self, now: u64) -> bool {
        let reactions = |s: &Store| s.reactions.values().map(HashMap::len).sum::<usize>();
        let before = (self.posts.len(), reactions(self), self.votes.len());
        self.posts.retain(|_, p| p.made + DAY > now);
        self.reactions.retain(|_, all| {
            all.retain(|_, r| r.made + DAY > now);
            !all.is_empty()
        });
        self.votes.retain(|_, all| {
            all.retain(|_, v| v.0 + DAY > now);
            !all.is_empty()
        });
        before != (self.posts.len(), reactions(self), self.votes.len())
    }

    /// Every record, as another PC takes it.
    pub fn records(&self) -> impl Iterator<Item = &[u8]> {
        let posts = self.posts.values().map(|p| p.wire.as_slice());
        let reactions = self.reactions.values().flat_map(|all| all.values().map(|r| r.wire.as_slice()));
        let votes = self.votes.values().flat_map(|all| all.values().map(|v| v.1.as_slice()));
        votes.chain(posts).chain(reactions)
    }

    /// For the file.
    pub fn written(&self) -> Vec<u8> {
        let mut all = Vec::new();
        for r in self.records() {
            all.extend(u32::try_from(r.len()).unwrap_or(0).to_be_bytes());
            all.extend(r);
        }
        all
    }

    /// What was written, without what has had its day since.
    pub fn read(mut all: &[u8], now: u64) -> Store {
        let mut store = Store::default();
        while let Some((length, rest)) = all.split_at_checked(4) {
            let length = length.try_into().map_or(0, u32::from_be_bytes) as usize;
            let Some((record, rest)) = rest.split_at_checked(length) else { break };
            store.take(record, now);
            all = rest;
        }
        store
    }

    /// Those to show, the oldest first.
    pub fn shown(&self) -> Vec<(Id, &Post)> {
        let mut all: Vec<_> = self.posts.iter().filter(|p| !p.1.gone).map(|p| (*p.0, p.1)).collect();
        all.sort_by_key(|p| (p.1.made, p.0));
        all
    }

    pub fn get(&self, id: Id) -> Option<&Post> {
        self.posts.get(&id)
    }

    fn is_removed(&self, id: Id) -> bool {
        self.votes.get(&id).is_some_and(|all| all.len() >= VOTES)
    }

    /// The emoji on a message: how many, and whether `me` is among them.
    pub fn reactions(&self, id: Id, me: Option<Who>) -> BTreeMap<&str, (usize, bool)> {
        let mut all: BTreeMap<&str, (usize, bool)> = BTreeMap::new();
        for ((who, emoji), _) in self.reactions.get(&id).into_iter().flatten().filter(|r| r.1.on) {
            let of = all.entry(emoji).or_default();
            *of = (of.0 + 1, of.1 || Some(*who) == me);
        }
        all
    }

    /// How many have voted to remove it, and whether `me` has.
    pub fn votes(&self, id: Id, me: Option<Who>) -> (usize, bool) {
        self.votes.get(&id).map_or((0, false), |all| (all.len(), me.is_some_and(|me| all.contains_key(&me))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me(n: u8, name: &str) -> Me {
        Me { key: SigningKey::from_bytes(&[n; 32]), name: name.into() }
    }

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn only_the_writer_edits_and_deletes() {
        let (mut s, ann, bob) = (Store::default(), me(1, "Ann"), me(2, "Bob"));
        assert!(s.take(&ann.post(7, 1, NOW, "hello", false), NOW));
        let id = (ann.who(), 7);
        // The same number from another writer is another message.
        assert!(s.take(&bob.post(7, 2, NOW, "not mine", false), NOW));
        assert_eq!(s.get(id).unwrap().text, "hello");
        let mut forged = bob.post(7, 2, NOW, "changed", false);
        forged[..32].copy_from_slice(&ann.who());
        assert!(!s.take(&forged, NOW));
        assert!(s.take(&ann.post(7, 2, NOW, "hello there", false), NOW));
        assert!(!s.take(&ann.post(7, 1, NOW, "hello", false), NOW), "an older version");
        assert!(!s.take(&ann.post(7, 3, NOW + 60, "later", false), NOW), "another time");
        assert!(s.take(&ann.post(7, 3, NOW, "", true), NOW));
        assert!(!s.take(&ann.post(7, 4, NOW, "back", false), NOW), "deleted stays deleted");
        assert_eq!(s.shown().len(), 1);
    }

    #[test]
    fn a_message_goes_after_a_day() {
        let (mut s, ann, bob) = (Store::default(), me(1, "Ann"), me(2, "Bob"));
        assert!(!s.take(&ann.post(1, 1, NOW - DAY, "old", false), NOW));
        assert!(!s.take(&ann.post(2, 1, NOW + AHEAD + 1, "early", false), NOW));
        assert!(s.take(&ann.post(3, 1, NOW, "now", false), NOW));
        assert!(s.take(&bob.react((ann.who(), 3), NOW, "👍", true, NOW), NOW));
        assert!(s.take(&bob.vote((ann.who(), 3), NOW), NOW));
        assert!(!s.prune(NOW + DAY - 1));
        assert!(s.prune(NOW + DAY));
        assert_eq!(s.records().count(), 0);
    }

    #[test]
    fn three_votes_of_others_remove_it() {
        let mut s = Store::default();
        let all: Vec<Me> = (1..=4).map(|n| me(n, "Person")).collect();
        let id = (all[0].who(), 1);
        let post = all[0].post(1, 1, NOW, "spam", false);
        assert!(s.take(&post, NOW));
        assert!(!s.take(&all[0].vote(id, NOW), NOW), "own message");
        assert!(s.take(&all[1].vote(id, NOW), NOW));
        assert!(!s.take(&all[1].vote(id, NOW), NOW), "once");
        assert!(s.take(&all[2].vote(id, NOW), NOW));
        assert_eq!((s.shown().len(), s.votes(id, Some(all[2].who()))), (1, (2, true)));
        assert!(s.take(&all[3].vote(id, NOW), NOW));
        assert!(s.shown().is_empty());
        assert!(!s.take(&post, NOW), "it does not come back");
        assert!(!s.records().any(|r| r == post.as_slice()), "nor is it passed on");
        // Votes that come before the message count as well.
        let mut late = Store::read(&s.written(), NOW);
        assert!(!late.take(&post, NOW));
    }

    #[test]
    fn a_flood_of_one_writer_is_cut() {
        let (mut s, ann) = (Store::default(), me(1, "Ann"));
        let minute = NOW / 60 * 60;
        let taken = (0..20).filter(|n| s.take(&ann.post(*n, 1, minute + n, "x", false), NOW + 60)).count();
        assert_eq!(taken, PER_MINUTE);
        assert!(s.take(&ann.post(99, 1, minute + 60, "next minute", false), NOW + 60));
    }

    #[test]
    fn names_texts_and_reactions_are_held_to_the_rules() {
        let (mut s, ann) = (Store::default(), me(1, "Ann"));
        assert!(!s.take(&me(2, "Al").post(1, 1, NOW, "x", false), NOW));
        assert!(!s.take(&me(3, "Thirteen char").post(1, 1, NOW, "x", false), NOW));
        assert!(!s.take(&ann.post(1, 1, NOW, &"x".repeat(LONGEST + 1), false), NOW));
        assert!(!s.take(&ann.post(1, 1, NOW, "turned \u{202e} around", false), NOW));
        assert!(s.take(&ann.post(1, 1, NOW, &"x".repeat(LONGEST), false), NOW));
        let id = (ann.who(), 1);
        for good in ["👍", "❤\u{fe0f}", "👩\u{200d}🚀", "🇺🇸", "😮"] {
            assert!(is_emoji(good), "{good}");
        }
        for bad in ["", "no", "ok 👍", "a", "中", "\u{202e}", "!", "👍👍👍👍👍👍👍👍👍👍👍"] {
            assert!(!is_emoji(bad), "{bad}");
        }
        assert!(s.take(&ann.react(id, NOW, "👍", true, NOW), NOW));
        assert_eq!(s.reactions(id, Some(ann.who())).get("👍"), Some(&(1, true)));
        assert!(s.take(&ann.react(id, NOW, "👍", false, NOW + 1), NOW));
        assert!(!s.take(&ann.react(id, NOW, "👍", true, NOW), NOW), "an older click");
        assert!(s.reactions(id, None).is_empty());
        assert_eq!(clean(" a\n\n\nb \n", 2), "a\n  b");
    }

    #[test]
    fn what_is_written_is_read_again() {
        let (mut s, ann, bob) = (Store::default(), me(1, "Ann"), me(2, "Bob"));
        s.take(&ann.post(1, 1, NOW, "one", false), NOW);
        s.take(&bob.react((ann.who(), 1), NOW, "😂", true, NOW), NOW);
        let again = Store::read(&s.written(), NOW);
        assert_eq!(again.shown()[0].1.text, "one");
        assert_eq!(again.reactions((ann.who(), 1), None).len(), 1);
        assert_eq!(Store::read(&s.written(), NOW + DAY).records().count(), 0);
        assert_eq!(Store::read(b"rubbish", NOW).records().count(), 0);
    }
}
