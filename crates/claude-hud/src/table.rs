//! Tables in Claude's answers. The markdown library never wraps a cell, so a wide table ran out of the window; here the columns
//! share the width there is.

use eframe::egui::{self, Align, Layout, ScrollArea, TextStyle, Ui, vec2};

#[derive(Debug, PartialEq)]
pub enum Part<'a> {
    Text(&'a str),
    /// The first row is the header. All rows are equally long.
    Table(Vec<Vec<String>>),
}

const GAP: f32 = 14.0;
/// Narrower no column gets; then the table scrolls sideways.
const LEAST: f32 = 44.0;

/// Tables inside lists and quotes stay with the library.
pub fn split(text: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let lines: Vec<(usize, &str)> = text
        .split_inclusive('\n')
        .scan(0, |at, line| {
            let start = *at;
            *at += line.len();
            Some((start, line))
        })
        .collect();
    let (mut from, mut i, mut fence) = (0, 0, None::<(char, usize)>);
    while i < lines.len() {
        let (start, line) = lines[i];
        let bare = line.trim();
        let mark = bare.chars().next().filter(|c| ['`', '~'].contains(c));
        let marks = mark.map_or(0, |m| bare.chars().take_while(|c| *c == m).count());
        match fence {
            // Closed by as many of the same, and nothing behind them.
            Some((m, n)) => {
                if mark == Some(m) && marks >= n && bare.len() == marks {
                    fence = None;
                }
            }
            None if marks >= 3 => fence = mark.map(|m| (m, marks)),
            None if !line.starts_with("    ") && !line.starts_with('\t') && line.contains('|') => {
                let head = cells(line);
                let rule = lines.get(i + 1).is_some_and(|l| is_rule(l.1, head.len()));
                if rule {
                    let mut rows = vec![head];
                    let mut end = i + 2;
                    while let Some((_, l)) = lines.get(end).filter(|l| !l.1.trim().is_empty() && l.1.contains('|')) {
                        let mut row = cells(l);
                        row.resize(rows[0].len(), String::new());
                        rows.push(row);
                        end += 1;
                    }
                    if !text[from..start].trim().is_empty() {
                        parts.push(Part::Text(&text[from..start]));
                    }
                    parts.push(Part::Table(rows));
                    from = lines.get(end).map_or(text.len(), |l| l.0);
                    i = end;
                    continue;
                }
            }
            None => {}
        }
        i += 1;
    }
    if parts.is_empty() || !text[from..].trim().is_empty() {
        parts.push(Part::Text(&text[from..]));
    }
    parts
}

/// The line under the header: `|---|:-:|`.
fn is_rule(line: &str, columns: usize) -> bool {
    let all = cells(line);
    let dashes = |c: &String| {
        let c = c.strip_prefix(':').unwrap_or(c);
        let c = c.strip_suffix(':').unwrap_or(c);
        !c.is_empty() && c.chars().all(|c| c == '-')
    };
    line.contains('|') && all.len() == columns && all.iter().all(dashes)
}

/// `\|` is a character of the cell.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let (mut all, mut cell, mut chars) = (Vec::new(), String::new(), line.chars().peekable());
    let mut open = true;
    while let Some(c) = chars.next() {
        open = true;
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cell.push('|');
                chars.next();
            }
            '|' => {
                all.push(std::mem::take(&mut cell).trim().to_owned());
                open = false;
            }
            c => cell.push(c),
        }
    }
    if open {
        all.push(cell.trim().to_owned());
    }
    all
}

/// Narrow columns keep what they need, the others share the rest.
fn widths(wanted: &[f32], room: f32) -> Vec<f32> {
    let mut given = vec![None; wanted.len()];
    let mut left = room;
    loop {
        let open = given.iter().filter(|g| g.is_none()).count();
        let share = (left / open.max(1) as f32).max(LEAST);
        let small = (0..wanted.len()).find(|i| given[*i].is_none() && wanted[*i] <= share);
        match small {
            Some(i) => {
                given[i] = Some(wanted[i]);
                left -= wanted[i];
            }
            None => return given.into_iter().map(|g| g.unwrap_or(share)).collect(),
        }
    }
}

/// `cell` draws the text of one, with its markdown.
pub fn show(ui: &mut Ui, id: usize, rows: &[Vec<String>], mut cell: impl FnMut(&mut Ui, &str)) {
    let font = TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let mut wanted = vec![0.0_f32; rows[0].len()];
    for row in rows {
        for (w, text) in wanted.iter_mut().zip(row) {
            let line = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), font.clone(), color)).size().x;
            // Bold letters and code are a little wider.
            *w = w.max((line * 1.08 + 4.0).ceil());
        }
    }
    egui::Frame::group(ui.style()).show(ui, |ui| {
        let room = ui.available_width() - GAP * (wanted.len() - 1) as f32;
        let widths = widths(&wanted, room);
        ScrollArea::horizontal().id_salt(("table", id)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for (r, row) in rows.iter().enumerate() {
                ui.push_id(r, |ui| {
                    ui.horizontal_top(|ui| {
                        if r == 0 {
                            ui.visuals_mut().override_text_color = Some(ui.visuals().strong_text_color());
                        }
                        for (c, (text, width)) in row.iter().zip(&widths).enumerate() {
                            ui.push_id(c, |ui| {
                                ui.allocate_ui_with_layout(vec2(*width, 0.0), Layout::top_down(Align::LEFT), |ui| {
                                    ui.set_width(*width);
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    cell(ui, text);
                                });
                            });
                        }
                    });
                });
                if r + 1 < rows.len() {
                    ui.separator();
                }
            }
        });
    });
}

#[test]
fn tables_are_found_and_the_rest_stays() {
    let row = |cells: &[&str]| cells.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>();
    let text = "Before\n\n| A | B |\n|---|:-:|\n| a \\| b | `c` |\n| only one |\n\nAfter | not\n";
    let table = vec![row(&["A", "B"]), row(&["a | b", "`c`"]), row(&["only one", ""])];
    assert_eq!(split(text), [Part::Text("Before\n\n"), Part::Table(table), Part::Text("\nAfter | not\n")]);
    assert_eq!(split("A | B\n--- | ---\n1 | 2"), [Part::Table(vec![row(&["A", "B"]), row(&["1", "2"])])]);
    assert_eq!(cells("| a | |"), ["a", ""]);
    for same in [
        "",
        "no table",
        "```\n| A |\n|---|\n```\n",
        "~~~~\n```\n| A |\n|---|\n~~~\n",
        "a | b\nc | d\n",
        "    | A |\n    |---|\n",
    ] {
        assert_eq!(split(same), [Part::Text(same)], "{same}");
    }
}

#[test]
fn columns_share_the_room() {
    assert_eq!(widths(&[50.0, 60.0], 300.0), [50.0, 60.0]);
    assert_eq!(widths(&[50.0, 900.0, 400.0], 350.0), [50.0, 150.0, 150.0]);
    assert_eq!(widths(&[500.0, 500.0], 20.0), [LEAST, LEAST]);
}
