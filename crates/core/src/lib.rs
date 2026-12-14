//! Dirt Town Sync engine: game reader (spec §4), local state and slots (§3, §6.6–6.8), sync
//! rules (§6) and the folder crew store (amendments). No UI.

pub mod applog;
pub mod engine;
pub mod folder;
pub mod game;
pub mod local;
pub mod model;
pub mod sync;
pub mod util;

pub use engine::{builtin_connectors, Engine, EngineConfig, RunningProbe, Timings};
pub use folder::{DirStore, FolderConnector, FolderCrew};
pub use local::Secrets;
