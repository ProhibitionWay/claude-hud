//! Which models a PC can make pictures, videos, 3D models and sounds with. Looked up in fixed tables: no Claude, no tokens, no
//! internet. Nothing here downloads or installs anything. `studio` starts ComfyUI, once the owner has set it up and Claude is to make something. `docs/ASSETS.md`.

mod cards;
mod engine;
mod flows;
mod hardware;
mod mesh;
mod models;
mod patch;
mod pick;
mod studio;
mod wave;

pub use cards::{Card, Maker, card};
pub use engine::{LEFT, Watch, claim, hold};
pub use hardware::{Cpu, Drive, Gpu, Specs, free_on, look, metered, windows_build};
pub use models::{Basis, ENGINE_VERSION, File, Kind, MODELS, Model, Package, Terms, engine};
pub use patch::{Repair, UNKNOWN, repair};
pub use pick::{Choice, Miss, Plan, SPARE, pick};
pub(crate) use studio::USE;
pub use studio::{LIST, Studio, check};
