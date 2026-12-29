//! Which models a PC can make pictures, videos, 3D models and sounds with. Looked up in fixed tables: no Claude, no tokens, no
//! internet. Nothing here downloads, installs or starts anything; it only reads and answers. `docs/ASSETS.md`.

mod cards;
mod hardware;
mod models;
mod pick;

pub use cards::{Card, Maker, card};
pub use hardware::{Cpu, Drive, Gpu, Specs, free_on, look, metered, windows_build};
pub use models::{Basis, ENGINE_VERSION, File, Kind, MODELS, Model, Package, Terms, engine};
pub use pick::{Choice, Miss, Plan, SPARE, pick};
