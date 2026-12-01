# GUI auto-update plan

Branch: `worktree-autoupdater` (worktree `.claude/worktrees/autoupdater`, from `main`).
Decisions: ADR-0056 and the **Self-update** entry in `CONTEXT.md`.

## Goal

The desktop app updates itself in one click and restarts into the new version.
It works on the `script`, `direct` and `bundle` channels.

## Already in place (do not rebuild)

- Update check, state file, toast, dialog and `Install update`:
  `gui/src/workspace/update.rs`.
- Channel detection: `tui/src/update/channel.rs` (`InstallChannel`, includes `Bundle`).
- Offer rules: `offer()` in `tui/src/logic/update.rs` (`UpdateOffer`).
- Backend trait and real backend: `UpdateBackend::install` in the same file.
- Raw-binary download, checksum and swap: `tui/src/update/apply.rs`.

## Slices

Do each slice test-first, run its tests, and report before starting the next
(per the regression-check rule).

### 1. Restart after a binary install (script, direct)

- Add a `restart` step to the update flow: after `install_landed` succeeds, the
  GUI relaunches the replaced binary and quits.
- Add the relaunch as a small helper in the `gui` crate. It spawns the new
  executable detached and then closes the window through the normal close path.
- Change the success state's text from "Restart Kimün to use it" to "Restarting
  Kimün…". Update `update_tests.rs` for the new state.
- The open note is already flushed before the install starts. Do not flush again.

### 2. One-click toast

- In `update_check_landed`, when the offer is `Install`, the toast action label
  becomes `Update now` and runs `install_update` directly. Keep `View` for every
  other offer.
- While the install runs, the toast text is "Updating Kimün…". A failure shows an
  error toast with a `Retry` action that starts the install again.
- Keep the once-per-session announcement rule and the dismiss and lifetime rules.
- Tests: toast action by offer, retry after failure, no second announcement.

### 3. Bundle signature helper (macOS only)

- New module `gui/src/bundle/signature.rs` behind `cfg(target_os = "macos")`.
- Struct `BundleSignature` with `verify(app) -> Result<()>` (runs
  `codesign --verify --deep --strict`) and `team_id(app) -> Result<String>` (runs
  `codesign -dv --verbose=2` and reads `TeamIdentifier=`).
- A `CommandRunner` trait wraps process calls so tests feed canned output.
- `trusts(staged, running)` is true only when the staged app verifies and both
  Team IDs exist and match. A running app with no Team ID is never trusted.
- Tests: valid and matching, invalid signature, different Team ID, missing Team ID
  on the running app, malformed `codesign` output.

### 4. Bundle swap (macOS only)

- New module `gui/src/bundle/swap.rs`, same `cfg`.
- Steps: download the `.dmg` asset (reuse the checksum code from
  `tui/src/update/apply.rs`, made `pub(crate)` or `pub` as needed), mount it with
  `hdiutil attach -nobrowse -readonly`, copy `Kimun.app` to a staging folder next
  to the installed app, detach the image, run `BundleSignature::trusts`, move the
  old app to `.Kimun.app.old`, move the new app in, restore the old app if the
  second move fails, then delete the backup.
- Always detach the image and delete the staging folder, on success and failure.
- Tests use a temp folder with fake `.app` directories and a fake runner for
  `hdiutil` and `codesign`. Cover: success, bad signature leaves the old app,
  failed second move restores the old app, cleanup on every path.

### 5. Bundle offer and relaunch

- In the GUI backend only, add the bundle rule: when the channel is `Bundle`, the
  frontend is the desktop app, the release has the `.dmg` for this platform, and
  the folder holding the app is writable, the offer is `Install`. Otherwise it is
  `Download`. Keep brew and cargo as `PackageManager`.
- Relaunch for the bundle: spawn a detached `sh` that waits for this process id to
  exit and then runs `open` on the bundle path. Then quit.
- Extend `tui/src/logic/update.rs` only as far as the offer rule needs. The
  swap and signature code stay in `gui`.
- Tests: offer table (channel by writable by `.dmg` present), relaunch command
  string.

### 6. Docs and glue

- `CONTEXT.md`: the **Install channel** entry still says four channels. Add
  `bundle` and its rule. Keep the file free of implementation detail.
- Update the module comment at the top of `gui/src/workspace/update.rs` (the toast,
  dialog and install sections).
- User docs under `docs/content` if the update flow is described there. Check
  before editing. Plans and ADRs stay out of `docs/`.
- Prefer no new crate: `std::process::Command` covers every call.

## Gates before the user pushes

Run the full CI gate set from the memory note (seven gates). The ones easy to
miss are the docs build and the bench-profile build. The macOS code only compiles
on macOS, so also run `cargo check` for the Linux GUI target and make sure the
`cfg` gates leave no unused-code warnings there.

## Manual checks (cannot be tested in CI)

- On a signed build installed by `install.sh`: toast shows `Update now`, one
  click downloads, swaps, restarts, and the new version number shows.
- A tampered `.dmg` (digest mismatch) stops before any swap.
- An app copy signed by another Team ID is refused and the old app stays.
- `/Applications` as a non-administrator: the toast shows `View`, not `Update now`.
- A development build never offers `Update now`.

## Out of scope

- Self-update for brew and cargo installs (ADR-0013 stands).
- Unattended or background updates.
- Windows installer formats.
- Minisign verification of `checksums-sha256.txt` (the binary path skips it today
  too). Raise it as its own change.
