# Plan: stable download names (ADR-0057)

Goal: every release carries a versionless copy of each archive, so the README and the site link to `releases/latest/download/<name>` and never change.

Alias set, per app (`kimun`, `kimun-gui`) and platform (`linux-x64`, `linux-arm64`, `macos-x64`, `macos-arm64`, `windows-x64`):

- `<app>-<platform>.tar.gz` (Linux and macOS) or `<app>-<platform>.zip` (Windows)
- `kimun-gui-macos-<arch>.dmg` (the terminal app has none)

No alias for raw binaries.

Each slice ends green: its own test, then `bash .github/scripts/test-release-dist.sh` and `test-verify-release-assets.sh`.

## Slice 1: the packaging script makes the aliases

File: `.github/scripts/release-dist.sh`.

- In `package`, after the versioned assets exist and before the checksum step, copy each archive and `.dmg` to its versionless name. Derive the name by removing `-${version}` from the versioned name, so the rule lives in one place.
- Add the alias names to the `files` list that feeds `sha256sum`. The existing globs (`kimun-*.zip`, `kimun-*.tar.gz`, `kimun-*.dmg`) already match them, so check that no alias is listed twice.
- Update the header comment (the Names line).

Test (`test-release-dist.sh`): after `package`, every alias exists, is byte-identical to its versioned file (`cmp`), and has a checksum line equal to the versioned file's line. With `.dmg` files present, the two `kimun-gui-macos-<arch>.dmg` aliases exist. Without them, none exists.

## Slice 2: the verifier knows the aliases

File: `.github/scripts/verify-release-assets.sh`.

- For each platform and app, require the alias, require a checksum line, and require its checksum to equal the versioned file's. Require the `.dmg` aliases when `EXPECT_DMG=1` and when the versioned `.dmg` exists.
- Fix the final "nothing else under the app's names" loop: it must accept the alias names, and must still reject a stray or misnamed file.
- Update the header comment.

Test (`test-verify-release-assets.sh`): a release with a missing alias fails, a release with an alias that differs from its versioned file fails, a stray `kimun-gui-extra.tar.gz` still fails, a complete release passes.

## Slice 3: the workflow uploads them

File: `.github/workflows/build.yml`.

- Check the upload globs. `kimun-*.zip`, `kimun-*.tar.gz` and `kimun-*.dmg` already match the aliases, so the likely change is a comment that says so. Do not add new globs unless the dry run shows a missing file.
- Dry run: run the `release` workflow by hand and read the `release-assets` artifact. Make sure that it holds the aliases and that the checksum lines are right.

Check `.github/scripts/release_manifest.py` and its test: aliases enter `latest.json` because the manifest keys assets by their names in `checksums-sha256.txt`. Make sure that the awk readers in `install.sh` and `install-server.sh` still find their versioned names. Add one case to `test_release_manifest.py` with alias lines among the checksums.

## Slice 4: the updater and the installers ignore the aliases

No code change is expected. Prove it instead:

- `tui/src/update/platform.rs` and `bundle_asset_name` build versioned names, so they never pick an alias.
- Run `bash .github/scripts/test-install.sh` and `cargo test -p kimun-notes update` with an alias in the fake release.

If one test shows a consumer matching by prefix or suffix, fix that consumer. This is the only slice where the plan can change.

## Slice 5: the README and the download page

- New page `docs/content/releases/_index.md` (served at `/releases/`). It lists the links by platform, in prose and short lists, for both apps. Every link is `https://github.com/nico2sh/kimun/releases/latest/download/<alias>`. Say that the Linux and macOS archives hold the binary at the root, that the `.dmg` is signed and notarized, and that `checksums-sha256.txt` and its `.minisig` sit in the same release. Check the repository slug against the existing links in `README.md` before writing.
- `README.md`: in Installation, add a short "Direct download" section with the main links (desktop app per platform) and a link to the `/releases/` page. Keep the install script first.
- Weight the page so it sits after the installation page. Check that the docs build passes (`zola check` as in `docs.yml`).

## Slice 6: gates and docs of the gates

Run the full gate set from the memory note: fmt, module boundary, `check-host-fs.py`, `check-logic-layer.sh`, cold clippy, bench-profile check, docs with `-D warnings`, tests, plus `shellcheck` on the two changed scripts and the Python tests.

## Manual checks (need a real tagged release)

- After the first stable release with aliases, `curl -fsSLI https://github.com/nico2sh/kimun/releases/latest/download/kimun-gui-macos-arm64.dmg` returns a redirect to the new release's file.
- A server release made after an app release does not move the link (`make_latest: false`).
- A prerelease does not move the link.
- Releases made before this change have no aliases: the links fail until the first release that has them.

## Risks

- The alias names are a public contract. Do not rename them later.
- Archives are stored twice per release. This is small next to the signed `.dmg` size.
- If a release is re-run, the upload overwrites assets of the same name. Check that `softprops/action-gh-release` does that for the aliases (it does for versioned files today).
