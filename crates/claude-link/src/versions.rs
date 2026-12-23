//! Finds the Claude versions on this computer. They sit side by side as `~/.local/share/claude/versions/<version>`.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Installed {
    pub version: [u32; 3],
    pub exe: PathBuf,
}

/// "2.1.357" -> [2, 1, 357]. Anything else (temp files, half downloads) is `None`.
pub fn parse_version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.').map(|p| p.parse().ok());
    let v = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(v)
}

/// All versions in `dir`, oldest first.
pub fn installed(dir: &Path) -> Vec<Installed> {
    let mut found: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
        .filter_map(|e| Some(Installed { version: parse_version(e.file_name().to_str()?)?, exe: e.path() }))
        .collect();
    found.sort();
    found
}

/// The newest version of this user, if there is one.
pub fn newest() -> Option<Installed> {
    installed(&std::env::home_dir()?.join(".local/share/claude/versions")).pop()
}
