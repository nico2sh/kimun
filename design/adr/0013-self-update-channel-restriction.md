# 0013. Self-update is restricted to the script and direct channels; package managers are notify-only

Date: 2026-06-14

## Status

Accepted

## Context

kimün gains update awareness: on launch it asks the GitHub releases API whether a
newer stable `kimun-notes-v{version}` exists, and surfaces the result in the TUI.
The open question is what the binary may then *do* about it.

kimün ships through four install channels (see CONTEXT.md → Updates):

- **brew** — the Homebrew tap. The formula is generated from the release archive
  checksums, so brew installs the *same prebuilt binary* as a direct download.
- **cargo** — `cargo install kimun-notes`, built from source on the user's machine.
- **script** — the official `install.sh`, which drops the binary in a
  user-writable directory and writes an install marker.
- **direct** — a release archive a user downloaded and unpacked by hand.

A package manager *owns* the binaries it installs: it records a manifest, a
version, and a content hash. If kimün overwrites a brew- or cargo-installed binary
in place, that manifest desyncs — the next `brew upgrade` / `cargo install`
sees a hash mismatch or silently clobbers the self-updated binary, and `brew`
may refuse or report corruption. The package manager, not kimün, is the source of
truth for those installs.

The script and direct channels have no such owner. The binary sits in a directory
the user controls, with no external manifest to desync. Replacing it in place is
exactly what `install.sh` already does on re-run.

## Decision

**Self-update is offered only on the `script` and `direct` channels. On `brew`
and `cargo`, the update is surfaced as a notification carrying the correct upgrade
command (`brew upgrade kimun` / `cargo install kimun-notes`) — never an in-app
binary swap.**

- The install channel is detected at runtime: the install marker written by
  `install.sh` is read first; absent, the channel is inferred from the
  canonicalised `current_exe()` path (under Homebrew Cellar / `HOMEBREW_PREFIX` →
  brew; under `~/.cargo/bin` / `CARGO_HOME` → cargo; otherwise → direct).
- When detection is **ambiguous or fails, the channel is treated as notify-only** —
  the conservative default never risks corrupting a managed install.
- The update dialog renders one of two actions based on channel: "Update now"
  (script/direct) or a copyable upgrade command (brew/cargo).
- `install.sh` exists specifically to give users a self-update-eligible channel
  that is also frictionless to adopt — it installs to a user-writable dir so the
  in-place swap needs no privilege escalation.

## Considered Options

- **Self-update on every channel.** Rejected: corrupts brew/cargo manifests, the
  exact failure described above. The convenience is not worth handing users a
  broken package-manager state.
- **Notify-only everywhere; never self-update.** Rejected: the explicit goal is an
  *easy* update path where one is safely possible. Half of installs (script,
  direct) can self-update with no downside, so refusing it everywhere
  under-delivers.
- **Writable-binary probe instead of channel classification** (offer self-update
  iff the binary file is writable). Rejected: brew dirs are frequently
  user-writable on macOS, so the probe would green-light a swap that still
  desyncs the brew manifest. Writability answers "can I overwrite the file?", not
  "does something else own this file?".

## Consequences

- The two channel families are deliberately asymmetric. A future reader should
  expect brew/cargo to *only* notify and not "fix" them to self-update — that
  asymmetry is the whole point.
- `install.sh` is load-bearing, not a convenience: it is the recommended path for
  users who want in-app updates, and it must keep writing the install marker and
  installing to a user-writable location.
- Detection is best-effort and fails safe toward notify-only. A user on an
  unusual layout may be classified direct→eligible or unknown→notify; the former
  only ever touches a binary the user owns, the latter only ever shows a message.
  Neither can corrupt a managed install.
