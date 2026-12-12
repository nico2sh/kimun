# The desktop app carries and updates the terminal app

Date: 2026-12-10. Status: approved on 2026-12-10. Decision record: `design/adr/0080-the-desktop-app-package-carries-and-owns-the-terminal-app.md`.

## Intent

Releases ship the desktop app and the terminal app (`kimun`) together, at the same version. Both apps write the same notes index, and two versions can disagree on its format. Today the two apps install and update apart. A user who updates only one of them gets a terminal app mismatch. The desktop app then warns at launch and tells the user to run `kimun update` in a terminal.

This feature removes the mismatch at its source. The desktop release package carries the terminal app of the same version. The desktop app installs it, or takes over an existing one, and then updates it in the same step as itself. One download updates both apps, so their versions cannot drift apart.

The app has about a hundred users. The design takes the simplest path that removes the mismatch, and it documents rare edge cases instead of adding code for them.

## Goals

- A user who uses both apps updates them with one action and one download.
- An owned terminal app always has the same version as the desktop app.
- An existing `install.sh` or hand-downloaded terminal app can come under the desktop app with one confirmed click.
- `install.sh` and `install.ps1` with no option set up an owned terminal app from the first day.

## Non-goals

- The terminal app never installs or updates the desktop app.
- `kimun-server` is not part of this feature.
- No change to the brew and cargo channels or to the standalone terminal app release.
- No migration that pushes existing users. Existing users find the takeover in Preferences, in the mismatch warning, or in a new run of the installer.

## Anti-goals

- The desktop app never changes a terminal app that brew or cargo installed, or one whose channel it cannot tell.
- The desktop app never installs the terminal app silently, and never asks for an administrator password.
- A failed install or update never leaves a broken `kimun`. The old file comes back.

## Approaches

Three ways were weighed.

1. The desktop app runs `kimun update` as a child process. Rejected. It installs the latest release, not the desktop app's version. It also depends on the channel that the child works out for itself. A brew or cargo user then clicks a button that does nothing.
2. The desktop app downloads the terminal binary of its own version, as a second step of its own update. Rejected. It needs two downloads. A failed second download leaves a new desktop app next to an old terminal app, which is the mismatch this feature removes.
3. The desktop release package carries the terminal binary, and one update installs both. Chosen by the user. The release unit and the update unit are the same thing. The cost is a bigger desktop download and changes to the build and signing. On Linux x64 the download grows by about 17 MB, on top of 44 MB.

## Terms

- Owned terminal app: a terminal app that the desktop app installed from its own package, or took over. Its install channel is `desktop`. It is defined in `CONTEXT.md`.
- Install directory: the directory in the install marker (`install.toml`, field `install_dir`).
- End-user text calls an owned terminal app "the terminal app that comes with the desktop app".

## Design

### Release packages

- Each desktop package also contains the `kimun` binary of the same version and platform:
  - Linux: `kimun-gui-<v>-<platform>.tar.gz` holds `kimun` at its root, next to `kimun-gui` and `share/`.
  - Windows: `kimun-gui-<v>-windows-x64.zip` holds `kimun.exe` next to `kimun-gui.exe`.
  - macOS: `Kimun.app/Contents/MacOS/kimun`, next to `kimun-gui`, inside the `.dmg`.
- `release-dist.sh` puts the binary into the desktop dist directory. `macos-bundle.sh` puts it into the bundle.
- `macos-sign.sh` signs the inner `kimun` (hardened runtime, timestamp, same identity) before it signs the app, because the app signature does not use `--deep`.
- `verify-release-assets.sh` makes sure that each desktop archive holds the terminal binary. On Windows that binary must be a console program.
- The standalone terminal assets stay as they are. The raw `kimun-gui-<v>-<platform>` asset also stays, so that desktop apps released before this feature can still update themselves.

### The `desktop` install channel

- A new `InstallChannel::Desktop`. It is not eligible for self-update and has no upgrade command.
- Detection:
  - Linux and Windows: the marker says `channel = "desktop"` and its `install_dir` is the directory of the executable. This works for both apps: for the desktop app it means "update both", for the terminal app it means "owned".
  - macOS: a terminal binary inside `.app/Contents/MacOS/` is `Desktop`. The desktop app binary at that place stays `Bundle`, as today.
- The terminal app on the `desktop` channel:
  - If a new release exists, `kimun update` says so. It then prints "This terminal app comes with the desktop app. Update the desktop app to update it." It installs nothing.
  - The update notice inside the terminal app shows the same text and has no install button.
- The desktop app treats the `desktop` channel as eligible for self-update (Linux and Windows).

### Where the files live

- Linux and Windows: the owned `kimun` sits next to `kimun-gui` in the install directory (default `~/.local/bin` on Linux, `%LOCALAPPDATA%\Programs\kimun` on Windows). The marker says `channel = "desktop"`.
- macOS: `kimun` stays inside `Kimun.app`. A link at `<install_dir>/kimun` points to it, with `~/.local/bin` as the default directory. The marker records `channel = "desktop"` and that `install_dir`.
- On Linux and macOS, a takeover of a `kimun` at another path replaces that file with a link to the owned copy. The user's `PATH` then needs no change.

### When the desktop app offers to install or take over

The desktop app offers an install or a takeover in one case only. All of these must be true:

1. The desktop app can update itself: `Script` or `Direct` on Linux and Windows, `Bundle` with a writable app folder on macOS.
2. One of the two cases below applies:
   - Install: no `kimun` is found.
   - Takeover: the found `kimun` has channel `Script` or `Direct`, and its version is the same as or older than the desktop app's version. On Windows, the found `kimun.exe` must also be in the install directory.

