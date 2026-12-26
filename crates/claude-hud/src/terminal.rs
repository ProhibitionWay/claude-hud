//! A terminal in the window: `alacritty_terminal` runs the program (ConPTY) and keeps the screen, this file draws it and
//! turns keys into bytes.
//!
//! With a keeper the program runs there and goes on without the window; else no process is left behind: when the pseudoconsole closes, also because our process died, Windows ends the console
//! programs in it. Windowed programs started from it live on, as in any terminal.

use crate::theme;
use alacritty_terminal::{
    Term,
    event::{Event as TermEvent, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{Config, TermMode, cell::Flags, color::Colors},
    tty::{self, Shell},
    vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb, StdSyncHandler},
};
use claude_link::{
    Host, Screen,
    console::{Piece, Program},
};
use eframe::egui::{
    self, Color32, Event, EventFilter, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
    text::{LayoutJob, TextFormat},
    vec2,
};
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    time::Instant,
};

const FONT_SIZE: f32 = 14.0;
/// So long after the end of a program its terminal must have noticed.
const MISSED: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq)]
struct Size {
    columns: usize,
    lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

impl Size {
    fn both(self) -> (u16, u16) {
        (self.columns as u16, self.lines as u16)
    }

    fn window(self) -> WindowSize {
        WindowSize { num_lines: self.lines as u16, num_cols: self.columns as u16, cell_width: 8, cell_height: 16 }
    }
}

/// Takes what is typed.
type Input = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// Called by the thread that reads the program's output.
#[derive(Clone)]
struct Listener {
    ctx: egui::Context,
    out: Arc<OnceLock<Input>>,
    /// What is shown again was answered long ago.
    replay: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
}

impl Listener {
    fn new(ctx: &egui::Context) -> Listener {
        Listener { ctx: ctx.clone(), out: Arc::default(), replay: Arc::default(), ended: Arc::default() }
    }
}

/// Fills the screen with what the keeper tells.
fn follow(pieces: &Receiver<Piece>, term: &FairMutex<Term<Listener>>, listener: &Listener) {
    let mut parser: Processor<StdSyncHandler> = Processor::new();
    loop {
        // A program can hold back drawing for a moment, but not for ever.
        let piece = match parser.sync_timeout().sync_timeout() {
            Some(at) => pieces.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => pieces.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match piece {
            Ok(Piece::Bytes(b)) => parser.advance(&mut *term.lock(), &b),
            Ok(Piece::Size((columns, lines))) => {
                term.lock().resize(Size { columns: columns.into(), lines: lines.into() });
            }
            Ok(Piece::Ready) => listener.replay.store(false, Ordering::Relaxed),
            Ok(Piece::About(_)) => {}
            Ok(Piece::End) | Err(RecvTimeoutError::Disconnected) => return listener.send_event(TermEvent::Exit),
            Err(RecvTimeoutError::Timeout) => parser.stop_sync(&mut *term.lock()),
        }
        listener.ctx.request_repaint();
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: TermEvent) {
        let reply = |text: String| {
            if let Some(out) = self.out.get() {
                out(text.into_bytes());
            }
        };
        match event {
            TermEvent::PtyWrite(_) | TermEvent::ColorRequest(..) | TermEvent::ClipboardStore(..)
                if self.replay.load(Ordering::Relaxed) => {}
            TermEvent::PtyWrite(text) => reply(text),
            TermEvent::ColorRequest(i, format) => {
                let c = palette(i);
                reply(format(Rgb { r: c.r(), g: c.g(), b: c.b() }));
            }
            TermEvent::ClipboardStore(_, text) => self.ctx.copy_text(text),
            TermEvent::Exit => {
                self.ended.store(true, Ordering::Relaxed);
                self.ctx.request_repaint();
            }
            TermEvent::Wakeup => self.ctx.request_repaint(),
            _ => {}
        }
    }
}

/// Where the program is.
enum Way {
    Own(EventLoopSender),
    /// With what it was told about it last.
    Kept(Screen, Value),
}

/// Dropping it closes the pseudoconsole and so ends the program, except after [`Terminal::let_go`].
pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    /// `None` only while it is dropped.
    way: Option<Way>,
    input: Input,
    ended: Arc<AtomicBool>,
    replay: Arc<AtomicBool>,
    size: Size,
    /// Wheel movement that is not a whole line yet.
    scroll: f32,
    /// Where the mouse was last reported to the program.
    reported: Option<Point>,
    want_focus: bool,
    /// It gets the keys, so the app must leave them alone.
    pub focused: bool,
    pub cwd: PathBuf,
    pub pid: Option<u32>,
}

impl Drop for Terminal {
    fn drop(&mut self) {
        match self.way.take() {
            Some(Way::Own(out)) => drop(out.send(Msg::Shutdown)),
            Some(Way::Kept(screen, _)) => screen.close(),
            None => {}
        }
    }
}

impl Terminal {
    /// PowerShell 7 if it is installed, else the one that comes with Windows.
    pub fn shell(ctx: &egui::Context, host: Option<&Host>, cwd: &Path) -> io::Result<Terminal> {
        Terminal::start(ctx, host, &crate::shell::powershell(), &["-NoLogo"], cwd, &[])
    }

