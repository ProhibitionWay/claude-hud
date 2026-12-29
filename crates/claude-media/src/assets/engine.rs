//! ComfyUI while it is needed: started without a window and only for this PC (`127.0.0.1`, a free port), asked over HTTP, ended with
//! us at the latest. Only one runs in a folder, whatever number of projects want it: a graphics card has no room for two.

use claude_link::Job;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const NO_WINDOW: u32 = 0x0800_0000;
/// The first start after the setup is slow: Python prepares its files, and the virus scanner reads them.
const START: Duration = Duration::from_secs(600);
/// Held as long as an engine runs in the folder.
const LOCK: &str = "engine.lock";
/// Made by who waits for it, so the other one ends its engine as soon as it has nothing to do.
const WANTED: &str = "engine.wanted";
const LOG: &str = "engine.log";
const SILENT: &str = "ComfyUI does not answer";
/// All we leave in the folder, for "Remove all of it...".
pub const LEFT: [&str; 3] = [LOCK, WANTED, LOG];

/// Whether to go on, and where to say how far it is.
pub trait Watch {
    /// `Err`: the owner stopped it.
    fn go_on(&self) -> Result<(), String>;
    fn say(&self, what: &str);
}

pub struct Engine {
    child: Child,
    _job: Job,
    _lock: fs::File,
    root: PathBuf,
    port: u16,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Nobody can start an engine in this folder while it is held. `None`: one runs there.
pub fn hold(root: &Path) -> Option<fs::File> {
    fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(root.join(LOCK)).ok()
}

/// The same, after a moment for one that runs but has nothing to do: it makes room.
pub fn claim(root: &Path) -> Option<fs::File> {
    for _ in 0..40 {
        if let Some(lock) = hold(root) {
            let _ = fs::remove_file(root.join(WANTED));
            return Some(lock);
        }
        let _ = fs::write(root.join(WANTED), "");
        thread::sleep(Duration::from_millis(100));
    }
    None
}

/// Another project waits for the engine.
pub fn is_wanted(root: &Path) -> bool {
    root.join(WANTED).exists()
}

/// ComfyUI's own folder, with `main.py`, `input` and `output`.
fn home(root: &Path) -> PathBuf {
    root.join("ComfyUI").join("ComfyUI")
}

fn wait_for_turn(root: &Path, watch: &dyn Watch) -> Result<fs::File, String> {
    loop {
        if let Some(lock) = hold(root) {
            let _ = fs::remove_file(root.join(WANTED));
            return Ok(lock);
        }
        let _ = fs::write(root.join(WANTED), "");
        watch.say("Another project is making something. Waiting for it");
        for _ in 0..4 {
            watch.go_on()?;
            thread::sleep(Duration::from_millis(250));
        }
    }
}

impl Engine {
    /// `card`: it may use the graphics card.
    pub fn start(root: &Path, card: bool, watch: &dyn Watch) -> Result<Engine, String> {
        let lock = wait_for_turn(root, watch)?;
        watch.say("Starting ComfyUI");
        let failed = |e: std::io::Error| format!("ComfyUI did not start: {e}");
        // If it fails, all but the 3D models work the same: `Repair::flaw` tells it with those.
        let _ = super::patch::mend(root);
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|l| l.local_addr()).map_err(failed)?.port();
        let log = fs::File::create(root.join(LOG)).map_err(failed)?;
        let at = root.join("ComfyUI");
        let mut c = Command::new(at.join("python_embeded").join("python.exe"));
        c.args(["-s", "ComfyUI\\main.py", "--windows-standalone-build", "--disable-auto-launch"]);
        // Nothing of others, nothing from the internet, and what is asked for is not written into the files.
        c.args(["--disable-all-custom-nodes", "--offline", "--disable-assets", "--disable-metadata"]);
        c.args(["--listen", "127.0.0.1", "--port", &port.to_string()]);
        if !card {
            c.arg("--cpu");
        }
        c.current_dir(&at).creation_flags(NO_WINDOW).stdin(Stdio::null());
        c.env_remove("PYTHONPATH").env_remove("PYTHONHOME").env("PYTHONIOENCODING", "utf-8");
        c.env("HF_HUB_OFFLINE", "1").env("TRANSFORMERS_OFFLINE", "1").env("HF_HUB_DISABLE_TELEMETRY", "1");
        c.stdout(log.try_clone().map_err(failed)?).stderr(log);
        let mut child = c.spawn().map_err(failed)?;
        let job = Job::around(&child).inspect_err(|_| drop(child.kill())).map_err(failed)?;
        let mut engine = Engine { child, _job: job, _lock: lock, root: root.to_owned(), port };
        let begun = Instant::now();
        while engine.ask("GET", "/system_stats", None).is_err() {
            watch.go_on()?;
            engine.lives()?;
            if begun.elapsed() > START {
                return Err(format!("ComfyUI did not answer in time.{}", engine.last_words()));
            }
            thread::sleep(Duration::from_millis(300));
        }
        Ok(engine)
    }

    fn lives(&mut self) -> Result<(), String> {
        match self.child.try_wait() {
            Ok(None) => Ok(()),
            Ok(Some(status)) => Err(format!("ComfyUI ended by itself ({status}).{}", self.last_words())),
            Err(e) => Err(format!("ComfyUI is lost: {e}")),
        }
    }

