//! Claude's `code` tool, for Unreal projects: definitions, declarations and uses by name, instead of searching and reading files.

mod cpp;
mod engine;

use cpp::{Item, Kind, Parsed, is_word};
use engine::Engine;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write,
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Characters in one answer, about 8,000 tokens.
const MOST: usize = 30_000;
const LINES: usize = 300;
/// The big classes of the engine are mostly not wanted whole.
const ENGINE_LINES: usize = 150;
const USES: usize = 60;
const FEW: usize = 8;
/// Shorter pieces are not worth a second question.
const REPEAT: usize = 600;

pub const USE: &str = " This is an Unreal project: for C++ use `code` in place of grep and Read. Ask for all the names you \
    need in one call. Before the first Edit of a file, Read one line of it.";

pub fn tool() -> Value {
    json!({
        "name": "code",
        "description": "Unreal C++ by name, from the project or else the engine: whole functions with their declaration, classes \
            without the function bodies. Names: `Func`, `UClass::Func`, `UClass`, `UClass::*Speed*` (lists members), `File.cpp` \
            (outline), `File.cpp:120` (the function there), `File.cpp:120-160`.",
        "annotations": {"readOnlyHint": true},
        "inputSchema": {"type": "object", "required": ["names"], "properties": {
            "names": {"type": "array", "items": {"type": "string"}},
            "uses": {"type": "boolean", "description": "Where the project uses them, in place of their code"},
            "body": {"type": "boolean", "description": "Engine functions with their body"},
            "again": {"type": "boolean", "description": "Also what this tool has shown before"}
        }}
    })
}

/// A file and which of its items.
type Hit = (PathBuf, usize);

struct File {
    stamp: (Option<SystemTime>, u64),
    src: String,
    parsed: Parsed,
}

impl File {
    fn read(path: &Path) -> io::Result<Self> {
        let stamp = stamp(path)?;
        let src = read(path)?;
        Ok(Self { stamp, parsed: cpp::parse(&src), src })
    }

    fn line(&self, at: usize) -> usize {
        self.src.as_bytes()[..at.min(self.src.len())].iter().filter(|b| **b == b'\n').count() + 1
    }

    /// With the comment above it.
    fn from(&self, item: &Item) -> usize {
        let line_start = |at: usize| self.src[..at].rfind('\n').map_or(0, |n| n + 1);
        let mut start = line_start(item.start);
        if !self.src[start..item.start].trim().is_empty() {
            return item.start;
        }
        while start > 0 {
            let above = line_start(start - 1);
            let text = self.src[above..start].trim();
            let code = self.parsed.mask[above..start].iter().any(|b| !b.is_ascii_whitespace());
            if text.is_empty() || code || text.starts_with('#') || text.ends_with('\\') {
                break;
            }
            start = above;
        }
        start
    }

    /// In a class the bodies of its functions are left out, and with `brief` also that of a function.
    fn text(&self, item: &Item, brief: bool) -> String {
        let from = self.from(item);
        let mut out = String::new();
        let mut at = from;
        if item.kind == Kind::Type || brief {
            for i in &self.parsed.items {
                let Some((open, close)) = i.body.filter(|_| i.kind == Kind::Function) else { continue };
                if open >= at && close <= item.end && self.src[open..close].contains('\n') {
                    out.push_str(self.src[at..open].trim_end());
                    out.push_str(" {...}");
                    at = close;
                }
            }
        }
        out.push_str(&self.src[at..item.end]);
        dedent(&out)
    }

    /// On one line, without macros in front and body.
    fn head(&self, item: &Item) -> String {
        let end = item.body.map_or(item.end, |b| b.0);
        let text = self.src[item.start..end].split_whitespace().collect::<Vec<_>>().join(" ");
        cut(&text, 200)
    }

    /// The innermost function or class around a place.
    fn around(&self, at: usize) -> Option<&Item> {
        let holds = |i: &&Item| i.start <= at && at < i.end && matches!(i.kind, Kind::Function | Kind::Type);
        self.parsed.items.iter().filter(holds).min_by_key(|i| i.end - i.start)
    }
}

