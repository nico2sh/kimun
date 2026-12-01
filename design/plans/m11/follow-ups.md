# M11 follow-ups (installer and release)

From the comparison with herdr's installers (`https://releases.herdr.dev/app/install.sh` and `install.ps1`, read 2026-11-09, not run).
The small set (friendly missing-build error, Rosetta, early tool check, Windows-shell hint) is done in `install.sh`; these are left.

1. **A static release manifest** (`latest.json`: version, per-platform url + sha256), published by the release workflow to the docs
   site, read by `install.sh` and by `update::provider`. Fixes two real weaknesses of the GitHub API lookup: it lists only the newest
   100 releases across three tag series (app, core, server) so the app release can fall out of the window, and unauthenticated calls
   are limited to 60/hour/IP (shared NATs, CI). Also lets `--gui` pick the newest release that has a desktop build.
2. **`install.ps1` for Windows** (`irm https://kimun.2co.dev/install.ps1 | iex`), for both apps; today Windows is the zip from the
   releases page. What herdr's gets right and we should copy:
   - one `& { ... }` scope so `irm | iex` does not leak variables into the caller; `throw`, never `exit` (exit closes the person's window);
   - no admin: `%LOCALAPPDATA%\Programs\<app>`; Start-menu shortcut through `WScript.Shell`;
   - the user PATH edited raw in the registry (`DoNotExpandEnvironmentNames`, keeping `ExpandString` kind) plus a throw-away user
     variable set/unset so running programs hear the environment changed;
   - a running app's folder can be renamed, not deleted: move the old one to `.old`, remove it now or next install;
   - Windows' own `System32\tar.exe` and `curl.exe` (Git Bash's tar takes `C:\` for a remote host); checksum with .NET `SHA256`, not
     `Get-FileHash` (breaks when PowerShell 7 starts 5.1); arch from `PROCESSOR_ARCHITEW6432`;
   - not to copy: the `?src=install|reinstall` download-counter query.
   Our `build.rs` already embeds the icon; the shortcut would use the exe's.
3. **PARTLY DONE (2026-11-12): Signatures, not just same-origin checksums.** Releases are minisign-signed and the three installers pin the key since app 0.24.11 and server 0.6.0 (verified against the real releases on Linux). Left: the in-app updater still trusts the sha256 in `latest.json` and checks no signature; `install.ps1` verification never ran on a real Windows machine; the no-minisign warning path was not run against the real release. Original problem: `install.sh` and the updater verify a sha256 fetched from the same server as the
   file: that catches corruption, not tampering. Options: minisign or cosign over `checksums-sha256.txt`, or GitHub artifact
   attestations. macOS `.app`s get this from notarization.
4. **DONE (slice D, 2026-11-10; first real run on a Mac against 0.24.10 worked, 2026-11-12): macOS: `install.sh --gui` installs the signed `.app`** into `~/Applications` (slice 5 now produces it as a `.dmg`; a curl installer
   would want a `.app.zip` asset, or mount the `.dmg` with `hdiutil`): verify the signature, `lsregister -f`; a curl download carries no
   quarantine flag. Its update path stays the `Bundle` channel (whole new download). A Homebrew cask for the `.dmg`.
5. `--uninstall` DONE 2026-11-10 in install.sh, install-server.sh, install.ps1 (the .ps1 one is untested until the Windows CI leg runs; no pwsh here). `shellcheck` in CI DONE. Maybe still: a `--version` flag beside `KIMUN_VERSION`, `shellcheck` in the lint job.
