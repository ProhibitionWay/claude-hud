//! Selecting text in the conversation as in a browser: a drag may begin and end anywhere, also beside or between the lines, and what
//! was painted comes along: the points and numbers of lists, tables, code. egui's own selection begins only right on the letters,
//! knows nothing of points and numbers, and is gone once one of its ends scrolls out of sight.
//!
//! It reads the texts out of what was painted, so it needs nothing from the widgets.

use crate::theme;
use eframe::egui::{
    self, CursorIcon, Event, Pos2, Rect, Response, Sense, Shape, Ui, Vec2, epaint::TextShape, layers::ShapeIdx,
    text::CharIndex, vec2,
};
use std::{collections::BTreeMap, sync::Arc, time::Instant};

/// The answer that is being written has no number yet.
pub const LIVE: usize = usize::MAX;
/// The marks of the terminal look, before a text and not part of it, and the button of a block of code.
const MARKS: [&str; 7] = ["●", "❯", "└", "✻", "!", "🗐", "✔"];

/// One text on the screen, or the point of a list.
struct Block {
    id: u64,
    /// `None`: a point.
    text: Option<Arc<egui::Galley>>,
    /// Place and size, from the upper left corner of its unit.
    rect: Rect,
    /// The part of the screen it may be seen in. `None`: not drawn in this frame.
    clip: Option<Rect>,
}

impl Block {
    fn rows(&self) -> usize {
        self.text.as_ref().map_or(1, |g| g.rows.len())
    }

    fn row(&self, n: usize) -> String {
        self.text.as_ref().map_or_else(|| "•".into(), |g| g.rows[n].text())
    }

    fn len(&self, n: usize) -> usize {
        self.text.as_ref().map_or(1, |g| g.rows[n].glyphs.len())
    }

    /// From the corner of the unit. Without the free space before the first word of a text that begins within a line.
    fn row_rect(&self, n: usize) -> Rect {
        match &self.text {
            Some(g) => g.rows[n].rect_without_leading_space().translate(self.rect.min.to_vec2()),
            None => self.rect,
        }
    }

    /// Where the letter `col` begins, from the left of the unit.
    fn x(&self, n: usize, col: usize) -> f32 {
        match &self.text {
            Some(g) if col < g.rows[n].glyphs.len() => {
                self.rect.min.x + g.rows[n].pos.x + g.rows[n].x_offset(CharIndex(col))
            }
            _ if col == 0 => self.row_rect(n).left(),
            _ => self.row_rect(n).right(),
        }
    }

    /// The gap between two letters that is nearest to `x`.
    fn col(&self, n: usize, x: f32) -> usize {
        match &self.text {
            Some(g) => g.rows[n].char_at(x - self.rect.min.x - g.rows[n].pos.x).0,
            None => usize::from(x > self.rect.center().x),
        }
    }

    fn breaks_after(&self, n: usize) -> bool {
        self.text.as_ref().is_some_and(|g| g.rows[n].ends_with_newline)
    }

    fn is_same(&self, new: &Block) -> bool {
        let place = (self.rect.min - new.rect.min).length() < 1.5;
        match (&self.text, &new.text) {
            // One in a box that scrolls has moved.
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || place,
            (None, None) => place,
            _ => false,
        }
    }
}

/// A place between two letters.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    unit: usize,
    block: u64,
    row: usize,
    col: usize,
}

/// The same, comparable: the later in the conversation the larger.
type Order = (usize, usize, usize, usize);

#[derive(Default)]
pub struct Select {
    /// The conversation and the width it was drawn in. With another one the texts stand elsewhere.
    key: Option<(u64, u32, bool)>,
    /// What was seen since the selection began, in the order it was painted; without one only what is on screen.
    units: BTreeMap<usize, Vec<Block>>,
    tops: BTreeMap<usize, Pos2>,
    last_id: u64,
    from: Option<Place>,
    to: Option<Place>,
    dragging: bool,
    /// Where the mouse was pressed.
    pressed: Pos2,
    back: Option<Response>,
    /// So many characters were copied, and when.
    pub copied: Option<(usize, Instant)>,
}

