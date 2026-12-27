//! The options of the exe itself.

use std::{
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// A Claude tried `--help`, and there was a second window with the owner's settings.
#[test]
fn an_unknown_option_and_help_open_no_window() {
    for (option, code) in [("--help", 0), ("-h", 0), ("/?", 0), ("--version", 0), ("--no-such-thing", 2)] {
        // If it does open one, not with the settings of this user.
        let dir = tempfile::tempdir().unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_claude-hud"));
        c.arg("--home").arg(dir.path()).arg(option).stdin(Stdio::null()).stdout(Stdio::piped());
        let (mut app, end) = (c.spawn().unwrap(), Instant::now() + Duration::from_secs(20));
        while app.try_wait().unwrap().is_none() {
            if Instant::now() > end {
                app.kill().unwrap();
                panic!("{option}: it stays open");
            }
            thread::sleep(Duration::from_millis(20));
        }
        let out = app.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(code), "{option}: {text}");
        assert!(text.contains(env!("CARGO_PKG_VERSION")) && text.contains("--home FOLDER"), "{option}: {text}");
        assert_eq!(text.contains(&format!("no option {option}")), code == 2, "{text}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "{option} leaves nothing");
    }
}
