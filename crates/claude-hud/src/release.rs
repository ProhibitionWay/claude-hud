//! Whether a newer version of the app is released. Only for an app that was built here from its source: then `git` knows where
//! that comes from and may read it. By itself it only asks and tells; it is fetched and built when the owner clicks "Get it now!".

use crate::app;
use claude_link::{dotted, parse_version};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// It is asked when something happens in the window, but not more often than this.
const AGAIN: Duration = Duration::from_secs(600);

pub type Version = [u32; 3];

#[derive(Default)]
pub struct News {
    /// The folder of the source. `None`: nobody asks.
    pub source: Option<PathBuf>,
    /// Our exe, where the new one goes.
    own: Option<PathBuf>,
    pub getting: Getting,
    asked: Option<Instant>,
    pub latest: Option<Release>,
    /// The owner does not want to see this one, nor those before it.
    pub hidden: Option<Version>,
}

/// "Get it now!"
#[derive(Debug, Default, PartialEq)]
pub enum Getting {
    #[default]
    No,
    Busy,
    /// It is in its place: the app goes over into it.
    Done,
    /// That one could not be had, and why, in words for the owner.
    Failed(Version, String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    /// Its page on GitHub.
    pub page: Option<String>,
}

impl News {
    pub fn new(start: &app::Start) -> News {
        News {
            source: start.source.clone(),
            own: start.own.clone(),
            hidden: parse_version(&start.hidden_release),
            ..News::default()
        }
    }

    /// The folder to ask in, if it is time to.
    pub fn due(&mut self) -> Option<PathBuf> {
        if self.asked.is_some_and(|a| a.elapsed() < AGAIN) {
            return None;
        }
        let source = self.source.clone()?;
        self.asked = Some(Instant::now());
        Some(source)
    }

    /// The work of "Get it now!", for a thread of its own.
    pub fn get(&mut self, version: Version) -> Option<impl FnOnce() -> Result<(), String> + Send + 'static> {
        let source = self.source.clone().filter(|_| !matches!(self.getting, Getting::Busy | Getting::Done))?;
        let own = self.own.clone();
        self.getting = Getting::Busy;
        Some(move || get(&source, own.as_deref(), version))
    }

    /// What there is to tell.
    pub fn shown(&self) -> Option<&Release> {
        let ours = parse_version(env!("CARGO_PKG_VERSION"));
        self.latest.as_ref().filter(|r| Some(r.version) > ours && Some(r.version) > self.hidden)
    }

    pub fn written(&self) -> String {
        self.hidden.map(dotted).unwrap_or_default()
    }
}

/// The source that this exe was built from.
pub fn source(exe: &Path) -> Option<PathBuf> {
    let here = |d: &&Path| d.join(".git").exists() && d.join("crates").join("claude-hud").is_dir();
    exe.ancestors().find(here).map(Path::to_owned)
}

/// What it said, or why it failed.
fn run(source: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let mut c = Command::new(program);
    c.args(args).current_dir(source).creation_flags(CREATE_NO_WINDOW);
    // It must never ask for a password by itself.
    c.env("GIT_TERMINAL_PROMPT", "0").env("GCM_INTERACTIVE", "never").stdin(Stdio::null());
    let out = c.output().map_err(|e| format!("{program} did not start: {e}"))?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    if out.status.success() {
        return Ok(text(&out.stdout));
    }
    let all = text(&out.stderr) + &text(&out.stdout);
    let lines: Vec<&str> = all.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    Err(lines[lines.len().saturating_sub(6)..].join("\n"))
}

/// Brings the source to that release and builds it into the place of our exe (`tools/update.ps1`). The app then notices the new exe
/// as always. Nothing of the owner's is lost: with changes or commits of its own in the source it only says so.
fn get(source: &Path, own: Option<&Path>, version: Version) -> Result<(), String> {
    let git = |args: &[&str]| run(source, "git", args);
    if !git(&["status", "--porcelain", "--untracked-files=no"])?.trim().is_empty() {
        return Err(format!("There are changes in {} that are not committed.", source.display()));
    }
    let tag = format!("refs/tags/v{}", dotted(version));
    git(&["fetch", "origin", &format!("{tag}:{tag}")]).map_err(|e| format!("It could not be fetched:\n{e}"))?;
    git(&["merge", "--ff-only", &tag]).map_err(|e| format!("It does not fit onto the source here:\n{e}"))?;
    let mut args = vec!["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", "tools/update.ps1"];
    let own = own.map(|o| o.to_string_lossy());
    if let Some(own) = &own {
        args.extend(["-Exe", own]);
    }
    run(source, "pwsh", &args).map(drop).map_err(|e| format!("It could not be built:\n{e}"))
}

/// `None`: no network, or no right to read it.
pub fn latest(source: &Path) -> Option<Release> {
    let git = |args: &[&str]| run(source, "git", args).ok();
    let version = newest(&git(&["ls-remote", "--tags", "--refs", "origin"])?)?;
    let page = git(&["remote", "get-url", "origin"]).and_then(|url| page(url.trim(), version));
    Some(Release { version, page })
}

fn newest(tags: &str) -> Option<Version> {
    tags.lines().filter_map(|l| parse_version(l.split_once("refs/tags/v")?.1.trim())).max()
}

