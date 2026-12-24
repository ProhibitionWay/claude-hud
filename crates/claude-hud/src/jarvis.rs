//! Jarvis: a small orb of characters in the side panel that shows what Claude does, with a movement of its own for each.

use crate::theme;
use eframe::egui::{self, Color32, FontId, RichText, TextFormat, Ui, text::LayoutJob};
use std::{f32::consts::TAU, time::Duration};

/// The height it needs in the side panel.
pub const HEIGHT: f32 = 122.0;
const COLUMNS: usize = 25;
const ROWS: usize = 13;
/// Pictures in a second while something moves.
const RATE: f32 = 15.0;
/// At rest a light goes round once in so many seconds, and takes so long for it.
const REST: f32 = 9.0;
const ROUND: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Idle,
    /// Only commands or agents in the background.
    Background,
    /// The request is sent, nothing came back yet.
    Waiting,
    Thinking,
    Writing,
    Reading,
    Editing,
    Running,
    Agents,
    /// Any other tool.
    Working,
    Compacting,
    Retrying,
    Asking,
    Limit,
    Offline,
}

impl Mood {
    pub const ALL: [Mood; 15] = [
        Mood::Idle,
        Mood::Background,
        Mood::Waiting,
        Mood::Thinking,
        Mood::Writing,
        Mood::Reading,
        Mood::Editing,
        Mood::Running,
        Mood::Agents,
        Mood::Working,
        Mood::Compacting,
        Mood::Retrying,
        Mood::Asking,
        Mood::Limit,
        Mood::Offline,
    ];

    pub fn of_tool(name: &str) -> Mood {
        match name {
            "Read" | "Grep" | "Glob" | "LS" | "WebFetch" | "WebSearch" | "ToolSearch" | "NotebookRead" => Mood::Reading,
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => Mood::Editing,
            "Bash" | "PowerShell" | "BashOutput" | "Monitor" => Mood::Running,
            "Task" | "Agent" => Mood::Agents,
            _ => Mood::Working,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mood::Idle => "Ready",
            Mood::Background => "In the background",
            Mood::Waiting => "Waiting for Claude",
            Mood::Thinking => "Thinking",
            Mood::Writing => "Writing",
            Mood::Reading => "Reading",
            Mood::Editing => "Editing",
            Mood::Running => "Running a command",
            Mood::Agents => "Agents at work",
            Mood::Working => "Using a tool",
            Mood::Compacting => "Compacting",
            Mood::Retrying => "Trying again",
            Mood::Asking => "Waiting for you",
            Mood::Limit => "Usage limit",
            Mood::Offline => "Not running",
        }
    }

    fn color(self) -> Color32 {
        match self {
            Mood::Asking | Mood::Limit => theme::warn(),
            Mood::Retrying => theme::bad(),
            Mood::Offline => theme::dim(),
            _ => theme::accent(),
        }
    }
}

/// The picture at `t` seconds: characters and how bright they are, 0 to 1.
pub fn frame(mood: Mood, t: f32) -> Vec<Vec<(char, f32)>> {
    (0..ROWS).map(|y| (0..COLUMNS).map(|x| cell(mood, t, x, y)).collect()).collect()
}

/// From the middle to the right and down; 1 is the edge. A line is twice as high as a character is wide; `show` sees to that.
fn place(x: usize, y: usize) -> (f32, f32) {
    ((x as f32 - (COLUMNS - 1) as f32 / 2.0) / 12.5, (y as f32 - (ROWS - 1) as f32 / 2.0) / 6.25)
}

/// Part of the eye. While he asks it looks around, and without Claude it is out.
fn eye(mood: Mood, t: f32, x: usize, y: usize) -> bool {
    let (dx, dy) = place(x, y);
    match mood {
        Mood::Offline => false,
        Mood::Asking => {
            let (open, side) = look(t);
            (dx - side).hypot(dy) < IRIS && dy.abs() < lid(dx, open)
        }
        _ => dx.hypot(dy) < 0.27,
    }
}

