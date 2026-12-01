# 0057. Stable download names are release assets on GitHub

Date: 2026-11-12

## Status

Accepted

## Context

Every release file carries its version in the name, for example `kimun-gui-0.24.8-macos-arm64.dmg`. The README cannot link to the newest build without editing it on each release. We want one permanent link per platform.

GitHub serves `releases/latest/download/<name>` for the release that holds the "Latest" badge. The app release reclaims that badge on every stable release, and the server release sets `make_latest: false`, so the link always names the newest stable app release.

The site at `kimun.2co.dev` is GitHub Pages. Pages cannot send HTTP redirects, so redirect pages fail for `curl`. Copying the files into Pages re-uploads every binary on each docs deploy and counts against the Pages limits (100 MB per file, 1 GB per site).

## Decision

The release workflow attaches a second copy of each archive with no version in its name, for both apps and all five platforms. The set is `kimun[-gui]-<platform>.tar.gz` and `.zip`, and `kimun-gui-macos-<arch>.dmg`. Raw binaries get no alias, because the updater and `install.sh` find them by versioned name.

Each alias is a byte-identical copy. It has its own line in `checksums-sha256.txt`, so the existing minisign signature covers it, and `latest.json` lists it.

The README links to the aliases through `github.com/.../releases/latest/download/`. The docs site gets a download page at `/releases/` that lists the same links by platform. Moving the files to a CDN later changes the link targets and nothing else.

## Consequences

The alias names become a public contract: a rename breaks every link that was shared. The links start with `github.com`, not with the project domain. A prerelease also gets aliases, but the "Latest" link never reaches them. Each release stores its archives twice.