pub struct Code {
    /// Files are named from here.
    root: PathBuf,
    places: Vec<PathBuf>,
    engine: Option<Engine>,
    files: BTreeMap<PathBuf, File>,
    /// Headers of the engine that were needed.
    foreign: HashMap<PathBuf, File>,
    /// What Claude has seen, by place and name.
    shown: HashMap<String, u64>,
}

impl Code {
    /// For a folder with a `.uproject`, in it, above it or up to two folders below. `keep`: for the index of the engine.
    pub fn open(folder: &Path, keep: &Path) -> Option<Self> {
        let project = project(folder)?;
        let text = read(&project).unwrap_or_default();
        let set: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
        let own = set["EngineAssociation"].as_str().unwrap_or_default();
        let dir = project.parent()?;
        // A project inside the source code of an engine names none.
        let above = || dir.ancestors().find(|d| d.join("Engine/Source").is_dir()).map(Path::to_owned);
        let engine = engine::installed(own).or_else(above);
        let mut code = Self::with(dir, engine, keep);
        // So Claude can open them as they are written.
        if dir.starts_with(folder) {
            code.root = folder.to_owned();
        }
        Some(code)
    }

    pub fn with(dir: &Path, engine: Option<PathBuf>, keep: &Path) -> Self {
        Self {
            root: dir.to_owned(),
            places: vec![dir.join("Source"), dir.join("Plugins")],
            engine: engine.map(|e| Engine::new(e, keep)),
            files: BTreeMap::new(),
            foreign: HashMap::new(),
            shown: HashMap::new(),
        }
    }

    pub fn call(&mut self, args: &Value) -> Result<Value, String> {
        let list = args["names"].as_array().ok_or("names is missing")?;
        let names: Vec<&str> = list.iter().filter_map(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).collect();
        if names.is_empty() {
            return Err("names is empty".into());
        }
        let on = |key: &str| args[key].as_bool() == Some(true);
        self.refresh();
        let mut out = String::new();
        let mut left = Vec::new();
        for name in names {
            if out.len() >= MOST {
                left.push(name);
                continue;
            }
            let room = MOST - out.len();
            let mut text = if on("uses") { self.uses(name) } else { self.find(name, on("body"), on("again")) };
            if text.len() > room + 2_000 {
                let end = text.floor_char_boundary(room);
                text.truncate(text[..end].rfind('\n').unwrap_or(end));
                text.push_str("\n... cut here: ask for less\n");
            }
            out.push_str(&text);
        }
        if !left.is_empty() {
            let _ = writeln!(out, "No room left for: {}", left.join(", "));
        }
        Ok(json!({"content": [{"type": "text", "text": out.trim_end()}]}))
    }

    /// Reads what is new or changed since the last call.
    fn refresh(&mut self) {
        let mut now = Vec::new();
        for place in &self.places {
            walk(place, &["h", "hpp", "inl", "cpp"], &mut now);
        }
        let mut old = std::mem::take(&mut self.files);
        for path in now {
            let known = old.remove(&path).filter(|f| stamp(&path).is_ok_and(|s| s == f.stamp));
            if let Some(file) = known.or_else(|| File::read(&path).ok()) {
                self.files.insert(path, file);
            }
        }
    }

    fn file(&self, path: &Path) -> &File {
        self.files.get(path).or_else(|| self.foreign.get(path)).expect("only read files are named")
    }

    fn short(&self, path: &Path) -> String {
        let engine = self.engine.as_ref().and_then(|e| path.strip_prefix(&e.root).ok());
        let own = path.strip_prefix(&self.root).ok();
        own.or(engine).unwrap_or(path).to_string_lossy().replace('\\', "/")
    }

    fn learn(&mut self, paths: Vec<PathBuf>) -> Vec<PathBuf> {
        let known = |c: &mut Self, p: &PathBuf| {
            if !c.foreign.contains_key(p) {
                let Ok(file) = File::read(p) else { return false };
                c.foreign.insert(p.clone(), file);
            }
            true
        };
        paths.into_iter().filter(|p| known(self, p)).collect()
    }

