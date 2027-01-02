//! The look "Claude terminal": the conversation, the message field and the bars drawn as Claude Code does it in a terminal.

use crate::{
    chat::{Detail, Item, Shell, Tool},
    gauges::Row,
    theme,
    view::{self, Cache},
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Label, Margin, RichText, Sense, Stroke, TextStyle,
    Ui, collapsing_header::CollapsingState, pos2, text::LayoutJob, vec2,
};
use std::time::Duration;

/// Free space above each entry; with that between two widgets nearly an empty line.
pub const LINE: f32 = 9.0;

fn body(ui: &Ui) -> FontId {
    TextStyle::Body.resolve(ui.style())
}

/// The width of two characters: what stands before the text.
pub fn indent(ui: &Ui) -> f32 {
    ui.painter().layout_no_wrap("MM".into(), body(ui), Color32::WHITE).size().x
}

/// `mark` at the left, and all that `add` draws indented beside it.
fn beside<R>(ui: &mut Ui, mark: &str, color: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut rect = ui.available_rect_before_wrap();
    ui.painter().text(rect.min, Align2::LEFT_TOP, mark, body(ui), color);
    rect.min.x += indent(ui);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), add).inner
}

/// A title that opens and closes what is under it.
fn opens(ui: &mut Ui, id: egui::Id, open: bool, title: &str, color: Color32) -> bool {
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, open);
    let mut job = LayoutJob::simple_singleline(title.to_owned(), body(ui), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width());
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let r =
        ui.add(Label::new(galley).selectable(false).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
    if r.clicked() {
        state.toggle(ui);
        state.store(ui.ctx());
    }
    state.is_open()
}