/// The place in the paint list from which `Select::unit` reads.
pub fn next(ui: &Ui) -> ShapeIdx {
    ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx())
}

impl Select {
    /// Before the conversation is drawn: behind all of it, so links and buttons get their clicks.
    pub fn begin(&mut self, ui: &mut Ui, generation: u64) {
        let key = Some((generation, ui.available_width().to_bits(), theme::terminal()));
        if self.key != key {
            *self = Select { key, last_id: self.last_id, ..Select::default() };
        }
        if self.from.is_none() {
            self.units.clear();
        }
        self.tops.clear();
        self.units.values_mut().flatten().for_each(|b| b.clip = None);
        ui.style_mut().interaction.selectable_labels = false;
        self.back = Some(ui.interact(ui.clip_rect(), ui.unique_id().with("select"), Sense::DRAG));
    }

    /// The units have other numbers now.
    pub fn forget(&mut self) {
        *self = Select { last_id: self.last_id, ..Select::default() };
    }

    /// Something is selected.
    pub fn any(&self) -> bool {
        self.from.is_some()
    }

    /// The mouse is held to select.
    pub fn dragging(&self) -> bool {
        self.dragging
    }

    /// The answer that was being written is done and stands in this unit now: what is selected in it stays so.
    pub fn settle(&mut self, unit: usize) {
        let live = |p: &&mut Place| p.unit == LIVE;
        let mut any = false;
        for p in [&mut self.from, &mut self.to].into_iter().flatten().filter(live) {
            (p.unit, any) = (unit, true);
        }
        if any && let Some(blocks) = self.units.remove(&LIVE) {
            self.units.insert(unit, blocks);
        }
    }

    /// Reads what was painted since `start` for the unit whose upper left corner is `top`.
    pub fn unit(&mut self, ui: &Ui, unit: usize, start: ShapeIdx, top: Pos2) {
        let mut new = Vec::new();
        ui.ctx().graphics(|g| {
            let all = g.get(ui.layer_id()).into_iter().flat_map(|l| l.all_entries()).skip(start.0);
            all.for_each(|s| read(&s.shape, s.clip_rect, top.to_vec2(), &mut new));
        });
        self.tops.insert(unit, top);
        let known = self.units.entry(unit).or_default();
        let (mut at, mut seen) = (None, Vec::new());
        for mut b in new {
            let old = known.iter().position(|k| k.is_same(&b) && !seen.contains(&k.id));
            let place = if let Some(old) = old {
                b.id = known[old].id;
                known[old] = b;
                // Those before the first known one came in one after the other; they stay before it.
                old
            } else {
                self.last_id += 1;
                b.id = self.last_id;
                let place = at.map_or_else(
                    || known.iter().position(|k| k.rect.top() > b.rect.top()).unwrap_or(known.len()),
                    |at: usize| at + 1,
                );
                known.insert(place, b);
                place
            };
            seen.push(known[place].id);
            at = Some(place);
        }
        // What should be on screen and is not has gone, for example with a part that was closed.
        let screen = ui.clip_rect().translate(-top.to_vec2());
        known.retain(|b| b.clip.is_some() || !screen.intersects(b.rect));
    }

