//! Replacing the desktop app's own `Kimun.app` bundle on macOS (ADR-0056).
//!
//! Frontend-specific host work that does not touch vault content, so it lives
//! here and not in core. The modules compile under `cfg(test)` on every
//! platform: they hold logic over a `signature::CommandRunner` seam, and the
//! tests run that logic against canned tool output.
//!
//! - `signature`: whether a staged app may replace the running one
//!   (valid Developer ID signature, same Team ID).
//! - `swap`: mount the release image, stage and check the new app, swap it
//!   in, and undo on failure.
//! - `system`: the real installer over those two, for the bundle that the
//!   install route names.
//! - [`backend`]: the desktop app's update backend, which routes the install
//!   by the install route (`kimun_notes::update::InstallRoute`).
//! - `package`: the real desktop package installer (design/adr/0080), for a
//!   desktop app outside a macOS bundle. It replaces the desktop app and the
//!   terminal app that comes with it from one download.
//!
//! Which bundle the app lives in, and whether its folder can be written to,
//! is the route's question: `kimun_notes::update::installed_bundle`.
//! - [`relaunch`]: starting the app again once an update replaced it (a bundle
//!   through `open`, a plain binary as it started).

#[cfg(any(target_os = "macos", test))]
pub(crate) mod signature;

#[cfg(any(target_os = "macos", test))]
pub(crate) mod swap;

pub(crate) mod backend;
#[cfg(not(test))]
pub(crate) mod package;
pub(crate) mod relaunch;

#[cfg(any(target_os = "macos", test))]
pub(crate) mod system;
