//! Global Chat as a phone shows and uses it: the chat of this PC, with its nickname and its messages. The phone connects to
//! nothing of its own, and nothing of what it asks here is written to the log of the phones.

use super::{Global, store};
use serde_json::{Value, json};
use std::hash::{DefaultHasher, Hash, Hasher};
use store::{Id, Who};

/// Messages that go to a phone at first, and with each "Show earlier".
const PART: usize = 60;

/// A message, as a phone names it. Text, as the number is too large for the numbers of some apps.
fn named(id: Id) -> String {
    let who: String = id.0.iter().map(|b| format!("{b:02x}")).collect();
    format!("{who}.{}", id.1)
}

fn found(text: &str) -> Option<Id> {
    let (who, number) = text.split_once('.')?;
    let who: Who = claude_line::unhex(who)?;
    Some((who, number.parse().ok()?))
}

impl Global {
    /// A request of a phone. `Err`: why not.
    pub fn phone(&mut self, what: &str, v: &Value) -> Result<Value, String> {
        let text = |k: &str| v[k].as_str().unwrap_or_default();
        let post = found(text("post"));
        let gone = || "This message is not there any more".to_owned();
        let not = || "Not done. Wait a moment and try again".to_owned();
        match what {
            "global" => return Ok(self.phone_page(text("mark"), v["more"].as_u64().unwrap_or(0))),
            "global_join" => {
                if !self.join(text("name")) {
                    return Err("A nickname has 3 to 12 characters".into());
                }
            }
            "global_say" => match text("post") {
                "" => self.post(text("text"))?,
                _ => {
                    let id = post.filter(|id| self.store.get(*id).is_some_and(|p| !p.gone)).ok_or_else(gone)?;
                    self.change(id, text("text")).then_some(()).ok_or_else(not)?;
                }
            },
            "global_react" => {
                let emoji = Some(text("emoji")).filter(|e| store::is_emoji(e)).ok_or("That is not an emoji")?;
                let id = post.filter(|id| self.store.get(*id).is_some()).ok_or_else(gone)?;
                self.react(id, emoji).then_some(()).ok_or_else(not)?;
            }
            "global_vote" => {
                let id = post.filter(|id| self.store.get(*id).is_some()).ok_or_else(gone)?;
                self.vote(id).then_some(()).ok_or_else(not)?;
            }
            _ => return Err("This PC does not know that".into()),
        }
        Ok(Value::Null)
    }

    /// The page. It is looked at, so nothing is new after it. `mark`: what the phone has; the messages come only if they are
    /// not those.
    fn phone_page(&mut self, mark: &str, more: u64) -> Value {
        self.unseen = false;
        let me = self.me.as_ref().map(store::Me::who);
        let all = self.store.shown();
        let shown = PART.saturating_add(usize::try_from(more).unwrap_or(0).saturating_mul(PART));
        let from = all.len().saturating_sub(shown);
        let posts: Vec<Value> = all[from..]
            .iter()
            .map(|&(id, post)| {
                let reactions: Vec<Value> = self
                    .store
                    .reactions(id, me)
                    .into_iter()
                    .map(|(emoji, (count, own))| json!({"emoji": emoji, "count": count, "own": own}))
                    .collect();
                let (votes, voted) = self.store.votes(id, me);
                json!({"post": named(id), "name": post.name, "mine": Some(id.0) == me, "made": post.made,
                    "edited": post.version > 1, "text": post.text, "reactions": reactions, "votes": votes, "voted": voted})
            })
            .collect();
        let posts = Value::Array(posts);
        let mut hasher = DefaultHasher::new();
        (posts.to_string(), from > 0).hash(&mut hasher);
        let now = format!("{:x}", hasher.finish());
        let (state, tone) = self.state();
        let mut page = json!({"name": self.name(), "state": state, "tone": tone, "mark": now});
        if now != mark {
            page["posts"] = posts;
            page["earlier"] = (from > 0).into();
        }
        page
    }
}