    pub fn start(
        ctx: &egui::Context,
        host: Option<&Host>,
        exe: &Path,
        args: &[&str],
        cwd: &Path,
        env: &[(&str, &str)],
    ) -> io::Result<Terminal> {
        let size = Size { columns: 100, lines: 12 };
        let env = [("COLORTERM", "truecolor")].iter().chain(env).map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
        if let Some(host) = host {
            let program = Program {
                exe: exe.to_owned(),
                args: args.iter().map(|a| (*a).to_owned()).collect(),
                cwd: cwd.to_owned(),
                env: env.collect(),
                size: size.both(),
            };
            let (screen, pieces) = host.start_console(&crate::app::new_uuid(), &program, &Value::Null)?;
            return Ok(Terminal::kept(ctx, screen, pieces, size, cwd));
        }
        Terminal::own(ctx, exe, args, cwd, env.collect(), |_| ())
    }

    /// Without a keeper. `before`: between the start of the program and that of the thread that listens to it, for a test.
    fn own(
        ctx: &egui::Context,
        exe: &Path,
        args: &[&str],
        cwd: &Path,
        env: std::collections::HashMap<String, String>,
        before: impl FnOnce(Option<u32>),
    ) -> io::Result<Terminal> {
        let size = Size { columns: 100, lines: 12 };
        let options = tty::Options {
            shell: Some(Shell::new(format!("\"{}\"", exe.display()), args.iter().map(|a| (*a).to_owned()).collect())),
            working_directory: Some(cwd.to_owned()),
            drain_on_exit: true,
            env,
            escape_args: true,
        };
        claude_link::allow_ctrl_c();
        let pty = tty::new(&options, size.window(), 0)?;
        let pid = pty.child_watcher().pid().map(Into::into);
        before(pid);
        let listener = Listener::new(ctx);
        let term = Arc::new(FairMutex::new(Term::new(Config::default(), &size, listener.clone())));
        let (cell, now) = (listener.out.clone(), listener.clone());
        let events = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let out = events.channel();
        let reply = out.clone();
        let input: Input = Arc::new(move |bytes| drop(reply.send(Msg::Input(bytes.into()))));
        let _ = cell.set(input.clone());
        events.spawn();
        if let Some(pid) = pid {
            let (out, now) = (out.clone(), now.clone());
            // The library drops the news of an end that comes before it listens (`ChildExitWatcher::register`).
            std::thread::spawn(move || {
                claude_link::wait_for(pid);
                // Normally it notices by itself, and reads the last output first.
                std::thread::sleep(MISSED);
                if !now.ended.load(Ordering::Relaxed) {
                    let _ = out.send(Msg::Shutdown);
                    now.send_event(TermEvent::Exit);
                }
            });
        }
        Ok(Terminal::new(term, (Way::Own(out), input), now, size, cwd, pid))
    }

    /// One that went on without a window.
    pub fn attach(ctx: &egui::Context, host: &Host, kept: &claude_link::KeptConsole) -> io::Result<Terminal> {
        let (screen, pieces) = host.attach_console(&kept.key)?;
        Ok(Terminal::kept(ctx, screen, pieces, Size { columns: 100, lines: 12 }, &kept.cwd))
    }

