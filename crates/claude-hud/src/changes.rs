//! All changes in the project since the last commit, file by file. Git or Mercurial tells them; it only reads.

use crate::theme;
use eframe::egui::{self, Color32, RichText, ScrollArea, Ui};
use std::{collections::HashSet, os::windows::process::CommandExt, path::Path, process::Command};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// What git calls "no files at all", for a project without a commit.
const EMPTY: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// A new file larger than this is only named.
const LARGEST: u64 = 1024 * 1024;
/// New files that are read; a forgotten .gitignore can bring thousands.
const MOST_NEW: usize = 500;
/// Lines shown of one file.
const MOST_LINES: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Changed,
    New,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// `+`, `-`, a space, or `@` for the head of a part.
    pub sign: char,
    /// Its number in the file as it is now; for a removed line, in the old one.
    pub number: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    /// From the project folder.
    pub path: String,
    pub kind: Kind,
    pub plus: usize,
    pub minus: usize,
    pub lines: Vec<Line>,
    /// Why there are no lines.
    pub note: Option<&'static str>,
}

/// `Err`: why there is nothing to show. The nearest repository counts; if it is both, Git.
pub fn read(cwd: &Path) -> Result<Vec<File>, String> {
    let mut files = match cwd.ancestors().find(|a| a.join(".git").exists() || a.join(".hg").is_dir()) {
        Some(root) if root.join(".git").exists() => git(cwd)?,
        Some(_) => mercurial(cwd)?,
        None => return Err("This folder is not in a Git or Mercurial project.".into()),
    };
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn mercurial(cwd: &Path) -> Result<Vec<File>, String> {
    let hg = |args: &[&str]| {
        let mut c = Command::new("hg");
        // Plain: no aliases, colours or pager of the user's own settings.
        c.args(args).current_dir(cwd).env("HGPLAIN", "1").env_remove("HGPLAINEXCEPT").creation_flags(CREATE_NO_WINDOW);
        let out = c.output().map_err(|e| format!("Mercurial did not start: {e}"))?;
        if out.status.success() {
            return Ok(claude_link::ansi::text(&out.stdout));
        }
        Err(claude_link::ansi::text(&out.stderr).lines().next().unwrap_or("Mercurial failed").to_owned())
    };
    let diff = hg(&["diff", "--git", "--no-binary", "--unified", "3", "--root", "."])?;
    let mut files = parse(&diff);
    let state = hg(&["status", "-mardu0", "--config", "commands.status.relative=True", "."])?;
    let mut new = 0;
    for one in state.split('\0') {
        let Some((sign, path)) = one.split_once(' ') else { continue };
        let path = path.replace('\\', "/");
        if sign == "?" {
            new += 1;
            if new <= MOST_NEW {
                files.push(new_file(cwd, &path));
            }
            continue;
        }
        // The diff leaves out large files, and those that were deleted without telling Mercurial. The old name of a renamed file is no change of its own.
        if files.iter().any(|f| f.path == path) || diff.contains(&format!("\nrename from {path}\n")) {
            continue;
        }
        let (kind, note) = match sign {
            "!" => (Kind::Deleted, "Deleted, but Mercurial was not told (hg remove)"),
            "R" => (Kind::Deleted, "Too large to show"),
            "A" => (Kind::New, "Too large to show"),
            _ => (Kind::Changed, "Too large to show"),
        };
        files.push(File { path, kind, plus: 0, minus: 0, lines: Vec::new(), note: Some(note) });
    }
    Ok(files)
}

fn git(cwd: &Path) -> Result<Vec<File>, String> {
    let git = |args: &[&str]| {
        let mut c = Command::new("git");
        c.args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=off"]).args(args);
        // Claude may use git at the same time.
        c.current_dir(cwd).env("GIT_OPTIONAL_LOCKS", "0").creation_flags(CREATE_NO_WINDOW);
        let out = c.output().map_err(|e| format!("Git did not start: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        Err(String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("Git failed").to_owned())
    };
    if git(&["rev-parse", "--is-inside-work-tree"]).map(|t| t.trim() != "true")? {
        return Err("This folder is not in a Git project.".into());
    }
    let base = if git(&["rev-parse", "--verify", "-q", "HEAD"]).is_ok() { "HEAD" } else { EMPTY };
    let diff = git(&[
        "diff",
        base,
        "--relative",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--find-renames",
        "--submodule=short",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--unified=3",
    ])?;
    let mut files = parse(&diff);
    let new = git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
    let new: Vec<&str> = new.split('\0').filter(|p| !p.is_empty()).collect();
    files.extend(new.iter().take(MOST_NEW).map(|p| new_file(cwd, p)));
    Ok(files)
}

fn new_file(cwd: &Path, path: &str) -> File {
    let mut file = File { path: path.to_owned(), kind: Kind::New, plus: 0, minus: 0, lines: Vec::new(), note: None };
    let full = cwd.join(path);
    // Mercurial can't tell a name with signs the old encoding of Windows does not have.
    if full.metadata().is_err() {
        file.note = Some("Can't be read");
        return file;
    }
    if !full.metadata().is_ok_and(|m| m.is_file() && m.len() <= LARGEST) {
        file.note = Some("Too large to show");
        return file;
    }
    match std::fs::read(full) {
        Ok(bytes) if bytes.contains(&0) => file.note = Some("Not a text file"),
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let line = |(n, text): (usize, &str)| Line { sign: '+', number: n + 1, text: text.to_owned() };
            file.lines = text.lines().enumerate().map(line).collect();
            file.plus = file.lines.len();
        }
        Err(_) => file.note = Some("Can't be read"),
    }
    file
}

/// Reads what `git diff` prints, and `hg diff --git`.
pub fn parse(diff: &str) -> Vec<File> {
    let mut files: Vec<File> = Vec::new();
    // Lines left in this part, old and new, and the numbers they have.
    let (mut left, mut at) = ((0usize, 0usize), (0, 0));
    for line in diff.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if left != (0, 0) {
            let Some(f) = files.last_mut() else { continue };
            let sign = line.chars().next().unwrap_or(' ');
            let text = line.get(1..).unwrap_or_default().to_owned();
            let (old, new) = match sign {
                '+' => (0, 1),
                '-' => (1, 0),
                '\\' => continue,
                _ => (1, 1),
            };
            let number = if sign == '-' { at.0 } else { at.1 };
            f.lines.push(Line { sign: if old == new { ' ' } else { sign }, number, text });
            (f.plus, f.minus) = (f.plus + new * (1 - old), f.minus + old * (1 - new));
            at = (at.0 + old, at.1 + new);
            left = (left.0.saturating_sub(old), left.1.saturating_sub(new));
            continue;
        }
        if let Some(names) = line.strip_prefix("diff --git ") {
            // Both names are the same unless the lines below say otherwise: `a/x b/x`.
            let half = names.len() / 2;
            let path = names.get(half + 1..).map(name).unwrap_or_default();
            files.push(File { path, kind: Kind::Changed, plus: 0, minus: 0, lines: Vec::new(), note: None });
            continue;
        }
        let Some(f) = files.last_mut() else { continue };
        if let Some(part) = line.strip_prefix("@@ ") {
            let mut ranges = part.split(' ').map(range);
            let (old, new) = (ranges.next().unwrap_or_default(), ranges.next().unwrap_or_default());
            (at, left) = ((old.0, new.0), (old.1, new.1));
            let about = part.split_once(" @@").map_or("", |p| p.1).trim();
            f.lines.push(Line { sign: '@', number: new.0, text: about.to_owned() });
        } else if line.starts_with("new file") {
            f.kind = Kind::New;
        } else if line.starts_with("deleted file") {
            f.kind = Kind::Deleted;
        } else if let Some(to) = line.strip_prefix("rename to ") {
            (f.kind, f.path) = (Kind::Renamed, unquoted(to));
        } else if let Some(to) = line.strip_prefix("copy to ") {
            // Only Mercurial tells copies; the lines are what differs from the original.
            (f.kind, f.path) = (Kind::New, unquoted(to));
        } else if let Some(p) = line.strip_prefix("--- ").or_else(|| line.strip_prefix("+++ ")) {
            if p != "/dev/null" {
                f.path = name(p);
            }
        } else if line.starts_with("Binary file") {
            f.note = Some("Not a text file");
        }
    }
    files
}

/// `-12,3` or `+12`: first line and how many.
fn range(text: &str) -> (usize, usize) {
    let text = text.trim_start_matches(['-', '+']);
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    (start.parse().unwrap_or(0), count.parse().unwrap_or(0))
}

/// Without `a/` or `b/`, and the tab git puts behind a name with spaces.
fn name(text: &str) -> String {
    let path = unquoted(text.trim_end_matches('\t'));
    path.strip_prefix("a/").or_else(|| path.strip_prefix("b/")).unwrap_or(&path).to_owned()
}

fn unquoted(text: &str) -> String {
    match text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        Some(inside) => inside.replace("\\\"", "\"").replace("\\\\", "\\"),
        None => text.to_owned(),
    }
}

