# 0080. The desktop app package carries and owns the terminal app

Date: 2026-12-10

## Status

Accepted on 2026-12-10. The spec is `design/specs/2026-12-10-terminal-app-update-design.md`.

This decision reverses the rule that the desktop app never installs or updates the terminal app (`CONTEXT.md`, the GUI entry). It amends ADR-0013 with one new install channel, and it extends the bundle swap of ADR-0056 to the terminal app inside the bundle.

## Context

Releases ship the desktop app and the terminal app together, at the same version. Both apps write the same notes index, and two versions can disagree on its format. Today the two apps install and update apart. A user who updates only one of them gets a terminal app mismatch. The desktop app warns about it at launch and tells the user to run `kimun update` in a terminal.

The user wants the desktop app to keep the terminal app at its own version, so that the mismatch cannot happen.

## Decision

1. Each desktop release package (the macOS `.dmg`, the Linux archive and the Windows zip) also contains the `kimun` terminal binary of the same version.
2. A terminal app that the desktop app installs from its own package is an owned terminal app. It belongs to a new install channel. It never updates itself. `kimun update` and its update dialog tell the user to update the desktop app.
3. When the desktop app updates itself, it updates the owned terminal app in the same step, from the same package. There is one download and one update for both apps.
4. The user starts each install of the terminal app. The button is on the terminal app row in Preferences and on the launch mismatch warning. The desktop app never installs it silently.
5. The desktop app can take over a terminal app of the `Script` or `Direct` channel. The takeover puts a link to the owned copy at the path of the old file, so the user's `PATH` needs no change. Where links are not possible, it puts a copy. The desktop app never takes over a terminal app of the `Brew`, `Cargo` or `Unknown` channel. For those it keeps today's notice.
6. `install.sh` and `install.ps1` with no option install the desktop package and an owned terminal app. With `--tui` alone they install the standalone terminal app, as today.
7. The standalone terminal release asset stays, with all its channels. Terminal-only users, brew, cargo and `install.sh --tui` use it.
8. The terminal app never installs or updates the desktop app.
9. A desktop app that cannot update itself never owns a terminal app. Self-update is possible on the `Script` and `Direct` channels on Linux and Windows, and the `Bundle` channel on macOS with a writable app folder.
10. On Linux and Windows, the owned `kimun` sits next to `kimun-gui` in the install directory, and the marker says `channel = "desktop"`. The update replaces both files. If a replace fails, it restores the old files. On macOS, `kimun` sits inside `Kimun.app`, and a link at the marker's directory (default `~/.local/bin`) points to it. The bundle swap of ADR-0056 then updates both.
11. The desktop self-update downloads the package archive on every platform and checks it against `checksums-sha256.txt`.
12. The uninstall of the desktop app also removes the owned terminal app and its link.

## Considered options

- The desktop app runs `kimun update` as a child process. Rejected. It installs the latest release, not the desktop app's version, and it depends on the channel that the child works out for itself.
- The desktop app downloads the terminal binary of its own version as a second step of its update. Rejected. It needs two downloads. A failed second download leaves a new desktop app next to an old terminal app, which is the mismatch that this decision removes.
- Keep the two apps apart and only warn. Rejected. This is today's behavior, and the user wants it gone.

## Consequences

- Each desktop download grows by the size of the terminal binary (about 17 MB on Linux x64, against 44 MB for the desktop binary).
- The build workflow and `verify-release-assets.sh` put `kimun` into each desktop package and make sure that it is there.
- On macOS the `kimun` binary inside `Kimun.app` needs its own signature before the app is signed, because the signing script does not use `--deep`.
- The desktop self-update on Linux and Windows downloads the package, not the raw `kimun-gui` binary, so that both binaries come from one download.
- The raw `kimun-gui` asset stays, so that desktop apps released before this change can still update.

## Amendment, 2026-12-11: a raw macOS desktop app

Items 9 and 11 do not name one case: a `kimun-gui` binary on macOS that is outside `Kimun.app`. The user ruled on it in decision 1 of `design/plans/2026-12-10-install-route-plan.md`.

- A raw `kimun-gui` on macOS outside `Kimun.app` has the install route `ReplaceBinary`. It replaces only its own binary from the raw `kimun-gui` asset, as before this ADR.
- It never owns a terminal app, because item 9 grants ownership only to a desktop app that updates from the package or the bundle.
- Item 11 therefore applies to a desktop app on Linux and Windows outside a bundle. The macOS bundle updates from its `.dmg` image (item 10), and a raw macOS binary from the raw `kimun-gui` asset.

The install route lives in `tui/src/update/route.rs` (see "Install route" in `CONTEXT.md`).
