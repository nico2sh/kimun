# 0047. The rename is one module; the facade forwards

Date: 2026-09-09

## Status

Accepted

## Context

Renaming a note is the vault's one multi-file, multi-store mutation: the
source moves on disk, every note linking to it is rewritten, its own
self-links are rewritten at the new path, and the index commits all of it at
once. `link_rewrite.rs` held the rewrite as three compiler-enforced stages
(scout → prepare → commit), which made running them out of order a compile
error. But the stages were only half of the recipe. `NoteVault::rename_note`
owned the other half — take the per-note locks, call `nfs::rename_note`
between prepare and commit, hand the result to `NoteIndex::rename_note` —
and explained in five paragraphs of prose what each failure leaves behind.

Two things followed. The order between locks, move, rewrite and index commit
was enforced by nothing but that prose, in a different file from the types
that enforce the rest. And the module could not be tested on its own: with
the locks living on `NoteVault` (a private `HashMap` of per-note mutexes),
every rename test went through the facade, and `link_rewrite.rs` had none.
The 2026-09-08 architecture review named this its third finding.

## Decision

1. **`NoteRename` owns the whole rename.** One entry point,
   `NoteRename::rename(from, to)`, runs scout → lock → prepare → move →
   commit → index. The typestate stages stay, but become private to the
   module: they are how the module keeps its own order straight, not an
   interface. The failure-atomicity prose moves into the module docs, next
   to the code that enforces it. `NoteVault::rename_note` forwards.
2. **`NoteLocks` is its own type.** The per-note lock table, with
   `lock_note` and `lock_notes` (stable order, deduped), leaves `NoteVault`
   for `note_locks.rs`. The vault holds one and clones share it; the rename
   borrows it. A module that needs the locks no longer needs the vault.
3. **The module is tested at its own door.** `note_rename.rs` builds a
   `NoteIndex`, a temp workspace and a `NoteLocks` and drives `rename`
   directly: the happy path, backups on and off, an occupied destination,
   an unreadable victim (nothing on disk changes), an unwritable victim
   (the move landed, the index did not), and two concurrent renames sharing
   a victim.

## Considered options

- **Keep the locks on `NoteVault`; hand `NoteRename` the guards.** Rejected:
  the victims are only known after scout, so the facade would still have to
  scout, lock, then hand off — the order stays split across two files, which
  is the finding.
- **Pass a locking closure into `rename`.** Rejected: avoids the new type
  but makes the seam a function signature nobody can name or read; the
  lock table is a thing, and naming it costs forty lines.
- **Keep the name `LinkRewrite`.** Rejected: after the change the module
  moves files, takes locks and commits the index; a name that says "rewrite"
  describes one stage of six.

## Consequences

- `NoteVault::rename_note` is three lines. The seven facade-level rename
  tests are unchanged and still pass; they now cover the forwarding, not the
  recipe.
- Reordering the stages fails a test: moving the source before prepare
  breaks the "unreadable victim changes nothing" and backup tests;
  committing the index before the victim writes breaks the "unwritable
  victim" test. That was checked by mutation before the tests were kept.
- `rename_dest_err` lives in `note_rename.rs` and is shared with
  `rename_directory`, which stays in the facade: a directory rename has no
  links to rewrite and no victims to lock.
- CONTEXT.md gains **NoteRename** and **NoteLocks**; **LinkRewrite** is now
  an avoided term.
