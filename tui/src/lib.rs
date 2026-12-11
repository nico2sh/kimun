//! kimun-notes as a library: the TUI, the CLI and the MCP server.
//!
//! `src/main.rs` is a shim over [`app::main`]. Everything — the app loop and
//! the screens included — lives here, so integration tests under `tests/` can
//! drive any screen, or the loop itself, without a terminal.
pub mod app;
pub mod app_screen;
pub mod ask;
pub mod cli;
pub mod components;
pub mod keys;
pub mod logic;
// Self-contained modules with no dependency on the rest of kimün. `ropetext` was a
// workspace crate, and `clip` and `agent` follow the same rule from the start. Each is kept extractable: nothing inside them may name `crate::` outside
// their own subtree (enforced in .github/workflows/check.yml).
pub mod agent;
pub mod clip;
pub(crate) mod clipboard;
pub mod ropetext;
pub mod settings;
pub mod update;
pub mod util;

#[cfg(test)]
mod test_support;
// Test code only. The file repeats this gate as an inner attribute, which
// `.github/scripts/check-host-fs.py` reads.
#[cfg(any(test, feature = "test-support"))]
pub mod test_tmp;
