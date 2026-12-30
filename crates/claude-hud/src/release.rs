//! Whether a newer version of the app is released, and "Get it now!": the finished exe from the Releases page (`download`), by itself only if
//! the owner has set that. An app that was built here from its source gets it only by itself, and only if that loses nothing (`holds`).

use crate::{app, review};
use claude_link::{dotted, parse_version, renew};
use serde_json::Value;
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How often GitHub is asked for a release, in minutes. 0: only when the app starts.
pub const EVERY: [u64; 6] = [2, 5, 10, 30, 60, 0];
/// So often it is looked whether it is time to ask. That asks nobody.
pub const LOOK: Duration = Duration::from_secs(60);
const REPO: &str = "ProhibitionWay/claude-hud";
const EXE: &str = "claude-hud.exe";

/// In the folder with the settings, and not among those of the window: they are written anew whenever the app ends.
const KEPT: &str = "updates.json";

pub type Version = [u32; 3];

fn wants_build(folder: &Path) -> bool {
    let kept = fs::read_to_string(folder.join(KEPT)).unwrap_or_default();
    serde_json::from_str::<Value>(&kept).is_ok_and(|v| v["build"] == true)
}

#[derive(Default)]
pub struct News {
    /// The folder of the source, if our exe was built in it.
    pub source: Option<PathBuf>,
    /// Our exe, where the new one goes.
    pub own: Option<PathBuf>,
    pub getting: Getting,
    /// Whether the internet is asked at all: not for a picture or a test.
    on: bool,
    /// One of `EVERY`, as the owner has set it. The thread that asks looks at it too.
    pub every: Arc<AtomicU64>,
    asked: Option<Instant>,
    /// "Check now".
    pub check: Check,
    pub latest: Option<Release>,
    /// The owner does not want to see this one, nor those before it.
    pub hidden: Option<Version>,
    /// Claude reads what has changed, and this PC builds it (`review`). Then the exe on the page is not used.
    pub build: bool,
    /// The file that says so.
    kept: Option<PathBuf>,
    /// Where that is done, and with which Claude.
    pub room: Option<PathBuf>,
    pub locked: PathBuf,
    /// What Claude said about the last one it read.
    pub last: Option<String>,
    /// How far it is: `review::READING`.
    pub step: Arc<AtomicU8>,
    /// The button at the top: what is found now is installed too.
    install: bool,
    /// The owner pressed for the one that comes: the app restarts into it at once, not at a quiet moment.
    pub at_once: bool,
    /// What a press of it came to, if there is nothing to install, and since when that stands there.
    pub answer: Option<(Instant, String)>,
}

/// How far "Check now" is.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Check {
    #[default]
    No,
    Busy,
    /// Whether GitHub answered.
    Done(bool),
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Release {
    pub version: Version,
    /// Its page on GitHub.
    pub page: Option<String>,
    /// For an app that was built here: its exe is there, and all of the source here is in it.
    pub holds: bool,
}

/// The two clocks, of the thread and of the window, are not in step.
const EARLY: Duration = Duration::from_secs(20);

/// Whether GitHub is to be asked again, so long after the last time.
pub fn time_for(since: Duration, every: &AtomicU64) -> bool {
    let minutes = every.load(Ordering::Relaxed);
    minutes > 0 && since >= Duration::from_secs(minutes * 60)
}

/// What the owner set before, if it is one that can be chosen.
pub fn every(kept: &str) -> u64 {
    kept.parse().ok().filter(|m| EVERY.contains(m)).unwrap_or(EVERY[0])
}

impl Release {
    fn on_page(version: Version) -> Release {
        Release { version, page: page(&format!("https://github.com/{REPO}"), version), holds: false }
    }
}

impl News {
    pub fn new(start: &app::Start) -> News {
        let mut news = News {
            source: start.source.clone(),
            own: start.own.clone(),
            on: start.news,
            every: Arc::new(start.news_every.into()),
            hidden: parse_version(&start.hidden_release),
            build: start.store.0.as_deref().is_some_and(wants_build),
            kept: start.store.0.as_ref().map(|d| d.join(KEPT)),
            room: start.news.then(review::room).flatten(),
            locked: start.store.0.clone().unwrap_or_else(std::env::temp_dir).join("locked"),
            ..News::default()
        };
        news.look_back();
        news.pin();
        news
    }

