//! The bars beside the message field, in the look of the owner's status line: context, usage limits and pace.

use crate::{autorun, chat::Limit, theme};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};

/// With short texts, and with everything written out.
pub const WIDTH: f32 = 350.0;
pub const WIDE: f32 = 425.0;
const ROW: f32 = 18.0;
const CELLS: usize = 20;
const CELL: f32 = 6.5;
const WEEK: u64 = 7 * 24 * 3600;

const FRAME: Color32 = Color32::from_rgb(0, 150, 200);
const GLOW: Color32 = Color32::from_rgb(160, 240, 255);
const FAINT: Color32 = Color32::from_rgb(70, 100, 120);
const UNDER: Color32 = Color32::from_rgb(120, 170, 255);

#[derive(Debug, PartialEq)]
pub enum Bar {
    /// Share that is full, 0 to 1.
    Full(f64),
    /// Share of the week that is gone, and the share of the limit that is used: a mark on the bar.
    Pace(f64, f64),
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub bar: Bar,
    pub short: Vec<(String, Color32)>,
    pub long: Vec<(String, Color32)>,
    pub about: String,
}

/// What is shown around the bars.
pub struct Head<'a> {
    pub model: &'a str,
    pub state: (&'a str, Color32),
    pub mode: Option<&'a str>,
}

fn color(share: f64) -> Color32 {
    match share {
        s if s >= 0.9 => theme::BAD,
        s if s >= 0.8 => theme::WARN,
        _ => theme::GOOD,
    }
}

/// 4d 16h, 2h 05m, 12m
fn span(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    match (days, hours) {
        (0, 0) => format!("{minutes}m"),
        (0, _) => format!("{hours}h {minutes:02}m"),
        _ => format!("{days}d {hours}h"),
    }
}

/// `now`: seconds since 1970, as in the limits. `share`: how full the model is, in percent.
pub fn rows(tokens: Option<u64>, limit: u64, share: Option<f64>, limits: &[Limit], now: u64) -> Vec<Row> {
    let part = tokens.map_or(0.0, |t| t as f64 / limit.max(1) as f64);
    let text = match tokens {
        Some(t) => (format!("{} / {} ({:.0}%)", autorun::short(t), autorun::short(limit), part * 100.0), color(part)),
        None => (format!("– / {}", autorun::short(limit)), FAINT),
    };
    let mut about = "How full this conversation is, against its context limit (Project settings)".to_owned();
    if let Some(p) = share {
        about += &format!("\n{p:.0}% of what the model can hold");
    }
    let mut rows =
        vec![Row { name: "CONTEXT".into(), bar: Bar::Full(part), short: vec![text.clone()], long: vec![text], about }];

    let limit = |name: &str| limits.iter().find(|l| l.name == name);
    let known = ["five_hour", "seven_day"];
    let others = limits.iter().filter(|l| !known.contains(&l.name.as_str())).map(|l| (l.title(), Some(l)));
    let all = [("5-HOUR".to_owned(), limit(known[0])), ("WEEKLY".to_owned(), limit(known[1]))];
    for (name, l) in all.into_iter().chain(others) {
        let Some(l) = l else {
            let text = vec![("–".to_owned(), FAINT)];
            let about = "Claude tells it with its first answer".into();
            rows.push(Row { name, bar: Bar::Full(0.0), short: text.clone(), long: text, about });
            continue;
        };
        let used = l.used_at(now);
        let mut short = vec![(format!("{:.0}% used", used * 100.0), color(used))];
        let mut long = short.clone();
        let left = l.resets.and_then(|r| r.checked_sub(now)).filter(|s| *s > 0).map(span);
        if let Some(left) = &left {
            short.push((format!("⟳ {left}"), FAINT));
            long.push((format!("⟳ resets in {left}"), FAINT));
        }
        let about =
            left.map_or_else(|| "Your plan's limit".into(), |s| format!("Your plan's limit. Starts again in {s}"));
        rows.push(Row { name, bar: Bar::Full(used), short, long, about });
    }
    rows.insert(3, pace(limit(known[1]), now));
    rows
}

/// What is used of the week's limit against how much of the week is gone. 1.0x ends the week at 100%.
fn pace(week: Option<&Limit>, now: u64) -> Row {
    let row = |bar, short, long, about: String| Row { name: "PACE".into(), bar, short, long, about };
    let about = "The bar is the week that is gone, the mark is what you used of its limit";
    let known = week.and_then(|w| Some((w.used, w.resets?.checked_sub(now).filter(|s| *s > 0)?.min(WEEK))));
    let Some((used, left)) = known else {
        let text = vec![("–".to_owned(), FAINT)];
        return row(Bar::Full(0.0), text.clone(), text, about.into());
    };
    let gone = (WEEK - left) as f64 / WEEK as f64;
    let ratio = used / gone.max(f64::MIN_POSITIVE);
    let (sign, word, color) = match ratio {
        _ if gone < 0.01 => ("▶", "WEEK JUST STARTED", theme::ACCENT),
        r if r > 1.15 => ("▲", "OVERSPENDING", theme::BAD),
        r if r < 0.85 => ("▼", "UNDERUSING", UNDER),
        _ => ("◆", "ON PACE", theme::GOOD),
    };
    let left = span(left);
    let number = if gone < 0.01 { String::new() } else { format!(" {ratio:.2}x") };
    let short = if number.is_empty() { " new week" } else { &number };
    let about = format!("{:.0}% used, {:.0}% of the week gone, {left} left\n{about}", used * 100.0, gone * 100.0);
    row(
        Bar::Pace(gone, used),
        vec![(format!("{sign}{short}"), color), (format!("{left} left"), FAINT)],
        vec![(format!("{sign} {word}{number}"), color), (left.clone(), FAINT)],
        about,
    )
}