    fn find(&mut self, asked: &str, body: bool, again: bool) -> String {
        if let Some((file, lines)) = place(asked) {
            return self.in_file(file, lines, again);
        }
        let (scope, name) = split(asked);
        if name.contains('*') {
            return self.list(&scope, &name);
        }
        let mut found = self.own(&scope, &name);
        let mut note = String::new();
        if found.is_empty() {
            match self.of_engine(&scope, &name) {
                Ok(f) => found = f,
                Err(e) => return format!("{asked}: not in the project; {e}\n\n"),
            }
        }
        if found.is_empty() && !scope.is_empty() {
            match self.inherited(&scope, &name) {
                Ok(Some((parent, f))) => {
                    note = format!("{asked} comes from {parent}:\n");
                    found = f;
                }
                Ok(None) => {}
                Err(e) => return format!("{asked}: not in the project; {e}\n\n"),
            }
        }
        // `FVector` is another name for `TVector<double>`.
        if found.is_empty()
            && let Some(rest) = scope.last().and_then(|c| c.strip_prefix('F'))
        {
            found = self.of_engine(&[format!("T{rest}")], &name).unwrap_or_default();
        }
        if found.is_empty() {
            let hint = if scope.is_empty() { ". Members of the engine need their class: `UClass::Name`" } else { "" };
            return format!("{asked}: not found{hint}\n\n");
        }
        if body {
            found.extend(self.engine_bodies(&found));
        }
        let mut scopes: Vec<_> = found.iter().map(|(p, n)| self.file(p).parsed.items[*n].scope.join("::")).collect();
        scopes.sort();
        scopes.dedup();
        if scopes.len() > 4 {
            let mut out = format!("{asked} is in {} classes, ask for one:\n", scopes.len());
            for (path, n) in &found {
                self.entry(&mut out, path, *n);
            }
            return out + "\n";
        }
        note + &self.show(&found, body, again)
    }

    /// Places of the project, code before declarations.
    fn own(&self, scope: &[String], name: &str) -> Vec<Hit> {
        matching(self.files.iter(), scope, name)
    }

    fn of_engine(&mut self, scope: &[String], name: &str) -> Result<Vec<Hit>, String> {
        let Some(engine) = &mut self.engine else { return Err("the engine was not found".into()) };
        let paths = engine.naming(scope.last().map_or(name, String::as_str))?;
        let paths = self.learn(paths);
        let mut found = matching(paths.iter().map(|p| (p, &self.foreign[p])), scope, name);
        // `TArray` is the one everybody means, not a helper of the same name in some namespace, nor a macro about it.
        let best = |of: &dyn Fn(&Item) -> bool, found: &mut Vec<Hit>| {
            let is = |(p, n): &Hit| of(&self.foreign[p].parsed.items[*n]);
            if found.iter().any(is) {
                found.retain(is);
            }
        };
        if scope.is_empty() {
            best(&|i| i.scope.is_empty() && i.kind != Kind::Macro, &mut found);
            best(&|i| i.kind == Kind::Type, &mut found);
        }
        Ok(found)
    }

    /// From the parents of the class, upwards.
    fn inherited(&mut self, scope: &[String], name: &str) -> Result<Option<(String, Vec<Hit>)>, String> {
        let mut next = vec![scope.last().cloned().unwrap_or_default()];
        for _ in 0..40 {
            if next.is_empty() {
                break;
            }
            let class = next.remove(0);
            let mut places = self.own(&[], &class);
            if places.is_empty() {
                places = self.of_engine(&[], &class)?;
            }
            let mut parents: Vec<String> = Vec::new();
            for (p, n) in &places {
                parents.extend(self.file(p).parsed.items[*n].parents.iter().cloned());
            }
            for parent in parents {
                let last = parent.rsplit("::").next().unwrap_or(&parent).to_owned();
                let of = [last.clone()];
                let mut found = self.own(&of, name);
                if found.is_empty() {
                    found = self.of_engine(&of, name)?;
                }
                if !found.is_empty() {
                    return Ok(Some((last, found)));
                }
                if !next.contains(&last) {
                    next.push(last);
                }
            }
        }
        Ok(None)
    }

    /// The `.cpp` files that go with headers of the engine.
    fn engine_bodies(&mut self, found: &[Hit]) -> Vec<Hit> {
        let mut out = Vec::new();
        for (path, n) in found {
            if self.files.contains_key(path) {
                continue;
            }
            let item = &self.foreign[path].parsed.items[*n];
            if item.kind != Kind::Function || item.body.is_some() {
                continue;
            }
            let (scope, name) = (item.scope.clone(), item.name.clone());
            let Some(module) = path.ancestors().find(|d| d.ends_with("Public") || d.ends_with("Classes")) else {
                continue;
            };
            let mut files = Vec::new();
            walk(&module.with_file_name("Private"), &["cpp"], &mut files);
            files.retain(|f| f.file_stem() == path.file_stem());
            let files = self.learn(files);
            for hit in matching(files.iter().map(|p| (p, &self.foreign[p])), &scope, &name) {
                if !out.contains(&hit) {
                    out.push(hit);
                }
            }
        }
        out
    }

