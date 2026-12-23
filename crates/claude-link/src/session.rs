//! One running Claude process.

use crate::{
    Ask, Event,
    job::{Family, Job},
    request,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Variables a Claude session sets for its own children. With them, our Claude would think it runs inside another one
/// (when the app is started from a Claude session). The last three belong to the owner's autorun tool and to background jobs.
const NOT_INHERITED: [&str; 16] = [
    "CLAUDECODE",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_BRIDGE_SESSION_ID",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SESSION_KIND",
    "CLAUDE_JOB_DIR",
    "CLAUDE_AUTORUN",
];

/// Removes these variables from our own process, for programs that are started another way (the terminal).
///
/// # Safety
/// Only while no other thread runs, so at the start of `main`: see [`std::env::remove_var`].
pub unsafe fn leave_parent_session() {
    // Claude's tool shell also turns colours off. Set by the owner, it stays.
    if std::env::var_os("CLAUDECODE").is_some() {
        // SAFETY: the caller promises it.
        unsafe { std::env::remove_var("NO_COLOR") };
    }
    for name in NOT_INHERITED {
        // SAFETY: the caller promises it.
        unsafe { std::env::remove_var(name) };
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub exe: PathBuf,
    pub cwd: PathBuf,
    /// Session id to continue.
    pub resume: Option<String>,
    /// With `resume`: Claude knows the conversation only up to this line of the saved file.
    pub resume_at: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub effort: Option<String>,
    pub add_dirs: Vec<PathBuf>,
    /// Passed on as they are.
    pub extra_args: Vec<String>,
}

enum Out {
    Line(Value),
    Close,
}

/// Dropping it kills the process and everything it started. Use [`Session::close`] for a clean end.
pub struct Session {
    child: Child,
    _job: Job,
    family: Family,
    out: Sender<Out>,
    next_id: AtomicU64,
}

impl Session {
    /// Starts Claude and sends `initialize`; its [`Event::Reply`] has the id `hud-0`. That alone uses no tokens.
    pub fn start(o: &Options) -> io::Result<(Session, Receiver<Event>)> {
        let mut c = Command::new(&o.exe);
        c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
        c.args(["--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool", "stdio"]);
        for (flag, value) in [
            ("--resume", &o.resume),
            ("--resume-session-at", &o.resume_at),
            ("--model", &o.model),
            ("--permission-mode", &o.permission_mode),
            ("--effort", &o.effort),
        ] {
            if let Some(v) = value {
                c.args([flag, v]);
            }
        }
        for d in &o.add_dirs {
            c.arg("--add-dir").arg(d);
        }
        c.args(&o.extra_args).current_dir(&o.cwd).creation_flags(CREATE_NO_WINDOW);
        for name in NOT_INHERITED {
            c.env_remove(name);
        }
        c.env("DISABLE_AUTOUPDATER", "1").env("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING", "1");
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());

        let mut child = c.spawn()?;
        let job = match Job::around(&child) {
            Ok(job) => job,
            Err(e) => {
                let _ = child.kill();
                return Err(e);
            }
        };
        let (mut stdin, stdout, stderr) = match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
            (Some(i), Some(o), Some(e)) => (i, o, e),
            _ => return Err(io::Error::other("no pipes to Claude")),
        };

        // Writing has its own thread: a big image must not freeze the caller.
        let (out, lines) = channel::<Out>();
        thread::spawn(move || {
            while let Ok(Out::Line(v)) = lines.recv() {
                if writeln!(stdin, "{v}").and_then(|()| stdin.flush()).is_err() {
                    break;
                }
            }
        });

        let (events, inbox) = channel();
        let errors = thread::spawn(move || tail(stderr));
        let refuse = out.clone();
        thread::spawn(move || {
            read_lines(stdout, |line| {
                let event = Event::parse(line);
                if let Event::Unknown(v) = &event
                    && v["type"] == "control_request"
                    && let Some(id) = v["request_id"].as_str()
                {
                    let subtype = v["request"]["subtype"].as_str().unwrap_or("?");
                    let _ = refuse.send(Out::Line(request::unsupported(id, subtype)));
                }
                let _ = events.send(event);
            });
            // A background child of Claude can hold stderr open, but the job ends those with the session.
            let stderr = errors.join().unwrap_or_default();
            let _ = events.send(Event::Exited { stderr });
        });

        let session = Session { child, _job: job, family: Family::default(), out, next_id: AtomicU64::new(0) };
        session.control("initialize", json!({}));
        Ok((session, inbox))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Queues one line. A dead process is reported by [`Event::Exited`], not here.
    pub fn send(&self, line: Value) {
        let _ = self.out.send(Out::Line(line));
    }

    pub fn say(&self, text: &str) {
        self.send(request::user_text(text));
    }

    pub fn allow(&self, ask: &Ask) {
        self.send(request::allow(ask, &[]));
    }

    pub fn deny(&self, ask: &Ask, message: &str) {
        self.send(request::deny(ask, message));
    }

    /// Sends a control request; the [`Event::Reply`] with the returned id is its answer.
    pub fn control(&self, subtype: &str, fields: Value) -> String {
        let id = format!("hud-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        self.send(request::control(&id, subtype, fields));
        id
    }

    pub fn interrupt(&self) -> String {
        self.control("interrupt", json!({}))
    }

    pub fn set_model(&self, model: &str) -> String {
        self.control("set_model", json!({"model": model}))
    }

    pub fn set_permission_mode(&self, mode: &str) -> String {
        self.control("set_permission_mode", json!({"mode": mode}))
    }

    /// Puts files back to how they were before the user message `uuid`. `dry_run` only reports what would change.
    pub fn rewind_files(&self, uuid: &str, dry_run: bool) -> String {
        self.control("rewind_files", json!({"user_message_id": uuid, "dry_run": dry_run}))
    }

    /// Ends work in the background.
    pub fn stop_task(&self, task_id: &str) -> String {
        self.control("stop_task", json!({"task_id": task_id}))
    }

    /// `None` while it runs.
    pub fn exit_code(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().and_then(|s| s.code())
    }

    /// Ends the input and gives Claude up to `wait` to finish; then whatever is left is killed.
    pub fn close(mut self, wait: Duration) -> Option<i32> {
        self.family.update(&self.child);
        let _ = self.out.send(Out::Close);
        let end = Instant::now() + wait;
        while Instant::now() < end {
            if let Some(code) = self.exit_code() {
                return Some(code);
            }
            thread::sleep(Duration::from_millis(20));
            self.family.update(&self.child);
        }
        None
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.family.update(&self.child);
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.family.kill(&self.child);
    }
}

/// Calls `each` for every non-empty line. Bytes that aren't UTF-8 are replaced, never fatal.
fn read_lines(from: impl Read, mut each: impl FnMut(&str)) {
    let (mut from, mut buf) = (BufReader::new(from), Vec::new());
    while matches!(from.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
        let line = String::from_utf8_lossy(&buf);
        if !line.trim().is_empty() {
            each(line.trim());
        }
        buf.clear();
    }
}

/// The last lines of stderr, for the error card.
fn tail(from: impl Read) -> String {
    let mut last = VecDeque::new();
    read_lines(from, |l| {
        if last.len() == 40 {
            last.pop_front();
        }
        last.push_back(l.to_owned());
    });
    Vec::from(last).join("\n")
}
