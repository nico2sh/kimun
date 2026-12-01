# kimun-server install/update channels — design (2026-07-15)

Approved design for a simple download/install/update story for `kimun-server`.

## Channels

| Channel | Audience | Install | Update |
|---------|----------|---------|--------|
| `install-server.sh` | Linux/macOS bare metal | `curl -fsSL https://kimun.2co.dev/install-server.sh \| sh` | re-run the same command |
| `ghcr.io/nico2sh/kimun-server` | homelab / NAS / VPS | `docker run` / compose | `docker pull` |
| cargo | from source | `cargo install --git https://github.com/nico2sh/kimun kimun_server` | same |

Windows bare metal: release zip only, documented. No Intel Mac binaries
(ort 2.0.0-rc.12 dropped x86_64-apple-darwin prebuilts) — script errors with
pointers to docker/cargo.

## install-server.sh

Sibling of `install.sh`, same skeleton (platform detect, latest stable
`kimun_server-v*` tag via releases API, checksum-verified tar.gz into
`~/.local/bin`). Differences:

- Idempotent: `kimun-server --version` equal to latest → "already up to date".
- `--service` flag: seeds a ready-default `~/.config/kimun/server.toml`
  (SQLite + fastembed — a *plain* first run would generate an UNCONFIGURED
  config per adr/0022/0024, and the embedder is not editable from the web UI),
  then writes + enables a systemd user unit (Linux) or launchd agent (macOS)
  with `WorkingDirectory=~/.local/share/kimun` so the fastembed model cache
  lands there.
- On update, restarts the service if one is set up.
- No install marker — the server has no self-update channel logic.
- Published by docs.yml at kimun.2co.dev next to install.sh.

## Docker

`server/docker/{Dockerfile,entrypoint.sh,server.toml.default}` + a `docker` job
in build-server.yml. No Rust compile in Docker: the job downloads the
`dist-linux-x64`/`dist-linux-arm64` artifacts built in the same run and buildx
copies per `TARGETARCH`, pushing multi-arch
`ghcr.io/nico2sh/kimun-server:<version>` (+ `:latest` for non-prerelease) with
`GITHUB_TOKEN` (`packages: write` scoped to that job).

- Base `debian:bookworm-slim` + ca-certificates (glibc binary; TLS roots for
  model download and LLM calls).
- Single volume `/data`: seeded `server.toml`, SQLite store
  (`/data/rag_sqlite`), fastembed cache (`WORKDIR /data` →
  `/data/.fastembed_cache`).
- Entrypoint copies the baked default config to `/data/server.toml` when
  missing and always starts `kimun-server --config /data/server.toml`.
  `--default-config` is unusable here: it never *reads* the file, so web-UI
  edits would be ignored on restart.
- Config binds `0.0.0.0` (container requirement); docs push `[auth]` token.

## Docs

- server/README.md install section rewritten (stale "no prebuilt binaries").
- docs/content/using-kimun/server.md: three-channel install/update section +
  compose example.

## Out of scope (YAGNI)

Uninstall, server self-update subcommand, Windows service, crates.io publish.
