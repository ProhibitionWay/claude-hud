//! Whether a newer version of the app is released. Only for an app that was built here from its source: then `git` knows where
//! that comes from and may read it. It only asks and tells; nothing is fetched, merged or built.

use crate::app;
use claude_link::{dotted, parse_version};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// It is asked when something happens in the window, but not more often than this.
const AGAIN: Duration = Duration::from_secs(600);

pub type Version = [u32; 3];

#[derive(Default)]
pub struct News {
    /// The folder of the source. `None`: nobody asks.
    source: Option<PathBuf>,
    asked: Option<Instant>,
    pub latest: Option<Release>,
    /// The owner does not want to see this one, nor those before it.
    pub hidden: Option<Version>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: Version,
    /// Its page on GitHub.
    pub page: Option<String>,
}

impl News {
    pub fn new(start: &app::Start) -> News {
        News { source: start.source.clone(), hidden: parse_version(&start.hidden_release), ..News::default() }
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

/// `None`: no network, or no right to read it.
pub fn latest(source: &Path) -> Option<Release> {
    let git = |args: &[&str]| {
        let mut c = Command::new("git");
        c.args(args).current_dir(source).creation_flags(CREATE_NO_WINDOW);
        // It must never ask for a password by itself.
        c.env("GIT_TERMINAL_PROMPT", "0").env("GCM_INTERACTIVE", "never");
        let out = c.output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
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
    #[ignore = "asks the real GitHub, with the right of this PC to read it"]
    fn live_release() {
        let r = latest(&source(&std::env::current_exe().unwrap()).unwrap()).expect("network and the right to read it");
        println!("{r:?}");
        assert!(r.version >= [0, 45, 0] && r.page.unwrap().starts_with("https://github.com/"));
    }
}
