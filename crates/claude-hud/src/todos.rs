//! The TODO list under the project's name: the open items of the project's own TODO files, each as a short title, in groups that
//! fold. The app reads and shortens them itself: no Claude, no tokens, and nothing is written. "Resolve" at an item asks Claude for it.

use crate::{theme, view};
use eframe::egui::{self, CollapsingHeader, Label, RichText, ScrollArea, Sense, Ui};
use regex::Regex;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, SystemTime},
};

/// So often the files are looked at again, while the project is on screen.
pub const EVERY: Duration = Duration::from_secs(30);
/// Letters of a title.
const LONG: usize = 56;
const DEEP: usize = 3;
/// Folders that are looked into, so that a huge project does not take for ever.
const FOLDERS: usize = 4000;
const BIG: u64 = 4_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub title: String,
    /// All of it, for the mouse over it.
    pub whole: String,
    pub file: PathBuf,
}

/// A category: an area with a file of its own, or a heading if there is only one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    /// By the headings in the file; "" for what stands under none.
    pub parts: Vec<(String, Vec<Item>)>,
}

impl Group {
    fn count(&self) -> usize {
        self.parts.iter().map(|p| p.1.len()).sum()
    }
}

/// The list of the project in this folder. `open`: the folders of all open projects; those that are copies of the same repository
/// share one list, and of each file the newest counts.
pub fn read(cwd: &Path, open: &[PathBuf]) -> Vec<Group> {
    let ours = place(cwd);
    let copies = open.iter().filter(|o| ours.is_some() && *o != cwd && place(o) == ours);
    let all: Vec<&Path> = std::iter::once(cwd).chain(copies.map(PathBuf::as_path)).collect();
    let mut files = newest(&all, lists);
    // Without a TODO file: the open boxes in the plans.
    let boxes = files.is_empty();
    if boxes {
        files = newest(&all, plans);
    }
    let read = |(name, file): (PathBuf, PathBuf)| {
        let text = String::from_utf8_lossy(&fs::read(&file).ok()?).into_owned();
        let parts = parts(&text, &file, boxes);
        (!parts.is_empty()).then(|| (area(&name), parts))
    };
    let mut files: Vec<_> = files.into_iter().filter_map(read).collect();
    if files.len() == 1 {
        let one = files.remove(0).1;
        let name = |n: String| if n.is_empty() { "General".to_owned() } else { n };
        return one
            .into_iter()
            .map(|(n, items)| Group { name: name(n), parts: vec![(String::new(), items)] })
            .collect();
    }
    let mut groups: Vec<Group> = files.into_iter().map(|(name, parts)| Group { name, parts }).collect();
    groups.sort_by_key(|g| g.name.to_lowercase());
    groups
}

/// Of the files with the same place in each copy, the one that was changed last.
fn newest(all: &[&Path], find: fn(&Path) -> Vec<PathBuf>) -> Vec<(PathBuf, PathBuf)> {
    let mut found: BTreeMap<PathBuf, (SystemTime, PathBuf)> = BTreeMap::new();
    for root in all {
        for file in find(root) {
            let Ok(about) = fs::metadata(&file) else { continue };
            let (Ok(at), Ok(name)) = (about.modified(), file.strip_prefix(root)) else { continue };
            if about.len() <= BIG && found.get(name).is_none_or(|f| f.0 < at) {
                found.insert(name.to_owned(), (at, file.clone()));
            }
        }
    }
    found.into_iter().map(|(name, (_, file))| (name, file)).collect()
}

