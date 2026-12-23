//! Decides which Claude version the app runs: our own copy of the newest one that passed the [`check`].

use crate::{Installed, check::check, installed, session::CREATE_NO_WINDOW};
use serde_json::{Value, json};
use std::{
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// Our copy of the last version that passed.
    pub good: Option<Installed>,
    /// The newest installed version, if it failed, and why.
    pub refused: Option<(Installed, String)>,
    /// The check could not decide (no network, limit reached, ...). Worth another try later.
    pub unclear: Option<String>,
}

pub struct Updater {
    /// Where Claude puts its versions.
    pub versions: PathBuf,
    /// Our own folder: `good/<version>`, `check/<version>` while it is tried out, `failed.json`.
    pub home: PathBuf,
    pub patience: Duration,
}

impl Updater {
    pub fn of_this_user() -> Option<Updater> {
        Some(Updater {
            versions: std::env::home_dir()?.join(".local/share/claude/versions"),
            home: PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("claude-hud"),
            patience: Duration::from_secs(120),
        })
    }

    /// What earlier checks found. Quick, starts nothing.
    pub fn known(&self) -> State {
        let good = installed(&self.home.join("good")).pop();
        let refused = self.newer_than(&good).into_iter().next().and_then(|v| {
            let why = self.failed(&v)?;
            Some((v, why))
        });
        State { good, refused, unclear: None }
    }

    /// Checks the versions that are newer than ours. Takes a while and a little Haiku, but only if there is a new one.
    pub fn look(&self) -> State {
        let good = self.known().good;
        let mut doubts = Vec::new();
        let mut adopted = false;
        let mut unclear = None;
        for v in self.newer_than(&good) {
            if self.failed(&v).is_some() {
                continue;
            }
            match self.examine(&v) {
                Ok(Ok(())) => {
                    adopted = true;
                    break;
                }
                Ok(Err(why)) => doubts.push((v, why)),
                Err(e) => {
                    unclear = Some(format!("no copy could be made: {e}"));
                    break;
                }
            }
        }
        // Blame a version only if another one passes now. Else it is the network, the login or the plan's limit.
        if let Some((_, why)) = doubts.first() {
            if adopted || good.is_some_and(|g| self.try_out(&g.exe).is_ok()) {
                self.remember(&doubts);
            } else {
                unclear = Some(why.clone());
            }
        }
        State { unclear, ..self.known() }
    }

    /// Lets Claude update itself. It installs next to the old versions, so nothing that runs is touched.
    pub fn update(&self) -> io::Result<()> {
        let own = std::env::home_dir().map(|h| h.join(".local/bin/claude.exe")).filter(|p| p.is_file());
        let exe = own.or_else(|| installed(&self.versions).pop().map(|v| v.exe));
        let exe = exe.ok_or_else(|| io::Error::other("Claude is not installed"))?;
        let out = Command::new(exe).arg("update").creation_flags(CREATE_NO_WINDOW).output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(String::from_utf8_lossy(&out.stderr).into_owned()))
        }
    }

    /// Newest first.
    fn newer_than(&self, good: &Option<Installed>) -> Vec<Installed> {
        let mut found = installed(&self.versions);
        found.retain(|v| good.as_ref().is_none_or(|g| v.version > g.version));
        found.reverse();
        found
    }

    /// Tries out our copy, not the original, so what passed is exactly what runs later.
    fn examine(&self, v: &Installed) -> io::Result<Result<(), String>> {
        let name = v.exe.file_name().unwrap_or_default();
        let (trial, good) = (self.home.join("check"), self.home.join("good"));
        fs::create_dir_all(&trial)?;
        fs::create_dir_all(&good)?;
        // Another window may be at it too.
        let copy = tempdir_in(&trial)?;
        let exe = copy.join(name);
        let result = fs::copy(&v.exe, &exe).map(|_| self.try_out(&exe)).and_then(|passed| {
            let to = good.join(name);
            if passed.is_ok() && !to.exists() {
                fs::rename(&exe, &to)?;
            }
            Ok(passed)
        });
        let _ = fs::remove_dir_all(copy);
        if let Ok(Ok(())) = result {
            // A version that still runs can't be deleted; the next update gets it.
            for old in installed(&good).iter().filter(|o| o.version < v.version) {
                let _ = fs::remove_file(&old.exe);
            }
        }
        result
    }

    /// Haiku may do something else than asked, so a failure gets a second try.
    fn try_out(&self, exe: &Path) -> Result<(), String> {
        let once = || {
            let dir = tempdir_in(&std::env::temp_dir()).map_err(|e| format!("no folder to try it in: {e}"))?;
            let result = check(exe, &dir, self.patience);
            let _ = fs::remove_dir_all(dir);
            result
        };
        once().or_else(|_| once())
    }

    fn failures(&self) -> Value {
        let read = fs::read(self.home.join("failed.json")).ok();
        let v: Value = read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // A new Claude HUD may get along with it.
        if v["app"] == env!("CARGO_PKG_VERSION") { v } else { json!({"app": env!("CARGO_PKG_VERSION")}) }
    }

    fn failed(&self, v: &Installed) -> Option<String> {
        let f = &self.failures()[dotted(v.version)];
        // Another size: it was still being installed the last time.
        (f["size"] == size(&v.exe)).then(|| f["why"].as_str().unwrap_or("it failed the check").to_owned())
    }

    fn remember(&self, failed: &[(Installed, String)]) {
        let mut all = self.failures();
        for (v, why) in failed {
            all[dotted(v.version)] = json!({"size": size(&v.exe), "why": why});
        }
        let _ = fs::write(self.home.join("failed.json"), all.to_string());
    }
}

pub fn dotted(v: [u32; 3]) -> String {
    v.map(|n| n.to_string()).join(".")
}

fn size(exe: &Path) -> u64 {
    exe.metadata().map_or(0, |m| m.len())
}

fn tempdir_in(parent: &Path) -> io::Result<PathBuf> {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
    let dir = parent.join(format!("claude-hud-{}-{now}", std::process::id()));
    fs::create_dir(&dir)?;
    Ok(dir)
}

#[test]
fn dotted_and_back() {
    assert_eq!(crate::parse_version(&dotted([2, 1, 357])), Some([2, 1, 357]));
}
