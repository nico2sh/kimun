//! The citation markers (`[n]`) of the Ask views (CONTEXT.md:
//! **Citation**). The grammar lives in `crate::agent::citations`, so the
//! agent and the views read the same markers. The views use it through this
//! module.

pub use crate::agent::citations::{CitationSpan, link_sources, scan, strip};