/// Which repository a folder is in, and where in it: the same for each copy.
fn place(cwd: &Path) -> Option<(Vec<u8>, PathBuf)> {
    let root = cwd.ancestors().find(|a| a.join(".hg").is_dir() || a.join(".git").exists())?;
    let within = cwd.strip_prefix(root).ok()?.to_owned();
    if root.join(".hg").is_dir() {
        // The first change ever made: its id is in the first entry of the list of changes.
        let mut first = [0; 52];
        let mut log = fs::File::open(root.join(".hg/store/00changelog.i")).ok()?;
        std::io::Read::read_exact(&mut log, &mut first).ok()?;
        return Some((first[32..].to_vec(), within));
    }
    let mut git = root.join(".git");
    if let Ok(text) = fs::read_to_string(&git) {
        // A worktree: `.git/worktrees/<name>` of the main one.
        let main = root.join(text.strip_prefix("gitdir:")?.trim());
        git = main.ancestors().nth(2)?.to_owned();
    }
    let config = fs::read_to_string(git.join("config")).unwrap_or_default();
    let origin = config.split("[remote \"origin\"]").nth(1).and_then(|t| t.split("\n[").next());
    let url = origin.and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("url = ")));
    let id = url.map_or_else(|| git.to_string_lossy().into_owned(), str::to_owned);
    Some((id.into_bytes(), within))
}

/// `TODO.md`, `AudioTODOs.md`, `OpenIssues.md`, and all in a folder `TODOs`.
fn lists(root: &Path) -> Vec<PathBuf> {
    const NOT: [&str; 14] = [
        "node_modules",
        "target",
        "binaries",
        "intermediate",
        "saved",
        "content",
        "deriveddatacache",
        "archive",
        "backups",
        "build",
        "dist",
        "vendor",
        "bin",
        "obj",
    ];
    let mut found = Vec::new();
    let mut level = vec![root.to_owned()];
    let mut looked = 0;
    for deep in 0..=DEEP {
        let mut next = Vec::new();
        for folder in level {
            looked += 1;
            if looked > FOLDERS {
                return found;
            }
            let all = matches!(low(&folder).as_str(), "todo" | "todos");
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                // Not through links: they can lead in a circle.
                let Ok(kind) = entry.file_type() else { continue };
                let path = entry.path();
                let name = low(&path);
                if kind.is_dir() {
                    if deep < DEEP && !name.starts_with('.') && !NOT.contains(&name.as_str()) {
                        next.push(path);
                    }
                } else if let Some(stem) = name.strip_suffix(".md").or_else(|| name.strip_suffix(".txt"))
                    && (stem.ends_with("todo") || stem.ends_with("todos") || issues(stem) || all && stem != "readme")
                {
                    found.push(path);
                }
            }
        }
        level = next;
    }
    found
}

/// `openissues`, `open-issues`, `open_issues`.
fn issues(stem: &str) -> bool {
    stem.replace(['-', '_', ' '], "").ends_with("openissues")
}

fn low(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn plans(root: &Path) -> Vec<PathBuf> {
    let all =
        [root.to_owned(), root.join("docs")].into_iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten());
    all.map(|e| e.path()).filter(|p| low(p).ends_with(".md")).collect()
}

/// `Docs/TODOs/AiPlayerTODOs.md`: "Ai Player".
fn area(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let short = stem.to_lowercase();
    let end = short.strip_suffix("todos").or_else(|| short.strip_suffix("todo")).map_or(stem.len(), str::len);
    let name = stem.get(..end).unwrap_or(&stem);
    let letters: Vec<char> = name.chars().map(|c| if matches!(c, '_' | '-') { ' ' } else { c }).collect();
    let mut out = String::new();
    for (i, c) in letters.iter().enumerate() {
        let after = i > 0 && letters[i - 1].is_lowercase();
        let before = i > 0 && letters[i - 1].is_uppercase() && letters.get(i + 1).is_some_and(|n| n.is_lowercase());
        if c.is_uppercase() && (after || before) {
            out.push(' ');
        }
        out.push(*c);
    }
    match out.trim() {
        "" => "General".into(),
        name => name.into(),
    }
}

