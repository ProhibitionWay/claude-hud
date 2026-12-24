//! All conversations of all tabs in one list, those that need the owner first. A click leads there.

use crate::{
    app::Sign,
    chat::{Chat, Item},
    theme, window,
};
use claude_link::Ask;
use eframe::egui::{self, Color32, RichText, Sense, TextStyle, Ui, vec2};

/// One conversation. `project` and `tab` are filled in by the window.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub tab: u64,
    pub project: String,
    pub generation: u64,
    pub sign: Sign,
    pub title: String,
    pub what: String,
}

impl Row {
    /// `done`: it ended and the owner has not looked yet.
    pub fn of(generation: u64, chat: &Chat, title: Option<&str>, done: bool) -> Row {
        let sign = match () {
            () if chat.needs_owner() => Sign::Asks,
            () if chat.busy || chat.helpers() => Sign::Working,
            () if chat.auto.waits().is_some() => Sign::Limit,
            () if done => Sign::Done,
            () if !chat.tasks.is_empty() => Sign::Shell,
            () => Sign::Quiet,
        };
        let mut what = match sign {
            Sign::Asks => chat.asks.first().map_or_else(|| "Goes on only after a word from you".into(), question),
            Sign::Working if chat.busy => chat.doing(),
            Sign::Working => "Helper agents are at work".into(),
            Sign::Limit => "Goes on once the usage limit has reset".into(),
            Sign::Shell => "A command still runs".into(),
            Sign::Done if chat.ended => "Ended".into(),
            Sign::Done if !chat.tasks.is_empty() => "Done, but a command still runs".into(),
            Sign::Done => "Done".into(),
            Sign::Quiet => "Nothing is going on".into(),
        };
        match chat.auto.saved().len() {
            0 => {}
            1 => what += "  ·  1 question for later",
            n => what += &format!("  ·  {n} questions for later"),
        }
        let title = title.map_or_else(|| chat.title(), str::to_owned);
        Row { tab: 0, project: String::new(), generation, sign, title, what }
    }
}

/// What Claude wants to know, in one line.
fn question(ask: &Ask) -> String {
    let first = ask.input["questions"][0]["question"].as_str();
    let text = first.map_or_else(|| format!("Wants to use {}", ask.tool), str::to_owned);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Chat {
    /// The first thing the owner said.
    pub fn title(&self) -> String {
        let said = self.items.iter().find_map(|i| match i {
            Item::User { text, .. } => text.lines().next().filter(|t| !t.is_empty()),
            _ => None,
        });
        said.unwrap_or("Conversation").chars().take(80).collect()
    }
}

/// The most urgent first; the order of the tabs stays among equals.
pub fn sort(rows: &mut [Row]) {
    rows.sort_by_key(|r| match r.sign {
        Sign::Asks => 0,
        Sign::Done => 1,
        Sign::Limit => 2,
        Sign::Working => 3,
        Sign::Shell => 4,
        Sign::Quiet => 5,
    });
}

pub fn color(sign: Sign) -> Color32 {
    match sign {
        Sign::Asks | Sign::Limit => theme::warn(),
        Sign::Working | Sign::Shell => theme::accent(),
        Sign::Done => theme::good(),
        Sign::Quiet => theme::dim(),
    }
}

/// Returns the place of the row that was clicked.
pub fn list(ui: &mut Ui, rows: &[Row]) -> Option<usize> {
    if rows.is_empty() {
        ui.label(RichText::new("No conversation is open.").color(theme::dim()));
    }
    let mut click = None;
    ui.set_width(460.0);
    let high = (ui.ctx().content_rect().height() - 160.0).max(120.0);
    let area = egui::ScrollArea::vertical().max_height(high).min_scrolled_height(high);
    area.show(ui, |ui| {
        for (i, row) in rows.iter().enumerate() {
            let line = ui.text_style_height(&TextStyle::Body);
            let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0 * line + 14.0), Sense::click());
            let name = format!("{}: {}", row.project, row.title);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if r.hovered() {
                ui.painter().rect_filled(rect, 3.0, ui.visuals().widgets.hovered.bg_fill);
            }
            window::draw_sign(ui, rect.left_center() + vec2(14.0, 0.0), row.sign, color(row.sign));
            let place = egui::Rect::from_min_max(rect.min + vec2(30.0, 5.0), rect.max - vec2(8.0, 5.0));
            let mut own = ui.new_child(egui::UiBuilder::new().max_rect(place));
            own.spacing_mut().item_spacing.y = 4.0;
            let mut put = |text: RichText| own.add(egui::Label::new(text).truncate().selectable(false));
            put(RichText::new(&name));
            put(RichText::new(&row.what).color(if row.sign == Sign::Asks { theme::warn() } else { theme::dim() }));
            if r.on_hover_text(format!("{name}\n{}", row.what)).clicked() {
                click = Some(i);
            }
        }
    });
    click
}