/// How big the eye is that waits for an answer.
const IRIS: f32 = 0.36;

/// How far that eye is open, 0 to 1, and how far it looks to the right, where the question is.
fn look(t: f32) -> (f32, f32) {
    let t = t % 5.0;
    // It blinks twice.
    let blink = [0.3, 0.75].map(|at| 1.0 - (t - at).abs() / 0.18).into_iter().fold(0.0, f32::max);
    let smooth = |from: f32| {
        let n = ((t - from) / 0.3).clamp(0.0, 1.0);
        n * n * (3.0 - 2.0 * n)
    };
    (1.0 - blink, 0.36 * (smooth(2.2) - smooth(3.7)))
}

/// Half the height between the lids.
fn lid(dx: f32, open: f32) -> f32 {
    0.68 * (1.0 - dx * dx).max(0.0) * open
}

fn cell(mood: Mood, t: f32, x: usize, y: usize) -> (char, f32) {
    let (dx, dy) = place(x, y);
    let r = dx.hypot(dy);
    // From the top, clockwise, 0 to 1.
    let turn = (dx.atan2(-dy) / TAU).rem_euclid(1.0);
    // How far behind a light that is at `at` on its way round.
    let behind = |at: f32| (at - turn).rem_euclid(1.0);
    let wave = |speed: f32| 0.5 + 0.5 * (t * speed).sin();
    let (outer, inner, core) = ((0.86..1.03).contains(&r), (0.48..0.68).contains(&r), r < 0.27);
    if r >= 1.03 {
        return (' ', 0.0);
    }
    // What all have in common, at rest.
    let rest = match () {
        () if outer => ('.', 0.45),
        () if inner => (':', 0.35),
        () if core => (if r < 0.1 { '@' } else { 'o' }, 0.9),
        () => (' ', 0.0),
    };
    let heart = |strength: f32| (if r < 0.1 { '@' } else { 'o' }, strength);
    match mood {
        Mood::Offline => (rest.0, rest.1 * 0.6),
        Mood::Idle => {
            let round = (t % REST) / ROUND;
            if outer && round < 1.0 && behind(round) < 0.12 { ('o', 0.9) } else { rest }
        }
        // At rest, with one small moon.
        Mood::Background => match behind(t * 0.2) {
            b if outer && b < 0.07 => ('@', 1.0),
            b if outer && b < 0.2 => ('o', 0.6),
            _ => rest,
        },
        // Three lights chase each other.
        Mood::Waiting => match (behind(t * 0.5) * 3.0).fract() {
            b if outer && b < 0.25 => ('*', 1.0),
            b if outer && b < 0.55 => ('+', 0.6),
            _ if core => heart(0.6 + 0.4 * wave(3.0)),
            _ => rest,
        },
        // Two broken rings turn against each other.
        Mood::Thinking => match () {
            () if outer && (turn * 5.0 - t * 0.7).rem_euclid(1.0) < 0.62 => ('#', 0.9),
            () if inner && (turn * 3.0 + t * 0.9).rem_euclid(1.0) < 0.6 => ('=', 0.8),
            () if core => heart(0.55 + 0.45 * wave(4.0)),
            () => (if outer || inner { '.' } else { ' ' }, 0.3),
        },
        // The wave of a voice.
        Mood::Writing => {
            let loud = ((x as f32 * 0.9 + t * 7.0).sin() * (x as f32 * 0.37 - t * 3.3).sin()).abs();
            let high = (0.1 + 0.75 * loud) * (1.0 - dx * dx);
            match () {
                () if core => heart(0.6 + 0.4 * wave(7.0)),
                () if outer => ('.', 0.5),
                () if r < 0.86 && dy.abs() < high => ('|', 1.0 - 0.5 * dy.abs() / high),
                () => (' ', 0.0),
            }
        }
        // A radar.
        Mood::Reading => match behind(t * 0.45) {
            _ if core => heart(0.8),
            b if b < 0.05 => ('#', 1.0),
            b if b < 0.32 && !outer => (':', 0.75 - 2.0 * b),
            _ => (if outer { '.' } else { ' ' }, 0.45),
        },
        // A line goes down and leaves something new behind.
        Mood::Editing => {
            let line = (t * 0.55).fract() * 2.6 - 1.3;
            match () {
                () if core => heart(0.8),
                () if (dy - line).abs() < 0.09 => ('=', 1.0),
                () if dy < line && !outer => (if (x + y).is_multiple_of(2) { '+' } else { '-' }, 0.55),
                () if outer => ('.', 0.5),
                () => (' ', 0.0),
            }
        }
        // Rings go out from the core.
        Mood::Running => match (r * 2.0 - t * 1.3).rem_euclid(1.0) {
            _ if core => heart(1.0),
            b if b < 0.36 => (if r > 0.65 { ')' } else { 'o' }, 1.0 - 0.6 * r),
            _ => (' ', 0.0),
        },
        // Small ones around the big one.
        Mood::Agents => {
            let near = (0..4).any(|n| {
                let at = (n as f32 / 4.0 + t * 0.16) * TAU;
                (dx - 0.72 * at.sin()).hypot(dy + 0.72 * at.cos()) < 0.2
            });
            match () {
                () if near => ('@', 0.95),
                () if core => heart(0.5 + 0.5 * wave(3.0)),
                () if (0.64..0.8).contains(&r) => ('.', 0.4),
                () => (' ', 0.0),
            }
        }
        // A gear.
        Mood::Working => match () {
            () if core => heart(0.8),
            () if r > 0.7 && (turn * 8.0 - t * 0.8).rem_euclid(1.0) < 0.5 => ('#', 0.8),
            () if (0.45..0.7).contains(&r) => ('+', 0.55),
            () => (' ', 0.0),
        },
        // Everything goes in.
        Mood::Compacting => match (r * 2.0 + t * 1.1).rem_euclid(1.0) {
            _ if core => ('@', 0.6 + 0.4 * wave(7.0)),
            b if b < 0.4 => ('*', 1.0 - 0.7 * r),
            _ => (' ', 0.0),
        },
        // A bad picture: other pieces are missing each time.
        Mood::Retrying => {
            let step = (t * 6.0) as u32;
            let noise = ((x as u32 * 73 + y as u32 * 1_790 + step * 28_300).wrapping_mul(2_654_435_769) >> 12) % 100;
            match noise {
                0..30 => (' ', 0.0),
                30..45 if outer || inner => ('x', 1.0),
                _ => rest,
            }
        }
        // An eye that looks at the owner, blinks, and glances at the question.
        Mood::Asking => {
            let (open, side) = look(t);
            let (lid, iris) = (lid(dx, open), (dx - side).hypot(dy));
            match () {
                () if (dy.abs() - lid).abs() < 0.085 => ('=', 1.0),
                () if dy.abs() > lid => (' ', 0.0),
                () if iris < 0.13 => ('@', 1.0),
                () if iris < IRIS => ('o', 0.8),
                () => ('.', 0.3),
            }
        }
        // A clock.
        Mood::Limit => match () {
            () if outer => (if turn < (t / 12.0).fract() { 'o' } else { '.' }, 0.7),
            () if r < 0.7 && behind(t / 12.0) < 0.06 => ('+', 0.9),
            () if core => heart(0.8),
            () => (' ', 0.0),
        },
    }
}

