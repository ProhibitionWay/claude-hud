//! The checks as the installed app has them. The keeper stays the old exe for as long as it holds a conversation, so what Claude is told
//! would not change with an update (owner, 2026-12-30). It asks a helper instead: the app's exe, started anew once another one is there.
//! `docs/CHECKS.md`.

use crate::checks;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Mutex, OnceLock,
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, SystemTime},
};

/// Where the app was started from. An update puts the next one there.
static APP: OnceLock<PathBuf> = OnceLock::new();

/// Before an answer of the helper. Whatever else it prints is not one.
const MARK: &str = "\u{1}judge ";
/// Less than Claude waits for a check.
const PATIENCE: Duration = Duration::from_secs(20);

pub fn installed(exe: PathBuf) {
    let _ = START.set(stamp(&exe));
    let _ = APP.set(exe);
}

/// The exe this process was started from, and how it looked then.
static START: OnceLock<Option<Stamp>> = OnceLock::new();
type Stamp = (u64, SystemTime);

fn stamp(exe: &Path) -> Option<Stamp> {
    exe.metadata().ok().and_then(|m| Some((m.len(), m.modified().ok()?)))
}

/// [`crate::todos::endings`] of the installed app, once it is another one than this. Asked once for each: the list is drawn with them.
pub fn words() -> Option<Value> {
    static KEPT: Mutex<Option<(Stamp, Value)>> = Mutex::new(None);
    let exe = app()?;
    let now = stamp(exe).filter(|now| START.get() != Some(&Some(*now)))?;
    let mut kept = KEPT.lock().ok()?;
    if kept.as_ref().is_none_or(|k| k.0 != now) {
        // The judge: a version without the words answers `{}`, and nothing else is started by asking.
        let answer =
            Helper::start(judging(exe), &json!({}), now).ok()?.ask(&json!({"hook_event_name": crate::todos::WORDS}))?;
        *kept = Some((now, answer));
    }
    kept.as_ref().map(|k| k.1.clone())
}

pub fn app() -> Option<&'static PathBuf> {
    APP.get()
}

/// `--judge`: what stands on the first line is what the judge has to know, then one question and one answer on each line.
pub fn serve(from: impl BufRead, mut to: impl Write) -> io::Result<()> {
    let mut lines = from.lines();
    let Some(about) = lines.next() else { return Ok(()) };
    let mut judge = checks::judge(&serde_json::from_str(&about?).unwrap_or_default());
    for line in lines {
        let answer = judge(&serde_json::from_str(&line?).unwrap_or_default());
        writeln!(to, "{MARK}{answer}")?;
        to.flush()?;
    }
    Ok(())
}

struct Helper {
    child: Child,
    to: ChildStdin,
    answers: Receiver<Value>,
    stamp: Stamp,
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Helper {
    fn start(mut command: Command, about: &Value, stamp: Stamp) -> io::Result<Helper> {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("no pipes"));
        };
        let (tx, answers) = channel();
        thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                if let Some((_, answer)) = line.split_once(MARK)
                    && tx.send(serde_json::from_str(answer).unwrap_or_else(|_| json!({}))).is_err()
                {
                    break;
                }
            }
        });
        writeln!(to, "{about}")?;
        Ok(Helper { child, to, answers, stamp })
    }

    fn ask(&mut self, input: &Value) -> Option<Value> {
        writeln!(self.to, "{input}").ok()?;
        self.to.flush().ok()?;
        self.answers.recv_timeout(PATIENCE).ok()
    }
}

/// The keeper's judge. `about["app"]`: the installed exe. Without it, or if the helper fails, the keeper's own checks answer.
pub fn judge(about: &Value) -> claude_link::Judge {
    let exe = about["app"].as_str().map(PathBuf::from);
    with(about, exe, judging)
}

fn judging(exe: &PathBuf) -> Command {
    let mut c = Command::new(exe);
    // CREATE_NO_WINDOW
    c.arg("--judge").current_dir(std::env::temp_dir()).creation_flags(0x0800_0000);
    c
}

fn with(about: &Value, exe: Option<PathBuf>, command: fn(&PathBuf) -> Command) -> claude_link::Judge {
    let about = about.clone();
    let mut own = checks::judge(&about);
    let mut helper: Option<Helper> = None;
    Box::new(move |input| {
        let Some(exe) = &exe else { return own(input) };
        // None while it is being replaced: the helper that runs goes on.
        let now = stamp(exe);
        if let Some(now) = now
            && helper.as_ref().is_none_or(|h| h.stamp != now)
        {
            helper = Helper::start(command(exe), &about, now).ok();
        }
        match helper.as_mut().and_then(|h| h.ask(input)) {
            Some(answer) => answer,
            None => {
                helper = None;
                own(input)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Store;

    /// Not a test: the helper, run by the one below.
    #[test]
    #[ignore = "run by the test of the helper"]
    fn helper() {
        serve(io::stdin().lock(), io::stdout()).unwrap();
    }

    fn me(exe: &PathBuf) -> Command {
        let mut c = Command::new(exe);
        c.args(["fresh::tests::helper", "--exact", "--ignored", "--nocapture", "--test-threads=1"]);
        c
    }

    #[test]
    fn the_keeper_asks_the_installed_app_and_anew_once_another_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let (home, project) = (dir.path().join("settings"), dir.path().join("project"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("CLAUDE.md"), "x".repeat(11_000)).unwrap();
        let installed = dir.path().join("app.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &installed).unwrap();
        let about = checks::about(&Store(Some(home)), &project);
        let mut ask = with(&about, Some(installed.clone()), me);
        let says = |id: &str| json!({"hook_event_name": "UserPromptSubmit", "session_id": id, "prompt": "hi"});
        assert!(ask(&says("one")).to_string().contains("[Notes too large]"));
        // Another exe is there: the old helper goes, the new one answers.
        std::fs::rename(&installed, dir.path().join("app.old.exe")).unwrap();
        let mut bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        bytes.push(b' ');
        std::fs::write(&installed, bytes).unwrap();
        assert!(ask(&says("two")).to_string().contains("[Notes too large]"));
        // No helper to be had: the keeper's own checks answer.
        std::fs::rename(&installed, dir.path().join("app.older.exe")).unwrap();
        std::fs::write(&installed, "no program").unwrap();
        assert!(ask(&says("three")).to_string().contains("[Notes too large]"));
    }
}