    /// After the conversation was drawn. `copy`: what was selected is copied once the mouse is let go. `raw` gives the text of a unit that was jumped over and so never seen.
    pub fn end(&mut self, ui: &mut Ui, copy: bool, raw: impl Fn(usize) -> Option<String>) {
        let Some(back) = self.back.take() else { return };
        let area = ui.clip_rect();
        let mut held = back.is_pointer_button_down_on();
        for (n, rect) in code(ui, area).into_iter().enumerate() {
            held |= ui.interact(rect, back.id.with(n), Sense::DRAG).is_pointer_button_down_on();
        }
        if [self.from, self.to].into_iter().flatten().any(|p| self.order(p).is_none()) {
            self.drop_it();
        }
        let (pos, pressed, down, shift) = ui.input(|i| {
            let p = &i.pointer;
            (p.interact_pos(), p.primary_pressed(), p.primary_down(), i.modifiers.shift)
        });
        // A click that shook a little is no selection to copy.
        let mut meant = shift || pos.is_none_or(|p| p.distance(self.pressed) > 6.0);
        if let Some(pos) = pos {
            if pressed && held {
                self.pressed = pos;
                let place = self.nearest(pos);
                self.dragging = place.is_some();
                if !shift || self.from.is_none() {
                    self.from = place;
                }
                self.to = place;
            } else if pressed && !area.contains(pos) {
                self.drop_it();
            } else if self.dragging && down {
                self.to = self.nearest(pos).or(self.to);
                // Beyond the edge it goes on, the faster the farther.
                let over = (area.top() + 12.0 - pos.y).max(0.0) - (pos.y - area.bottom() + 12.0).max(0.0);
                if over != 0.0 {
                    let time = ui.input(|i| i.stable_dt).min(0.1);
                    ui.scroll_with_delta_animation(
                        vec2(0.0, over.clamp(-90.0, 90.0) * 12.0 * time),
                        egui::style::ScrollAnimation::none(),
                    );
                    ui.ctx().request_repaint();
                }
            }
            let nothing_else = ui.ctx().interaction_snapshot(|s| s.clicked.is_none());
            let (twice, thrice) = ui.input(|i| {
                let left = egui::PointerButton::Primary;
                (i.pointer.button_double_clicked(left), i.pointer.button_triple_clicked(left))
            });
            if (twice || thrice) && nothing_else && self.dragging {
                self.widen(pos, thrice);
                meant = true;
            }
            let on_text = || self.rows_seen().any(|(_, r)| r.contains(pos));
            if ui.ctx().output(|o| o.cursor_icon) == CursorIcon::Default
                && (self.dragging && down || back.contains_pointer() && on_text())
            {
                ui.set_cursor_icon(CursorIcon::Text);
            }
        }
        let let_go = self.dragging && !down;
        if !down {
            self.dragging = false;
        }
        self.paint(ui);
        // A field with a selection of its own, such as the message, has copied that already. It is meant before this one.
        let copied = |c: &egui::OutputCommand| matches!(c, egui::OutputCommand::CopyText(_));
        let in_field = ui.ctx().output(|o| o.commands.iter().any(copied));
        let asked = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy | Event::Cut)));
        if !in_field && (asked || copy && let_go && meant) {
            let text = self.text(raw);
            if !text.is_empty() {
                self.copied = Some((text.chars().count(), Instant::now()));
                ui.ctx().copy_text(text);
                ui.ctx().request_repaint();
            }
        }
    }

    fn drop_it(&mut self) {
        (self.from, self.to, self.dragging) = (None, None, false);
    }

    fn order(&self, p: Place) -> Option<Order> {
        let at = self.units.get(&p.unit)?.iter().position(|b| b.id == p.block && p.row < b.rows())?;
        Some((p.unit, at, p.row, p.col))
    }

    fn range(&self) -> Option<(Order, Order)> {
        let (a, b) = (self.order(self.from?)?, self.order(self.to?)?);
        (a != b).then(|| if a < b { (a, b) } else { (b, a) })
    }

    /// The lines on screen, each with its place there.
    fn rows_seen(&self) -> impl Iterator<Item = (Place, Rect)> {
        self.units.iter().filter_map(|(unit, all)| Some((*unit, self.tops.get(unit)?.to_vec2(), all))).flat_map(
            |(unit, top, all)| {
                all.iter().filter_map(move |b| Some((b, b.clip?))).flat_map(move |(b, clip)| {
                    let rows = (0..b.rows()).map(move |row| {
                        (Place { unit, block: b.id, row, col: 0 }, b.row_rect(row).translate(top).intersect(clip))
                    });
                    rows.filter(|(_, r)| r.height() > 1.0 && r.width() >= 0.0)
                })
            },
        )
    }

    fn block(&self, p: Place) -> Option<&Block> {
        self.units.get(&p.unit)?.iter().find(|b| b.id == p.block)
    }

    fn nearest(&self, pos: Pos2) -> Option<Place> {
        let far = |r: &Rect| {
            let off = |at: f32, min: f32, max: f32| (min - at).max(at - max).max(0.0);
            // First the line, then what is nearest in it.
            (off(pos.y, r.top(), r.bottom()), off(pos.x, r.left(), r.right()))
        };
        let near = |a: &(Place, Rect), b: &(Place, Rect)| {
            let (a, b) = (far(&a.1), far(&b.1));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        };
        let (mut p, _) = self.rows_seen().min_by(near)?;
        p.col = self.block(p)?.col(p.row, pos.x - self.tops.get(&p.unit)?.x);
        Some(p)
    }

    /// To the whole word, or to the whole paragraph.
    fn widen(&mut self, pos: Pos2, paragraph: bool) {
        let Some(p) = self.nearest(pos) else { return };
        let (Some(all), Some((_, at, ..))) = (self.units.get(&p.unit), self.order(p)) else { return };
        if !paragraph {
            let b = &all[at];
            let letters: Vec<char> = b.row(p.row).chars().collect();
            let word = |c: &char| c.is_alphanumeric() || *c == '_';
            let left = letters[..p.col.min(letters.len())].iter().rev().take_while(|c| word(c)).count();
            let right = letters[p.col.min(letters.len())..].iter().take_while(|c| word(c)).count();
            self.from = Some(Place { col: p.col - left, ..p });
            self.to = Some(Place { col: p.col + right, ..p });
            return;
        }
        let rows: Vec<(usize, usize)> =
            all.iter().enumerate().flat_map(|(b, k)| (0..k.rows()).map(move |r| (b, r))).collect();
        let goes_on = |n: usize| !between(all, rows[n], rows[n + 1]).contains(['\n', '\t']);
        let Some(here) = rows.iter().position(|r| *r == (at, p.row)) else { return };
        let (mut first, mut last) = (here, here);
        while first > 0 && goes_on(first - 1) {
            first -= 1;
        }
        while last + 1 < rows.len() && goes_on(last) {
            last += 1;
        }
        let place = |(b, row): (usize, usize), end: bool| {
            let col = if end { all[b].len(row) } else { 0 };
            Some(Place { unit: p.unit, block: all[b].id, row, col })
        };
        (self.from, self.to) = (place(rows[first], false), place(rows[last], true));
    }

    /// The letters of this line that are selected.
    fn part((from, to): (Order, Order), b: &Block, at: (usize, usize, usize)) -> Option<(usize, usize)> {
        let start = if (from.0, from.1, from.2) == at { from.3 } else { 0 };
        let end = if (to.0, to.1, to.2) == at { to.3 } else { b.len(at.2) };
        ((from.0, from.1, from.2) <= at && at <= (to.0, to.1, to.2)).then_some((start, end.max(start)))
    }

    /// Over the texts, see-through: their cards are painted together with them.
    fn paint(&self, ui: &Ui) {
        let Some(range) = self.range() else { return };
        let color = theme::veil();
        for (unit, all) in self.units.range(range.0.0..=range.1.0) {
            let Some(top) = self.tops.get(unit) else { continue };
            for (n, b) in all.iter().enumerate() {
                let Some(clip) = b.clip else { continue };
                for row in 0..b.rows() {
                    let Some((start, end)) = Select::part(range, b, (*unit, n, row)).filter(|p| p.0 < p.1) else {
                        continue;
                    };
                    let line = b.row_rect(row).y_range();
                    let rect = Rect::from_x_y_ranges(b.x(row, start)..=b.x(row, end), line).translate(top.to_vec2());
                    ui.painter().with_clip_rect(clip).rect_filled(rect, 0.0, color);
                }
            }
        }
    }

    fn text(&self, raw: impl Fn(usize) -> Option<String>) -> String {
        let Some(range) = self.range() else { return String::new() };
        let mut units: BTreeMap<usize, String> = BTreeMap::new();
        for unit in range.0.0.saturating_add(1)..range.1.0.min(raw_end(&self.units)) {
            if self.units.get(&unit).is_none_or(Vec::is_empty) {
                units.extend(raw(unit).map(|t| (unit, t)));
            }
        }
        for (unit, all) in self.units.range(range.0.0..=range.1.0) {
            let (mut text, mut last) = (String::new(), None);
            for (n, b) in all.iter().enumerate() {
                for row in 0..b.rows() {
                    let Some((start, end)) = Select::part(range, b, (*unit, n, row)) else { continue };
                    if let Some(last) = last {
                        text += between(all, last, (n, row));
                    }
                    last = Some((n, row));
                    text.extend(b.row(row).chars().skip(start).take(end - start));
                }
            }
            units.insert(*unit, text);
        }
        let units = units.values().map(|t| t.lines().map(str::trim_end).collect::<Vec<_>>().join("\n"));
        units.filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n\n")
    }
}