    fn kept(ctx: &egui::Context, screen: Screen, pieces: Receiver<Piece>, size: Size, cwd: &Path) -> Terminal {
        let listener = Listener::new(ctx);
        listener.replay.store(true, Ordering::Relaxed);
        let term = Arc::new(FairMutex::new(Term::new(Config::default(), &size, listener.clone())));
        let input: Input = Arc::new(screen.sender());
        let _ = listener.out.set(input.clone());
        let (shown, now, pid) = (term.clone(), listener.clone(), screen.pid);
        std::thread::spawn(move || follow(&pieces, &shown, &listener));
        Terminal::new(term, (Way::Kept(screen, Value::Null), input), now, size, cwd, Some(pid))
    }

    fn new(
        term: Arc<FairMutex<Term<Listener>>>,
        (way, input): (Way, Input),
        listener: Listener,
        size: Size,
        cwd: &Path,
        pid: Option<u32>,
    ) -> Terminal {
        Terminal {
            term,
            way: Some(way),
            input,
            ended: listener.ended,
            replay: listener.replay,
            size,
            scroll: 0.0,
            reported: None,
            want_focus: true,
            focused: false,
            cwd: cwd.to_owned(),
            pid,
        }
    }

    /// The window closes: the program goes on in the keeper, if it has one.
    pub fn let_go(mut self) {
        if let Some(Way::Kept(screen, _)) = self.way.take() {
            drop(screen);
        }
    }

    /// Tells the keeper what the next window has to know of it.
    pub fn about(&mut self, now: Value) {
        if let Some(Way::Kept(screen, told)) = &mut self.way
            && *told != now
        {
            screen.send(Piece::About(now.clone()));
            *told = now;
        }
    }

    /// The program has ended by itself.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    pub fn focus(&mut self) {
        self.want_focus = true;
    }

    pub fn send(&self, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        // The reader thread hangs on an empty write.
        if !bytes.is_empty() {
            (self.input)(bytes);
        }
    }

    #[cfg(test)]
    pub fn text(&self) -> String {
        let term = self.term.lock();
        let end = Point::new(term.bottommost_line(), term.last_column());
        term.bounds_to_string(Point::new(term.topmost_line(), Column(0)), end)
    }