    fn show(&mut self, found: &[Hit], body: bool, again: bool) -> String {
        let mut out = String::new();
        for (path, n) in found {
            let file = self.file(path);
            let item = &file.parsed.items[*n];
            let first = file.line(file.from(item));
            let own = self.files.contains_key(path);
            let text = file.text(item, !own && !body);
            let most = if own { LINES } else { ENGINE_LINES };
            let place = format!("{}:{first}", self.short(path));
            let key = format!("{}|{}|{}", path.display(), item.scope.join("::"), file.head(item));
            out.push_str(&self.piece(key, &place, &text, most, again));
        }
        out
    }

    /// A headline and the text, or only that nothing changed.
    fn piece(&mut self, key: String, place: &str, text: &str, most: usize, again: bool) -> String {
        let seen = self.shown.insert(key, hash(text.as_bytes())) == Some(hash(text.as_bytes()));
        if seen && !again && text.len() > REPEAT {
            return format!("== {place}\nshown before, unchanged (`again` shows it)\n\n");
        }
        let count = text.lines().count();
        if count <= most {
            return format!("== {place}\n{text}\n\n");
        }
        let start: Vec<_> = text.lines().take(most).collect();
        format!(
            "== {place}\n{}\n... {} more lines: ask for File:from-to, or Class::*part of a name*\n\n",
            start.join("\n"),
            count - most
        )
    }

    fn entry(&self, out: &mut String, path: &Path, n: usize) {
        let file = self.file(path);
        let item = &file.parsed.items[n];
        let _ = writeln!(out, "{}:{} {}", self.short(path), file.line(item.start), file.head(item));
    }

    fn list(&mut self, scope: &[String], pattern: &str) -> String {
        let mut paths: Vec<PathBuf> = self.files.keys().cloned().collect();
        if let Some(class) = scope.last()
            && self.own(&[], class).is_empty()
        {
            match self.engine.as_mut().map(|e| e.naming(class)) {
                Some(Ok(p)) => paths = self.learn(p),
                Some(Err(e)) => return format!("{pattern}: {e}\n\n"),
                None => {}
            }
        }
        let (mut out, mut count) = (String::new(), 0);
        for path in &paths {
            let file = self.file(path);
            for (n, item) in file.parsed.items.iter().enumerate() {
                if item.scope.ends_with(scope) && fits(pattern, &item.name) {
                    count += 1;
                    if count <= USES {
                        self.entry(&mut out, path, n);
                    }
                }
            }
        }
        match count {
            0 => format!("{pattern}: nothing fits\n\n"),
            n if n > USES => format!("{out}... {} more\n\n", n - USES),
            _ => out + "\n",
        }
    }

