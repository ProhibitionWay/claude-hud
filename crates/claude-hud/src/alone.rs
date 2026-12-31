//! Goes on with a conversation in the keeper while no window has it: the same decisions, without anything to see.

use crate::{
    autorun::{Auto, Moment},
    chat::{Chat, Do},
};
use claude_link::{
    Event,
    keep::Keep,
    keeper::{Alone, Left, Order},
    request,
};
use serde_json::Value;

struct Lone {
    chat: Chat,
    /// What the window needs to know when it is back.
    about: Value,
}

pub fn decide(left: &Left) -> Box<dyn Alone> {
    let mut chat = Chat::default();
    chat.read_waiting(&left.about["waiting"]);
    left.lines.iter().for_each(|l| chat.apply(Event::parse(l)));
    chat.auto = Auto::back(left.about);
    chat.busy = left.busy;
    let mut lone = Lone { chat, about: left.about.clone() };
    lone.trim();
    Box::new(lone)
}

impl Lone {
    /// Nobody looks at it here, but it takes the same memory.
    fn trim(&mut self) {
        let keep = Keep::read(&self.about["keep"]);
        if self.chat.too_long(keep) {
            self.chat.trim(keep);
        }
    }

    fn act(&mut self, what: Option<Do>) -> Vec<Order> {
        match what {
            None => Vec::new(),
            Some(Do::Send(text)) => vec![Order::Send(request::user_text(&text))],
            Some(Do::Respond(reply)) => vec![Order::Send(reply)],
            Some(Do::Reply(why, reply)) => vec![Order::Send(request::user_text(&why)), Order::Send(reply)],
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
        self.trim();
        let what = self.chat.steer(&moment);
        self.act(what)
    }

    fn tick(&mut self) -> Vec<Order> {
        if self.chat.ended {
            return Vec::new();
        }
        let what = self.chat.after_reset().or_else(|| self.chat.look()).or_else(|| self.chat.owner_left());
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