    /// The owner wants to know now. Also a version that was hidden is told then.
    pub fn check_now(&mut self) {
        if self.on {
            (self.asked, self.hidden, self.check) = (None, None, Check::Busy);
        }
    }

    /// The owner wants the newest one now, if there is one.
    pub fn check_and_get(&mut self) {
        self.check_now();
        (self.install, self.answer) = (self.on, None);
    }

    /// Whether something is on its way that the owner pressed for.
    pub fn works(&self) -> bool {
        self.install || self.getting == Getting::Busy
    }

    /// The one to get after a press of the button, once GitHub has said something. Also one that failed before.
    pub fn pressed(&mut self) -> Option<Version> {
        if !std::mem::take(&mut self.install) {
            return None;
        }
        let version = self.shown().map(|r| r.version);
        if version.is_some() && self.can_get() {
            self.at_once = true;
            return version;
        }
        let text = match version {
            _ if matches!(self.getting, Getting::Busy | Getting::Done) => return None,
            Some(v) if self.source.is_some() => {
                format!(
                    "v{} can't be installed yet: its exe is not there, or your source has changes that are not in it",
                    dotted(v)
                )
            }
            Some(v) => format!("v{} can't be installed: it is not known where this app is", dotted(v)),
            None => self.found()?,
        };
        self.say(text);
        None
    }

    pub fn say(&mut self, text: String) {
        self.answer = Some((Instant::now(), text));
    }

    /// What GitHub said, or that it did not.
    pub fn told(&mut self, now: Option<Release>) {
        if self.check == Check::Busy {
            self.check = Check::Done(now.is_some());
        }
        self.latest = now.or(self.latest.take());
    }

    /// What "Check now" found, in words.
    pub fn found(&self) -> Option<String> {
        Some(match (self.check, self.shown()) {
            (Check::No, _) => return None,
            (Check::Busy, _) => "Looking…".into(),
            (Check::Done(false), _) => "GitHub did not answer. Is the internet there?".into(),
            (Check::Done(true), Some(new)) => format!("v{} is out: see the top of the window", dotted(new.version)),
            (Check::Done(true), None) => format!("You have the newest version, v{}", env!("CARGO_PKG_VERSION")),
        })
    }