#[derive(Default)]
pub struct View {
    /// `None`: Git or Mercurial has not answered yet.
    pub files: Option<Result<Vec<File>, String>>,
    /// Paths that are opened.
    pub open: HashSet<String>,
}

impl View {
    pub fn fill(&mut self, files: Result<Vec<File>, String>) {
        // A few small changes are open at once.
        if let (None, Ok(f)) = (&self.files, &files)
            && f.len() <= 5
            && f.iter().map(|f| f.lines.len()).sum::<usize>() <= 300
        {
            self.open = f.iter().map(|f| f.path.clone()).collect();
        }
        self.files = Some(files);
    }
}

pub enum Click {
    Refresh,
    Back,
    /// Write this in the message field: a place in a file.
    Mention(String),
}

enum Row<'a> {
    File(&'a File),
    Line(&'a File, &'a Line),
    Note(String),
}

impl View {
    fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        for f in self.files.iter().flatten().flatten() {
            rows.push(Row::File(f));
            if !self.open.contains(&f.path) {
                continue;
            }
            rows.extend(f.lines.iter().take(MOST_LINES).map(|l| Row::Line(f, l)));
            if f.lines.len() > MOST_LINES {
                rows.push(Row::Note(format!("{} more lines", f.lines.len() - MOST_LINES)));
            }
            if let Some(note) = f.note.or_else(|| f.lines.is_empty().then_some("No lines changed")) {
                rows.push(Row::Note(note.into()));
            }
        }
        rows
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Click> {
        let mut click = None;
        let count = self.files.iter().flatten().flatten().count();
        ui.horizontal(|ui| {
            ui.label(RichText::new("CHANGES").color(theme::accent()));
            let sum = |of: fn(&File) -> usize| self.files.iter().flatten().flatten().map(of).sum::<usize>();
            let files = if count == 1 { "1 file".into() } else { format!("{count} files") };
            ui.label(RichText::new(files).color(theme::dim())).on_hover_text("Since the last commit");
            ui.label(RichText::new(format!("+{}", sum(|f| f.plus))).color(theme::good()));
            ui.label(RichText::new(format!("-{}", sum(|f| f.minus))).color(theme::bad()));
            if ui.button("Back to chat").on_hover_text("Ctrl+D").clicked() {
                click = Some(Click::Back);
            }
            if ui.button("Refresh").clicked() {
                click = Some(Click::Refresh);
            }
            let all = count > 0 && self.open.len() >= count;
            if count > 0 && ui.button(if all { "Close all" } else { "Open all" }).clicked() {
                let paths = self.files.iter().flatten().flatten().map(|f| f.path.clone());
                self.open = if all { HashSet::new() } else { paths.collect() };
            }
        });
        match &self.files {
            None => drop(ui.spinner()),
            Some(Err(why)) => drop(ui.label(why)),
            Some(Ok(f)) if f.is_empty() => drop(ui.label("Nothing has changed since the last commit.")),
            Some(Ok(_)) => {}
        }
        let mut toggle = None;
        let rows = self.rows();
        let height = ui.text_style_height(&egui::TextStyle::Monospace) + 4.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        // Only the rows in sight are drawn, so all have the same height.
        ScrollArea::both().id_salt("changes").auto_shrink(false).show_rows(ui, height, rows.len(), |ui, range| {
            for n in range {
                match &rows[n] {
                    Row::File(f) => {
                        if head(ui, f, self.open.contains(&f.path), height) {
                            toggle = Some(f.path.clone());
                        }
                    }
                    Row::Line(f, l) => {
                        if line(ui, l, height) {
                            let place = if l.sign == '-' { "old line" } else { "line" };
                            let about = format!("{} {place} {}: ", crate::attach::written(&f.path), l.number);
                            click = Some(Click::Mention(about));
                        }
                    }
                    Row::Note(text) => {
                        drop(row(ui, height, RichText::new(format!("      {text}")).color(theme::dim()), None))
                    }
                }
            }
        });
        if let Some(path) = toggle
            && !self.open.remove(&path)
        {
            self.open.insert(path);
        }
        click
    }
}