/// "Ran 2 shell commands, read 1 file"
pub fn told(names: &[&str]) -> String {
    let mut kinds: Vec<(&str, &str, &str, usize)> = Vec::new();
    for name in names {
        let (verb, one, many) = match *name {
            "Bash" | "PowerShell" => ("ran", "shell command", "shell commands"),
            "Read" => ("read", "file", "files"),
            "Grep" | "Glob" => ("searched for", "pattern", "patterns"),
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ("made", "file edit", "file edits"),
            "WebSearch" => ("searched the web", "time", "times"),
            "WebFetch" => ("fetched", "page", "pages"),
            "Agent" | "Task" => ("ran", "agent", "agents"),
            other => ("used", other, ""),
        };
        match kinds.iter_mut().find(|k| (k.0, k.1) == (verb, one)) {
            Some(k) => k.3 += 1,
            None => kinds.push((verb, one, many, 1)),
        }
    }
    let one = |(verb, one, many, n): &(&str, &str, &str, usize)| match (*many, *n) {
        ("", 1) => format!("{verb} {one}"),
        ("", n) => format!("{verb} {one} {n} times"),
        (_, 1) => format!("{verb} 1 {one}"),
        (many, n) => format!("{verb} {n} {many}"),
    };
    let text = kinds.iter().map(one).collect::<Vec<_>>().join(", ");
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

/// The steps of a run of work by their kind, each kind where its first one stands.
pub fn kinds(items: &[Item]) -> Vec<(String, Vec<usize>)> {
    let mut all: Vec<(String, Vec<usize>)> = Vec::new();
    for (n, item) in items.iter().enumerate() {
        let Item::Tool(t) = item else { continue };
        let kind = match t.name.as_str() {
            "PowerShell" => "Bash",
            "Write" | "MultiEdit" | "NotebookEdit" => "Edit",
            "Glob" => "Grep",
            "Task" => "Agent",
            other => other,
        };
        match all.iter_mut().find(|k| k.0 == kind) {
            Some(k) => k.1.push(n),
            None => all.push((kind.to_owned(), vec![n])),
        }
    }
    all
}

/// What a kind of steps is called: "Ran 3 shell commands · 1 failed".
pub fn kind_title(items: &[Item], these: &[usize]) -> String {
    let tools: Vec<&Tool> = these.iter().filter_map(|n| if let Item::Tool(t) = &items[*n] { Some(t) } else { None }).collect();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    let failed = tools.iter().filter(|t| crate::chat::outcome(t) == crate::chat::Outcome::Failed).count();
    let mut title = told(&names);
    if failed > 0 {
        title += &format!(" · {failed} failed");
    }
    title
}

/// 3m 53s
pub fn span(time: Duration) -> String {
    let s = time.as_secs();
    match (s / 3600, s / 60 % 60) {
        (0, 0) => format!("{s}s"),
        (0, m) => format!("{m}m {}s", s % 60),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// One item, or quiet steps as one line that opens.
pub fn unit(ui: &mut Ui, cache: &mut Cache, items: &[Item], detail: Detail) {
    let tools: Vec<&Tool> = items.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None }).collect();
    if tools.len() < 2 || detail == Detail::Everything {
        for i in items.iter().filter(|i| detail != Detail::Normal || !matches!(i, Item::Thinking(_))) {
            item(ui, cache, i, detail);
        }
        return;
    }
    for (kind, these) in kinds(items) {
        if let [one] = these[..] {
            ui.push_id(one, |ui| item(ui, cache, &items[one], detail));
            continue;
        }
        ui.add_space(LINE);
        beside(ui, "", theme::dim(), |ui| {
            let id = ui.scope_id().with(("steps", &kind));
            if opens(ui, id, false, &kind_title(items, &these), theme::dim()) {
                for n in &these {
                    ui.push_id(n, |ui| item(ui, cache, &items[*n], detail));
                }
            } else {
                for n in &these {
                    cache.pictures_of(ui, std::slice::from_ref(&items[*n]));
                }
            }
        });
    }
}

fn item(ui: &mut Ui, cache: &mut Cache, item: &Item, detail: Detail) {
    let all = detail == Detail::Everything;
    let hidden = match item {
        Item::Reminder(_) => true,
        Item::Note { text, error } => !error && crate::fold::housekeeping(text),
        _ => false,
    };
    if hidden && !all {
        return;
    }
    ui.add_space(LINE);
    match item {
        Item::Reminder(text) => beside(ui, "", theme::dim(), |ui| {
            ui.label(RichText::new(text).color(theme::dim()));
        }),
        Item::User { text, pictures, .. } => {
            Frame::new().fill(theme::said()).inner_margin(Margin::symmetric(0, 2)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                beside(ui, "❯", theme::dim(), |ui| {
                    if let Some(title) = crate::fold::message(text) {
                        let id = ui.scope_id().with(("fold", &title));
                        if opens(ui, id, detail == Detail::Everything, &title, theme::strong()) {
                            ui.label(RichText::new(text).color(theme::strong()));
                        }
                    } else if !text.is_empty() {
                        ui.label(RichText::new(text).color(theme::strong()));
                    }
                    cache.pictures(ui, pictures.iter().map(|p| (p.as_str(), None)));
                });
            });
        }
        Item::Text(text) => match crate::fold::proof(text).filter(|_| !all) {
            Some((body, proofs)) => {
                reply(ui, cache, &body);
                beside(ui, "", theme::dim(), |ui| {
                    let id = ui.scope_id().with("proof");
                    if opens(ui, id, false, "proof", theme::dim()) {
                        ui.push_id("proof", |ui| view::markdown(ui, &mut cache.md, &proofs));
                    }
                });
            }
            None => reply(ui, cache, text),
        },
        Item::Thinking(text) => beside(ui, "✻", theme::dim(), |ui| {
            if opens(ui, ui.scope_id().with("thinking"), detail == Detail::Everything, "Thinking…", theme::dim()) {
                ui.label(RichText::new(text).color(theme::dim()));
            }
        }),
        Item::Tool(t) => tool(ui, cache, t, detail == Detail::Everything),
        Item::Shell(s) => shell(ui, s),
        Item::Note { text, error } => beside(ui, "", theme::dim(), |ui| {
            let color = if *error { theme::bad() } else { theme::dim() };
            if let Some(title) = crate::fold::note(text).filter(|_| !*error) {
                let id = ui.scope_id().with(("fold", &title));
                if !opens(ui, id, detail == Detail::Everything, &title, color) {
                    return;
                }
            }
            ui.label(RichText::new(text).color(color));
        }),
    }
}

/// What Claude says.
pub fn reply(ui: &mut Ui, cache: &mut Cache, text: &str) {
    beside(ui, "●", theme::strong(), |ui| view::markdown(ui, &mut cache.md, text));
}