    fn in_file(&mut self, name: &str, lines: Option<(usize, usize)>, again: bool) -> String {
        let end = name.replace('\\', "/").to_lowercase();
        let ends = |p: &PathBuf| {
            let p = p.to_string_lossy().replace('\\', "/").to_lowercase();
            p == end || p.ends_with(&format!("/{end}"))
        };
        let mut paths: Vec<PathBuf> = self.files.keys().filter(|p| ends(p)).cloned().collect();
        if paths.is_empty() {
            let direct = self.engine.as_ref().map(|e| e.root.join(name)).filter(|p| p.is_file());
            let found = match (direct, &mut self.engine) {
                (Some(p), _) => vec![p],
                (None, Some(engine)) => match engine.called(name) {
                    Ok(p) => p,
                    Err(e) => return format!("{name}: not in the project; {e}\n\n"),
                },
                _ => Vec::new(),
            };
            paths = self.learn(found);
        }
        let mut out = String::new();
        for path in &paths {
            let file = self.file(path);
            let starts: Vec<usize> =
                std::iter::once(0).chain(file.src.match_indices('\n').map(|(n, _)| n + 1)).collect();
            let place = self.short(path);
            match lines {
                None => {
                    let _ = writeln!(out, "== {place}, {} lines", file.src.lines().count());
                    let mut last = 0;
                    for (n, item) in file.parsed.items.iter().enumerate() {
                        // What a class holds is in the class; code outside of it is what a source file is about.
                        if item.start >= last && item.kind != Kind::Macro {
                            let _ = writeln!(
                                out,
                                "{} {}",
                                file.line(item.start),
                                cut(&file.head(&file.parsed.items[n]), 140)
                            );
                            last = item.end;
                        }
                    }
                    out.push('\n');
                }
                Some((from, to)) => {
                    let Some(at) = starts.get(from.max(1) - 1).copied() else {
                        let _ = writeln!(out, "{place} has only {} lines\n", file.src.lines().count());
                        continue;
                    };
                    let line = &file.src[at..];
                    let inner = at + (line.len() - line.trim_start().len());
                    let around = if from == to { file.around(inner) } else { None };
                    if let Some(item) = around {
                        let n = file.parsed.items.iter().position(|i| std::ptr::eq(i, item)).expect("from this list");
                        out.push_str(&self.show(&[(path.clone(), n)], true, again));
                        continue;
                    }
                    let (from, to) = if from == to { (from.saturating_sub(5), to + 5) } else { (from, to) };
                    let from = from.max(1);
                    let end = starts.get(to).copied().unwrap_or(file.src.len());
                    let text = dedent(file.src[starts[from - 1]..end.max(at)].trim_end());
                    let headline = format!("{place}:{from}");
                    let key = format!("{headline}-{to}");
                    out.push_str(&self.piece(key, &headline, &text, LINES, again));
                }
            }
        }
        if out.is_empty() { format!("{name}: no such file\n\n") } else { out }
    }

    fn uses(&self, asked: &str) -> String {
        // A few come with the lines after them, which mostly answer the next question.
        let (few, count) = self.uses_with(asked, 3);
        if count <= FEW { few } else { self.uses_with(asked, 1).0 }
    }

    fn uses_with(&self, asked: &str, lines: usize) -> (String, usize) {
        let (_, name) = split(asked);
        let (mut out, mut count) = (String::new(), 0);
        for (path, file) in &self.files {
            let mask = &file.parsed.mask;
            let (mut last, mut named) = (0, false);
            for at in words(mask, name.as_bytes()) {
                let own = |i: &Item| {
                    i.name == name && i.start <= at && at < i.body.map_or(i.end, |b| b.0) && i.kind != Kind::Type
                };
                let from = file.src[..at].rfind('\n').map_or(0, |n| n + 1);
                if (from == last && named) || file.parsed.items.iter().any(own) {
                    continue;
                }
                last = from;
                count += 1;
                if count > USES {
                    continue;
                }
                if !named {
                    let _ = writeln!(out, "{}", self.short(path));
                    named = true;
                }
                let around =
                    file.around(at).map(|i| i.scope.iter().chain([&i.name]).cloned().collect::<Vec<_>>().join("::"));
                let mut text = file.src[from..].lines();
                let first = text.next().unwrap_or_default();
                let _ = writeln!(out, "  {} {}: {}", file.line(at), around.unwrap_or_default(), cut(first.trim(), 160));
                let indent = first.len() - first.trim_start().len();
                for more in text.take(lines - 1).take_while(|l| !l.starts_with('}')) {
                    let more = more.get(indent..).filter(|_| more[..indent].trim().is_empty()).unwrap_or(more.trim());
                    let _ = writeln!(out, "      {}", cut(more.trim_end(), 160));
                }
            }
        }
        let more = if count > USES { format!("... {} more\n", count - USES) } else { String::new() };
        let what = if asked == name { String::new() } else { format!(" (every `{name}`, whatever its class)") };
        (format!("== {count} uses of {name}{what}\n{out}{more}\n"), count)
    }
}

