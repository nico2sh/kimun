# 0056. The desktop app bundle self-updates behind a signature check

Date: 2026-11-12

## Status

Accepted

Amends ADR-0013 for the `Bundle` channel only. Brew and cargo stay notify-only.

## Context

ADR-0013 restricted self-update to the `script` and `direct` channels. The
`Bundle` channel (the signed `Kimun.app` that `install.sh` copies from the release
`.dmg`) was left on "Download": the update dialog offered the releases page, and
the user had to fetch and install the app by hand. That path has the most
buttons and the least help, and it is the path the macOS desktop user takes.

A bundle has no package-manager owner, so ADR-0013's reason for refusing (a
manifest that goes out of sync) does not apply. The risk is different: a whole
signed app is replaced, so a wrong download could install code that the user
never trusted.

## Decision

**The desktop app on the `Bundle` channel self-updates, and the swap runs only
after the staged app passes two checks: `codesign` reports a valid signature, and
its Team ID equals the Team ID of the running app.**

- The app downloads `kimun-gui-<version>-<platform>.dmg`, checks it against
  `checksums-sha256.txt`, mounts it, and copies `Kimun.app` into a staging folder
  next to the installed app. The two checks run on the staged copy, before the old
  app moves aside. If either check fails, the update stops and the old app stays.
- The swap mirrors `install.sh`: move the old app aside, move the new app in, and
  restore the old app if the second move fails.
- A running app with no Team ID (a development or ad-hoc build) never updates
  itself.
- The offer checks, up front, that the folder holding the app is writable. If it
  is not (for example `/Applications` for a non-administrator), the offer stays
  "Download", so the user never clicks an update that cannot work.
- After the swap, the app restarts into the new version without a second click.
  A detached shell waits for this process to exit and then runs `open` on the
  bundle, so two instances never share the vault index.
- The signature helper and the swap live in the `gui` crate and are macOS-only.
  They are not part of core, because they do not touch vault content (see the
  `CLAUDE.md` rule on what belongs in core). The download and checksum code stays
  in `tui/src/update`, which the GUI already reuses (ADR-0049).
- The update toast offers `Update now` when an install is possible. It runs the
  whole flow in one click. When no install is possible it keeps `View`.

## Considered Options

- **Keep the bundle on "Download".** Rejected: it is the reason for this change.
  The user had to leave the app, download, and install by hand.
- **Check only the SHA-256 digest, as the binary self-update does.** Rejected for
  the bundle: the digest proves the file matches the release, not that a trusted
  developer signed the app. Replacing a whole app deserves the stronger check.
- **Check only that the signature is valid.** Rejected: an app signed by a
  different developer is also valid. The Team ID match ties the new app to the
  developer of the running one.
- **Put the swap in core's `system` module.** Rejected: core owns operations on
  vault content, and this swap is specific to one frontend and one OS.

## Consequences

- A future reader should expect brew and cargo to stay notify-only. Only the
  `Bundle` channel changed.
- The release pipeline must keep signing the `.dmg` with the same Developer ID
  Team. If the Team ID ever changes, running apps refuse the update and users must
  reinstall by hand once.
- The offer is decided from the update check, which does not list the
  release's files. A release without a macOS `.dmg` (no Apple signing secrets)
  is therefore still offered `Update now`. The install then fails with "this
  release has no macOS app image; see the releases page", and the dialog's
  `Release notes` button stays available. Knowing earlier would need the check
  to carry the file list.
- The CI gate `check-host-fs.py` scans `gui/src` like `tui/src`, so it exempts
  `gui/src/bundle/` by name (`GUI_EXEMPT`). Direct `std::fs` calls anywhere else
  in `gui` are still flagged, and reviewers must watch the exempt folder by hand.
- The helper shells out to `codesign`, `hdiutil` and `open`. Tests use a stubbed
  command runner, and the real path needs a manual check on a signed build.
