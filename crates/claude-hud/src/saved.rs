//! Whether work in a project would be lost if a fresh conversation took over now: git and Mercurial.

use std::{os::windows::process::CommandExt, path::Path, process::Command};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Changed files that are not committed, as the tool lists them. Files it does not know yet stay on the disk, and pushing is Claude's
/// call, so neither counts. Without a repo there is nothing to check.
pub fn uncommitted(cwd: &Path) -> Vec<String> {
    let Some((tool, args)) = cwd.ancestors().find_map(|d| match () {
        () if d.join(".git").exists() => {
            Some(("git", ["-c", "core.fsmonitor=false", "status", "--porcelain", "--untracked-files=no"].as_slice()))
        }
        () if d.join(".hg").is_dir() => Some(("hg", ["status", "-mard"].as_slice())),
        () => None,
    }) else {
        return Vec::new();
    };
    let mut c = Command::new(tool);
    c.args(args).current_dir(cwd).env("HGPLAIN", "1").env("GIT_OPTIONAL_LOCKS", "0").creation_flags(CREATE_NO_WINDOW);
    match c.output() {
        Ok(o) if o.status.success() => {
            String::from_utf8_lossy(&o.stdout).lines().map(|l| l.trim().to_owned()).collect()
        }
        Ok(o) => vec![format!("{tool} could not tell: {}", String::from_utf8_lossy(&o.stderr).trim())],
        Err(e) => vec![format!("{tool} did not start: {e}")],
    }
}
