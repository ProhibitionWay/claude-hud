//! Finds the Claude versions on this computer. They sit side by side as `~/.local/share/claude/versions/<version>`.

use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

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

/// The permission modes this version offers. Claude names them only in its help text; empty if that changes.
pub fn permission_modes(exe: &Path) -> Vec<String> {
    let out = Command::new(exe).arg("--help").creation_flags(crate::session::CREATE_NO_WINDOW).output();
    out.map(|o| modes_in(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// Whether somebody is signed in, as Claude says it. Nothing else of the answer is read. `None`: it did not say.
pub fn signed_in(exe: &Path) -> Option<bool> {
    let mut ask = Command::new(exe);
    ask.args(["auth", "status", "--json"]).creation_flags(crate::session::CREATE_NO_WINDOW);
    said_signed_in(&ask.output().ok()?.stdout)
}

fn said_signed_in(answer: &[u8]) -> Option<bool> {
    serde_json::from_slice::<serde_json::Value>(answer).ok()?["loggedIn"].as_bool()
}

#[test]
fn reads_whether_somebody_is_signed_in() {
    assert_eq!(said_signed_in(br#"{"loggedIn": false, "authMethod": "none"}"#), Some(false));
    assert_eq!(said_signed_in(br#"{"loggedIn": true}"#), Some(true));
    assert_eq!(said_signed_in(b"error: unknown command"), None);
    assert_eq!(said_signed_in(b"{}"), None);
}

pub(crate) fn modes_in(help: &str) -> Vec<String> {
    let choices = help
        .split_once("--permission-mode")
        .and_then(|(_, rest)| rest.split_once("(choices:"))
        .filter(|(between, _)| !between.contains(" --"))
        .and_then(|(_, rest)| rest.split_once(')'));
    let Some((choices, _)) = choices else { return Vec::new() };
    choices.split(',').map(|c| c.trim().trim_matches('"').to_owned()).filter(|c| !c.is_empty()).collect()
}

#[test]
fn reads_modes_from_help() {
    let help = "  --permission-mode <mode>   Mode to use\n    (choices: \"acceptEdits\",\n    \"plan\")\n  --print  x";
    assert_eq!(modes_in(help), ["acceptEdits", "plan"]);
    assert!(modes_in("  --permission-mode <m>  Mode\n  --other <x> (choices: \"a\")").is_empty());
    assert!(modes_in("nothing").is_empty());
}
