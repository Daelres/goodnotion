//! Core domain types, hashing, text normalization, CER scoring, and F0 reports.

pub mod hash;
pub mod report;
pub mod slug;
pub mod text;

pub use hash::hash_bytes;
pub use report::{EnginePageResult, EngineReport, F0Report, PageMeta};
pub use slug::engine_slug;
pub use text::{cer, normalize_text};
