//! A tab for each conversation of a project that is open: the one on screen and those behind it. The project itself is
//! there once, so its settings, timed messages and lists are written from one place.

use super::{App, Sign, Tab};
use crate::chat::Chat;

/// One of them, as its tab shows it.
pub struct ChatTab {
    /// Which one: the number its events carry.
    pub generation: u64,
    /// The one on screen in its project.
    pub on: bool,
    pub title: String,
    pub sign: Sign,
    /// Kept for later.
    pub questions: usize,
}

/// What the tab of one conversation tells. `news`: it is done and was not looked at since.
fn sign(chat: &Chat, news: bool, testing: bool, in_line: bool) -> Sign {
    match () {
        () if chat.needs_owner() => Sign::Asks,
        () if chat.compacting => Sign::Compacting,
        // The queue knows the project only: the hammer goes on the conversations that are at something.
        () if testing && (chat.busy || !chat.tasks.is_empty()) => Sign::Testing,
        () if chat.busy || chat.helpers() => Sign::Working,
        () if chat.auto.waits().is_some() => Sign::Limit,
        () if chat.lines_up(in_line) => Sign::Queued,
        () if news => Sign::Done,
        () if !chat.tasks.is_empty() => Sign::Shell,
        () => Sign::Quiet,
    }
}

fn title(chat: &Chat) -> String {
    chat.said_first().unwrap_or_else(|| if chat.earlier { "Conversation".into() } else { "New chat".into() })
}

impl App {
    /// In the order they came up, which switching between them does not change.
    pub fn chat_tabs(&self) -> Vec<ChatTab> {
        let one = |generation, on, chat: &Chat, news| ChatTab {
            generation,
            on,
            title: title(chat),
            sign: sign(chat, news, self.testing, self.in_line),
            questions: chat.auto.saved().len(),
        };
        let here = one(self.generation, true, &self.chat, self.news && self.news_here);
        let behind = self.parked.iter().map(|p| (p.place, one(p.generation, false, &p.chat, p.news)));
        let mut all: Vec<_> = std::iter::once((self.place, here)).chain(behind).collect();
        all.sort_by_key(|t| t.0);
        all.into_iter().map(|t| t.1).collect()
    }

    pub fn has_tabs(&self) -> bool {
        !self.parked.is_empty()
    }

    pub fn on_screen(&self) -> u64 {
        self.generation
    }

    /// A conversation that comes up gets its tab after those that are there.
    pub(super) fn new_place(&mut self) -> u64 {
        self.places += 1;
        self.places
    }

    /// Whether the conversation on screen may make way for another tab. It says why not.
    pub(super) fn may_switch(&mut self) -> bool {
        let why = match () {
            () if !matches!(self.tab, Tab::Closed) => {
                "Claude is in the terminal in this chat. Go back to the chat first."
            }
            () if self.shell.is_some() => "A command you started with ! still runs here. Stop it or wait for it first.",
            () => return true,
        };
        self.chat.note(why, true);
        false
    }

    pub fn switch_tab(&mut self, generation: u64) {
        if let Some(i) = self.parked.iter().position(|p| p.generation == generation) {
            self.unpark(i);
        }
    }

    /// A new conversation beside this one. One in which nothing was said is that already.
    pub fn new_tab(&mut self) {
        if !self.chat.begun() || !self.may_switch() {
            return;
        }
        let draft = (std::mem::take(&mut self.input), std::mem::take(&mut self.pictures));
        self.park(true);
        if let Some(p) = self.parked.last_mut() {
            p.draft = draft;
        }
        self.new_chat();
        self.opened = true;
    }

    /// Whether closing this tab would stop something.
    pub fn tab_at_work(&self, generation: u64) -> bool {
        let behind = self.parked.iter().find(|p| p.generation == generation);
        let (chat, coming) = match behind {
            Some(p) => (&p.chat, p.coming_back),
            None => (&self.chat, self.coming_back),
        };
        coming || !chat.ended && !chat.idle() || behind.is_none() && self.shell.is_some()
    }

    /// Ends one of several conversations; it stays in the list. For the last one the project's tab closes.
    pub fn end_tab(&mut self, generation: u64) {
        if let Some(i) = self.parked.iter().position(|p| p.generation == generation) {
            let p = self.parked.remove(i);
            return self.end(p.session);
        }
        if generation != self.generation || self.parked.is_empty() || !self.may_switch() {
            return;
        }
        // Its neighbour to the right comes on screen, else the one to the left.
        let after = self.parked.iter().enumerate().filter(|(_, p)| p.place > self.place).min_by_key(|(_, p)| p.place);
        let next = after.or_else(|| self.parked.iter().enumerate().max_by_key(|(_, p)| p.place)).map(|(i, _)| i);
        let Some(next) = next else { return };
        self.stop_shell();
        let old = self.session.take();
        self.end(old);
        (self.chat, self.opened, self.coming_back) = (Chat::default(), false, false);
        self.input.clear();
        self.pictures.clear();
        self.unpark(next);
    }
}