pub fn height(rows: &[Row]) -> f32 {
    (rows.len() + 2) as f32 * ROW
}

/// Draws into the width there is.
pub fn show(ui: &mut Ui, rows: &[Row], head: &Head) {
    let width = ui.available_width();
    let wide = width >= WIDE;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height(rows)), egui::Sense::hover());
    let font = FontId::monospace(12.5);
    let paint = ui.painter().with_clip_rect(rect.expand(1.0));
    let write = |x: f32, y: f32, text: &str, color| {
        paint.text(pos2(x, y), Align2::LEFT_CENTER, text, font.clone(), color).max.x
    };
    let line = |a: Pos2, b: Pos2| paint.line_segment([a, b], Stroke::new(1.5, FRAME));
    let (left, first) = (rect.min.x + 1.0, rect.min.y + ROW / 2.0);
    let last = first + ROW * (rows.len() + 1) as f32;

    line(pos2(left + 4.0, first), pos2(left + 14.0, first));
    line(pos2(left, first + 4.0), pos2(left + 4.0, first));
    line(pos2(left, first + 4.0), pos2(left, last - 4.0));
    line(pos2(left, last - 4.0), pos2(left + 4.0, last));
    line(pos2(left + 4.0, last), pos2(left + 14.0, last));
    let mut x = write(left + 18.0, first, "◉ HUD", theme::ACCENT) + 5.0;
    for (text, color) in [(head.model, GLOW), head.state] {
        if text.is_empty() {
            continue;
        }
        line(pos2(x, first), pos2(x + 12.0, first));
        x = write(x + 16.0, first, "[", FAINT);
        x = write(x + 5.0, first, text, color);
        x = write(x + 5.0, first, "]", FAINT) + 4.0;
    }
    if x + 8.0 < rect.max.x {
        line(pos2(x, first), pos2(rect.max.x, first));
    }

    for (i, row) in rows.iter().enumerate() {
        let y = first + ROW * (i + 1) as f32;
        write(left + 9.0, y, "◆", theme::ACCENT);
        write(left + 24.0, y, &row.name.chars().take(8).collect::<String>(), GLOW);
        let at = left + 86.0;
        bar(&paint, pos2(at, y), &row.bar);
        let mut x = at + CELLS as f32 * CELL + 14.0;
        let texts = if wide { &row.long } else { &row.short };
        for (text, color) in texts {
            x = write(x, y, text, *color) + 10.0;
        }
        let area = Rect::from_min_max(pos2(rect.min.x, y - ROW / 2.0), pos2(rect.max.x, y + ROW / 2.0));
        let r = ui.interact(area, ui.scope_id().with(("gauge", i)), egui::Sense::hover());
        let said = texts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join("  ");
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{}: {said}", row.name)));
        r.on_hover_text(&row.about);
    }

    if let Some(mode) = head.mode {
        let x = write(left + 18.0, last, &format!("▶▶ {mode} mode"), theme::WARN);
        write(x + 8.0, last, "(shift+tab to cycle)", FAINT);
        let area = Rect::from_min_max(pos2(rect.min.x, last - ROW / 2.0), pos2(rect.max.x, last + ROW / 2.0));
        let r = ui.interact(area, ui.scope_id().with("mode"), egui::Sense::hover());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("permissions: {mode}")));
        r.on_hover_text("What Claude may do without asking. Shift+Tab in the message field changes it here");
    }
}

/// Drawn, not written: no font has these signs in one width.
fn bar(paint: &egui::Painter, at: Pos2, bar: &Bar) {
    let end = at.x + CELLS as f32 * CELL + 7.0;
    for (x, inside) in [(at.x, 3.0), (end, -3.0)] {
        let points =
            vec![pos2(x + inside, at.y - 6.0), pos2(x, at.y - 6.0), pos2(x, at.y + 6.0), pos2(x + inside, at.y + 6.0)];
        paint.add(Shape::line(points, Stroke::new(1.0, FAINT)));
    }
    let cells = |share: f64| (share.clamp(0.0, 1.0) * CELLS as f64).round() as usize;
    let (full, fill, mark) = match *bar {
        Bar::Full(share) => (cells(share), color(share), None),
        Bar::Pace(gone, used) => (cells(gone), theme::ACCENT, Some(cells(used).min(CELLS - 1))),
    };
    for i in 0..CELLS {
        let x = at.x + 3.0 + i as f32 * CELL;
        if mark == Some(i) {
            let (c, r) = (pos2(x + 3.5, at.y), 4.5);
            let points = vec![c - vec2(0.0, r), c + vec2(r, 0.0), c + vec2(0.0, r), c - vec2(r, 0.0)];
            paint.add(Shape::convex_polygon(points, theme::WARN, Stroke::NONE));
            continue;
        }
        let points =
            vec![pos2(x + 2.0, at.y - 3.5), pos2(x + 6.5, at.y - 3.5), pos2(x + 4.5, at.y + 3.5), pos2(x, at.y + 3.5)];
        let (fill, line) =
            if i < full { (fill, Stroke::NONE) } else { (Color32::TRANSPARENT, Stroke::new(0.8, FAINT)) };
        paint.add(Shape::convex_polygon(points, fill, line));
    }
}