fn tool(ui: &mut Ui, cache: &mut Cache, t: &Tool, all: bool) {
    let color = if t.result.is_none() { theme::dim() } else { view::went(t) };
    let title = match view::title(t) {
        (name, about) if about.is_empty() || view::says(t) => {
            if about.is_empty() {
                name
            } else {
                about
            }
        }
        (name, about) => format!("{name}({about})"),
    };
    beside(ui, "●", color, |ui| {
        let open = opens(ui, ui.scope_id().with((&t.id, all)), all, &title, theme::strong());
        // A shut step with nothing to keep in sight is its title alone.
        if !open && !view::shows(t) {
            return;
        }
        beside(ui, "└", theme::dim(), |ui| {
            if open {
                ui.push_id("input", |ui| view::input_of(ui, t));
                view::inner(ui, t);
                view::result(ui, t);
            } else {
                view::gist(ui, t);
            }
            view::sent(ui, cache, t);
            cache.pictures(ui, crate::chat::shown(t));
        });
    });
}

fn shell(ui: &mut Ui, s: &Shell) {
    beside(ui, "!", theme::bash(), |ui| {
        ui.label(RichText::new(&s.command).color(theme::strong()));
        beside(ui, "└", theme::dim(), |ui| {
            let Some(o) = &s.output else {
                ui.label(RichText::new("Running…").color(theme::dim()));
                return;
            };
            for (n, (text, error)) in [(&o.out, false), (&o.err, true)].into_iter().enumerate() {
                if !text.is_empty() {
                    ui.push_id(n, |ui| view::output(ui, text, error));
                }
            }
            if o.out.is_empty() && o.err.is_empty() {
                ui.label(RichText::new("(No output)").color(theme::dim()));
            }
            if !s.sent {
                ui.label(RichText::new("Claude gets this with your next message").color(theme::dim()));
            }
        });
    });
}

/// What Claude does now, and for how long.
pub fn status(ui: &mut Ui, doing: &str, time: Duration) {
    const STAR: [&str; 6] = ["·", "✢", "✳", "✶", "✻", "✽"];
    let step = ui.input(|i| i.time * 8.0) as usize % 10;
    ui.ctx().request_repaint_after(Duration::from_millis(125));
    beside(ui, STAR[if step < 6 { step } else { 10 - step }], theme::accent(), |ui| {
        let mut job = LayoutJob::default();
        let mut add = |text: String, color| job.append(&text, 0.0, egui::TextFormat::simple(body(ui), color));
        add(format!("{}… ", doing.trim_end_matches('…')), theme::accent());
        add(format!("({})", span(time)), theme::dim());
        ui.add(Label::new(job).truncate());
    });
}

pub fn worked(ui: &mut Ui, time: Duration) {
    ui.add_space(LINE);
    let text = RichText::new(format!("Worked for {}", span(time))).color(theme::dim());
    if theme::terminal() {
        beside(ui, "✻", theme::dim(), |ui| ui.label(text));
    } else {
        ui.label(text.small());
    }
}

/// The height a line above or below the message field takes.
pub const RULE: f32 = 8.0;

/// A line over the whole width, above and below the message field. Returns where it begins.
pub fn rule(ui: &mut Ui, name: Option<&str>) -> f32 {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), RULE), Sense::hover());
    let (paint, line) = (ui.painter(), Stroke::new(1.0, theme::rule()));
    let mut end = rect.right();
    if let Some(name) = name {
        let short: String = name.chars().take(40).collect();
        let text = paint.layout_no_wrap(short, body(ui), theme::dim());
        let left = end - 2.0 * indent(ui) - text.size().x;
        paint.hline(end - indent(ui)..=end, rect.center().y, line);
        paint.galley(pos2(left + indent(ui) / 2.0, rect.center().y - text.size().y / 2.0), text, theme::dim());
        end = left;
    }
    paint.hline(rect.left()..=end, rect.center().y, line);
    rect.center().y - 0.5 * line.width
}

/// `[####----------------]`
pub fn bar(share: f64, cells: usize) -> String {
    let full = (share.clamp(0.0, 1.0) * cells as f64).round() as usize;
    format!("[{}{}]", "#".repeat(full), "-".repeat(cells - full))
}

