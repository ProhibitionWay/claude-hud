//! `claude-relay [--listen 0.0.0.0:47831] [--log FILE] [--rate KB] [--chat-only]`: `docs/RELAY.md`.

use claude_relay::{Limits, Relay};
use std::{
    fs,
    io::Write,
    net::TcpListener,
    process::ExitCode,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Two files of this size at most.
const LOG: u64 = 1_000_000;
const HOUR: Duration = Duration::from_secs(3600);

fn log(file: Option<&str>, text: &str) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let line = format!("{now} {text}");
    println!("{line}");
    let Some(file) = file else { return };
    if fs::metadata(file).is_ok_and(|m| m.len() > LOG) {
        let _ = fs::rename(file, format!("{file}.old"));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{line}");
    }
}

fn main() -> ExitCode {
    let (mut listen, mut file, mut limits) = ("0.0.0.0:47831".to_owned(), None, Limits::default());
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        // The one without a value.
        if name == "--chat-only" {
            limits.chat_only = true;
            continue;
        }
        let value = args.next();
        match (name.as_str(), value) {
            ("--listen", Some(v)) => listen = v,
            ("--log", Some(v)) => file = Some(v),
            ("--rate", Some(v)) if v.parse::<u64>().is_ok_and(|v| v > 0) => {
                limits.rate = v.parse::<u64>().unwrap_or(1).saturating_mul(1000);
                limits.pair_rate = limits.pair_rate.min(limits.rate);
            }
            _ => {
                eprintln!("claude-relay [--listen 0.0.0.0:47831] [--log FILE] [--rate KB per second] [--chat-only]");
                return ExitCode::FAILURE;
            }
        }
    }
    let listener = match TcpListener::bind(&listen) {
        Ok(l) => l,
        Err(e) => {
            log(file.as_deref(), &format!("{listen} can't be used: {e}"));
            return ExitCode::FAILURE;
        }
    };
    log(file.as_deref(), &format!("claude-relay {} listens on {listen}", env!("CARGO_PKG_VERSION")));
    let relay = Relay::new(limits);
    let of = relay.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(HOUR);
            log(file.as_deref(), &of.counts());
        }
    });
    relay.serve(&listener);
    ExitCode::SUCCESS
}
