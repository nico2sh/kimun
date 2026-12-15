# 0044. Filesystem operations live in `nfs` and `system`; the boundary is a CI check

Date: 2026-08-07

## Status

Accepted

## Context

CLAUDE.md has always said that file operations belong in core, never in the
TUI. The TUI had roughly forty of them anyway.

Not from carelessness. `nfs` is **vault-scoped**: it addresses notes with
`VaultPath` inside one workspace directory, and almost nothing it exposes is
public. The TUI's file work is **host-scoped** — its own config file, the
per-workspace index cache, history files, the log file, a downloaded binary, a
directory picker. There was no seam to route those through, so each caller
improvised, and the improvisations disagreed. Three Windows bugs in one week
landed in three different files, each of which had answered "how do I make this
path usable" its own way. A rule with nowhere to go is a rule that gets
ignored.

ADR-0021 established the same discipline for note paths inside the index;
ADR-0042 established that a module boundary the compiler no longer enforces can
be kept by a CI check instead. This decision applies both to filesystem access.

`kimun_core::system` now exists as the host-scoped counterpart to `nfs`,
carrying `SystemPath` (absolute and normalized by construction), the app's
directory layout, and the operations whose behaviour is OS-specific:
cross-volume moves, atomic replace, permissions, canonicalization, directory
creation and removal.

## Decision

**Every filesystem operation lives in `core/src/nfs` (vault-scoped) or
`core/src/system` (host-scoped). In the TUI, the operations that differ by
platform or carry an invariant go through `kimun_core::system`. A CI script
enforces both.**

The TUI rule is deliberately narrower than "no `std::fs`". Guarded:

- `rename`, `copy`, `remove_file`, `remove_dir*` — cross-volume behaviour,
  sidecar files, and delete semantics differ by host
- `create_dir*`, `canonicalize` — the verbatim-path trap on Windows lives here
- `set_permissions` — a unix concept with no Windows equivalent
- `write` — a truncating write is a crash away from a half-file; callers want
  `replace_atomically`

Not guarded: `read_to_string`, `File::open`, `OpenOptions`, `metadata`.
`read_to_string` behaves the same on every platform and holds no invariant;
wrapping it would produce a pass-through with no leverage — an interface as
wide as its implementation, which is the shape this codebase spends its
refactors removing.

Test code is exempt. A test creating and deleting its own `TempDir` fixtures is
not what the rule is about, and routing fixtures through the abstraction under
test makes tests confirm themselves.

The check is `.github/scripts/check-host-fs.py`, run by the `Filesystem
operations stay in nfs and system` step. A script rather than a grep because
`#[cfg(test)]` blocks must be stripped before matching, which grep cannot do.

## Consequences

- The TUI's file work reads as verbs (`move_file`, `replace_atomically`,
  `create_dir`, `make_executable`) instead of `std::fs` calls with
  platform caveats in comments beside them.
- OS-specific behaviour has one home. A new Windows quirk is fixed in
  `system` and every caller inherits the fix — the three bugs that motivated
  this would have been one.
- Two rules to explain instead of one: contributors must know whether their
  path is vault-scoped or host-scoped. The types make it obvious in practice
  (`VaultPath` versus `SystemPath`), and picking wrong is a compile error, not
  a silent mistake.
- The check is a floor, not a proof. `OpenOptions::new().write(true)
  .truncate(true)` is a truncating write it does not catch, and a sufficiently
  determined `std::process::Command` call is invisible to it. Same limitation
  ADR-0042 names for the module-boundary grep, accepted for the same reason: a
  floor that holds beats a rule that nothing checks.
- Core's own tests still call `std::fs` freely, so a genuine violation
  introduced inside a `#[cfg(test)]` block and later promoted to production
  code would pass the check on the way in.

## Alternatives considered

- **Route everything, including reads.** Rejected: ten more pass-through
  wrappers, no leverage gained, and a check enforcing ceremony teaches
  contributors that the rule is arbitrary.
- **Enforce with visibility instead of a check.** Rejected for the reason
  ADR-0042 gives: `std::fs` is not ours to make private, and the TUI legitimately
  needs some of it.
- **Leave the rule in CLAUDE.md and rely on review.** Rejected: that is what
  produced the forty call sites.

## Amendment, 2026-12-15: the TUI updater leaves core

`make_executable`, `exe_name_for`, `swap_files` and `install_files` move from `kimun_core::system` into the TUI. They update the TUI and install agent skills, and they never touch vault content. The swap renames through `kimun_core::system::move_file`, so the Windows lock rule stays in `system`. `make_executable` calls `std::fs::set_permissions`, so `check-host-fs.py` exempts `tui/src/update/`, as it exempts `gui/src/bundle/`. The other rules of this ADR do not change. See `design/adr/0093-core-has-a-stable-tier-and-a-toolkit.md`.