/// The open items below each heading. `boxes`: only those with an empty box.
fn parts(text: &str, file: &Path, boxes: bool) -> Vec<(String, Vec<Item>)> {
    let mut parts: Vec<(String, Vec<Item>)> = Vec::new();
    let (mut head, mut over, mut code) = (String::new(), false, false);
    let mut item: Option<String> = None;
    let mut keep = |item: &mut Option<String>, head: &str| {
        let Some(text) = item.take() else { return };
        let Some(title) = title(&text) else { return };
        let whole = text.strip_prefix("[ ]").unwrap_or(&text).replace(['`', '*'], "");
        let one = Item { title, whole: whole.trim().chars().take(700).collect(), file: file.to_owned() };
        match parts.iter_mut().find(|p| p.0 == head) {
            Some(p) => p.1.push(one),
            None => parts.push((head.to_owned(), vec![one])),
        }
    };
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            code = !code;
            keep(&mut item, &head);
        } else if code {
        } else if line.starts_with('#') {
            keep(&mut item, &head);
            let level = line.chars().take_while(|c| *c == '#').count();
            let name = clean(line[level..].trim());
            over = OVER.is_match(&name);
            // The title of the file is no category.
            head = if level == 1 { String::new() } else { name.trim_end_matches(':').to_owned() };
        } else if let Some(text) = entry(line) {
            keep(&mut item, &head);
            item = (!over && (!boxes || text.starts_with("[ ]"))).then(|| text.to_owned());
        } else if line.trim().is_empty() || !line.starts_with(' ') || entry(line.trim_start()).is_some() {
            // What is below an item belongs to it, but not to its title.
            keep(&mut item, &head);
        } else if let Some(text) = &mut item {
            *text += " ";
            *text += line.trim();
        }
    }
    keep(&mut item, &head);
    parts
}

/// The text of a line that starts with "-", "*" or a number.
fn entry(line: &str) -> Option<&str> {
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
    let rest = rest.or_else(|| number.strip_prefix(". ").filter(|_| number.len() < line.len()));
    rest.map(str::trim).filter(|t| !t.is_empty())
}

fn regex(text: &str) -> Regex {
    Regex::new(text).expect("a fixed text")
}

/// A heading or an item that is over.
static OVER: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"^(?i:\W*(done|fixed|closed|solved|resolved|obsolete|dropped|finished|archived?|history)\b)")
});
static OVER_WITHIN: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b(DONE|FIXED)\b|\b(?i:done|fixed|closed) \d{4}-\d\d-\d\d"));
static LINK: LazyLock<Regex> = LazyLock::new(|| regex(r"\[([^\]]+)\]\([^)]*\)"));
static BOLD: LazyLock<Regex> = LazyLock::new(|| regex(r"^\*\*(.+?)\*\*"));
/// Words before the point: who said it and when, or that it is open.
static BEFORE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"^(?i:((the )?user, )?\d{4}-\d\d-\d\d[\s:,]+|(next|open|new|note|todo|user)\s*[:,]\s*)"));
static AFTER: LazyLock<Regex> = LazyLock::new(|| regex(r"[\s,]+\d{4}-\d\d-\d\d$"));
static SPACE: LazyLock<Regex> = LazyLock::new(|| regex(r"\s+([,.:;?!])(\s|$)"));
/// Where the point ends and the explanation starts.
static END: LazyLock<Regex> =
    LazyLock::new(|| regex(r"[.:;!?](\s|$)|\s[–—-]\s|, (because|so|which|but|since|as) | (because|so that) "));

