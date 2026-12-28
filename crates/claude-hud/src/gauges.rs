//! The bars beside the message field: context, usage limits and pace.

use crate::{autorun, chat::Limit, theme};
use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, TextStyle, Ui, pos2, vec2};

/// The least it needs, and the most it takes.
pub const WIDTH: f32 = 340.0;
pub const WIDE: f32 = 430.0;
const ROW: f32 = 26.0;
const PAD: f32 = 7.0;
const WEEK: u64 = 7 * 24 * 3600;

#[derive(Debug, PartialEq)]
pub struct Row {
    pub name: String,
    /// Share that is full, 0 to 1.
    pub used: f64,
    /// Where it would be with an even use: a mark on the bar, and what is over it stands out.
    pub even: Option<f64>,
    pub color: Color32,
    /// The first counts most: the others are left out if there is no room.
    pub texts: Vec<(String, Color32)>,
    /// The same in fewer words, where there is little room.
    tight: Vec<String>,
    /// The first text and the time that is left, for all in one line.
    pub short: String,
    pub left: Option<String>,
    pub about: String,
}

impl Row {
    pub fn said(&self, tight: bool) -> Vec<(String, Color32)> {
        if !tight || self.tight.len() != self.texts.len() {
            return self.texts.clone();
        }
        self.tight.iter().cloned().zip(self.texts.iter().map(|t| t.1)).collect()
    }
}

/// Quiet as long as nothing is near its limit.
fn colors(share: f64) -> (Color32, Color32) {
    match share {
        s if s >= 0.9 => (theme::bad(), theme::bad()),
        s if s >= 0.8 => (theme::warn(), theme::warn()),
        _ => (theme::fill(), theme::text()),
    }
}

/// 4d 16h, 2h 05m, 12m
pub fn span(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes:02}m"),
        _ => format!("{days}d {hours}h"),
    }
}

fn unknown(name: String) -> Row {
    let texts = vec![("–".to_owned(), theme::dim())];
    Row {
        name,
        used: 0.0,
        even: None,
        color: theme::fill(),
        texts,
        tight: Vec::new(),
        short: "–".into(),
        left: None,
        about: "Claude tells it with its first answer".into(),
    }
}

/// `now`: seconds since 1970, as in the limits. `share`: how full the model is, in percent.
pub fn rows(tokens: Option<u64>, limit: u64, share: Option<f64>, limits: &[Limit], now: u64) -> Vec<Row> {
    let used = tokens.map_or(0.0, |t| t as f64 / limit.max(1) as f64);
    let (color, text) = colors(used);
    let text = match tokens {
        Some(t) => (format!("{} / {} ({:.0}%)", autorun::short(t), autorun::short(limit), used * 100.0), text),
        None => (format!("– / {}", autorun::short(limit)), theme::dim()),
    };
    let part = tokens.map_or_else(|| "–".to_owned(), |_| format!("{:.0}%", used * 100.0));
    let short = format!("({part}) {}", autorun::short(limit));
    let mut about = "How full this conversation is, against its context limit (Ctrl+,)".to_owned();
    if let Some(p) = share {
        about += &format!("\n{p:.0}% of what the model can hold");
    }
    let texts = vec![text];
    let mut rows = vec![Row {
        name: "Context".into(),
        used,
        even: None,
        color,
        texts,
        tight: Vec::new(),
        short,
        left: None,
        about,
    }];

    let limit = |name: &str| limits.iter().find(|l| l.name == name);
    let known = ["five_hour", "seven_day"];
    let others = limits.iter().filter(|l| !known.contains(&l.name.as_str())).map(|l| (l.title(), Some(l)));
    let all = [("5-hour".to_owned(), limit(known[0])), ("Weekly".to_owned(), limit(known[1]))];
    for (name, l) in all.into_iter().chain(others) {
        let Some(l) = l else {
            rows.push(unknown(name));
            continue;
        };
        let used = l.used_at(now);
        let (color, text) = colors(used);
        let mut texts = vec![(format!("{:.0}% used", used * 100.0), text)];
        let mut tight = vec![texts[0].0.clone()];
        let mut about = "Your plan's limit".to_owned();
        let left = l.resets.and_then(|r| r.checked_sub(now)).filter(|s| *s > 0).map(span);
        if let Some(left) = &left {
            texts.push((format!("resets in {left}"), theme::dim()));
            tight.push(format!("{left} left"));
            about += &format!(". It starts again in {left}");
        }
        let short = format!("{:.0}%", used * 100.0);
        rows.push(Row { name, used, even: None, color, texts, tight, short, left, about });
    }
    rows.insert(3, limit(known[1]).and_then(|w| pace(w, now)).unwrap_or_else(|| unknown("Pace".into())));
    rows
}