/// Marks each place on the screen that has this text, among what was painted since `start`. Small and capital letters are the same.
pub fn mark(ui: &Ui, start: ShapeIdx, wanted: &str) -> usize {
    let wanted: Vec<char> = wanted.chars().map(crate::history::lower).collect();
    if wanted.is_empty() {
        return 0;
    }
    let mut all = Vec::new();
    ui.ctx().graphics(|g| {
        let shapes = g.get(ui.layer_id()).into_iter().flat_map(|l| l.all_entries()).skip(start.0);
        shapes.for_each(|s| read(&s.shape, s.clip_rect, Vec2::ZERO, &mut all));
    });
    let color = theme::warn().gamma_multiply(0.4);
    let mut count = 0;
    for b in &all {
        let Some(clip) = b.clip.filter(|_| b.text.is_some()) else { continue };
        // The letters of all lines in a row, so that words are also found where the text wraps.
        let mut letters: Vec<(char, usize, usize)> = Vec::new();
        for row in 0..b.rows() {
            letters.extend(b.row(row).chars().enumerate().map(|(col, c)| (crate::history::lower(c), row, col)));
            if b.breaks_after(row) {
                letters.push(('\n', row, b.len(row)));
            }
        }
        let mut at = 0;
        while at + wanted.len() <= letters.len() {
            let hit = &letters[at..at + wanted.len()];
            if !hit.iter().zip(&wanted).all(|(l, w)| l.0 == *w) {
                at += 1;
                continue;
            }
            count += 1;
            at += wanted.len();
            for line in hit.chunk_by(|a, b| a.1 == b.1) {
                let ((_, row, from), (_, _, to)) = (line[0], line[line.len() - 1]);
                let x = b.x(row, from)..=b.x(row, to + 1);
                let rect = Rect::from_x_y_ranges(x, b.row_rect(row).y_range());
                ui.painter().with_clip_rect(clip).rect_filled(rect, 0.0, color);
            }
        }
    }
    count
}