The desktop app works out the channel of the found `kimun` from its path. It uses the rules that `channel::detect` uses for the running executable. First comes the marker, but only for a matching `install_dir`. Then comes the path heuristic. Anything else is `Unknown`. This needs a new function that classifies a given path.

In every other case, the desktop app keeps today's read-only row and today's notice. Brew and cargo installs get their upgrade command. A newer terminal app gets the text that tells the user to update the desktop app.

### Where the user starts it

- Preferences > Display, terminal app row:
  - No `kimun` found: an "Install terminal app" button.
  - Takeover possible: an "Update with the desktop app" button.
  - Owned: the row says "Comes with the desktop app, version X". It has no button.
- The launch mismatch warning with a takeover possible: "Update the terminal app" comes first and opens the takeover dialog. "Do not warn for these versions" comes second. The kit `Notification` takes one `action`, and the code now puts the action button in the content (`ToastAction::attach` in `gui/src/workspace.rs`). The second button goes on the same row. When no takeover is possible, the warning stays as it is today.
- The setup assistant gets no new step.

### Confirmation

- A takeover asks once, in a dialog. The dialog names the path of the file and says what changes. The terminal app that comes with the desktop app, at version X, replaces the file. After that, `kimun update` tells the user to update the desktop app.
- A fresh install asks nothing. The click is the request.

### The install and the takeover

1. Get the terminal binary of the desktop app's own version:
   - macOS: the copy inside the running `Kimun.app`.
   - Linux and Windows: download the `kimun-gui-<v>-<platform>` archive of the desktop app's own version from the fixed GitHub download address (`releases/download/<tag>/<asset>`). Make sure that it matches the `checksums-sha256.txt` of the same release. The release manifest is not extended, because it knows only the latest release.
2. Put it in place:
   - Linux and Windows: stage it next to the target, then rename it over the target. On Windows a running `kimun.exe` is renamed aside first, as `install.ps1` does.
   - macOS: create the link. For a takeover, the link replaces the old file.
3. Write the marker with `channel = "desktop"` and the install directory.
4. Run `kimun --version` on the path that was found or created, and compare the result with the desktop app's version.
5. Success: a toast says "The terminal app is now version X and updates with the desktop app", and the Preferences row updates. Failure at any step: the old file comes back, and an error toast gives the reason.

All of this runs on the blocking pool, never on the UI thread. Every file operation goes through `kimun_core::system` (`CLAUDE.md`, design/adr/0044).

### The desktop self-update

- Linux and Windows: the desktop app downloads the archive of the new version, not the raw `kimun-gui` binary, and makes sure that it matches `checksums-sha256.txt`. It replaces `kimun-gui`. When the marker says `desktop`, it also replaces `kimun` in the install directory. If the second replace fails, it puts both old files back and reports the error. The restart after the update stays as it is.
- macOS: the bundle swap of design/adr/0056 replaces the whole `Kimun.app`, so the owned `kimun` inside it changes with it. The link needs no change.
- On Windows, a `kimun.exe` that runs in a terminal during the update is renamed aside, as the self-update already does for the running exe.

### Installers

- `install.sh` and `install.ps1` with no option:
  - Install the desktop package.
  - Put the owned terminal app in place: the file next to `kimun-gui` on Linux and Windows, the link into `Kimun.app` on macOS.
  - Write the marker with `channel = "desktop"`.
  - If another `kimun` comes first on `PATH`, print a note with its path. Never remove it.
- `--tui` alone: the standalone terminal app, as today.
- `--gui` alone: the desktop app only, with no `kimun` command. A script-installed `kimun` already in the same directory stays untouched, and the marker keeps its `script` channel.
- Uninstall of the desktop app: also removes the owned terminal app and its link.

### Texts to amend

- `CONTEXT.md`: the GUI entry and the install channel entry, and the new "Owned terminal app" term. These are done.
- The module doc of `gui/src/workspace/terminal_app.rs`, which says that the window never installs or updates the terminal app.
- The module doc of `tui/src/update/terminal_app.rs`, which says that nothing there installs or updates the terminal app.
- `tui/src/logic/update.rs`: new texts for the buttons, the dialog, the toasts and the `desktop` channel notice.
- Docs: `docs/content/getting-started/installation.md`, `docs/content/using-kimun/desktop-app.md` and `docs/content/getting-started/troubleshooting.md`. The troubleshooting page covers the broken link after the user moves or deletes `Kimun.app` on macOS, with the command that removes or fixes it.

## Edge cases, handled by documentation only

- macOS: the user moves `Kimun.app` or drags it to the Trash. The link at `~/.local/bin/kimun` breaks, and the shell says "no such file". The docs give the command to fix it.
- A brew or cargo `kimun` earlier on `PATH` hides the owned one. The installer prints a note. The desktop app shows what it finds first.

## Tests

- Unit tests with fakes for the channel of a given path, the offer rules (each row of "When the desktop app offers"), the install and takeover steps with rollback, and the two-file replace with rollback.
- In CI, `verify-release-assets.sh` makes sure that the new archive contents are there.
- Tests by hand on a real release build: the signed and notarized macOS `.dmg` with the inner `kimun`, a takeover on Linux, and an update on Windows while `kimun` runs in a terminal.

## Left to the builder

- The exact module layout and names, within the rules of `CLAUDE.md`.
- The exact button and dialog wording, within the texts above.
- How the two-button toast row fits the kit.