    /// Fills the space that is left in `ui`.
    pub fn show(&mut self, ui: &mut Ui) {
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Terminal, true, "Terminal"));
        if std::mem::take(&mut self.want_focus) || r.clicked() || r.drag_started() {
            r.request_focus();
        }
        let painter = ui.painter_at(rect);
        // Measured over many letters, because one advance may be rounded.
        let sample = painter.layout_no_wrap("M".repeat(100), font(), Color32::WHITE);
        let cell = vec2(sample.size().x / 100.0, sample.size().y);
        self.resize(rect, cell);

        let point_at = |pos: Pos2, offset: usize, size: Size| {
            let p = (pos - rect.min) / cell;
            let column = (p.x.max(0.0) as usize).min(size.columns - 1);
            let line = (p.y.max(0.0) as usize).min(size.lines - 1);
            let side = if p.x - column as f32 > 0.5 { Side::Right } else { Side::Left };
            (Point::new(Line(line as i32 - offset as i32), Column(column)), side)
        };
        self.mouse(ui, &r, cell, point_at);
        self.focused = r.has_focus();
        if self.focused {
            let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, filter));
            self.keys(ui);
        }

        painter.rect_filled(rect, 0.0, ui.visuals().extreme_bg_color);
        self.paint(&painter, rect.min, cell, r.has_focus());
        if r.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
    }

    fn resize(&mut self, rect: Rect, cell: Vec2) {
        let count = |space: f32, one: f32, least| ((space / one) as usize).clamp(least, 1000);
        let size = Size { columns: count(rect.width(), cell.x, 2), lines: count(rect.height(), cell.y, 1) };
        // While old output is shown again it has the sizes of then.
        if self.replay.load(Ordering::Relaxed) {
            return;
        }
        let mut term = self.term.lock();
        if size != self.size || term.columns() != size.columns || term.screen_lines() != size.lines {
            self.size = size;
            term.resize(size);
            match &self.way {
                Some(Way::Own(out)) => drop(out.send(Msg::Resize(size.window()))),
                Some(Way::Kept(screen, _)) => screen.send(Piece::Size(size.both())),
                None => {}
            }
        }
    }

    fn mouse(
        &mut self,
        ui: &Ui,
        r: &egui::Response,
        cell: Vec2,
        point_at: impl Fn(Pos2, usize, Size) -> (Point, Side),
    ) {
        let Some(pos) = r.interact_pointer_pos().or(r.hover_pos()) else { return };
        let mut term = self.term.lock();
        let (point, side) = point_at(pos, term.grid().display_offset(), self.size);
        let mode = *term.mode();
        let shift = ui.input(|i| i.modifiers.shift);
        // The program wants the mouse. With Shift it stays ours, for selecting text.
        let theirs = mode.intersects(TermMode::MOUSE_MODE) && mode.contains(TermMode::SGR_MOUSE) && !shift;
        if theirs {
            let out = self.input.clone();
            let report = |button: u8, at: Point, end: char| {
                let text = format!("\x1b[<{button};{};{}{end}", at.column.0 + 1, at.line.0 + 1);
                out(text.into_bytes());
            };
            let (events, down) = ui.input(|i| (i.events.clone(), i.pointer.primary_down()));
            for e in events {
                match e {
                    Event::PointerButton { pos, button, pressed, .. } if r.contains_pointer() => {
                        let button = match button {
                            egui::PointerButton::Primary => 0,
                            egui::PointerButton::Middle => 1,
                            egui::PointerButton::Secondary => 2,
                            _ => continue,
                        };
                        report(button, point_at(pos, 0, self.size).0, if pressed { 'M' } else { 'm' });
                    }
                    Event::PointerMoved(pos) => {
                        let at = point_at(pos, 0, self.size).0;
                        let wanted =
                            mode.contains(TermMode::MOUSE_MOTION) || down && mode.contains(TermMode::MOUSE_DRAG);
                        if wanted && self.reported != Some(at) {
                            self.reported = Some(at);
                            report(if down { 32 } else { 35 }, at, 'M');
                        }
                    }
                    _ => {}
                }
            }
        }
        let whole = if r.triple_clicked() {
            Some(SelectionType::Lines)
        } else if r.double_clicked() {
            Some(SelectionType::Semantic)
        } else {
            None
        };
        if theirs {
            term.selection = None;
        } else if let Some(kind) = whole {
            term.selection = Some(Selection::new(kind, point, side));
        } else if r.drag_started_by(egui::PointerButton::Primary) {
            // The drag is noticed only after some pixels: start where the button went down.
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let (from, side) = point_at(from, term.grid().display_offset(), self.size);
            term.selection = Some(Selection::new(SelectionType::Simple, from, side));
        } else if r.clicked() {
            term.selection = None;
        }
        if r.dragged_by(egui::PointerButton::Primary)
            && let Some(s) = &mut term.selection
        {
            s.update(point, side);
        }

        if !r.hovered() {
            return;
        }
        self.scroll += ui.input(|i| i.smooth_scroll_delta().y) / cell.y;
        let lines = self.scroll.trunc();
        self.scroll -= lines;
        let lines = lines as i32;
        if lines == 0 {
            return;
        }
        let times = lines.unsigned_abs() as usize;
        if theirs {
            let (column, line) = (point.column.0 + 1, point.line.0 + 1);
            let button = if lines > 0 { 64 } else { 65 };
            self.send(format!("\x1b[<{button};{column};{line}M").repeat(times));
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key = if lines > 0 { Key::ArrowUp } else { Key::ArrowDown };
            self.send(key_bytes(key, Modifiers::NONE, mode).unwrap_or_default().repeat(times));
        } else {
            term.scroll_display(Scroll::Delta(lines));
        }
    }

    /// Takes the keyboard events out of the input, so that nothing else in the window reacts to them.
    fn keys(&mut self, ui: &Ui) {
        let mut events = Vec::new();
        ui.input_mut(|i| {
            i.events.retain(|e| {
                let ours = matches!(e, Event::Key { .. } | Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_));
                if ours {
                    events.push((e.clone(), i.modifiers));
                }
                !ours
            });
        });
        for (event, held) in events {
            let mut term = self.term.lock();
            let mode = *term.mode();
            let selected = term.selection_to_string().filter(|s| !s.is_empty());
            let bytes = match event {
                Event::Copy => match selected {
                    Some(text) => {
                        ui.ctx().copy_text(text);
                        term.selection = None;
                        continue;
                    }
                    None => vec![3],
                },
                Event::Cut => vec![0x18],
                Event::Paste(text) => paste_bytes(&text, mode),
                Event::Text(text) if held.alt && !held.ctrl => format!("\x1b{text}").into_bytes(),
                Event::Text(text) => text.into_bytes(),
                Event::Key { key, pressed: true, modifiers: m, .. } => match key {
                    Key::C if m.ctrl && m.shift => {
                        if let Some(text) = selected {
                            ui.ctx().copy_text(text);
                        }
                        continue;
                    }
                    Key::V if m.ctrl && m.shift => {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        continue;
                    }
                    Key::PageUp | Key::PageDown if m.shift => {
                        term.scroll_display(if key == Key::PageUp { Scroll::PageUp } else { Scroll::PageDown });
                        continue;
                    }
                    _ => key_bytes(key, m, mode).unwrap_or_default(),
                },
                _ => continue,
            };
            if !bytes.is_empty() {
                term.selection = None;
                term.scroll_display(Scroll::Bottom);
                self.send(bytes);
            }
        }
    }

    fn paint(&self, painter: &egui::Painter, origin: Pos2, cell: Vec2, focused: bool) {
        struct Run {
            line: i32,
            column: usize,
            text: String,
            color: Color32,
            flags: Flags,
        }
        let at = |line: i32, column: usize| origin + vec2(column as f32, line as f32) * cell;
        let mut runs: Vec<Run> = Vec::new();
        let mut backs: Vec<(Rect, Color32)> = Vec::new();
        let look = Flags::ALL_UNDERLINES | Flags::STRIKEOUT | Flags::ITALIC;

        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let cursor = content.cursor;
        let block = focused && cursor.shape == CursorShape::Block;
        // The next cell of a run must follow directly and be plain ASCII: a character from another font can have another
        // width, so each of those gets its own run at its own place.
        let mut next = None;
        for c in content.display_iter {
            let (line, column) = (c.point.line.0 + offset, c.point.column.0);
            if c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let mut fg = color(c.fg, content.colors, c.flags);
            let mut bg = color(c.bg, content.colors, Flags::empty());
            let mut filled = c.bg != Color::Named(NamedColor::Background);
            if c.flags.contains(Flags::INVERSE) {
                (fg, bg, filled) = (bg, fg, true);
            }
            if content.selection.is_some_and(|s| s.contains(c.point)) {
                (fg, bg, filled) = (theme::chosen().unwrap_or(fg), theme::marked(), true);
            }
            if block && c.point == cursor.point {
                (fg, bg, filled) = (palette(NamedColor::Background as usize), theme::cursor(), true);
            }
            let width = if c.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            if filled {
                let r = Rect::from_min_size(at(line, column), vec2(cell.x * width as f32, cell.y));
                match backs.last_mut() {
                    Some((last, color))
                        if *color == bg && last.top() == r.top() && (last.right() - r.left()).abs() < 0.1 =>
                    {
                        last.max.x = r.right();
                    }
                    _ => backs.push((r, bg)),
                }
            }
            let flags = c.flags & look;
            let ch = if c.flags.contains(Flags::HIDDEN) || c.c.is_control() { ' ' } else { c.c };
            let plain = ch.is_ascii() && c.zerowidth().is_none();
            match runs.last_mut() {
                Some(run) if plain && next == Some((line, column)) && run.color == fg && run.flags == flags => {
                    run.text.push(ch);
                }
                _ => {
                    let mut text = String::from(ch);
                    text.extend(c.zerowidth().into_iter().flatten());
                    runs.push(Run { line, column, text, color: fg, flags });
                }
            }
            next = plain.then_some((line, column + 1));
        }
        drop(term);

        for (rect, color) in backs {
            painter.rect_filled(rect, 0.0, color);
        }
        for run in runs {
            let line = |on: bool| if on { Stroke::new(1.0, run.color) } else { Stroke::NONE };
            let format = TextFormat {
                underline: line(run.flags.intersects(Flags::ALL_UNDERLINES)),
                strikethrough: line(run.flags.contains(Flags::STRIKEOUT)),
                italics: run.flags.contains(Flags::ITALIC),
                ..TextFormat::simple(font(), run.color)
            };
            if run.text.trim().is_empty() && !run.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) {
                continue;
            }
            let galley = painter.layout_job(LayoutJob::single_section(run.text, format));
            painter.galley(at(run.line, run.column), galley, run.color);
        }
        let r = Rect::from_min_size(at(cursor.point.line.0 + offset, cursor.point.column.0), cell);
        match cursor.shape {
            CursorShape::Hidden => {}
            _ if !focused => {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, theme::dim()), StrokeKind::Inside);
            }
            CursorShape::Block => {}
            CursorShape::HollowBlock => {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
            }
            CursorShape::Beam => {
                painter.rect_filled(r.with_max_x(r.left() + 2.0), 0.0, theme::accent());
            }
            CursorShape::Underline => {
                painter.rect_filled(r.with_min_y(r.bottom() - 2.0), 0.0, theme::accent());
            }
        }
    }
}

