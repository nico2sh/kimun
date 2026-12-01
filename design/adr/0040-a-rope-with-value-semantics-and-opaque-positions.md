# 0040. The buffer is a rope with value semantics; a position is opaque and revision-tagged

Date: 2026-07-30

## Status

Accepted; amended 2026-09-08 — §3 predicted that `revisions.rs`, `EditOutcome`
and the `apply_edit_outcome` drain would dissolve. They did not: the **nvim**
backend has no edit buffer, so the revision clock stays on the component, and
the kimün-side buffer over the engine (`RopeBuffer`, CONTEXT.md **Rope buffer**)
reports each edit's outcome — changed, bulk, damage hull, line delta — for the
component to drain. That layer is the kept design, not a migration leftover:
it owns the undo groups, the indent step, the find pattern and the yank
transport the engine refuses (ADR-0041). Everything else stands.

Names the representation behind ADR-0039. Independent of it: owning the engine
does not by itself require any of what follows, which is why it is recorded
separately.

## Context

Owning the history (ADR-0039) is enough on its own to delete the two per-edit
full-buffer passes: explicit transactions remove the hash-grouping clone, and a
published delta removes `compute_damage_range`'s diff. `Vec<String>` plus an
owned history would have satisfied the whole motive. Both prior openspec designs
recorded exactly that — "switching the buffer model to a rope is a separate
architectural change".

So the representation needs its own argument, and speed is not it. Notes are not
large enough for `Vec<String>`'s O(lines) line-insert to matter.

The argument is **identity**. A `Vec<String>` is a mutable thing every consumer
must be handed a *copy* of, and kimün has been paying for that in three separate
places:

- `EditorSnapshot.lines` is a `Cow` so the textarea backend can borrow while the
  nvim backend clones out from behind its `Mutex`.
- The deferred full parse takes `lines.clone()`, because the buffer it was told
  about will have moved on by the time it runs.
- A whole openspec change — `atomic-editor-snapshot` — exists because `cursor`,
  `lines` and the derived caches travel as separate values and can drift apart
  for a frame. Its fix was defensive `.get()` guards in at least three places.

Every one of those is the same fact: the text has no identity, so nothing can
hold *the* text — only a copy of it, taken at a moment nothing records.

## Decision

**1. A rope (`ropey`), and the text is a value.**

`Rope: Clone` is O(1) copy-on-write, so a snapshot *is* the text rather than a
copy of it. The deferred parse, the undo history and the **replace preview** all
hold one instead of duplicating a buffer. `ropey` specifically because it indexes
by line *and* char *and* byte, and all three are load-bearing: rows for
everything above, char columns for the vim engine, byte offsets for pulldown and
for nvim's cursor decode. `crop` is faster and byte-only; `jumprope` has no line
index.

**2. One history entry holds a snapshot pair and the exact delta.**

`{ before, after, delta, cursor/selection either side }`. Because snapshots are
free, ADR-0037's sentence — "identified by the buffer states it runs between" —
stops being a reconstruction from hashes and becomes the literal contents of the
entry. The delta is what the incremental parser needs, so the damaged range is
*told*, never diffed.

**3. The text carries the revision.**

A committed transaction yields a new revision. `revisions.rs`, `EditOutcome` and
the `apply_edit_outcome` drain dissolve: "did this change the note?" is "did the
revision advance?". ADR-0037's "one clock, one `+1` site" survives — structurally
now, rather than by keeping 22 hand-placed bumps down to three. The nvim backend
gets a revision the same way, by building a text value per sync, so the second
derivation from `content_gen` goes too.

**4. A `Position` is opaque, crate-constructed, and revision-tagged.**

Built only by asking the text (`text.position(row, col) -> Option<Position>`),
and it reports row, char column, byte column and global offset. Two defect
classes die: an unaddressable position has no value at all, so
`CursorMove::Jump`'s `u16` clamp and the `checked_jump` `debug_assert` at 41
sites are both unrepresentable; and a position used against a newer revision is
rejected rather than silently misread. For the values that legitimately outlive
an edit — a stepped **replace**'s matches, the autocomplete trigger point — an
`Anchor` is mapped forward by the transaction.

**5. The cursor steps by grapheme cluster; columns are indexed by char.**

`word_wrap.rs` already breaks only on cluster boundaries, so today the cursor can
sit inside something the renderer treats as atomic. Grapheme correctness is
therefore a rule the *motions* obey — and since the only things that move the
cursor are motions and `Layout::position_at_cell`, both of which land on
boundaries, the cursor can never rest inside a cluster.

A `Column` is a char index, not a grapheme ordinal. `ropey` indexes chars
natively; graphemes are not indexable, so a grapheme ordinal means segmenting the
line from its start — O(line) per position, against O(log n). Nothing wants
grapheme ordinals: vim's `|` counts characters, nvim speaks bytes, pulldown
speaks bytes, and layout works in clusters internally without ever naming one by
number.

The cost of the split is that two units now travel together, and a caller that
spends one where it counted the other silently overruns. Five defects of exactly
that shape were found after the migration, each real and each fixed where the
conversion happens rather than by making the units the same:

- vim's `3x` bounded its count with `line.chars().count()` and spent it on
  cluster-wise deletes, so on a ZWJ emoji it ran off the row and ate the next.
- `~` read one scalar, removed a cluster and put one scalar back, destroying a
  combining acute and collapsing a family emoji to its first character.
- `delete_str` documented scalars and stepped clusters; the autocomplete glue
  counted scalars, so accepting a completion over a flag swallowed the character
  after it.
- A search abandoned its whole scan on a match starting inside a cluster, and
  `replace_current` inserted beside such a match rather than over it — the second
  of its two jumps being refused, correctly, half-way through the edit.