fn row(ui: &mut Ui, height: f32, text: impl Into<egui::WidgetText>, fill: Option<Color32>) -> egui::Response {
    let button = egui::Button::new(text)
        .fill(fill.unwrap_or(Color32::TRANSPARENT))
        .stroke(egui::Stroke::NONE)
        .corner_radius(0)
        .wrap_mode(egui::TextWrapMode::Extend)
        .min_size(egui::vec2(0.0, height));
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(4.0, 0.0);
        ui.add(button)
    })
    .inner
}

fn head(ui: &mut Ui, f: &File, open: bool, height: f32) -> bool {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let mut text = egui::text::LayoutJob::default();
    let mut add = |t: &str, color| text.append(t, 0.0, egui::TextFormat::simple(font.clone(), color));
    add(if open { "- " } else { "+ " }, theme::dim());
    add(&f.path, theme::accent());
    match f.kind {
        Kind::Changed => {}
        Kind::New => add("  new", theme::good()),
        Kind::Deleted => add("  deleted", theme::bad()),
        Kind::Renamed => add("  renamed", theme::warn()),
    }
    add(&format!("  +{}", f.plus), theme::good());
    add(&format!(" -{}", f.minus), theme::bad());
    let r = row(ui, height, text, Some(theme::card()));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &f.path));
    r.clicked()
}

fn line(ui: &mut Ui, l: &Line, height: f32) -> bool {
    let (color, fill) = match l.sign {
        '+' => (theme::good(), Some(theme::good().gamma_multiply(0.10))),
        '-' => (theme::bad(), Some(theme::bad().gamma_multiply(0.10))),
        '@' => {
            row(ui, height, RichText::new(format!("  ...   {}", l.text)).monospace().color(theme::dim()), None);
            return false;
        }
        _ => (ui.visuals().text_color(), None),
    };
    // A line of a minified file can be endless.
    let text: String = l.text.chars().take(400).collect();
    let text = format!("{:>5} {} {}", l.number, l.sign, text.replace('\t', "    "));
    let r = row(ui, height, RichText::new(text).monospace().color(color), fill);
    r.on_hover_text_at_pointer("Click: write about this line").clicked()
}