    /// The question for the newest release, if it is time for it.
    pub fn due(&mut self) -> Option<impl FnOnce() -> Option<Release> + Send + 'static> {
        if !self.on || self.asked.is_some_and(|a| !time_for(a.elapsed() + EARLY, &self.every)) {
            return None;
        }
        self.asked = Some(Instant::now());
        let (source, known) = (self.source.clone(), self.latest.clone());
        Some(move || match source {
            Some(source) => latest(&source, known),
            None => there(known),
        })
    }

    /// An app that was built here from its source is not replaced by one that lacks some of it.
    pub fn can_get(&self) -> bool {
        let loses = self.source.is_some() && !self.latest.as_ref().is_some_and(|r| r.holds);
        !loses && self.own.is_some() && !matches!(self.getting, Getting::Busy | Getting::Done)
    }

    /// The one to get without a click. One that failed is not tried again before the next start.
    pub fn by_itself(&self) -> Option<Version> {
        self.shown().filter(|_| self.can_get() && self.getting == Getting::No).map(|r| r.version)
    }

    /// The work of "Get it now!", for a thread of its own.
    pub fn get(
        &mut self,
        version: Version,
        claude: &Path,
    ) -> Option<impl FnOnce() -> Result<(), String> + Send + 'static> {
        let own = self.own.clone().filter(|_| self.can_get())?;
        self.getting = Getting::Busy;
        self.step.store(review::GETTING, Ordering::Relaxed);
        let review = self.build.then(|| self.review(claude, self.at_once));
        Some(move || match review {
            // Never the exe of the page instead.
            Some(review) => built(&own, version, &review.ok_or("There is no folder to build it in.")?),
            None => download(&own, version),
        })
    }

    fn review(&self, claude: &Path, pressed: bool) -> Option<review::Review> {
        Some(review::Review {
            room: self.room.clone()?,
            locked: self.locked.clone(),
            claude: claude.to_owned(),
            url: format!("https://github.com/{REPO}.git"),
            source: self.source.clone(),
            pressed,
            step: self.step.clone(),
        })
    }

    /// What reads a new version of the phone app, in a room of its own.
    pub fn phone_review(&self, claude: &Path) -> Option<review::Review> {
        let mut review = self.review(claude, false)?;
        review.room = review.room.join("phone");
        review.url = format!("https://github.com/{}.git", review::phone::REPO);
        review.source = None;
        Some(review)
    }

    /// The owner has switched `build`.
    pub fn choose_build(&mut self) {
        if let Some(file) = &self.kept
            && let Err(e) = fs::write(file, serde_json::json!({"build": self.build}).to_string())
        {
            self.say(format!("That could not be kept: {e}"));
        }
        self.pin();
    }

    pub fn look_back(&mut self) {
        self.last = self.room.as_deref().and_then(review::last);
    }

    /// Holds on to the source of the version that runs, before anybody could move its tag.
    pub fn pin(&self) {
        if self.on
            && self.build
            && let (Some(review), Some(ours)) =
                (self.review(Path::new(""), false), parse_version(env!("CARGO_PKG_VERSION")))
        {
            std::thread::spawn(move || review.pin(ours));
        }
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

/// A release as its page has it, with the exe.
#[derive(Debug, PartialEq)]
struct Published {
    version: Version,
    url: String,
    /// SHA-256, as GitHub worked it out.
    sum: String,
}

impl Published {
    fn release(&self) -> Release {
        Release::on_page(self.version)
    }

    /// Only an exe from our own page, with a sum to check it by.
    fn read(answer: &str) -> Option<Published> {
        let v: Value = serde_json::from_str(answer).ok()?;
        let version = parse_version(v["tag_name"].as_str()?.strip_prefix('v')?)?;
        let exe = v["assets"].as_array()?.iter().find(|a| a["name"] == EXE)?;
        let url = exe["browser_download_url"].as_str()?;
        let sum = exe["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
        let ours = url == format!("https://github.com/{REPO}/releases/download/v{}/{EXE}", dotted(version));
        let whole = sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit());
        (ours && whole).then(|| Published { version, url: url.to_owned(), sum })
    }
}

/// A program that comes with Windows, and no other of that name.
fn windows(name: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{root}\\System32\\{name}")
}

pub(crate) fn curl(args: &[&str]) -> Result<String, String> {
    let always = ["--silent", "--show-error", "--fail", "--location", "--proto", "=https", "--connect-timeout", "20"];
    run(&std::env::temp_dir(), &windows("curl.exe"), &[&always, args].concat())
}

/// The newest release on the page. The tests must not depend on the internet.
fn published() -> Option<Published> {
    if cfg!(test) { None } else { ask_github() }
}

/// The newest release. GitHub answers the question of `ask_github` only 60 times an hour for one address, so that one is put only
/// if there is something new.
fn there(known: Option<Release>) -> Option<Release> {
    if cfg!(test) {
        return None;
    }
    let ours = parse_version(env!("CARGO_PKG_VERSION"));
    enough(newest_page(), known, ours).or_else(|| published().map(|p| p.release()))
}

/// What is known without asking further. `there`: the version that the page shows. `None`: it has to be asked for.
fn enough(there: Option<Version>, known: Option<Release>, ours: Option<Version>) -> Option<Release> {
    let there = there?;
    known.filter(|k| k.version == there).or_else(|| (Some(there) <= ours).then(|| Release::on_page(there)))
}

/// Where the address of the newest release leads. Only that: the page itself is not loaded.
fn newest_page() -> Option<Version> {
    let url = format!("https://github.com/{REPO}/releases/latest");
    let only =
        ["--silent", "--show-error", "--fail", "--proto", "=https", "--connect-timeout", "20", "--max-time", "60"];
    let tell = ["--output", "NUL", "--write-out", "%{redirect_url}", &url];
    version_in(&run(&std::env::temp_dir(), &windows("curl.exe"), &[&only[..], &tell].concat()).ok()?)
}

fn version_in(url: &str) -> Option<Version> {
    parse_version(url.trim().strip_prefix(&format!("https://github.com/{REPO}/releases/tag/v"))?)
}

/// Nothing is sent but the question.
fn ask_github() -> Option<Published> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    Published::read(&curl(&["--max-time", "60", &url]).ok()?)
}

