# 0042. The engine is a module; the boundary is a CI check

Date: 2026-08-02

## Status

Accepted

Amends ADR-0039. That decision — kimün owns its editing engine, and the engine
is not allowed to know anything about kimün — stands unchanged. Only its
*mechanism* changes: the engine stops being a workspace crate. The same change
applies to `kimun_server_client`, which was never covered by an ADR.

## Context

kimün-notes is published to crates.io; `cargo install kimun-notes` and the
crates.io badge are both in the README. ADR-0039 made the engine a workspace
crate with `publish = false`, and `release-plz.toml` carried a note anticipating
the interaction:

> When kimun-notes starts depending on it, the dependency must stay path-only
> with no version requirement, so there is no pin for release-plz to rewrite.

That was written before anything depended on it. `refactor: no textarea`
(c7654129) made kimun-notes depend on it, and the next release run failed:

```
error: failed to verify manifest at `/home/runner/work/kimun/kimun/tui/Cargo.toml`

Caused by:
  all dependencies must have a version requirement specified when publishing.
  dependency `ropetext` does not specify a version
```

The note had the constraint backwards. A path-only dependency is invisible to
release-plz, which is what it was chosen for — but `cargo publish` rejects it
outright, and adding the version requirement does not help, because cargo strips
the `path` and then demands the crate exist on crates.io. For a workspace member
that a published crate depends on there are exactly two ends: **published
forever, or not a crate.** There is no unpublished-but-depended-upon state.

This is not a new rule; kimün had already paid it once. `kimun_server_client` is
on crates.io for no reason of its own, as `release-plz.toml` recorded:

> Published to crates.io: kimun-notes depends on it, and crates.io requires all
> dependencies of a published crate to be published themselves.

So the real question is not what to do about `ropetext`. It is whether kimün
wants to keep discovering, one crate at a time, that every internal seam it draws
becomes a public API it maintains. Two crates in, the answer is no. Neither has a
consumer outside kimün, neither has an API worth stabilising, and a published
crate is a promise to strangers.

What made the boundary real, though, was never the manifest. ADR-0039 was
explicit that a module could not do the job:

> A module inside `tui/` was the alternative and cannot do that — nothing stops
> `use crate::settings::Theme` inside a module.

That objection is correct and unaffected by any of the above. Folding the crate
in removes the compiler as the enforcer of the one property the engine's design
rests on.

## Decision

**Both crates become modules of kimun-notes; a CI check takes over from the
compiler.**

`ropetext/src` becomes `tui/src/ropetext`, `client/src` becomes
`tui/src/server_client`. The workspace drops to three members — `core`, `tui`,
`server` — and `release-plz.toml` drops both package entries. `ropey` and
`reqwest` move onto kimun-notes' own dependency list.

The boundary is restated as a grep in `.github/workflows/check.yml`: no file
under either module may name `crate::` outside its own subtree. `crate::ropetext::…`
and `crate::server_client::…` are allowed — those are the modules addressing
themselves, and they are exactly what the paths become again on extraction.
`use crate::settings::Theme` fails the build, which is the property ADR-0039
wanted; it is now checked by a different tool rather than abandoned.

The modules stay **extractable on demand**. Neither is a fold-in-and-forget: if
either grows a consumer — a reusable editor widget built on the engine is the
obvious candidate — going back out is `git mv`, a manifest, and nothing else,
because the grep guarantees there is nothing else to untangle. Extraction is
deferred until something actually wants it, rather than paid for in advance by a
published crate nobody imports.

The naming rule from ADR-0039 survives verbatim: `ropetext` carries no `kimun`
prefix. Under a module tree it reads oddly on purpose — anything
kimün-flavoured that tries to move in still looks wrong on sight.

## Considered Options

- **Publish `ropetext` to crates.io.** The name is free, and it is the smallest
  diff — a version requirement and dropping two `publish = false` lines. Rejected:
  it answers this failure without answering the pattern behind it. kimün would
  own a second public crate with no consumers, no stable API, and a version
  history driven entirely by kimün's internal refactors, and the next seam drawn
  would present the same bill.

- **Publish it, and un-publish `kimun_server_client` later.** Rejected as strictly
  worse than doing both now: it claims a third crates.io name in order to arrive
  at the same place.

- **Stop publishing kimun-notes.** Ships GitHub release binaries and `install.sh`
  only, and every crate question disappears. Rejected: it breaks the documented
  `cargo install kimun-notes` and the crates.io badge — a real cost to users, paid
  to solve a packaging problem they do not have.

- **Fold in without the CI check.** Rejected: this is the option ADR-0039 named
  and refused. Without an enforcer the engine's independence degrades silently,
  one convenient import at a time, and is discovered only when extraction is
  attempted and turns out to be expensive.

- **Enforce with `pub(in …)` visibility instead of grep.** Rejected: visibility
  controls who may look *in*, and the property needed is about what the module
  reaches *out* to. Nothing in the language expresses "this module may not name
  its parent".

## Consequences

- kimün publishes one crate that consumes another: `kimun_core` and
  `kimun-notes`. Every other seam is internal and costs nothing to move.
- `kimun_server_client` 0.1.0–0.2.0 stay on crates.io, unmaintained and
  unreferenced. They are not yanked: yanking breaks anyone who resolved them,
  and leaving them costs nothing.
- The engine's independence is now a CI failure rather than a compile failure.
  It is caught before merge instead of at the keystroke, which is later — and it
  is a text match, so it sees imports and not intent. Genuine coupling that
  routes around `crate::` (a type from `kimun_core` in the engine's signatures,
  say) passes the grep. The check is a floor, not a proof.
- Both modules compile twice, once into the lib target and once into the bin,
  like every other module kimun-notes declares in both `lib.rs` and `main.rs`.
- `ropetext`'s benches move to `tui/benches/rope_layout.rs` and
  `tui/benches/rope_edit.rs`; its proptest regression seeds move to
  `tui/proptest-regressions/ropetext/`.
- Integration tests and benches address the engine as
  `kimun_notes::ropetext::…` rather than `ropetext::…`. Its unit tests are
  unchanged apart from the module prefix.