/// What a terminal sends for a key. Keys that type a character come as text instead, except with Ctrl.
fn key_bytes(key: Key, m: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    let letter = |c: char| {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{c}")
        } else if mode.contains(TermMode::APP_CURSOR) || matches!(c, 'P'..='S') {
            format!("\x1bO{c}")
        } else {
            format!("\x1b[{c}")
        }
    };
    let number = |n: u8| if modifier > 1 { format!("\x1b[{n};{modifier}~") } else { format!("\x1b[{n}~") };
    let alt = |s: &str| if m.alt { format!("\x1b{s}") } else { s.to_owned() };
    let text = match key {
        // Shift+Enter as Alt+Enter: a new line in Claude.
        Key::Enter if m.shift => "\x1b\r".into(),
        Key::Enter => alt("\r"),
        Key::Backspace => alt(if m.ctrl { "\x08" } else { "\x7f" }),
        Key::Tab if m.shift => "\x1b[Z".into(),
        Key::Tab => "\t".into(),
        Key::Escape => "\x1b".into(),
        Key::ArrowUp => letter('A'),
        Key::ArrowDown => letter('B'),
        Key::ArrowRight => letter('C'),
        Key::ArrowLeft => letter('D'),
        Key::Home => letter('H'),
        Key::End => letter('F'),
        Key::F1 => letter('P'),
        Key::F2 => letter('Q'),
        Key::F3 => letter('R'),
        Key::F4 => letter('S'),
        Key::Insert => number(2),
        Key::Delete => number(3),
        Key::PageUp => number(5),
        Key::PageDown => number(6),
        Key::F5 => number(15),
        Key::F6 => number(17),
        Key::F7 => number(18),
        Key::F8 => number(19),
        Key::F9 => number(20),
        Key::F10 => number(21),
        Key::F11 => number(23),
        Key::F12 => number(24),
        Key::Space if m.ctrl => "\0".into(),
        Key::OpenBracket if m.ctrl => "\x1b".into(),
        Key::Backslash if m.ctrl => "\x1c".into(),
        Key::CloseBracket if m.ctrl => "\x1d".into(),
        Key::Minus if m.ctrl => "\x1f".into(),
        _ if m.ctrl => match key.name().as_bytes() {
            [c @ b'A'..=b'Z'] => alt(&char::from(c & 0x1f).to_string()),
            _ => return None,
        },
        _ => return None,
    };
    Some(text.into_bytes())
}

