//! The slim strip at the right edge of the conversation: a mark for each message of the owner. A click goes there.

use crate::theme;
use eframe::egui::{self, CursorIcon, Rect, Sense, Stroke, Ui, pos2, vec2};

pub const WIDTH: f32 = 14.0;
/// Free above the first mark and below the last one.
const EDGE: f32 = 8.0;
/// So far apart, as long as there is room.
const GAP: f32 = 7.0;
/// So far from a mark a click still means it.
const REACH: f32 = 6.0;

/// Where the marks stand: as near to their places as the gaps allow. `places`: from the top down.
fn spread(places: &[f32], from: f32, to: f32) -> Vec<f32> {
    let gap = GAP.min((to - from) / places.len().saturating_sub(1).max(1) as f32);
    let mut all: Vec<f32> = Vec::with_capacity(places.len());
    for y in places {
        let least = all.last().map_or(from, |last| last + gap);
        all.push(y.clamp(from, to).max(least));
    }
    let mut most = to;
    for y in all.iter_mut().rev() {
        *y = y.min(most);
        most = *y - gap;
    }
    all
}

/// The start of a message, for the text under the mouse.
fn start(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut short: String = lines[..lines.len().min(6)].join("\n");
    let cut = short.char_indices().nth(300).map(|c| c.0);
    short.truncate(cut.unwrap_or(short.len()));
    if cut.is_some() || lines.len() > 6 {
        short.push_str(" …");
    }
    if short.is_empty() { "A picture".into() } else { short }
}

/// What is in sight, in points of the whole conversation.
pub struct Sight {
    pub top: f32,
    pub height: f32,
    pub all: f32,
}

/// `marks`: each message with its place in the conversation. The one that was clicked.
pub fn show<'a>(
    ui: &mut Ui,
    strip: Rect,
    marks: &[(usize, f32)],
    sight: &Sight,
    text: impl Fn(usize) -> &'a str,
) -> Option<usize> {
    let (from, to) = (strip.top() + EDGE, strip.bottom() - EDGE);
    if marks.is_empty() || to <= from || sight.all <= sight.height {
        return None;
    }
    let at = |y: f32| from + (y / sight.all).clamp(0.0, 1.0) * (to - from);
    let seen = Rect::from_x_y_ranges(strip.x_range(), at(sight.top)..=at(sight.top + sight.height));
    ui.painter().rect_filled(seen, 3.0, theme::dim().gamma_multiply(0.15));
    // The message whose answer is on screen. At the end that is the last one.
    let end = sight.top + sight.height >= sight.all - 1.0;
    let here = if end { marks.len() } else { marks.partition_point(|m| m.1 <= sight.top + 40.0) }.checked_sub(1);
    let places: Vec<f32> = marks.iter().map(|m| at(m.1)).collect();
    let places = spread(&places, from, to);
    let mut clicked = None;
    for (n, (&(unit, _), &y)) in marks.iter().zip(&places).enumerate() {
        // Each has its own part of the strip, also where they are close.
        let above = n.checked_sub(1).map_or(REACH, |p| ((y - places[p]) / 2.0).min(REACH));
        let below = places.get(n + 1).map_or(REACH, |next| ((next - y) / 2.0).min(REACH));
        let place = Rect::from_x_y_ranges(strip.x_range(), y - above..=y + below);
        let r = ui.interact(place, ui.scope_id().with(("mark", unit)), Sense::click());
        r.widget_info(|| {
            let first = start(text(unit));
            let first = first.lines().next().unwrap_or_default();
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Go to your message: {first}"))
        });
        let (long, color) = match (r.hovered(), here == Some(n)) {
            (true, _) => (WIDTH - 2.0, theme::accent()),
            (_, true) => (WIDTH - 4.0, theme::accent()),
            _ => (WIDTH - 6.0, theme::dim()),
        };
        let line = Rect::from_center_size(pos2(strip.center().x, y), vec2(long, 0.0));
        ui.painter().hline(line.x_range(), y, Stroke::new(if r.hovered() { 3.0 } else { 2.0 }, color));
        if r.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| drop(ui.label(start(text(unit))))).clicked() {
            clicked = Some(unit);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_keep_apart_and_inside() {
        assert_eq!(spread(&[10.0, 11.0, 50.0], 0.0, 100.0), [10.0, 17.0, 50.0]);
        assert_eq!(spread(&[0.0, 99.0, 100.0], 0.0, 100.0), [0.0, 93.0, 100.0]);
        // More than there is room for: still in order, none outside.
        let many = spread(&vec![100.0; 201], 0.0, 100.0);
        assert!(many.windows(2).all(|w| w[1] - w[0] > 0.4) && many[0] > -0.1 && many[200] < 100.1);
        assert!(spread(&[], 0.0, 100.0).is_empty());
    }

    #[test]
    fn the_start_of_a_message_is_short() {
        assert_eq!(start("One\n\ntwo"), "One\ntwo");
        assert_eq!(start(" "), "A picture");
        assert_eq!(start(&"ä".repeat(400)).chars().count(), 302);
        assert!(start(&"x\n".repeat(9)).ends_with("x …"));
    }
}