/// The share of the week's limit that is used minus the share of the week that is gone, in points.
fn pace(week: &Limit, now: u64) -> Option<Row> {
    let left = week.resets?.checked_sub(now).filter(|s| *s > 0)?.min(WEEK);
    let gone = (WEEK - left) as f64 / WEEK as f64;
    let points = ((week.used - gone) * 100.0).round() as i64;
    let (text, color, advice) = match points {
        10.. => (format!("Well over by {points} pts"), theme::bad(), "Slow down, or it runs out early"),
        3.. => (format!("Over by {points} pts"), theme::warn(), "A little fast"),
        -2.. => ("On pace".into(), theme::good(), "It lasts just until the reset"),
        _ => (format!("Under by {} pts", -points), theme::accent(), "There is room for more"),
    };
    let short = match points {
        3.. => format!("{points} over"),
        -2.. => "on".to_owned(),
        _ => format!("{} under", -points),
    };
    let left = span(left);
    let about = format!(
        "{:.0}% used, {:.0}% of the week gone, {left} left. {advice}.\nThe mark is where an even use would be now",
        week.used * 100.0,
        gone * 100.0
    );
    let tight = match points {
        3.. => format!("{points} pts over"),
        -2.. => text.clone(),
        _ => format!("{} pts under", -points),
    };
    let tight = vec![tight, format!("{left} left")];
    let texts = vec![(text, color), (format!("{left} left"), theme::dim())];
    // The time is that of the week, which stands beside it.
    Some(Row { name: "Pace".into(), used: week.used, even: Some(gone), color, texts, tight, short, left: None, about })
}

/// Under each of them: a click opens `usage.rs`.
pub fn about(row: &Row) -> String {
    format!("{}\nClick to see where it goes", row.about)
}

/// All of them in one line, without bars. What is left until a reset gives way first if there is no room. Whether one was clicked.
pub fn line(ui: &mut Ui, rows: &[Row]) -> bool {
    let font = TextStyle::Body.resolve(ui.style());
    let part = |row: &Row, left: bool| {
        let color = if theme::terminal() { crate::plain::hue(row) } else { row.texts[0].1 };
        let mut job = egui::text::LayoutJob::default();
        let mut add = |text: String, color| job.append(&text, 0.0, egui::TextFormat::simple(font.clone(), color));
        add(format!("{} ", row.name.split(' ').next_back().unwrap_or_default()), theme::dim());
        add(row.short.clone(), color);
        if let Some(left) = row.left.as_ref().filter(|_| left) {
            add(format!(" {left}"), theme::dim());
        }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let bar = ui.painter().layout_no_wrap(" | ".into(), font.clone(), theme::dim());
    let room = ui.available_width();
    let wide = |parts: &[std::sync::Arc<egui::Galley>]| {
        parts.iter().map(|p| p.size().x + bar.size().x).sum::<f32>() - bar.size().x
    };
    // All times, only that of the 5 hours, none; then the last ones go.
    let mut parts = Vec::new();
    for times in [rows.len(), 2, 0] {
        parts = rows.iter().enumerate().map(|(n, r)| part(r, n < times)).collect();
        if wide(&parts) <= room {
            break;
        }
    }
    while parts.len() > 1 && wide(&parts) > room {
        parts.pop();
    }
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (n, (part, row)) in parts.into_iter().zip(rows).enumerate() {
            if n > 0 {
                ui.add(egui::Label::new(bar.clone()).selectable(false));
            }
            let r = ui.add(egui::Label::new(part).selectable(false).sense(Sense::click()));
            clicked |= r.on_hover_text(about(row)).clicked();
        }
    });
    clicked
}