/// `--demo`: every state for some seconds, and which one of them it is. `None`: it is over.
pub fn demo(since: Duration) -> Option<(Mood, usize)> {
    let n = (since.as_secs() / 4) as usize;
    Mood::ALL.get(n).map(|mood| (*mood, n + 1))
}

/// When the picture changes next. `None`: never by itself.
pub fn pause(mood: Mood, t: f32) -> Option<Duration> {
    let seconds = match mood {
        Mood::Offline => return None,
        Mood::Idle if t % REST > ROUND => REST - t % REST,
        _ => 1.0 / RATE,
    };
    Some(Duration::from_secs_f32(seconds.max(0.01)))
}

/// The orb, and beside it the state and `more`: how long already, or what about. `light`: how bright, 0 to 1.
/// Gives the place of the orb.
pub fn show(ui: &mut Ui, mood: Mood, more: &str, light: f32) -> egui::Rect {
    // `t` starts again after some hours, before its steps get coarse.
    let t = ui.input(|i| i.time % 7200.0) as f32;
    // At rest behind other windows it need not move at all.
    if let Some(pause) = pause(mood, t).filter(|_| mood != Mood::Idle || ui.input(|i| i.focused)) {
        ui.ctx().request_repaint_after(pause);
    }
    let font = FontId::monospace(8.0);
    let wide = ui.painter().layout_no_wrap("#".repeat(COLUMNS), font.clone(), mood.color()).size().x / COLUMNS as f32;
    // Lines are whole pixels high, so the rest goes between the characters.
    let pixel = ui.ctx().pixels_per_point();
    let line = (2.0 * wide * pixel).ceil() / pixel;
    let mut job = LayoutJob::default();
    let step = |light: f32| (light.clamp(0.0, 1.0) * 10.0).round() as u8;
    for (n, row) in frame(mood, t).iter().enumerate() {
        if n > 0 {
            job.append(
                "\n",
                0.0,
                TextFormat { line_height: Some(line), ..TextFormat::simple(font.clone(), theme::dim()) },
            );
        }
        let row: Vec<_> = row.iter().enumerate().map(|(x, c)| (c.0, step(c.1), eye(mood, t, x, n))).collect();
        for run in row.chunk_by(|a, b| (a.1, a.2) == (b.1, b.2)) {
            let color =
                if run[0].2 { theme::eye() } else { mood.color() }.gamma_multiply(f32::from(run[0].1) / 10.0 * light);
            let format = TextFormat::simple(font.clone(), color);
            let format = TextFormat { line_height: Some(line), extra_letter_spacing: line / 2.0 - wide, ..format };
            job.append(&run.iter().map(|c| c.0).collect::<String>(), 0.0, format);
        }
    }
    let picture = ui.painter().layout_job(job);
    let all = ui.available_rect_before_wrap();
    ui.expand_to_include_rect(all);
    let place = egui::pos2(all.left(), all.center().y - picture.size().y / 2.0);
    let orb = egui::Rect::from_min_size(place, picture.size());
    ui.painter().galley(place, picture, theme::accent());
    words(ui, mood, more, light, orb, all);
    orb
}

/// The state and `more`, beside the picture `orb`.
pub fn words(ui: &mut Ui, mood: Mood, more: &str, light: f32, orb: egui::Rect, all: egui::Rect) {
    let beside = orb.right() + 12.0;
    let text = egui::Rect::from_min_max(egui::pos2(beside, all.center().y - 26.0), all.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(text), |ui| {
        ui.multiply_opacity(light);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.set_max_width((all.right() - beside).max(20.0));
        // Smaller where the longest word has no room: it would break inside.
        let font = egui::TextStyle::Body.resolve(ui.style());
        let wide = |word: &str| ui.painter().layout_no_wrap(word.into(), font.clone(), mood.color()).size().x;
        let longest = mood.name().split(' ').map(wide).fold(1.0, f32::max);
        let size = font.size * (ui.available_width() / longest * 0.98).clamp(0.6, 1.0);
        ui.label(RichText::new(mood.name()).color(mood.color()).size(size));
        if !more.is_empty() {
            ui.add(egui::Label::new(RichText::new(more).small().color(theme::dim())).truncate()).on_hover_text(more);
        }
    });
}