fn sum_of(file: &Path) -> Option<String> {
    let said =
        run(&std::env::temp_dir(), &windows("certutil.exe"), &["-hashfile", &file.to_string_lossy(), "SHA256"]).ok()?;
    // A line of its own among words in the language of Windows. Older ones put spaces between the bytes.
    let lines = said.lines().map(|l| l.replace(' ', "").trim().to_lowercase());
    lines.into_iter().find(|l| l.len() == 64 && l.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The finished exe into the place of ours.
fn download(own: &Path, version: Version) -> Result<(), String> {
    let new = published().ok_or("GitHub does not tell of a release with an exe. Is the internet there?")?;
    if new.version < version {
        return Err(format!("GitHub has only v{} now.", dotted(new.version)));
    }
    bring(own, &new)
}

fn bring(own: &Path, new: &Published) -> Result<(), String> {
    let file = own.with_extension("exe.new");
    let got = curl(&["--max-time", "1200", "--output", &file.to_string_lossy(), &new.url]);
    let done = got.map_err(|e| format!("It could not be downloaded:\n{e}")).and_then(|_| put(&file, own, &new.sum));
    if done.is_err() {
        let _ = fs::remove_file(&file);
    }
    done
}

/// Read by Claude and built here, into the place of ours.
fn built(own: &Path, version: Version, review: &review::Review) -> Result<(), String> {
    let ours = parse_version(env!("CARGO_PKG_VERSION")).ok_or("This app does not know its version.")?;
    let exe = review.make(ours, version)?;
    let file = own.with_extension("exe.new");
    let done = fs::copy(&exe, &file)
        .map_err(|e| format!("It could not be put in its place: {e}"))
        .and_then(|_| place(&file, own));
    if done.is_err() {
        let _ = fs::remove_file(&file);
    }
    done
}

/// Checks the new exe and puts it where ours is. Ours stays beside it as `.old` until the new one has started (`clean_up`). The app then notices it as always.
fn put(new: &Path, own: &Path, sum: &str) -> Result<(), String> {
    if sum_of(new).as_deref() != Some(sum) {
        return Err("What came is not what GitHub has: its checksum is another one.".into());
    }
    place(new, own)
}

fn place(new: &Path, own: &Path) -> Result<(), String> {
    if !renew::starts(new).unwrap_or(false) {
        return Err("The new version does not start on this PC.".into());
    }
    let failed = |e: std::io::Error| format!("It could not be put in its place: {e}");
    // One that runs can't be deleted or replaced, but it can get another name.
    let mut old = own.with_extension("old.exe");
    if old.exists() && fs::remove_file(&old).is_err() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        old = own.with_extension(format!("old-{now}.exe"));
    }
    fs::rename(own, &old).map_err(failed)?;
    fs::rename(new, own).map_err(|e| {
        let _ = fs::rename(&old, own);
        failed(e)
    })
}

/// The exes that updates put aside beside ours (`place`, `tools/update.ps1`).
fn put_aside(own: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(name)) = (own.parent(), own.file_stem().and_then(|n| n.to_str())) else {
        return Vec::new();
    };
    let ours = |f: &PathBuf| {
        let rest = f.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix(name)?.strip_prefix(".old"));
        let Some(rest) = rest.and_then(|r| r.strip_suffix(".exe")) else { return false };
        let number = rest.strip_prefix('-');
        rest.is_empty() || number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).filter(ours).collect()
}

/// True: none is left. One that still runs can't be deleted.
fn sweep(own: &Path) -> bool {
    // While ours is not there, an update is just putting the new one in its place and may need the old one.
    own.exists() && put_aside(own).into_iter().filter(|old| fs::remove_file(old).is_err()).count() == 0
}

