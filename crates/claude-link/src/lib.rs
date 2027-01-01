//! Drives an installed Claude Code (`claude -p`, JSON lines both ways). Knows nothing about the GUI.
//!
//! Rule for everything that reads: a line we don't know is never an error. It becomes [`Event::Unknown`] or
//! [`Event::Broken`], so a Claude update can add messages without breaking the app.

mod admin;
pub mod ansi;
mod check;
pub mod clock;
pub mod console;
mod event;
pub mod gone;
mod job;
mod judge;
pub mod keep;
pub mod keeper;
mod link;
pub mod pipe;
pub mod place;
pub mod renew;
pub mod request;
pub mod secret;
mod session;
pub mod tray;
mod update;
mod versions;

pub use admin::elevated;
pub use check::check;
pub use event::{Ask, Block, ELICITATION, Event, ToolResult, TurnEnd};
pub use job::{
    Family, Job, Program, allow_ctrl_c, beep, children, end, end_at_once, file_of, folder_of, hide_windows, is_running,
    programs, wait_for,
};
pub use judge::{Judge, SAID, judge_with};
pub use link::{Host, Kept, KeptConsole, Screen};
pub use session::{Options, Session, is_remote, leave_parent_session};
pub use update::{State, Updater, dotted};
pub use versions::{Installed, installed, newest, parse_version, permission_modes, signed_in};