fn page(url: &str, version: Version) -> Option<String> {
    let repo = url.strip_prefix("https://github.com/")?.trim_end_matches('/').trim_end_matches(".git");
    Some(format!("https://github.com/{repo}/releases/tag/v{}", dotted(version)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_tag_counts_and_only_one_that_is_newer_is_told() {
        let tags = "a1\trefs/tags/v0.9.0\nb2\trefs/tags/v0.10.1\nc3\trefs/tags/v0.10.0\nd4\trefs/tags/try\ne5\trefs/tags/v1.0\n";
        assert_eq!(newest(tags), Some([0, 10, 1]));
        assert_eq!(newest(""), None);
        let there = Some("https://github.com/a/b/releases/tag/v0.10.1".to_owned());
        assert_eq!(page("https://github.com/a/b.git", [0, 10, 1]), there);
        assert_eq!(page("https://github.com/a/b", [0, 10, 1]), there);
        assert_eq!(page(r"D:\repo.git", [0, 10, 1]), None);

        let ours = parse_version(env!("CARGO_PKG_VERSION")).unwrap();
        let next = [ours[0], ours[1] + 1, 0];
        let told = |version, hidden| {
            News { latest: Some(Release { version, page: None }), hidden, ..News::default() }.shown().is_some()
        };
        assert!(told(next, None) && !told(ours, None) && !told([0, 0, 1], None));
        assert!(!told(next, Some(next)) && told([ours[0], ours[1] + 2, 0], Some(next)), "hidden until the next one");
    }

    #[test]
    fn it_asks_the_real_place_of_a_source_and_not_too_often() {
        let dir = tempfile::tempdir().unwrap();
        let git = |folder: &Path, args: &[&str]| {
            assert!(Command::new("git").args(args).current_dir(folder).output().unwrap().status.success(), "{args:?}");
        };
        let (theirs, ours) = (dir.path().join("theirs"), dir.path().join("ours"));
        std::fs::create_dir_all(theirs.join("crates/claude-hud")).unwrap();
        std::fs::write(theirs.join("crates/claude-hud/a"), "a").unwrap();
        git(&theirs, &["init"]);
        git(&theirs, &["add", "."]);
        git(&theirs, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-m", "x"]);
        git(dir.path(), &["clone", "theirs", "ours"]);
        assert_eq!(latest(&ours), None, "nothing released");
        // After our copy was made, so we have to ask there.
        git(&theirs, &["tag", "v7.1.0"]);
        assert_eq!(latest(&ours), Some(Release { version: [7, 1, 0], page: None }));
        let known = Command::new("git").arg("tag").current_dir(&ours).output().unwrap().stdout;
        assert!(known.is_empty(), "and nothing was fetched");

        assert_eq!(source(&ours.join("target/release/claude-hud.exe")), Some(ours.clone()));
        assert_eq!(source(Path::new(r"C:\Windows\explorer.exe")), None);
        let mut news = News { source: Some(ours.clone()), ..News::default() };
        assert_eq!((news.due(), news.due()), (Some(ours), None));
        assert_eq!(News::default().due(), None);
    }

    #[test]
    fn a_release_is_brought_in_and_built_but_never_over_own_work() {
        let dir = tempfile::tempdir().unwrap();
        let git = |folder: &Path, args: &[&str]| {
            let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let out = Command::new("git").args(who).args(args).current_dir(folder).output().unwrap();
            assert!(out.status.success(), "{args:?}");
        };
        let (theirs, ours, exe) = (dir.path().join("theirs"), dir.path().join("ours"), dir.path().join("my app.exe"));
        let write = |text: &str| {
            std::fs::create_dir_all(theirs.join("tools")).unwrap();
            std::fs::write(theirs.join("tools/update.ps1"), text).unwrap();
            git(&theirs, &["add", "."]);
            git(&theirs, &["commit", "-m", "x"]);
        };
        std::fs::create_dir_all(&theirs).unwrap();
        git(&theirs, &["init"]);
        write("throw 'old'");
        git(dir.path(), &["clone", "theirs", "ours"]);
        write("param([string]$Exe)\nSet-Content $Exe 'new'");
        git(&theirs, &["tag", "v7.1.0"]);
        write("throw 'not released yet'");

        let script = ours.join("tools/update.ps1");
        std::fs::write(&script, "mine").unwrap();
        assert!(get(&ours, Some(&exe), [7, 1, 0]).unwrap_err().contains("not committed"));
        assert_eq!(std::fs::read_to_string(&script).unwrap(), "mine");
        git(&ours, &["checkout", "."]);
        assert!(get(&ours, Some(&exe), [7, 2, 0]).unwrap_err().contains("could not be fetched"));
        assert!(!exe.exists());
        assert_eq!(get(&ours, Some(&exe), [7, 1, 0]), Ok(()));
        assert_eq!(std::fs::read_to_string(&exe).unwrap().trim(), "new");

        git(&theirs, &["tag", "v7.2.0"]);
        assert!(get(&ours, Some(&exe), [7, 2, 0]).unwrap_err().contains("not released yet"), "why the build failed");
        write("later");
        git(&theirs, &["tag", "v7.3.0"]);
        std::fs::write(ours.join("own"), "own").unwrap();
        git(&ours, &["add", "."]);
        git(&ours, &["commit", "-m", "own"]);
        assert!(get(&ours, Some(&exe), [7, 3, 0]).unwrap_err().contains("does not fit"));
        assert!(ours.join("own").exists());
    }

    #[test]
    #[ignore = "asks the real GitHub, with the right of this PC to read it"]
    fn live_release() {
        let r = latest(&source(&std::env::current_exe().unwrap()).unwrap()).expect("network and the right to read it");
        println!("{r:?}");
        assert!(r.version >= [0, 45, 0] && r.page.unwrap().starts_with("https://github.com/"));
    }
}