pub fn height(rows: &[Row]) -> f32 {
    rows.len() as f32 * ROW + 2.0 * PAD
}

/// A card like the message field, as wide as there is room. Whether one was clicked.
pub fn show(ui: &mut Ui, rows: &[Row]) -> bool {
    let mut clicked = false;
    let (card, _) = ui.allocate_exact_size(vec2(ui.available_width(), height(rows)), Sense::hover());
    let paint = ui.painter().with_clip_rect(card);
    let line = Stroke::new(1.0, theme::line());
    paint.rect(card, CornerRadius::same(3), theme::deep(), line, StrokeKind::Inside);
    let font = TextStyle::Body.resolve(ui.style());
    // All that they tell is there: with little room it is said shorter, then the bars get shorter.
    let most = if card.width() < 400.0 { 90.0 } else { 140.0 };
    let wide = |row: &Row, tight: bool| {
        let one = |t: &(String, Color32)| paint.layout_no_wrap(t.0.clone(), font.clone(), t.1).size().x;
        row.said(tight).iter().map(one).sum::<f32>() + 10.0 * (row.texts.len() - 1) as f32
    };
    let room = card.width() - 72.0 - 12.0 - 8.0;
    let fits = |bar: f32| rows.iter().all(|r| bar + wide(r, true) <= room);
    let bar = [most, 90.0, 64.0, 48.0].into_iter().find(|b| fits(*b)).unwrap_or(48.0);
    for (i, row) in rows.iter().enumerate() {
        let y = card.min.y + PAD + ROW * (i as f32 + 0.5);
        let write = |x: f32, room: f32, text: &str, color| {
            let text = paint.layout_no_wrap(text.to_owned(), font.clone(), color);
            let (width, height) = (text.size().x, text.size().y);
            let fits = x + width <= room;
            if fits {
                paint.galley(pos2(x, y - height / 2.0), text, color);
            }
            fits.then_some(x + width)
        };
        let start = card.min.x + 10.0;
        let name = row.name.split(' ').next_back().unwrap_or_default();
        write(start, start + 60.0, name, theme::dim());
        let track = Rect::from_min_size(pos2(start + 62.0, y - 4.0), vec2(bar, 8.0));
        draw(&paint, track, row);
        let mut x = track.max.x + 12.0;
        for (text, color) in row.said(bar + wide(row, false) > room) {
            let Some(end) = write(x, card.max.x - 8.0, &text, color) else { break };
            x = end + 10.0;
        }
        let area = Rect::from_center_size(pos2(card.center().x, y), vec2(card.width(), ROW));
        let r = ui.interact(area, ui.scope_id().with(("gauge", i)), Sense::click());
        let said = row.texts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join("  ");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}: {said}", row.name)));
        clicked |= r.on_hover_text(about(row)).clicked();
    }
    clicked
}

fn draw(paint: &egui::Painter, track: Rect, row: &Row) {
    let round = CornerRadius::same(3);
    let at = |share: f64| track.min.x + track.width() * share.clamp(0.0, 1.0) as f32;
    let part = |from: f64, to: f64, color| {
        if to > from {
            let area = Rect::from_x_y_ranges(at(from)..=at(to), track.y_range());
            paint.with_clip_rect(area.intersect(paint.clip_rect())).rect_filled(track, round, color);
        }
    };
    paint.rect_filled(track, round, theme::card());
    match row.even {
        Some(even) => {
            part(0.0, row.used.min(even), theme::fill());
            part(even, row.used, row.color);
        }
        None => part(0.0, row.used, row.color),
    }
    paint.rect_stroke(track, round, Stroke::new(1.0, theme::line()), StrokeKind::Outside);
    if let Some(even) = row.even {
        paint.vline(at(even), track.y_range().expand(3.0), Stroke::new(2.0, theme::text()));
    }
}
