//! Adding a phone while its owner is not at the PC: `--add-phone` gives the code, `--phone-number` takes the number that the
//! phone shows. Both ask the app that is open, over a pipe only this Windows user can use. The number is never told there:
//! it has to come from the owner, who reads it on the phone. `docs/PHONE.md`, "From afar".

use claude_link::pipe;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    sync::mpsc::{Receiver, Sender, channel, sync_channel},
    thread,
    time::Duration,
};

pub const ADD: &str = "--add-phone";
pub const NUMBER: &str = "--phone-number";
const LONGEST: u64 = 4096;

/// A wish, and the way for the answer.
pub type Wish = (Value, std::sync::mpsc::SyncSender<Value>);

/// The same name for the app and the command: that of the keeper, with the folder of the settings if it is not the usual one.
pub fn name(pipe: &str, home: Option<&Path>) -> String {
    let home = home.map(|h| h.to_string_lossy().chars().filter(char::is_ascii_alphanumeric).collect::<String>());
    format!("{pipe}{}-phone", home.map(|h| format!("-{h}")).unwrap_or_default())
}

/// Hears the commands as long as the app runs.
pub fn listen(name: String, wake: impl Fn() + Send + 'static) -> Receiver<Wish> {
    let (tx, rx): (Sender<Wish>, _) = channel();
    thread::spawn(move || {
        loop {
            // The version before this one may still have the name.
            let Ok(mut listener) = pipe::Listener::bind(&name) else {
                thread::sleep(Duration::from_secs(5));
                continue;
            };
            while let Ok(mut file) = listener.accept() {
                let mut line = String::new();
                if BufReader::new((&file).take(LONGEST)).read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(wish) = serde_json::from_str(&line) else { continue };
                let (back, answer) = sync_channel(1);
                if tx.send((wish, back)).is_err() {
                    return;
                }
                wake();
                let answer = answer.recv_timeout(Duration::from_secs(20));
                let answer = answer.unwrap_or_else(|_| json!({"error": "Claude HUD is busy. Try it again."}));
                let _ = writeln!(file, "{answer}");
            }
        }
    });
    rx
}

pub fn ask(name: &str, wish: &Value) -> Result<Value, String> {
    let mut file = pipe::connect(name).map_err(|_| "Claude HUD is not open on this PC, or is older.".to_owned())?;
    writeln!(file, "{wish}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&line).map_err(|_| "Claude HUD gave no answer.".to_owned())?;
    v["error"].as_str().map_or(Ok(v.clone()), |e| Err(e.into()))
}

/// What the command prints, and whether it worked. `rest`: `[--home FOLDER] [RELAY]` or `[--home FOLDER] NUMBER`.
pub fn command(what: &str, rest: impl Iterator<Item = String>) -> (String, bool) {
    let (mut home, mut words, mut rest) = (None, Vec::new(), rest);
    while let Some(a) = rest.next() {
        if a == "--home" {
            home = rest.next().and_then(|d| std::path::absolute(d).ok());
        } else {
            words.push(a);
        }
    }
    let Ok(host) = claude_link::Host::of_this_user() else {
        return ("Windows does not say who this user is.".into(), false);
    };
    let name = name(&host.pipe, home.as_deref());
    let wish = if what == ADD {
        json!({"do": "add", "relay": words.first()})
    } else {
        json!({"do": "number", "number": words.join(" ")})
    };
    match ask(&name, &wish) {
        Ok(v) => (v["said"].as_str().unwrap_or_default().to_owned(), true),
        Err(e) => (e, false),
    }
}
