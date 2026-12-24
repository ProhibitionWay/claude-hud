//! Goes on with a conversation in the keeper while no window has it: the same decisions, without anything to see.

use crate::{
    autorun::{Auto, Moment},
    chat::{Chat, Do},
    saved,
};
use claude_link::{
    Event,
    keeper::{Alone, Left, Order},
    request,
};
use serde_json::{Value, json};
use std::path::PathBuf;

struct Lone {
    chat: Chat,
    cwd: PathBuf,
    /// What the window needs to know when it is back.
    about: Value,
}

pub fn decide(left: &Left) -> Box<dyn Alone> {
    let mut chat = Chat::default();
    chat.read_waiting(&left.about["waiting"]);
    left.lines.iter().for_each(|l| chat.apply(Event::parse(l)));
    chat.auto = Auto::back(left.about);
    chat.busy = left.busy;
    Box::new(Lone { chat, cwd: left.options.cwd.clone(), about: left.about.clone() })
}

impl Lone {
    fn act(&mut self, what: Option<Do>) -> Vec<Order> {
        match what {
            None => Vec::new(),
            Some(Do::Send(text)) => vec![Order::Send(request::user_text(&text))],
            Some(Do::Reply(why, reply)) => vec![Order::Send(request::user_text(&why)), Order::Send(reply)],
            Some(Do::Check) => {
                let what = self.chat.checked(&saved::uncommitted(&self.cwd));
                self.act(what)
            }
            Some(Do::Restart) => {
                self.chat = self.chat.successor();
                let first = self.chat.auto.first();
                self.chat.busy = first.is_some();
                for old in ["id", "bytes", "resume_at"] {
                    self.about[old] = Value::Null;
                }
                self.about["took_over"] = json!(true);
                vec![Order::Restart(first.map(|t| request::user_text(&t)))]
            }
        }
    }
}

impl Alone for Lone {
    fn line(&mut self, line: Option<&str>) -> Vec<Order> {
        let Some(line) = line else {
            self.chat.ended = true;
            return Vec::new();
        };
        let event = Event::parse(line);
        let moment = Moment::of(&event);
        self.chat.apply(event);
        let what = self.chat.steer(&moment);
        self.act(what)
    }

    fn tick(&mut self) -> Vec<Order> {
        if self.chat.ended {
            return Vec::new();
        }
        // The window went away while it looked at the project.
        let what = if self.chat.auto.checking { Some(Do::Check) } else { self.chat.after_reset() };
        self.act(what)
    }

    fn about(&self) -> Value {
        let mut about = self.about.clone();
        about["auto"] = self.chat.auto.written();
        if !about["waiting"].is_null() {
            about["waiting"] = self.chat.waiting_written();
        }
        about
    }
}