/// Deletes what updates put aside. The one before us may need a moment to end, or has another window open: then later, or at the next start.
pub fn clean_up(own: PathBuf) {
    std::thread::spawn(move || {
        for seconds in [2, 10, 60, 600] {
            std::thread::sleep(Duration::from_secs(seconds));
            if sweep(&own) {
                return;
            }
        }
    });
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

/// `None`: no network, or no right to read it.
pub fn latest(source: &Path, known: Option<Release>) -> Option<Release> {
    let git = |args: &[&str]| run(source, "git", args).ok();
    let tags = git(&["ls-remote", "--tags", "--refs", "origin"])?;
    let version = newest(&tags)?;
    if let Some(known) = known.filter(|k| k.version == version && k.holds) {
        return Some(known);
    }
    let page = git(&["remote", "get-url", "origin"]).and_then(|url| page(url.trim(), version));
    // The tag is there some minutes before the exe.
    let newer = Some(version) > parse_version(env!("CARGO_PKG_VERSION"));
    let holds = newer && holds(source, &tags, version) && published().is_some_and(|p| p.version >= version);
    Some(Release { version, page, holds })
}

/// Whether all that the source here has is in that version: nothing changed and not committed, no commit that it lacks. If git does
/// not say, it is not.
fn holds(source: &Path, tags: &str, version: Version) -> bool {
    let name = format!("refs/tags/v{}", dotted(version));
    let Some((id, _)) = tags.lines().filter_map(|l| l.split_once('\t')).find(|t| t.1.trim() == name) else {
        return false;
    };
    let git = |args: &[&str]| run(source, "git", args);
    let changed = git(&["--no-optional-locks", "status", "--porcelain", "--untracked-files=no"]);
    // Gets only what git needs to compare: no branch and no tag here changes.
    changed.is_ok_and(|c| c.trim().is_empty())
        && git(&["fetch", "--quiet", "--no-tags", "origin", &name]).is_ok()
        && git(&["merge-base", "--is-ancestor", "HEAD", id]).is_ok()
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
    fn github_is_asked_for_more_only_if_there_is_something_new() {
        let at = |v| Some(Release { version: v, ..Release::default() });
        let ours = Some([0, 58, 0]);
        let asks = |there, known| enough(there, known, ours).map(|r| r.version);
        assert_eq!(asks(Some([0, 58, 0]), None), ours);
        assert_eq!(asks(Some([0, 59, 0]), None), None, "a new one");
        assert_eq!(asks(Some([0, 59, 0]), at([0, 59, 0])), Some([0, 59, 0]), "known by now");
        assert_eq!(asks(Some([0, 60, 0]), at([0, 59, 0])), None, "a newer one than that");
        assert_eq!(asks(None, at([0, 59, 0])), None, "the page does not say");
        let page = format!("https://github.com/{REPO}/releases/");
        assert_eq!(version_in(&format!("{page}tag/v0.59.1\n")), Some([0, 59, 1]));
        assert_eq!(version_in(&page), None);
        assert_eq!(version_in("https://example.com/releases/tag/v9.9.9"), None);
    }

    #[test]
    fn github_is_asked_as_often_as_it_was_set() {
        let after = |minutes: u64, seconds| time_for(Duration::from_secs(seconds), &minutes.into());
        assert!(!after(2, 119) && after(2, 120) && !after(30, 1700) && after(30, 1800));
        assert!(!after(0, 1_000_000), "only when the app starts");
        assert_eq!(["", "x", "7", "30", "0"].map(every), [2, 2, 2, 30, 0]);
        let mut news = News { on: true, every: Arc::new(0.into()), ..News::default() };
        assert!(news.due().is_some() && news.due().is_none(), "once, at the start");
    }

    #[test]
    fn check_now_asks_at_once_and_says_what_it_found() {
        let mut news = News { on: true, hidden: Some([999, 0, 0]), ..News::default() };
        assert!(news.due().is_some() && news.due().is_none() && news.found().is_none());
        news.check_now();
        assert!(news.due().is_some());
        assert_eq!(news.found().unwrap(), "Looking…");
        news.told(None);
        assert!(news.found().unwrap().contains("did not answer"));
        news.check_now();
        news.told(Some(Release { version: [0, 0, 1], ..Release::default() }));
        assert!(news.found().unwrap().contains("the newest version"));
        news.check_now();
        news.told(Some(Release { version: [999, 0, 0], ..Release::default() }));
        assert!(news.found().unwrap().starts_with("v999.0.0 is out"), "also one that was hidden");
        // Where the internet is not asked, it does not look for ever.
        let mut off = News::default();
        off.check_now();
        assert_eq!(off.check, Check::No);
    }

    #[test]
    fn a_press_of_the_button_gets_what_is_there_or_says_why_not() {
        let new = |holds| Some(Release { version: [999, 0, 0], holds, ..Release::default() });
        let press = |news: &mut News, now| {
            news.check_and_get();
            assert!(news.works());
            news.told(now);
            let get = news.pressed();
            assert!(!news.works() && news.pressed().is_none(), "one press, one time");
            (get, news.answer.take().map(|a| a.1).unwrap_or_default())
        };
        let mut news = News { on: true, own: Some("claude-hud.exe".into()), ..News::default() };
        assert!(press(&mut news, None).1.contains("did not answer"));
        let old = Some(Release { version: [0, 0, 1], ..Release::default() });
        assert!(press(&mut news, old).1.contains("the newest version"));
        (news.hidden, news.getting) = (Some([999, 0, 0]), Getting::Failed([999, 0, 0], "why".into()));
        let got = (Some([999, 0, 0]), String::new());
        assert_eq!(press(&mut news, new(false)), got, "also one that was hidden or failed");
        // What the owner changed in the source is never replaced, not by a press either.
        news.source = Some("source".into());
        let (get, why) = press(&mut news, new(false));
        assert!(get.is_none() && why.contains("your source"), "{why}");
        assert_eq!(press(&mut news, new(true)), got);
        // Without a press nothing is installed.
        news.told(new(true));
        assert!(news.pressed().is_none());
    }

    /// Asks the real GitHub.
    #[test]
    #[ignore = "needs the internet"]
    fn live_newest_page() {
        assert_eq!(newest_page(), ask_github().map(|p| p.version));
        assert!(newest_page().is_some());
    }

    #[test]
    fn only_an_exe_from_our_own_page_with_a_sum_counts() {
        let answer = |url: &str, digest: Value| {
            let exe = serde_json::json!({"name": EXE, "browser_download_url": url, "digest": digest});
            serde_json::json!({"tag_name": "v9.1.0", "assets": [{"name": "notes.txt"}, exe]}).to_string()
        };
        let good = "https://github.com/ProhibitionWay/claude-hud/releases/download/v9.1.0/claude-hud.exe";
        let sum = "AB".repeat(32);
        let found = Published::read(&answer(good, format!("sha256:{sum}").into())).unwrap();
        assert_eq!((found.version, found.sum.as_str()), ([9, 1, 0], sum.to_lowercase().as_str()));
        assert!(found.release().page.unwrap().ends_with("/ProhibitionWay/claude-hud/releases/tag/v9.1.0"));
        assert_eq!(Published::read(&answer(good, Value::Null)), None, "no sum");
        assert_eq!(Published::read(&answer(good, "sha256:12".into())), None);
        let other = good.replace("ProhibitionWay", "Somebody");
        assert_eq!(Published::read(&answer(&other, format!("sha256:{sum}").into())), None);
        assert_eq!(Published::read("<html>"), None);
    }

    #[test]
    fn a_download_takes_the_place_of_our_exe_only_if_it_is_right_and_starts() {
        let dir = tempfile::tempdir().unwrap();
        let (new, own, old) = (dir.path().join("a.exe.new"), dir.path().join("a.exe"), dir.path().join("a.old.exe"));
        let read = |p: &Path| fs::read(p).unwrap();
        fs::write(&own, "ours").unwrap();
        fs::write(&old, "older").unwrap();
        fs::write(&new, "abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sum_of(&new).as_deref(), Some(abc));
        assert!(put(&new, &own, &"0".repeat(64)).unwrap_err().contains("checksum"));
        assert!(put(&new, &own, abc).unwrap_err().contains("does not start"));
        assert_eq!((read(&own), read(&old)), (b"ours".to_vec(), b"older".to_vec()), "nothing was touched");
        // Ends at once with 0, whatever it is told.
        fs::copy(windows("rundll32.exe"), &new).unwrap();
        let (sum, bytes) = (sum_of(&new).unwrap(), read(&new));
        assert_eq!(put(&new, &own, &sum), Ok(()));
        assert_eq!((read(&own), read(&old)), (bytes, b"ours".to_vec()));
        assert!(!new.exists());
    }

    #[test]
    fn what_updates_put_aside_is_deleted_and_nothing_else() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("claude-hud.exe");
        let old = ["claude-hud.old.exe", "claude-hud.old-1798359555.exe", "claude-hud.old-20261225191916.exe"];
        let others = [
            "claude-hud.old-mine.exe",
            "claude-hud.old-.exe",
            "claude-hud.older.exe",
            "claude-hud.old.txt",
            "other.old.exe",
        ];
        for name in old.iter().chain(&others) {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        let left = || put_aside(&own).len();
        assert!(!sweep(&own) && left() == 3, "ours is not there: an update is at it");
        fs::write(&own, "ours").unwrap();
        // One that is in use stays until it is free.
        let used = fs::OpenOptions::new().read(true).share_mode(1).open(dir.path().join(old[1])).unwrap();
        assert!(!sweep(&own) && left() == 1);
        drop(used);
        assert!(sweep(&own) && left() == 0);
        assert!(own.exists() && others.iter().all(|n| dir.path().join(n).exists()));
    }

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
            News { latest: Some(Release { version, ..Release::default() }), hidden, ..News::default() }
                .shown()
                .is_some()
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
        assert_eq!(latest(&ours, None), None, "nothing released");
        // After our copy was made, so we have to ask there.
        git(&theirs, &["tag", "v7.1.0"]);
        let seven = Release { version: [7, 1, 0], ..Release::default() };
        assert_eq!(latest(&ours, None), Some(seven.clone()));
        let known = Command::new("git").arg("tag").current_dir(&ours).output().unwrap().stdout;
        assert!(known.is_empty(), "and nothing was fetched");

        assert_eq!(source(&ours.join("target/release/claude-hud.exe")), Some(ours.clone()));
        assert_eq!(source(Path::new(r"C:\Windows\explorer.exe")), None);
        let mut news = News { source: Some(ours.clone()), ..News::default() };
        assert!(news.due().is_none(), "not in a picture or a test");
        news.on = true;
        assert_eq!(news.due().map(|ask| ask()), Some(Some(seven.clone())));
        assert!(news.due().is_none(), "not so soon again");
        news.own = Some(ours.join("target/release/claude-hud.exe"));
        assert!(!news.can_get(), "built here");
        news.latest = Some(seven.clone());
        assert_eq!(news.by_itself(), None, "it may lack something");
        news.latest = Some(Release { holds: true, ..seven });
        assert_eq!(news.by_itself(), Some([7, 1, 0]));
        news.latest = None;
        news.source = None;
        assert!(news.can_get());
    }

    #[test]
    fn a_release_that_lacks_something_of_the_source_is_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let git = |folder: &Path, args: &[&str]| {
            let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
            let out = Command::new("git").args(who).args(args).current_dir(folder).output().unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        let (theirs, ours) = (dir.path().join("theirs"), dir.path().join("ours"));
        fs::create_dir_all(&theirs).unwrap();
        fs::write(theirs.join("a"), "a").unwrap();
        git(&theirs, &["init"]);
        git(&theirs, &["add", "."]);
        git(&theirs, &["commit", "-m", "x"]);
        git(dir.path(), &["clone", "theirs", "ours"]);
        git(&theirs, &["commit", "--allow-empty", "-m", "newer"]);
        git(&theirs, &["tag", "v7.1.0"]);
        let tags = git(&ours, &["ls-remote", "--tags", "--refs", "origin"]);
        let holds = |version| super::holds(&ours, &tags, version);
        assert!(holds([7, 1, 0]) && !holds([7, 2, 0]));
        assert!(git(&ours, &["tag"]).is_empty(), "nothing here has changed");
        // A file that git does not know is not lost.
        fs::write(ours.join("note"), "n").unwrap();
        assert!(holds([7, 1, 0]));
        fs::write(ours.join("a"), "b").unwrap();
        assert!(!holds([7, 1, 0]), "changed here");
        git(&ours, &["commit", "-am", "ours"]);
        assert!(!holds([7, 1, 0]), "a commit of ours that it lacks");
    }

    #[test]
    #[ignore = "asks the real GitHub, with the right of this PC to read it"]
    fn live_release() {
        let r = latest(&source(&std::env::current_exe().unwrap()).unwrap(), None)
            .expect("network and the right to read it");
        println!("{r:?}");
        assert!(r.version >= [0, 45, 0] && r.page.unwrap().starts_with("https://github.com/"));
        // The same without the source, as an app has it that came as an exe: the real one is fetched and takes the place of ours.
        let new = ask_github().expect("the page can be read by everybody");
        assert_eq!(new.version, r.version);
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("claude-hud.exe");
        fs::write(&own, "ours").unwrap();
        assert_eq!(bring(&own, &new), Ok(()));
        assert_eq!(sum_of(&own), Some(new.sum));
        assert_eq!(fs::read(dir.path().join("claude-hud.old.exe")).unwrap(), b"ours");
    }
}