/// The colour of what a bar tells.
pub fn hue(row: &Row) -> Color32 {
    let pace = row.even.is_some();
    match row.used {
        _ if row.texts.first().is_none_or(|t| t.0 == "–") => theme::dim(),
        _ if pace && row.color == theme::bad() => theme::ansi(1),
        _ if pace && row.color == theme::warn() => theme::ansi(3),
        _ if pace && row.color == theme::accent() => theme::ansi(6),
        u if !pace && u >= 0.9 => theme::ansi(1),
        u if !pace && u >= 0.7 => theme::ansi(3),
        _ => theme::ansi(2),
    }
}

/// The bars as lines of text. All that they tell is there: with little room it is said shorter, then the bars get shorter.
pub fn gauges(ui: &mut Ui, rows: &[Row]) {
    let wide = ui.available_width();
    let line = |row: &Row, cells: usize, tight: bool| {
        let color = hue(row);
        let mut start = format!("{:<8}", row.name.split(' ').next_back().unwrap_or_default());
        if row.even.is_none() {
            start += &format!("{} ", bar(row.used, cells));
        }
        let mut job = LayoutJob::default();
        for (n, (part, _)) in row.said(tight).iter().enumerate() {
            let (part, color) =
                if n == 0 { (format!("{start}{part}"), color) } else { (format!("  {part}"), theme::dim()) };
            job.append(&part, 0.0, egui::TextFormat::simple(body(ui), color));
        }
        job
    };
    let fits = |job: LayoutJob| ui.fonts_mut(|f| f.layout_job(job)).size().x <= wide;
    let cells = [20, 15, 10].into_iter().find(|c| rows.iter().all(|r| fits(line(r, *c, true)))).unwrap_or(10);
    let jobs: Vec<LayoutJob> = rows.iter().map(|r| line(r, cells, !fits(line(r, cells, false)))).collect();
    for (i, (mut job, row)) in jobs.into_iter().zip(rows).enumerate() {
        job.wrap = egui::text::TextWrapping::truncate_at_width(wide);
        let r = ui.push_id(("gauge", i), |ui| ui.add(Label::new(job).selectable(false).sense(Sense::hover()))).inner;
        r.on_hover_text(&row.about);
    }
}

/// How Claude Code names a permission mode, and its colour.
pub fn mode(mode: &str) -> (String, Color32) {
    match mode {
        "auto" => ("⏵⏵ auto mode on".into(), theme::warn()),
        "acceptEdits" => ("⏵⏵ accept edits on".into(), theme::admin()),
        "plan" => ("⏸ plan mode on".into(), theme::ansi(6)),
        "bypassPermissions" => ("⏵⏵ bypass permissions on".into(), theme::bad()),
        "default" => ("asks before it acts".into(), theme::dim()),
        other => (format!("⏵⏵ {other} on"), theme::dim()),
    }
}

/// A tab as in Windows Terminal: the open one goes over into the page.
pub fn tab(paint: &egui::Painter, rect: egui::Rect, on: bool, hovered: bool) {
    let round = CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
    let fill = match (on, hovered) {
        (true, _) => theme::deep(),
        (_, true) => theme::strip().lerp_to_gamma(Color32::WHITE, 0.08),
        _ => return,
    };
    let rect = if on { rect.with_max_y(rect.max.y + 6.0) } else { rect };
    paint.rect_filled(rect, round, fill);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_and_bars_read_as_in_the_terminal() {
        assert_eq!(told(&["Bash"]), "Ran 1 shell command");
        assert_eq!(told(&["Bash", "Read", "PowerShell", "Read"]), "Ran 2 shell commands, read 2 files");
        assert_eq!(told(&["Skill", "Grep"]), "Used Skill, searched for 1 pattern");
        assert_eq!(bar(0.93, 20), "[###################-]");
        assert_eq!(bar(0.17, 20), "[###-----------------]");
        assert_eq!((bar(-1.0, 20).len(), bar(2.0, 20).len()), (22, 22));
        assert_eq!(span(Duration::from_secs(829)), "13m 49s");
        assert_eq!(view::few("a\nb\nc\nd\ne"), "a\nb\nc\n… +2 lines");
        assert_eq!(view::few(&"ä".repeat(300)), "ä".repeat(300));
        assert_eq!(view::few(&"ä".repeat(301)), "ä".repeat(300) + "…");
    }
}