/// One after the last unit with a number.
fn raw_end(units: &BTreeMap<usize, Vec<Block>>) -> usize {
    units.keys().rev().find(|u| **u != LIVE).map_or(0, |u| u + 1)
}

/// What stands between two lines that follow each other, by where they are.
fn between(all: &[Block], a: (usize, usize), b: (usize, usize)) -> &'static str {
    let (one, two) = (&all[a.0], &all[b.0]);
    if a.0 == b.0 {
        // Else it was only wrapped.
        return if one.breaks_after(a.1) { "\n" } else { "" };
    }
    let (r, s) = (one.row_rect(a.1), two.row_rect(b.1));
    if next_cell(one, two) {
        return "\t";
    }
    if in_line(r, s) {
        return if is_point(one) && !two.row(b.1).starts_with(' ') { " " } else { "" };
    }
    // The points of a list and the rows of a table stay together, however much room is between them.
    let list = || {
        let new = if is_blank(two) { all.get(b.0 + 1) } else { Some(two) };
        new.is_some_and(is_point) && is_point(&all[line(all, a.0)])
    };
    let table = || {
        let next = all.get(b.0 + 1).is_some_and(|next| next_cell(two, next));
        next && a.0 > 0 && next_cell(&all[a.0 - 1], one)
    };
    if s.top() - r.bottom() > 0.6 * s.height() && !list() && !table() { "\n\n" } else { "\n" }
}

