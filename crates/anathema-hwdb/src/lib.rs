//! anathema-hwdb: the Anathema hardware database as a library.
//!
//! - `model`: the data files as types, `Db::embedded()` loads the copy compiled into this crate
//! - `matching`: IOKit-style personality matching (the semantics of the old check.py)
//! - `parse` / `report`: lspci, Windows, ioreg and plain-id readers, and the text report
//! - `compat`: compat.json, per-part verdicts for detected devices, prefilled-issue URLs
//!
//! No unix-only dependencies, so it builds for Windows (msvc and gnu). A kext matching a device does not mean the
//! device works.

pub mod compat;
pub mod limits;
pub mod matching;
pub mod model;
pub mod parse;
pub mod report;

pub use compat::{issue_url, Compat, Detected, MachineInfo, PartKind, PartVerdict, COMPAT_URL, REPO_URL};
pub use limits::{Limit, Limits, LIMITS_URL};
pub use matching::Device;
pub use model::{Db, InKc, Verdict};
