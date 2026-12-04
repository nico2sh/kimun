# 0059. The app updates a local server, and only one that the install script put there

Date: 2026-11-14

## Status

Superseded by design/adr/0071. It was: Accepted

## Context

The app shows a notice when a newer Kimün server exists. The notice says "update it the way you installed it". The user then runs `install-server.sh`. That script had a bug. With `--service` on Linux it ran `systemctl --user enable --now`, which does not restart a unit that already runs. The new binary was on disk, but the old server kept running.

The user also wants to update the server from the app, the way the app updates itself (ADR-0014, ADR-0056). The server is harder than the app. It can run on another machine, in Docker, or from Cargo. The app cannot tell which. A wrong guess replaces a binary that something else owns, or leaves the old process running.

## Decision

**The app updates a server that the install script put on this machine and set up as a service. Every other server keeps the notice and gets no button.**

- `install-server.sh` writes a server install marker, `server-install.toml`, next to `server.toml`. It records the install folder and the service kind: `systemd`, `launchd`, or `none`.
- The script restarts the service whenever it replaces the binary, with or without `--service`. This fixes the bug where the old server keeps running.
- Before the app offers the update, all of these must be true:
  - The marker is valid, and the binary and the service file that it names exist.
  - The service is active.
  - The configured server URL points at this machine.
  - The platform is Linux or macOS.
- A server installed before this change has no marker, so it gets no button until the user runs the script once. The app never guesses from a path or a unit file.
- The app does the update in its own code, in a `server_manage` module of the terminal crate. It does not run the script. The module checks the minisign signature of `checksums-sha256.txt` against a key pinned in the app. It takes the digest from the signed file and unpacks the archive. It keeps the old binary and swaps the new one in. Then it restarts the service through `systemctl --user` or `launchctl`.
- After the restart the app asks the server for its version. If the new version does not answer in time, the app puts the old binary back, restarts the service again, and reports the failure. The same rollback covers a Docker container that answers at the same URL while an old script install still exists on the disk.
- The terminal app keeps its notice. It can call `server_manage` later.

## Safeguards

A review of the first version added these rules. Each closes a way for the update to go wrong.

- The old binary is never moved away. A hard link keeps it as the backup, and one rename puts the new binary over the real name. A crash at any point leaves a working binary under the real name.
- A lock file in the install folder allows one update at a time. A lock older than 15 minutes is taken over, because a crash left it.
- The version floor is the installed binary: the app runs `kimun-server --version` and refuses any release that is not newer. The release signature carries no version or date, so a manifest that names an old signed release is stopped here and not by the signature. A signed floor in the release itself would need a change to the release process.
- The update counts as done only when the new version answers five times in a row and the service still runs. The backup stays until then.
- A rollback counts as done only when the old server answers again. An old server that predates version reporting counts when it answers at all.
- The app offers the update only when the port in the address matches the port in `server.toml`, which is the service's own configuration. A container on another port is not the server that the service runs.
- Every program the update calls (`--version`, `systemctl`, `launchctl`) has a time limit. A download or an unpacked binary over its size limit is an error, not a cut-off file.
- The script writes an absolute, escaped install folder in the marker. It restarts a running service only when the binary or the unit changed.

## Considered Options

- **Run `install-server.sh` from the app.** Rejected. The app runs a downloaded shell script, there is no rollback, and the app cannot check that the new server came up.
- **Offer the update on any local server.** Rejected. The app cannot tell a script install from Docker or Cargo. It can replace a binary that nothing uses and report success.
- **Keep the notice and fix the script.** Rejected. It fixes the bug but not the wish to update from the app.
- **Find the server process and restart it directly.** Rejected. The app did not start that process, and finding it is unreliable. A service manager is the one dependable way to restart a server.

## Consequences

- The app now checks a minisign signature for the server. The app's own update still trusts the sha256 in `latest.json`. The two paths differ on purpose, because a service binary runs unattended.
- The app gains two small dependencies, `minisign-verify` and `tar`. It also uses `flate2`, which is already in the build.
- Old installs need one run of the script before the button appears. This is the price of never guessing.
- A server that changes its data format at start may not run on the old binary after a rollback. The app cannot know this. The backup is kept until the new server is steady, but a rollback after a data change is the user's to check.

## Amendment, 2026-12-03: superseded

The Kimün server was removed, with its installer, its install marker and the update of a local server by the app. Nothing replaces them.