fn in_line(r: Rect, s: Rect) -> bool {
    r.y_range().contains(s.center().y) || s.y_range().contains(r.center().y)
}

/// The next column of a table: apart in the same line, or higher up beside a cell of several lines.
fn next_cell(one: &Block, two: &Block) -> bool {
    let (r, s) = (one.row_rect(one.rows() - 1), two.row_rect(0));
    if in_line(r, s) {
        return !is_point(one) && !is_blank(one) && s.left() - r.right() > 6.0;
    }
    s.bottom() <= r.top() && s.left() > one.rect.left() + 10.0 && s.left() >= r.right()
}

/// The point or the number of a list.
fn is_point(b: &Block) -> bool {
    let number = |t: &str| t.strip_suffix('.').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    b.text.as_ref().is_none_or(|g| g.rows.len() == 1 && number(g.text()))
}

/// Only spaces: what moves a list within a list to the right.
fn is_blank(b: &Block) -> bool {
    b.text.as_ref().is_some_and(|g| g.text().trim().is_empty())
}

/// The first block of the line in which this one begins, without the spaces before it.
fn line(all: &[Block], mut n: usize) -> usize {
    while n > 0 && !is_blank(&all[n - 1]) && in_line(all[n - 1].row_rect(all[n - 1].rows() - 1), all[n].row_rect(0)) {
        n -= 1;
    }
    n
}

/// The texts and points in what was painted, with their places from the corner of the unit.
fn read(shape: &Shape, clip: Rect, top: Vec2, to: &mut Vec<Block>) {
    match shape {
        Shape::Vec(all) => all.iter().for_each(|s| read(s, clip, top, to)),
        Shape::Text(TextShape { pos, galley, .. }) => {
            let empty = galley.rows.iter().all(|r| r.glyphs.is_empty());
            if !empty && !MARKS.contains(&galley.text()) {
                let rect = Rect::from_min_size(*pos - top, galley.size());
                to.push(Block { id: 0, text: Some(galley.clone()), rect, clip: Some(clip) });
            }
        }
        Shape::Circle(c) if c.radius < 8.0 => {
            let rect = Rect::from_center_size(c.center - top, Vec2::splat(2.0 * c.radius + 2.0));
            to.push(Block { id: 0, text: None, rect, clip: Some(clip) });
        }
        _ => {}
    }
}

/// Blocks of code are text fields of their own, which would keep a drag to themselves. This is where they are, without their buttons.
fn code(ui: &Ui, area: Rect) -> Vec<Rect> {
    let ctx = ui.ctx();
    let near = |w: &&egui::WidgetRect| w.sense.senses_click() && area.intersects(w.interact_rect);
    let all: Vec<egui::WidgetRect> =
        ctx.viewport(|v| v.this_pass.widgets.get_layer(ui.layer_id()).filter(near).copied().collect());
    let mut rects = Vec::new();
    // Bars that scroll take drags too, and keep them.
    for w in all.iter().filter(|w| w.sense.senses_drag() && egui::text_edit::TextEditState::load(ctx, w.id).is_some()) {
        let rect = w.interact_rect.intersect(area);
        match all.iter().find(|b| b.id != w.id && w.rect.contains_rect(b.rect)) {
            Some(button) => {
                rects.push(rect.with_max_x(button.rect.left() - 2.0));
                rects.push(rect.with_min_y(button.rect.bottom() + 2.0));
            }
            None => rects.push(rect),
        }
    }
    rects.retain(|r| r.is_positive());
    rects
}