/// Without escape characters: pasted text must not be able to end the bracket and type commands.
fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace('\x1b', "").replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) { format!("\x1b[200~{text}\x1b[201~") } else { text }.into_bytes()
}

fn color(c: Color, set: &Colors, flags: Flags) -> Color32 {
    let index = match c {
        Color::Spec(c) => return dim(Color32::from_rgb(c.r, c.g, c.b), flags),
        Color::Indexed(i) => usize::from(i),
        Color::Named(n) => n as usize,
    };
    // Bold text in the bright variant: we draw no bold letters.
    let index = if index < 8 && flags.contains(Flags::BOLD) { index + 8 } else { index };
    dim(set[index].map_or_else(|| palette(index), |c| Color32::from_rgb(c.r, c.g, c.b)), flags)
}

fn dim(c: Color32, flags: Flags) -> Color32 {
    if flags.contains(Flags::DIM) { c.lerp_to_gamma(Color32::BLACK, 0.35) } else { c }
}

/// Numbers as in `alacritty_terminal::term::color`.
fn palette(i: usize) -> Color32 {
    let step = |n: usize| if n == 0 { 0 } else { 55 + 40 * n as u8 };
    match i {
        0..16 => theme::ansi(i),
        16..232 => Color32::from_rgb(step((i - 16) / 36), step((i - 16) / 6 % 6), step((i - 16) % 6)),
        232..=255 => Color32::from_gray(8 + 10 * (i - 232) as u8),
        257 | 268 => theme::deep(),
        258 => theme::cursor(),
        259..267 => dim(theme::ansi(i - 259), Flags::DIM),
        267 => theme::ansi(15),
        _ => theme::letters(),
    }
}