fn matching<'a>(files: impl Iterator<Item = (&'a PathBuf, &'a File)>, scope: &[String], name: &str) -> Vec<Hit> {
    let mut found = Vec::new();
    for (path, file) in files {
        for (n, i) in file.parsed.items.iter().enumerate() {
            // A constructor has the name of its class, which shows it.
            let twin = scope.is_empty() && i.kind == Kind::Function && i.scope.last() == Some(&i.name);
            if i.name == name && i.scope.ends_with(scope) && !twin {
                found.push((i.body.is_none(), path.clone(), n));
            }
        }
    }
    found.sort_by_key(|(declared, _, _)| *declared);
    found.into_iter().map(|(_, p, n)| (p, n)).collect()
}

fn split(asked: &str) -> (Vec<String>, String) {
    let asked = asked.split('(').next().unwrap_or(asked).trim();
    let mut parts: Vec<String> = asked.split("::").map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect();
    let name = parts.pop().unwrap_or_default();
    (parts, name)
}

/// `File.cpp`, `File.cpp:12` or `File.cpp:12-30`.
fn place(asked: &str) -> Option<(&str, Option<(usize, usize)>)> {
    let is_file = |f: &str| [".h", ".hpp", ".inl", ".cpp"].iter().any(|e| f.to_lowercase().ends_with(e));
    if is_file(asked) {
        return Some((asked, None));
    }
    let (file, lines) = asked.rsplit_once(':').filter(|(f, _)| is_file(f))?;
    let (from, to) = lines.split_once('-').unwrap_or((lines, lines));
    let (from, to) = (from.trim().parse().ok()?, to.trim().parse().ok()?);
    (from <= to).then_some((file, Some((from, to))))
}

fn fits(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_lowercase(), name.to_lowercase());
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if name.len() < first.len() + last.len() || !name.starts_with(first) || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    parts[1..parts.len() - 1].iter().all(|p| match rest.find(p) {
        Some(at) => {
            rest = &rest[at + p.len()..];
            true
        }
        None => false,
    })
}

fn words<'a>(mask: &'a [u8], name: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let edge = |at: Option<usize>| at.and_then(|n| mask.get(n)).is_none_or(|b| !is_word(*b));
    // The mask has whole characters or none.
    let text = std::str::from_utf8(mask).unwrap_or_default();
    let name = std::str::from_utf8(name).unwrap_or_default();
    let hits = text.match_indices(name).map(|(at, _)| at).filter(move |_| !name.is_empty());
    hits.filter(move |at| edge(at.checked_sub(1)) && edge(Some(at + name.len())))
}

fn dedent(text: &str) -> String {
    let text = text.replace('\r', "");
    let indent = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
    let least = text.lines().filter(|l| !l.trim().is_empty()).map(indent).min().unwrap_or(0);
    text.lines().map(|l| l.get(least..).unwrap_or("").trim_end()).collect::<Vec<_>>().join("\n")
}

fn cut(text: &str, most: usize) -> String {
    if text.len() <= most { text.to_owned() } else { format!("{}...", &text[..text.floor_char_boundary(most)]) }
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

fn stamp(path: &Path) -> io::Result<(Option<SystemTime>, u64)> {
    let m = fs::metadata(path)?;
    Ok((m.modified().ok(), m.len()))
}

fn read(path: &Path) -> io::Result<String> {
    let text = match String::from_utf8(fs::read(path)?) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    // The engine writes FString once for several kinds of letters.
    let string = path.ends_with("UnrealString.h.inl");
    Ok(if string { text.replace("UE_STRING_CLASS", "FString") } else { text })
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten();
    // Links are left out: `file_type` does not follow them.
    let mut found: Vec<_> = all.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    found.sort();
    found
}

fn walk(dir: &Path, endings: &[&str], out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        if kind.is_dir() {
            let name = e.file_name();
            let skip = ["Intermediate", "Binaries", "Content", "ThirdParty", "Saved", "Resources", "Shaders"];
            if !skip.iter().any(|s| name.eq_ignore_ascii_case(s)) {
                walk(&path, endings, out);
            }
        } else if path.extension().is_some_and(|x| endings.iter().any(|w| x.eq_ignore_ascii_case(w))) {
            out.push(path);
        }
    }
}

fn project(folder: &Path) -> Option<PathBuf> {
    let here = |dir: &Path| {
        let files = fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
        files.filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("uproject"))).min()
    };
    let below =
        || folders(folder).into_iter().find_map(|d| here(&d).or_else(|| folders(&d).iter().find_map(|d| here(d))));
    folder.ancestors().find_map(here).or_else(below)
}
