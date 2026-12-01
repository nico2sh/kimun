# 0014. Self-update is hand-rolled (ureq + self-replace + raw-binary assets), not the `self_update` crate

Date: 2026-06-14

## Status

Accepted

## Context

ADR-0013 establishes that kimün self-updates on the script and direct channels.
This ADR fixes *how* — which carries an unusually strong constraint: kimün's
release profile is tuned hard for binary size (`opt-level = "z"`, `lto = true`,
`codegen-units = 1`, `strip = true`, `panic = "abort"`), and the binary currently
has **no HTTP client at all** — `rmcp` talks over stdio, not HTTP. Any update
mechanism that pulls a full async HTTP+TLS stack is a large, visible regression
against that size goal.

The obvious off-the-shelf answer is the `self_update` crate, which does
GitHub-release discovery, download, checksum, and in-place replacement in one
dependency. But it pulls `reqwest` (→ `hyper`/`tower`/the async TLS stack), which
is precisely the weight the profile is built to avoid.

Existing assets and deps that constrain the design:

- Releases publish per-platform archives (`.tar.gz` / `.zip`) plus
  `checksums-sha256.txt`. Decompressing those client-side would add `tar` and
  `zip` dependencies purely for self-update.
- `sha2` and `semver` are already in the dependency tree (transitively); `tar`,
  `zip`, and any HTTP client are not.

## Decision

**Self-update is hand-rolled from minimal parts, and the release adds a raw
binary asset so the client never decompresses anything.**

- **HTTP: `ureq` + `rustls`**, run on `tokio::task::spawn_blocking`. A blocking
  client on a blocking task is sufficient for one API request and one download,
  and its dependency tree is a fraction of `reqwest`'s. `rustls` avoids a system
  OpenSSL dependency.
- **Discovery:** `GET /repos/nico2sh/kimun/releases?per_page=100`, then take the
  newest tag of the form `kimun-notes-v{version}` whose version carries no
  pre-release suffix. **`/releases/latest` cannot be used:** the repo publishes
  two interleaved tag series — `kimun-notes-v*` (the app) and `kimun_core-v*`
  (the core library) — and "latest" is the newest of *either*, frequently a core
  release that has no platform binaries. The releases list is returned
  newest-first, so the first stable `kimun-notes-v*` entry is the latest app
  release (no `sort` needed). The version is stripped of its `kimun-notes-v`
  prefix and compared with the compiled-in version; hyphenated (pre-release)
  tags are skipped, satisfying the stable-only policy. Pre-release status comes
  from the **tag hyphen**, not GitHub's `prerelease` boolean — that flag is
  unreliable in this repo (release-plz has marked plain stable releases such as
  0.17.0/0.18.0 as prerelease), and the tag convention is the shared source of
  truth with `install.sh`.
- **Asset: raw, uncompressed per-platform binaries.** `build.yml` publishes
  `kimun-{version}-{platform}` alongside the existing archives and extends
  `checksums-sha256.txt` to cover them. The client downloads the raw binary for
  its compile-time platform, verifies it with `sha2` against the published
  checksum, and swaps — **no `tar`/`zip`/decompression dependency**.
- **Swap: the `self-replace` crate.** It is tiny and encapsulates the
  cross-platform live-executable replacement (atomic rename over the target on
  Unix; the rename-self-then-move dance on Windows) that is easy to get subtly
  wrong by hand.

Net new dependencies: `ureq`, `rustls`, `self-replace`. Everything else
(`sha2`, `semver`) is already present.

## Considered Options

- **The `self_update` crate.** Rejected: pulls `reqwest`/`hyper`, the size
  regression the profile is designed to prevent. The convenience does not justify
  the weight for a once-a-day check plus an occasional download.
- **`reqwest` directly (async, integrates with the existing tokio runtime).**
  Rejected for the same size reason. Async ergonomics buy nothing for two
  sequential network calls that `spawn_blocking` handles cleanly.
- **Reuse the existing `.tar.gz` / `.zip` archives and decompress client-side.**
  Rejected: adds `tar` (+`zip` on Windows) and extraction logic to the binary,
  directly fighting the size goal, to avoid a small `build.yml` change.
- **A gzip-only `binary.gz` asset** (reuses `flate2`, already in tree; no
  `tar`/`zip`). A viable middle ground, rejected only because raw binaries need
  *zero* client-side decompression and the extra asset costs the release nothing.

## Consequences

- `build.yml` now owns a contract the client depends on: raw `kimun-{version}-
  {platform}` assets and their checksum lines must keep being published with
  stable names. Dropping or renaming them silently breaks self-update — this is a
  release-pipeline obligation, not just a code detail.
- The platform string is resolved at compile time from the target
  (`linux-x64`, `macos-x64`, `macos-arm64`, `windows-x64`) and must match the
  names `build.yml` emits. The two are coupled and must change together.
- `ureq` is blocking by design; all update work is confined to `spawn_blocking`
  so the TUI event loop never stalls. Network or verification failure is logged
  and swallowed — the check is best-effort and never blocks launch or note
  operations.
- Checksum verification is mandatory before any swap: a download that fails its
  `sha2` check is discarded and the swap is aborted.