fn font() -> FontId {
    FontId::new(FONT_SIZE, crate::theme::terminal_font())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The library misses the end of a program that is gone before it listens.
    #[test]
    fn a_program_that_ends_at_once_is_noticed() {
        let end = Instant::now() + std::time::Duration::from_secs(20);
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            while !done() {
                assert!(Instant::now() < end, "{what}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        let gone = |pid: Option<u32>| {
            wait("the program itself", &|| !claude_link::is_running(pid.unwrap()));
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let (ctx, here) = (egui::Context::default(), std::env::temp_dir());
        let t = Terminal::own(&ctx, Path::new("cmd.exe"), &["/c", "exit"], &here, Default::default(), gone).unwrap();
        wait("it seems to run on", &|| t.ended());
    }

    #[test]
    fn keys_become_the_bytes_programs_expect() {
        let none = TermMode::empty();
        let bytes = |k, m, mode| String::from_utf8(key_bytes(k, m, mode).unwrap_or_default()).unwrap();
        assert_eq!(bytes(Key::ArrowUp, Modifiers::NONE, none), "\x1b[A");
        assert_eq!(bytes(Key::ArrowUp, Modifiers::NONE, TermMode::APP_CURSOR), "\x1bOA");
        assert_eq!(bytes(Key::ArrowLeft, Modifiers::CTRL, TermMode::APP_CURSOR), "\x1b[1;5D");
        assert_eq!(bytes(Key::F1, Modifiers::NONE, none), "\x1bOP");
        assert_eq!(bytes(Key::Delete, Modifiers::SHIFT, none), "\x1b[3;2~");
        assert_eq!(bytes(Key::D, Modifiers::CTRL, none), "\x04");
        assert_eq!(bytes(Key::Tab, Modifiers::SHIFT, none), "\x1b[Z");
        assert_eq!(bytes(Key::A, Modifiers::NONE, none), "", "comes as text");
    }

    #[test]
    fn pasted_text_cannot_leave_the_bracket() {
        let sent = paste_bytes("a\r\nb\x1b[201~c\n", TermMode::BRACKETED_PASTE);
        assert_eq!(sent, b"\x1b[200~a\rb[201~c\r\x1b[201~");
        assert_eq!(paste_bytes("a\nb", TermMode::empty()), b"a\rb");
    }

    #[test]
    fn colours_cover_the_whole_table() {
        assert_eq!(palette(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(palette(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(palette(255), Color32::from_gray(238));
        (0..alacritty_terminal::term::color::COUNT).for_each(|i| assert_eq!(palette(i).a(), 255));
    }
}