/// Without brackets, marks and links.
fn clean(text: &str) -> String {
    let text = LINK.replace_all(text, "$1");
    let (mut out, mut deep) = (String::new(), 0);
    for c in text.chars() {
        match c {
            '(' => deep += 1,
            ')' if deep > 0 => deep -= 1,
            '`' | '*' | '"' | '“' | '”' => {}
            c if deep == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    SPACE.replace_all(&out, "$1$2").trim().to_owned()
}

/// What an item is about, in a few words. `None`: it is done.
pub fn title(text: &str) -> Option<String> {
    if text.starts_with("[x]") || text.starts_with("[X]") || text.starts_with("~~") || OVER.is_match(text) {
        return None;
    }
    let text = text.strip_prefix("[ ]").unwrap_or(text).trim();
    // What the writer made bold is the point already, unless it is a single word.
    let bold = BOLD.captures(text).map(|b| clean(&b[1])).filter(|b| b.split(' ').count() > 1);
    if OVER.is_match(text) || bold.as_ref().is_some_and(|b| OVER_WITHIN.is_match(b)) {
        return None;
    }
    let text = bold.unwrap_or_else(|| clean(text));
    let text = BEFORE.replace(&text, "");
    let trim = |t: &str| t.trim_matches([' ', ',', ':', '.', ';']).to_owned();
    let mut title = match END.find(&text) {
        Some(end) => {
            let (first, rest) = (trim(&text[..end.start()]), &text[end.end()..]);
            let second = trim(&rest[..END.find(rest).map_or(rest.len(), |e| e.start())]);
            if first.chars().count() < 12 && !second.is_empty() { format!("{first}: {second}") } else { first }
        }
        None => trim(&text),
    };
    title = AFTER.replace(&title, "").into_owned();
    if title.chars().count() > LONG
        && let Some(at) = title.find(", ").filter(|at| *at >= 18)
    {
        title.truncate(at);
    }
    let title = shorten(&title);
    let mut letters = title.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect())
}

/// Whole words only, and none at the end that leads on to nothing.
fn shorten(title: &str) -> String {
    const LEADS: &str = " a an the of in on at to for from by with without and or but is are was were be does do not that which when \
        while if as its it their than into only no still can must should will has have after before until once through whose ";
    if title.chars().count() <= LONG {
        return title.to_owned();
    }
    let mut words: Vec<&str> = Vec::new();
    let mut long = 0;
    for word in title.split(' ') {
        long += word.chars().count() + 1;
        if long > LONG {
            break;
        }
        words.push(word);
    }
    while words.len() > 2 && words.last().is_some_and(|w| LEADS.contains(&format!(" {} ", w.to_lowercase()))) {
        words.pop();
    }
    if words.is_empty() {
        return title.chars().take(LONG).collect();
    }
    words.join(" ").trim_end_matches([',', ':']).to_owned()
}

/// What Claude is told when the owner clicks "Resolve". `head`: what the item stands under.
pub fn resolve(item: &Item, head: &str, cwd: &Path) -> String {
    let file = match item.file.strip_prefix(cwd) {
        Ok(within) => within.display().to_string(),
        Err(_) => format!(
            "{} (another copy of this repository, where the file is newer: read it there, but change only your own copy)",
            item.file.display()
        ),
    };
    format!(
        "Resolve the TODO: {}

File: {file}
Under: {head}
It begins: {}

1. Read the whole item in its file. If it is not there any more, or another Claude already works on it, tell me and stop.
2. Check what the documentation, the code and the history of the repository say about it: what is done, what is missing, and whether it \
still holds.
3. Then ask me what you need to know to resolve it, now and with the AskUserQuestion tool, not as ASK LATER: short, in plain words, \
with what you found and what you recommend. Ask further if my answers leave something open. If it looks done or outdated already, show \
me why and ask whether it can go.
4. Do what my answers call for and check it. Once it is resolved, or I say that it is not wanted, remove the item from the file. If \
something stays open, keep the item and bring it up to date instead.",
        item.title,
        item.whole.chars().take(300).collect::<String>().trim()
    )
}

/// `key`: of the project, so that each remembers what is folded. `high`: the most it may take.
/// `queued`: the messages that wait already. Returns the message for the item whose "Resolve" was clicked.
pub fn show(ui: &mut Ui, groups: &[Group], key: u64, high: f32, cwd: &Path, queued: &[&str]) -> Option<String> {
    let mut wanted = None;
    let all: usize = groups.iter().map(Group::count).sum();
    if all == 0 {
        return None;
    }
    let head = RichText::new(format!("TODO  ·  {all}")).color(theme::accent());
    let head = CollapsingHeader::new(head).id_salt(("todos", key)).default_open(true);
    head.show_unindented(ui, |ui| {
        let area = ScrollArea::vertical().id_salt(("todo list", key)).auto_shrink([false, true]).max_height(high);
        area.show(ui, |ui| {
            for group in groups {
                let name = format!("{}  ·  {}", group.name, group.count());
                CollapsingHeader::new(name).id_salt((key, &group.name)).show_unindented(ui, |ui| {
                    for (part, items) in &group.parts {
                        if !part.is_empty() {
                            ui.add(Label::new(RichText::new(part).small().color(theme::accent())).truncate());
                        }
                        let head = if part.is_empty() { &group.name } else { part };
                        for item in items {
                            let text = resolve(item, head, cwd);
                            if line(ui, item, queued.contains(&text.as_str())) {
                                wanted = Some(text);
                            }
                        }
                    }
                    ui.add_space(4.0);
                });
            }
        });
    });
    wanted
}

/// Whether "Resolve" was clicked.
fn line(ui: &mut Ui, item: &Item, queued: bool) -> bool {
    // Each look has a font of its own. On the right the scroll bar needs a little room.
    let font = egui::TextStyle::Small.resolve(ui.style());
    let long = |t: &str| ui.painter().layout_no_wrap(t.into(), font.clone(), theme::dim()).size().x;
    let button_wide = (long("Resolve").max(long("Queued")) + 2.0 * ui.spacing().button_padding.x).ceil();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new("•").color(theme::dim()));
        let wide = (ui.available_width() - button_wide - 14.0).max(40.0);
        let r = ui.vertical(|ui| {
            ui.set_width(wide);
            ui.add(Label::new(&item.title).wrap().selectable(false).sense(Sense::click()))
        });
        let r = r.inner;
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
        let name = item.file.file_name().unwrap_or_default().to_string_lossy();
        if r.on_hover_text(format!("{}\n\nA click opens {name}", item.whole)).clicked() {
            view::open(&item.file);
        }
        let (name, about) = if queued {
            ("Queued", "It waits above the message field until Claude is idle. \"Delete\" there takes it back")
        } else {
            let about = "Once Claude is idle, the Claude of the open tab reads this item, checks the documentation, the code and the history, \
                         asks you what it needs to know, and removes the item when it is resolved";
            ("Resolve", about)
        };
        let button = egui::Button::new(RichText::new(name).small()).min_size(egui::vec2(button_wide, 0.0));
        let r = ui.add_enabled(!queued, button);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !queued, format!("{name}: {}", item.title)));
        r.on_hover_text(about).on_disabled_hover_text(about).clicked()
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_becomes_a_short_title() {
        for (text, short) in [
            (
                "**The rattle never fades (found 2026-01-02, not heard):** `Update` turns it off",
                "The rattle never fades",
            ),
            ("[ ] **Bots walk through lava.** In a long run", "Bots walk through lava"),
            ("2026-01-02 (evening) the guide is sent", "The guide is sent"),
            ("Vein and stat balancing.", "Vein and stat balancing"),
            ("No test yet: a new skin (needs a tool), and more", "No test yet: a new skin, and more"),
            ("**Lamps**: are they bright enough?", "Lamps: are they bright enough"),
            ("**User, 2026-01-02: \"Make it faster\"**", "Make it faster"),
            ("See [the plan](docs/plan.md) for `a.rs`, because it is long", "See the plan for a.rs"),
            (
                "A crawl up a tube that is long and dark stalls while the body still climbs up to the end",
                "A crawl up a tube that is long and dark stalls",
            ),
        ] {
            assert_eq!(title(text).as_deref(), Some(short));
        }
        for done in
            ["[x] a box", "~~old~~ gone", "**Fixed 2026-01-02:** it", "Done: all", "**The split DONE 2026-01-02:** it"]
        {
            assert_eq!(title(done), None, "{done}");
        }
    }

    fn put(root: &Path, name: &str, text: &str) {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn told(groups: &[Group]) -> Vec<String> {
        let part = |g: &Group, p: &(String, Vec<Item>)| {
            let items: Vec<&str> = p.1.iter().map(|i| i.title.as_str()).collect();
            format!("{}/{}: {}", g.name, p.0, items.join(", "))
        };
        groups.iter().flat_map(|g| g.parts.iter().map(move |p| part(g, p))).collect()
    }

    #[test]
    fn one_file_is_grouped_by_its_headings_and_several_by_area() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(read(root, &[]).is_empty());
        put(root, "PLAN.md", "# Plan\n- a rule\n## Light\n- [x] Sun\n- [ ] Lamps\n");
        assert_eq!(told(&read(root, &[])), ["Light/: Lamps"], "without a TODO file the open boxes");
        let text = "# TODOs\n- First\n## Bugs\n- **A long point\n  over two lines:** more\n  - a detail\n```\n- code\n```\n## Done\n- Old\n\
                    ## Later (user)\n1. Third\n## Bugs\n- Fourth\n";
        put(root, "tool/TODOs.md", text);
        put(root, "node_modules/x/TODO.md", "- Not ours\n");
        put(root, "todos_old.md", "- Not one\n");
        let all = read(root, &[]);
        assert_eq!(told(&all), ["General/: First", "Bugs/: A long point over two lines, Fourth", "Later/: Third"]);
        put(root, "Docs/TODOs/NPCTestTodo.md", "## Bugs\n- Lava\n");
        put(root, "Docs/TODOs/README.md", "- Not one\n");
        assert_eq!(told(&read(root, &[]))[3..], ["NPC Test/Bugs: Lava"]);
    }

    #[test]
    fn a_file_of_open_issues_counts_as_a_todo_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        put(root, "Docs/PLAN.md", "- [ ] A box in a plan\n");
        put(
            root,
            "Docs/OpenIssues.md",
            "# Open Issues\n## Bugs\n- [ ] **TODO: fix the lamp** (user)\n- [x] Old\n- No box\n",
        );
        put(root, "Docs/Archive/OpenIssues.md", "- Long gone\n");
        put(root, "Docs/Issues.md", "- Not one\n");
        assert_eq!(told(&read(root, &[])), ["Bugs/: Fix the lamp, No box"]);
        put(root, "Docs/TODOs/ToolTODOs.md", "- A tool\n");
        put(root, "sound/sound-open-issues.md", "- Too loud\n");
        assert_eq!(
            told(&read(root, &[])),
            ["Open Issues/Bugs: Fix the lamp, No box", "sound open issues/: Too loud", "Tool/: A tool"]
        );
    }

    #[test]
    fn copies_of_a_repository_share_the_newest_of_each_file() {
        let dir = tempfile::tempdir().unwrap();
        let [one, two, other] = ["one", "two", "other"].map(|n| dir.path().join(n));
        for (root, url) in [(&one, "a"), (&two, "a"), (&other, "b")] {
            put(
                root,
                ".git/config",
                &format!("[core]\n[remote \"origin\"]\n\turl = https://x/{url}\n[branch \"m\"]\n"),
            );
        }
        put(&one, "game/ATodo.md", "- Old\n");
        put(&one, "game/BTodo.md", "- Mine\n");
        put(&two, "game/ATodo.md", "- New\n");
        put(&other, "game/CTodo.md", "- Not ours\n");
        let past = SystemTime::now() - Duration::from_secs(100);
        fs::File::options().write(true).open(one.join("game/ATodo.md")).unwrap().set_modified(past).unwrap();
        let open = [&one, &two, &other].map(|r| r.join("game"));
        assert_eq!(told(&read(&open[0], &open)), ["A/: New", "B/: Mine"]);
        assert_eq!(read(&open[0], &open), read(&open[1], &open), "one list");
        assert_eq!(told(&read(&open[2], &open)), ["General/: Not ours"]);
        // A worktree belongs to its main one; Mercurial goes by the first change.
        put(dir.path(), "tree/.git", &format!("gitdir: {}", one.join(".git/worktrees/tree").display()));
        assert_eq!(place(&dir.path().join("tree")), place(&one));
        for hg in ["h1", "h2"] {
            put(dir.path(), &format!("{hg}/.hg/store/00changelog.i"), &"x".repeat(60));
        }
        assert!(place(&dir.path().join("h1")).is_some_and(|p| Some(p) == place(&dir.path().join("h2"))));
    }

    /// Of the owner's own project: `HUD_TODOS=<folders with ;> cargo test real_todos -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads a real project"]
    fn real_todos() {
        let open: Vec<PathBuf> = std::env::var("HUD_TODOS").unwrap().split(';').map(PathBuf::from).collect();
        for cwd in &open {
            let start = std::time::Instant::now();
            let all = read(cwd, &open);
            println!(
                "== {} groups, {} items, {:?}",
                all.len(),
                all.iter().map(Group::count).sum::<usize>(),
                start.elapsed()
            );
            told(&all).iter().for_each(|t| println!("{t}"));
        }
    }
}