- A committed edit derived its new cursor as a plain byte offset, which lands
  inside a cluster when the insert abuts a combining mark. That one needed a
  *direction*: the enclosing-cluster snap puts the cursor in front of the
  character just typed, so the cursor snaps forward
  ([`Text::position_at_cursor_byte`]) while a crate-derived offset that should
  never have missed still asserts.

Four constructors, because the boundary rule differs by caller — and, for the two
that approximate, so does the *direction*:

```rust
fn position(&self, row: usize, col: Column) -> Option<Position>;      // refuses mid-cluster
fn position_at_byte(&self, byte: usize) -> Option<Position>;          // refuses a non-boundary
fn position_at_byte_snapped(&self, byte: usize) -> Option<Position>;  // snaps to the enclosing cluster
fn position_at_cursor_byte(&self, byte: usize) -> Position;           // snaps forward, for a cursor
```

The third is named for what it does: this ADR forbids *quiet* approximation, not
approximation a caller asks for by name. It was introduced for the **nvim**
backend, which can report a codepoint offset inside a cluster — but that backend
speaks to an external process that reports *lines*, so it kept its own
`Vec<String>` snapshot and decodes columns with a per-line kernel
(`text_coords::byte_col_to_char_col`) rather than building rope positions at all.
The snapping constructor's only caller is therefore internal: it is the fallback
behind the `debug_assert` in `position_at_derived_byte`, which turns a
crate-derived offset that somehow misses a boundary into a wrong cursor in
release rather than a panic in a user's note.

**6. A line break is `\n`, and nothing else.**

Core hands the editor pure LF and writes back what the file had — file policy in
core, per CLAUDE.md. The detection happens at *save* time, by reading the first
few kilobytes of the existing file, rather than being carried from load as state:
there are several writers (the editor, the CLI, the MCP server) and a rule each
has to remember is one each can forget. A new file is LF. Today lines are
split on `\n`, so a CRLF note carries a literal `\r` the cursor can sit on and
wrap measures. A rope also represents the trailing newline honestly, so
open-then-save stops silently adding or dropping one. The crate normalises again
on construction: two layers, because the invariant is cheap to guarantee where it
is relied upon, and a `Text` that cannot contain a `\r` needs no defence anywhere
above.

`ropey` must be built with `default-features = false` for this. Its default
line-break set is all of Unicode's — VT, FF, NEL, LS, PS and lone CR — so
`"a\u{2028}b"` is *two rows* to a default rope and *one line* to CommonMark,
pulldown-cmark and `str::split('\n')`. That disagreement is not cosmetic: rows
are the axis the parse cache, the damage range and the layout are all indexed on,
so a single U+2028 in a note would give the editor one more row than the parser
has lines and silently shift every construct after it. Turning the feature off
makes the rope agree with the parser by construction rather than by luck.

## Considered Options

- **`Vec<String>` plus an owned history.** The honest minimum, and it satisfies
  ADR-0039's motive completely. Rejected because it leaves the identity problem
  untouched: the `Cow`, the parse-time clone and `atomic-editor-snapshot`'s
  guards all remain, and the representation is in every signature — so "rope
  later" means writing the engine twice.
- **Inverse deltas only, no snapshots.** Cheapest history. Rejected: the
  pre-edit state becomes implied by replay rather than held, which reconstructs
  in miniature the thing ADR-0037 removed.
- **Snapshots only, no delta.** Simplest undo. Rejected: with nothing published,
  the parser goes back to diffing two buffers to find damage.
- **A cached contiguous `String` per revision**, so consumers keep getting
  `&str` free. Rejected: 2× memory per open note and an O(buffer) rebuild per
  commit — a per-edit full-buffer pass reintroduced immediately after deleting
  two. Instead the crate materialises *ranges* on demand (`Cow<str>`, borrowed
  when the range sits in one chunk); a full parse pays what the join costs today,
  an incremental parse pays only its damaged range.
- **A global char offset as the position**, helix-style. Rejected: an integer is
  forgeable, so the clamp class of bug stays representable, and the vim engine's
  row/column arithmetic would convert at every edge anyway.
- **Byte offsets with boundary snapping.** Rejected: "snap to a valid boundary"
  is the defensive-clamp shape ADR-0038 ruled out.
- **Grapheme-indexed columns**, so the API's unit matches the cursor's step.
  Rejected on cost: `ropey` cannot index graphemes, so every position built from
  a column or an offset — the ~42 jump sites, nvim's per-keystroke cursor decode,
  and the byte-offset→position conversion for every overlay on every visible row
  — walks the line from its start. Irrelevant on prose; a pasted 100 KB single
  line (base64, minified JSON) makes it ~50 linear walks per frame. The escape is
  a per-line cluster-count cache: a new invalidation surface bought to solve a
  problem the choice itself creates.

## Consequences

- `EditorSnapshot`'s `Cow<[String]>` is replaced by the text value plus a
  cursor. Every downstream consumer — `view.rs`, wrap, the parser, click
  mapping, the autocomplete host — changes shape. This is the bulk of the
  branch's diff and the reason it is a branch.
- The **replace preview** gains a cheaper implementation: an actual edited clone,
  rendered instead of the real buffer, with the transaction's delta ranges giving
  the overlay positions. ADR-0035's three objections — history churn, revision
  advance, autosave risk — all still hold, because the clone is never installed.
- `ropey` becomes a load-bearing dependency. Swapping it later means re-deriving
  line/char/byte indexing, which is why it is recorded here rather than treated
  as an implementation detail.
- A `Position` resolves row, char column and byte offset once, at construction,
  and is `Copy` thereafter — so accessors are free but *making* one is an
  O(log n) rope lookup. Loops should carry positions forward rather than rebuild
  them from `(row, col)` each iteration.
