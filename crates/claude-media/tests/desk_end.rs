//! In a file of its own, so that no other test starts processes at the same time.

use claude_link::{children, is_running};
use claude_media::Desk;
use serde_json::json;
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[test]
fn nothing_is_left_behind() {
    let exe = env!("CARGO_BIN_EXE_desk-fixture");
    let mut desk = Desk::open(Path::new(exe)).unwrap();
    desk.call("window_open", &json!({"program": exe, "args": ["--with-child"]})).unwrap();
    let mut all = children(std::process::id());
    let mut i = 0;
    while i < all.len() {
        all.extend(children(all[i]));
        i += 1;
    }
    // The helper, the program and what the program started.
    assert!(all.len() >= 3, "{all:?}");
    drop(desk);
    // Told to end, a program can take a moment to go on a busy PC. One that was forgotten never goes.
    let end = Instant::now() + Duration::from_secs(10);
    while !all.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        all.retain(|p| is_running(*p));
    }
    assert_eq!(all, [0u32; 0]);
}
