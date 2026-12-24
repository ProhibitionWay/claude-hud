//! Which header of the engine names what. Read once per engine version, then kept in a file.

use super::cpp::{self, Kind};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Change it when the index would come out different.
const VERSION: u32 = 3;
/// A call that takes longer than this looks broken.
const WAIT: Duration = Duration::from_secs(45);

pub struct Engine {
    pub root: PathBuf,
    file: PathBuf,
    /// A line per header: its path, a tab, then the names, each between two spaces.
    index: Option<String>,
    making: Option<JoinHandle<io::Result<String>>>,
}

impl Engine {
    /// `root` holds `Engine/`; the index goes to the folder `keep`.
    pub fn new(root: PathBuf, keep: &Path) -> Self {
        let version = fs::read(root.join("Engine/Build/Build.version")).unwrap_or_default();
        let key = super::hash(&[root.to_string_lossy().as_bytes(), &version, &VERSION.to_le_bytes()].concat());
        Self { file: keep.join(format!("unreal-{key:016x}.txt")), root, index: None, making: None }
    }

    fn index(&mut self) -> Result<&str, String> {
        if self.index.is_none() {
            self.index = match fs::read_to_string(&self.file) {
                Ok(text) => Some(text),
                Err(_) => Some(self.wait()?),
            };
        }
        Ok(self.index.as_deref().expect("just set"))
    }

    fn wait(&mut self) -> Result<String, String> {
        let making = self.making.get_or_insert_with(|| {
            let (root, file) = (self.root.clone(), self.file.clone());
            std::thread::spawn(move || make(&root, &file))
        });
        let start = Instant::now();
        while !making.is_finished() {
            if start.elapsed() > WAIT {
                return Err(
                    "the index of the engine is still being made (only the first time): ask again in a minute".into()
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let made = self.making.take().expect("just there").join();
        made.map_err(|_| "the index of the engine failed".to_owned())?.map_err(|e| format!("index of the engine: {e}"))
    }

    /// The headers that name it, at most 12.
    pub fn naming(&mut self, name: &str) -> Result<Vec<PathBuf>, String> {
        let root = self.root.clone();
        let index = self.index()?;
        let mut found: Vec<&str> = Vec::new();
        for (at, _) in index.match_indices(&format!(" {name} ")) {
            let line = &index[index[..at].rfind('\n').map_or(0, |n| n + 1)..at];
            let path = line.split('\t').next().unwrap_or(line);
            if !found.contains(&path) {
                found.push(path);
            }
        }
        // The engine itself before its plugins, Windows before other systems.
        let other = ["/Android/", "/IOS/", "/Mac/", "/Linux/", "/Unix/", "/Apple/"];
        found.sort_by_key(|p| (other.iter().any(|o| p.contains(o)), p.contains("/Plugins/"), !p.contains("/Core")));
        Ok(found.into_iter().take(12).map(|p| root.join(p)).collect())
    }

    /// The headers with this file name, or the end of this path.
    pub fn called(&mut self, file: &str) -> Result<Vec<PathBuf>, String> {
        let root = self.root.clone();
        let end = format!("/{}", file.replace('\\', "/").to_lowercase());
        let paths = self.index()?.lines().filter_map(|l| l.split('\t').next());
        Ok(paths.filter(|p| p.to_lowercase().ends_with(&end)).take(4).map(|p| root.join(p)).collect())
    }
}

fn make(root: &Path, file: &Path) -> io::Result<String> {
    let engine = root.join("Engine");
    let mut parts = Vec::new();
    for top in ["Source/Runtime", "Source/Editor", "Source/Developer"] {
        parts.extend(super::folders(&engine.join(top)));
    }
    for group in super::folders(&engine.join("Plugins")) {
        parts.push(group.clone());
        // The big groups in pieces, so no thread is left with all of them.
        let inner = super::folders(&group);
        if !inner.iter().any(|d| d.ends_with("Source")) && !inner.is_empty() {
            parts.pop();
            parts.extend(inner);
        }
    }
    if parts.is_empty() {
        return Err(io::Error::other(format!("no source code in {}", engine.display())));
    }
    let (next, lines) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let threads = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(2, 8));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(part) = parts.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut headers = Vec::new();
                    super::walk(part, &["h", "inl"], &mut headers);
                    let made: Vec<String> = headers.iter().filter_map(|h| line(root, h)).collect();
                    lines.lock().expect("no panic holds it").extend(made);
                }
            });
        }
    });
    let mut lines = lines.into_inner().expect("no panic held it");
    lines.sort();
    let text = lines.concat();
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    // Two sessions can do this at once.
    let part = file.with_extension(format!("{}.part", std::process::id()));
    fs::write(&part, &text)?;
    fs::rename(&part, file)?;
    Ok(text)
}

fn line(root: &Path, header: &Path) -> Option<String> {
    let src = super::read(header).ok()?;
    let mut names = BTreeSet::new();
    let parsed = cpp::parse(&src);
    for i in &parsed.items {
        let inside = i.scope.last().is_some_and(|s| parsed.items.iter().any(|t| t.kind == Kind::Type && t.name == *s));
        if !inside && i.kind != Kind::Variable && !i.name.starts_with("operator") {
            names.insert(i.name.as_str());
        }
    }
    let path = header.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
    let names: Vec<_> = names.into_iter().collect();
    Some(format!("{path}\t {} \n", names.join("  ")))
}

/// Where the engine of a project is: `EngineAssociation` in its `.uproject`.
pub fn installed(association: &str) -> Option<PathBuf> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let builds = r"Software\Epic Games\Unreal Engine\Builds";
    let own = format!(r"SOFTWARE\EpicGames\Unreal Engine\{association}");
    let found = text(HKEY_CURRENT_USER, builds, association)
        .or_else(|| text(HKEY_LOCAL_MACHINE, &own, "InstalledDirectory"))
        .map(PathBuf::from);
    found.filter(|p| !association.is_empty() && p.join("Engine/Source").is_dir())
}

fn text(root: windows::Win32::System::Registry::HKEY, key: &str, name: &str) -> Option<String> {
    use windows::{Win32::System::Registry::*, core::HSTRING};
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    // SAFETY: the buffer is as long as `size` says and outlives the call.
    let done = unsafe {
        RegGetValueW(root, &key, &name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
    };
    done.ok().ok()?;
    let end = buffer.iter().position(|c| *c == 0)?;
    String::from_utf16(&buffer[..end]).ok()
}