    /// One that does not answer has often just ended, and Windows says so a moment later. If not, it is of no use any more.
    fn or_ended(&mut self, why: String) -> String {
        if !why.starts_with(SILENT) {
            return why;
        }
        for _ in 0..20 {
            if let Err(ended) = self.lives() {
                return ended;
            }
            thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        why
    }

    pub fn is_alive(&mut self) -> bool {
        self.lives().is_ok()
    }

    /// The end of what it wrote.
    fn last_words(&self) -> String {
        let text = fs::read(self.root.join(LOG)).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let last = lines[lines.len().saturating_sub(8)..].join("\n");
        if last.is_empty() { String::new() } else { format!(" Its last lines:\n{last}") }
    }

    fn ask(&self, how: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (status, bytes) = http(self.port, how, path, body).map_err(|e| format!("{SILENT}: {e}"))?;
        let answer = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status == 200 { Ok(answer) } else { Err(refused(status, &answer)) }
    }

    /// Every node it has, with its inputs.
    pub fn nodes(&self) -> Result<Value, String> {
        self.ask("GET", "/object_info", None)
    }

    /// Where a picture has to be for `LoadImage`.
    pub fn input(&self) -> PathBuf {
        home(&self.root).join("input")
    }

    /// Runs one workflow and gives the files it saved.
    pub fn run(&mut self, flow: &Value, what: &str, watch: &dyn Watch) -> Result<Vec<PathBuf>, String> {
        let begun = Instant::now();
        let answer = self.ask("POST", "/prompt", Some(&json!({"prompt": flow}))).map_err(|e| self.or_ended(e))?;
        let id = answer["prompt_id"].as_str().ok_or("ComfyUI did not take the job.")?.to_owned();
        let mut silent = 0;
        let done = loop {
            if let Err(stopped) = watch.go_on() {
                let _ = self.ask("POST", "/interrupt", Some(&json!({"prompt_id": id})));
                return Err(stopped);
            }
            self.lives()?;
            match self.ask("GET", &format!("/history/{id}"), None) {
                Ok(mut all) if all[&id].is_object() => break all[&id].take(),
                Ok(_) => silent = 0,
                // Python can be too busy to answer for a while.
                Err(why) if silent >= 20 => return Err(self.or_ended(why)),
                Err(_) => silent += 1,
            }
            watch.say(&format!("{what}, {} s", begun.elapsed().as_secs()));
            thread::sleep(Duration::from_millis(400));
        };
        if done["status"]["status_str"] != "success" {
            return Err(broken(&done["status"]));
        }
        let output = home(&self.root).join("output");
        let outputs = done["outputs"].as_object().into_iter().flatten().flat_map(|(_, o)| o.as_object()).flatten();
        let saved = outputs.flat_map(|(_, list)| list.as_array()).flatten().filter(|f| f["type"] == "output");
        let files = saved.filter_map(|f| {
            let folder = f["subfolder"].as_str().unwrap_or_default();
            Some(output.join(folder).join(f["filename"].as_str()?))
        });
        // What it names is looked for in its own folder only.
        let clean =
            |f: &PathBuf| !f.components().any(|c| c == std::path::Component::ParentDir) && f.starts_with(&output);
        let files: Vec<PathBuf> = files.filter(clean).filter(|f| f.is_file()).collect();
        if files.is_empty() { Err("ComfyUI ended the job, but made no file.".into()) } else { Ok(files) }
    }
}

/// Why it does not take a workflow, in one line for each node.
fn refused(status: u16, answer: &Value) -> String {
    let mut why = answer["error"]["message"].as_str().unwrap_or("no reason given").to_owned();
    for (id, node) in answer["node_errors"].as_object().into_iter().flatten() {
        for e in node["errors"].as_array().into_iter().flatten() {
            let text = |key: &str| e[key].as_str().unwrap_or_default();
            why += &format!(
                "\n{id} {}: {} {}",
                node["class_type"].as_str().unwrap_or("?"),
                text("message"),
                text("details")
            );
        }
    }
    format!("ComfyUI refused it ({status}): {why}")
}

/// What went wrong while it worked.
fn broken(status: &Value) -> String {
    let all = status["messages"].as_array().into_iter().flatten();
    let error = all.filter(|m| m[0] == "execution_error").map(|m| &m[1]).next_back();
    let Some(e) = error else { return "ComfyUI stopped the job.".into() };
    let (node, why) = (e["node_type"].as_str().unwrap_or("?"), e["exception_message"].as_str().unwrap_or("?").trim());
    let kind = e["exception_type"].as_str().unwrap_or_default();
    let memory = kind.contains("OutOfMemory") || why.contains("out of memory");
    let hint = if memory {
        " The graphics card is out of memory: other programs may use it (a game, an editor), or this one was too large."
    } else {
        ""
    };
    format!("ComfyUI failed at {node}: {why}{hint}")
}

/// One question and its answer. HTTP 1.0, so the answer comes in one piece and ends with the connection.
fn http(port: u16, how: &str, path: &str, body: Option<&Value>) -> std::io::Result<(u16, Vec<u8>)> {
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut line = TcpStream::connect_timeout(&to, Duration::from_secs(5))?;
    line.set_read_timeout(Some(Duration::from_secs(60)))?;
    line.set_write_timeout(Some(Duration::from_secs(60)))?;
    let body = body.map(Value::to_string).unwrap_or_default();
    let head = format!(
        "{how} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    line.write_all(head.as_bytes())?;
    line.write_all(body.as_bytes())?;
    let mut all = Vec::new();
    line.read_to_end(&mut all)?;
    let wrong = || std::io::Error::other("not an answer over HTTP");
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(wrong)?;
    let first = String::from_utf8_lossy(&all[..end]);
    let status = first.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or_else(wrong)?;
    Ok((status, all.split_off(end + 4)))
}
