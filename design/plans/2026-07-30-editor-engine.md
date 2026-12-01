# Kimün's own editing engine — design

Date: 2026-07-30
ADRs: [0039](../adr/0039-kimun-owns-its-editing-engine.md) ·
[0040](../adr/0040-a-rope-with-value-semantics-and-opaque-positions.md) ·
[0041](../adr/0041-the-engine-knows-nothing-of-markdown-or-the-renderer.md)

## Goal

Replace `ratatui-textarea` with a workspace crate that owns the **edit buffer**
and the **Layout**. Motive is contract ownership, not performance and not reuse:
`edit_buffer.rs` is 910 lines whose subject is a library's behaviour, and three of
the six costs ADR-0038 recorded cannot be reached from inside an adapter.

## Non-goals

- Markdown, painting, input handling, search, registers, clipboard — all stay in
  kimün (ADR-0041).
- Publishing the crate. `publish = false`; the name is chosen so publishing later
  needs no rename.
- Horizontal scroll, bracket matching, folding, autoindent, multi-cursor, macros.
- Making pulldown faster. `ExclusionZones::from_text`'s per-keystroke
  whole-buffer scan is named as the next perf target and is out of scope.

## Crate

`ropetext` — fifth workspace member, `publish = false`. No `kimun` prefix, by
ADR-0041: the name is what makes a `Theme` or a `VaultPath` inside it look wrong
at a glance. Check crates.io availability before any decision to publish.

Dependencies: `ropey`, `unicode-width`, `unicode-segmentation`. Dev-only, for the
branch: `ropey`'s own test helpers, `proptest`, and `ratatui-textarea` as a
differential oracle — removed when the branch lands. **Done:** the oracle and the
dependency are gone; `ratatui-textarea` is absent from `Cargo.lock`.

```
src/
  text.rs        Text, Revision, line/slice access, position construction
  position.rs    Position, Anchor, Column
  buffer.rs      EditBuffer, cursor, selection, transactions
  history.rs     History, Entry, Change
  motion.rs      grapheme/word/line/paragraph/visual-line motions
  layout.rs      Layout, VisualLine, RowHints, Viewport, cell mapping
  width.rs       cluster display width, tab stops
```

## API sketch

Signatures are illustrative, not final.

```rust
// A text value. Clone is O(1) (ropey copy-on-write), which is what makes a
// snapshot *be* the text rather than a copy of it.
#[derive(Clone)]
pub struct Text { /* rope, revision */ }

impl Text {
    pub fn revision(&self) -> Revision;
    pub fn line_count(&self) -> usize;
    pub fn line(&self, row: usize) -> Option<Cow<'_, str>>;
    pub fn slice(&self, range: Range<Position>) -> Cow<'_, str>;

    /// The only ways to make a Position. `None` when the buffer cannot address
    /// it — never a quiet clamp (ADR-0040 §4). `Column` is a char index, not a
    /// grapheme ordinal: grapheme correctness is a rule motions obey, and
    /// indexing by cluster would cost an O(line) walk per position (ADR-0040 §5).
    pub fn position(&self, row: usize, col: Column) -> Option<Position>;
    pub fn position_at_byte(&self, byte: usize) -> Option<Position>;
    /// Snaps to the enclosing cluster. For the nvim backend only, which can
    /// report a codepoint offset inside one. Named for what it does.
    pub fn position_at_byte_snapped(&self, byte: usize) -> Option<Position>;
}

/// Resolves row / char column / byte offset once, at construction. Copy.
/// Carries the revision it was made against; using it on a newer Text is
/// rejected, not silently misread.
#[derive(Clone, Copy)]
pub struct Position { /* byte, row, char_col, revision */ }

pub struct EditBuffer { /* text, cursor, anchor, history, open txn */ }

impl EditBuffer {
    pub fn text(&self) -> &Text;
    pub fn snapshot(&self) -> Snapshot;              // Text clone + cursor + selection
    pub fn cursor(&self) -> Position;
    pub fn selection(&self) -> Option<Range<Position>>;

    pub fn set_cursor(&mut self, to: Position);      // drops the anchor
    pub fn extend_to(&mut self, to: Position);       // starts or keeps it

    /// One transaction is one undo group. May stay open across keystrokes;
    /// the backend decides where it ends (CONTEXT: **Undo group**).
    pub fn begin(&mut self) -> Txn<'_>;
    pub fn undo(&mut self) -> Option<Change>;
    pub fn redo(&mut self) -> Option<Change>;
}

impl Txn<'_> {
    pub fn insert(&mut self, at: Position, text: &str);
    pub fn delete(&mut self, range: Range<Position>);
    pub fn replace(&mut self, range: Range<Position>, text: &str);
    pub fn commit(self) -> Option<Change>;           // None when nothing changed
}

/// What an edit did, told rather than diffed. `rows` + `line_delta` are exactly
/// what ParsedBuffer::splice needs.
pub struct Change {
    pub revision: Revision,
    pub edits: Vec<Range<usize>>,   // byte ranges in the new text
    pub rows: Range<usize>,
    pub line_delta: isize,
}

// Motions return a position; they never move the cursor (ADR-0041).
pub mod motion {
    pub fn grapheme_next(t: &Text, from: Position) -> Position;
    pub fn word_next(t: &Text, from: Position, class: CharClass) -> Position;
    pub fn line_end(t: &Text, from: Position) -> Position;
    pub fn paragraph_next(t: &Text, from: Position) -> Position;
    pub fn visual_line_down(l: &Layout, from: Position) -> Position;
}

/// Markdown reaches layout only as this, per logical row (ADR-0041 §1).
pub struct RowHints<'a> {
    pub hidden: &'a [bool],   // per grapheme cluster; empty = all visible
    pub inset: usize,         // blockquote gutter width, repeated on continuations
}

impl Layout {
    pub fn compute(t: &Text, width: usize, hints: &[RowHints<'_>]) -> Layout;
    pub fn visual_lines(&self) -> &[VisualLine];
    pub fn visual_row_of(&self, p: Position) -> usize;
    pub fn position_at_cell(&self, row: usize, col: usize) -> Option<Position>;
    pub fn scroll_to(&mut self, cursor: Position, height: usize) -> usize;
}
```

Positions handed to an open `Txn` from before it opened are mapped forward
through the transaction's accumulated edits — the `Anchor` machinery applied
internally, so a caller composing three edits does not have to re-derive
positions between them.

## What leaves `tui/`

| moves into the crate | deleted outright |
| --- | --- |
| `word_wrap.rs` (650) — reshaped to `RowHints` + `Text` | `edit_buffer.rs`'s hash grouping, group tracking, `MAX_GROUP_REPLAY` |
| `view.rs`'s wrap/viewport/click-mapping half | `parse_incremental::compute_damage_range` (the diff; the widening stays) |
| `text_coords.rs` and `autocomplete_glue::byte_to_row_char_col` — one kernel, in `Position` | `revisions.rs`, `EditOutcome`, `apply_edit_outcome` |

Stays in `tui/`: all of `markdown/`, `view.rs`'s painting half, `find_bar.rs`,
`find_replace.rs`, `vim.rs`, `autocomplete/`, the nvim modules, and the new
key→operation table for the **plain** backend.

## Port order on the branch

1. ~~`Text`, `Revision`, `Position`, `Column` + unit tests.~~ **Done.** 33 tests,
   clippy clean. `Span` was added alongside `Position`: since `Position` is
   deliberately not `Ord`, something has to establish "these two agree on a
   revision, and this end comes first", and doing it once at construction beats
   re-establishing it at every use.

   Two things worth knowing came out of it. `ropey` needs
   `default-features = false` or a rope disagrees with the markdown parser about
   how many rows a note has (ADR-0040 §6). And `ropetext` needs
   `release = false` in `release-plz.toml`: `publish = false` alone would leave
   release-plz consulting crates.io, finding nothing, and treating every run as
   an unreleased first version — the trap already documented there for
   `kimun_server`.
2. ~~`History`, `Txn`, `Change`. Differential proptest against
   `ratatui-textarea`.~~ **Done.** 75 tests, clippy clean, and the oracle passes
   at 4 000 proptest cases.

   `EditBuffer`, `Txn`, `Snapshot`, `Change`, `Edit` shipped alongside, because a
   transaction cannot be tested without a cursor and a selection to move.
   Decisions taken while building, none of which the plan had settled:

   - **A group spanning keystrokes is a merge, not an open state.**
     `begin_extending()` folds into the newest entry instead of holding a group
     open across event-loop turns. Same observable undo, no half-open state to
     crash in the middle of, and it cannot fold across an undo — that would
     rewrite a future the user can still walk into.
   - **Dropping a `Txn` rolls it back.** Free, because restoring a text is
     restoring a handle. A panic part-way through a compound edit cannot leave
     half of one behind.
   - **Undo mints a new revision** rather than restoring the old one, so
     revisions stay monotonic and a cache or a background task can compare two
     without also asking which way history was walking. Cursors are therefore
     stored in history as byte offsets, not positions.
   - **Gravity, not a rule.** An edit remaps the cursor forward and a mapped
     marker backward, so "typing advances the cursor" and "an edit elsewhere does
     not move it" both fall out of one function instead of being special cases.
   - **An edit clears the selection.** Typing over a selection must not leave the
     typed text selected; a caller that does want one — wrapping a selection in
     brackets so the next wrap nests — says so with `select`.
   - **`Change::edits()` is `Option`.** A coalesced group spans two coordinate
     spaces, and a list of ranges each correct at a different moment is worse
     than no list. `rows()` is always populated, and widened rather than
     narrowed when a group merges.

   The oracle found two more `ratatui-textarea` surprises on its first run, both
   now recorded in design/adr/0039: a delete that removes nothing still pushes a history
   entry, and a forward delete records the far end of the deleted range as the
   cursor the edit began from. Both are asserted the other way round in
   `src/buffer.rs`.
3. ~~`motion` — including the char-class parameterisation that collapses vim's
   four hand-rolled WORD walkers.~~ **Done.** 115 tests, clippy clean.

   Vocabulary taken from the vim engine's `Motion` enum, so it is what a real
   caller asks for and nothing else: `right`/`left` (row-bounded) and
   `next_cluster`/`prev_cluster` (row-crossing), row bounds and first/last
   non-blank, `text_start`/`text_end`/`goto_row`, `vertical`, paragraph forward and
   back, the four word motions × `Words::{Small, Big}`, `find_char` forward and
   back with `till`, and `matching_bracket`.

   - **`Words` collapses the duplication.** One implementation of crossing rows,
     empty-row stops and end-of-text behaviour, parameterised by which runs count
     as a word. `Words::class_of` is public so vim's text objects divide the text
     the same way rather than reimplementing the rule.
   - **`Goal` carries the sticky column.** The incumbent's vertical motion does
     `min(col, row_len)` and forgets, so walking down through a short row loses the
     column permanently. `Goal::{Column, RowEnd}` is vim's `curswant`, passed in
     rather than remembered — this module holds no state. Add to the enumerated
     behaviour changes.
   - **`Option` only where an operator must abort.** `word_end_forward`,
     `word_end_back`, `find_char_*` and `matching_bracket` can find nothing, and
     `de` at the end of a buffer has to delete nothing rather than delete to the
     end. Everything else saturates.
   - **`Text` grew windowed cluster stepping.** `next_cluster_byte`/
     `prev_cluster_byte` run the segmenter over a 64-byte window that grows only
     when the segmenter asks, so an arrow key does not cost the length of its row.

   Two bugs the tests found, both in the first draft of this step: `word_end_back`
   stepped off the cursor and searched for the previous non-blank, which lands
   *inside* the word the cursor is already in — restated as a search for the
   nearest run end instead. And `word_start_forward` returned the position it was
   given when the cursor already sat on an empty row, because the empty-row stop
   applied to the starting row — a motion a caller could loop on forever. The
   `walking_by_words_terminates` property is what catches that class.
4. ~~`layout` — port `word_wrap.rs`, keep its grapheme-boundary and display-width
   behaviour, take hints as data.~~ **Done.** 162 tests, clippy clean.

   `Layout` (wrap + row/cell mapping), `Viewport`, `RowHints`, `VisualLine`,
   `Cell`, `Metrics`, and `motion::{visual_vertical, visual_line_start,
   visual_line_end, VisualGoal}`.

   - **`Viewport` is separate from `Layout`.** A layout is thrown away on resize;
     where the reader had scrolled to is not. This is CONTEXT's "a buffer survives
     a resize, a layout does not", applied one level further.
   - **Cell queries take the text again.** A layout stores where rows break, not
     what they contain, so it cannot hand out a cell column on its own. Stated in
     the signature rather than fixed by caching the text inside a derived value.
   - **Tabs are measured to their stop, and the column resets per visual line.**
     Today wrap measures a tab as *zero* cells (`unicode-width` on a control
     character) while the renderer expands it to a tab stop, so a row with a tab
     wraps in the wrong place. Enumerated change #9. A test pins which model is in
     use, because measuring from the logical row's column instead of the drawn
     line's is a plausible wrong answer that differs only on continuation rows.

   Bench, same machine and the same corpus `tui`'s `wrap_5000_lines` uses:

   | | |
   | --- | --- |
   | `tui` `wrap_5000_lines` (incumbent) | 8.3 ms |
   | `ropetext` full compute, 5 000 rows | 10.3 ms |
   | `ropetext` incremental relayout, one row | ~3 µs |

   The full wrap is **24 % slower**, from reading rows through the rope rather than
   indexing a `Vec<String>`. Not chased: a tab fast path made no measurable
   difference (p = 0.44), a full wrap happens on open and on resize, and the
   incremental path — which is what runs while typing — is three orders of
   magnitude cheaper than the full wrap the editor does today on every
   text-mutating frame. Note for the record that `wrap_5000_lines`' own comment
   ("if > 1 ms, open a wrap-incremental follow-up") describes a budget the
   incumbent never met.

   One real bug, found by test: `relayout_rows` spliced the visual lines and fixed
   up `row_starts` but never **renumbered** `logical_row` on the lines after the
   spliced region. A row inserted above therefore left every line below drawing
   from the wrong row — `"two"` rendered as `"mid"`. Kimün's `splice_range` has the
   same shape and avoids it by detecting a line-count change and recomputing
   everything (`row_starts_len` exists for that); renumbering is a pass over
   integers rather than a re-wrap, so the incremental path now covers that case
   too. Guarded by a property that relayout must equal a full recompute for any
   edit at any width — verified non-vacuous by removing the fix and watching it
   fail.
5. `tui`: the adapter, then `EditorSnapshot` → the crate's `Snapshot`; `view.rs`
   consumes `Layout`; delete `word_wrap.rs`.

   **Sequencing correction.** The plan's 5/6 boundary does not hold. `&[String]`
   is the editor's internal vocabulary — `vim.rs` alone has 162 `.lines()` calls
   and `ParsedBuffer::parse` has 65 callers — and a rope has no `&[String]` to hand
   out, so the snapshot cannot change before the buffer does and the buffer drags
   `vim.rs` with it. Taken adapter-first with `lines()` scaffolding, so every
   intermediate state compiles and both nets run.

   **5a — the adapter. Done.** `rope_buffer::RopeBuffer` presents the surface
   `vim.rs`, `find_bar.rs` and the component already call, over
   `ropetext::EditBuffer`. Its own `CursorMove` (with `Jump(usize, usize)`, so the
   `u16` clamp is unrepresentable), `edit()` taking `&mut Self` so the ten existing
   closures keep working, regex search held for `n`/`N`, and `lines()` rebuilt on
   change so reads stay `&self`. 26 tests in
   `tests/rope_buffer_differential.rs` — two properties against the incumbent plus
   24 pinned behaviours — green at 20 000 proptest cases.

   `ropetext` gained one motion doing this: `word_end_at_or_after`. Deleting to a
   word's end must name the word the cursor is *in*, while `e` deliberately refuses
   the position it starts on — conflating them made `dw` on `"a "` eat the trailing
   space.

   **What the differential test found.** Seven behaviours of the shipped editor
   that it is right to change; four were not previously recorded anywhere.

   | | |
   | --- | --- |
   | An operation that changes nothing **moves the cursor** | `edit()` treats unchanged content as possible orphaned history, undoes to sweep it, redoes when that overshoots — and the redo carries the *older* edit's cursor |
   | An operation that changes nothing can **destroy history** | the same sweep pops until the content matches what the operation started from; when an *earlier* state matches, every entry in between is consumed. Type `a`, delete it, press a key that does nothing: there is nothing left to undo |
   | A no-op delete **fills the register** with text it did not remove | the phantom-row path yanks a chunk for a range it never deleted |
   | `w` crossing rows lands on **whitespace** | the incumbent steps to the next row's column 0; vim lands on the word, and so does this |
   | `delete_str(n)` with `n` past the end walks to a row that does not exist | already recorded in design/adr/0039 |
   | Undo returns the cursor somewhere it never was | two paths; already recorded in design/adr/0039 |
   | Pasting an empty register deletes the selection | design/adr/0038's first surprise, by a third route |

   Deliberate non-changes, so the swap stays a swap: undo does **not** restore the
   selection an entry began with (the engine can, but a painted selection appearing
   on undo is a visible change and this is the wrong place to make one), and
   `Top`/`Bottom` do **not** keep a goal column (that would be a third behaviour
   neither vim nor the incumbent has — change #8 is about `Up`/`Down`).

   **5b — the flip. Done.** `backend.rs`, `vim.rs`, `mod.rs`, `find_bar.rs` and
   `autocomplete_glue.rs` now run on `RopeBuffer`. **All 42 render snapshots
   reproduce byte-for-byte**, 1 510 lib tests and 4 234 workspace tests pass, and
   nothing in the application references `ratatui_textarea` any more.
   `edit_buffer.rs` survives only as the differential oracle and is marked as such;
   `EditOutcome` moved to `rope_buffer.rs` so that module can later be deleted
   rather than disentangled.

   Three things the flip deleted rather than ported:

   - **`checked_jump` and its `debug_assert`**, at every call site. `Jump` takes
     `usize` now, so there is no cast to survive and nothing to assert about.
   - **`fits_jump`** in `find_bar.rs`, which existed only to narrow a
     `(row, start, end)` triple into `u16`s, along with the three comments
     explaining which clamps were relied upon to stay correct.
   - **`mouse_input`**. A click and a drag were already handled by the component
     via `view.click_at_screen`; the remaining arm forwarded scrolls to the widget,
     which scrolled a viewport kimün never renders from. Scroll is classified as an
     **Intent** before it reaches the buffer, so the arm was doing nothing useful
     and is now empty.

   `input_without_shortcuts` became `apply_plain_key`: a five-line table over the
   text-entry keys, since every navigational key is mapped explicitly before it. It
   is also the end of design/adr/0038's fourth surprise — the incumbent's version bound
   Ctrl+U and Ctrl+R to undo and redo behind the caller's back. Step 7 grows it
   into the **plain** backend's full table.

   **5c — the layout. Done.** `EditorSnapshot` carries the `Text` (an O(1) clone on
   the **plain**/**vim** path, since the buffer already holds it), `view.rs` runs on
   `ropetext::Layout`, and `word_wrap.rs` is deleted. 42 snapshots still
   byte-identical, 1 510 lib tests, 4 189 workspace tests.

   `RowHints.hidden` became `RowHints.visible` on the way. A syntax layer computes
   what it *draws* — `visible_positions_with` returns exactly that — so the
   hidden-phrased field would have cost an inversion per row per frame to say the
   same thing.

   Deleting `word_wrap.rs` took 24 tests with it. Checked one by one against the
   crate's: 23 have a counterpart, several stronger (its five `splice_range` cases
   became two properties that hold for any edit at any width). One did not —
   *a grapheme cluster is never split across visual lines*, which is the invariant
   that file's own documentation led with. Restored as a unit test over a ZWJ
   family at every width from 1 to 10, and folded into the tiling property, whose
   corpus is now arbitrary Unicode rather than `[a-z ]`.

   **5d — the shim got cheap.** `RopeBuffer::lines` is spliced from the change
   rather than rebuilt, using the same coordinate reasoning as `relayout_rows`.
   Measured on a 5 000-row note: **1.06 ms → ~1 µs per edit**, so the shim stops
   being a per-keystroke cost while it waits to be deleted.

   Guarded two ways. The differential property already compares `lines()` against
   the incumbent after every operation, so a wrong splice diverges immediately —
   verified by breaking the delta arithmetic and watching it fail. And a
   `debug_assert` inside the splice states the invariant the shim exists to hold:
   its length is the text's row count.

   **5e — damage is told, not found.** `EditOutcome` carries the rows the edits
   changed (the hull when several ran before the drain), the component hands them
   to the view alongside `note_bulk_edit`, and `try_incremental_parse` uses them
   instead of comparing the buffer with a copy of its previous self. ADR-0040's
   promise, collected.

   `compute_damage_range` survives, deliberately, as the fallback for the callers
   that genuinely have nothing to report: the **nvim** backend hands over lines
   rather than changes, and a whole-buffer replacement reports nothing. A report
   naming rows past the end of the buffer is also refused and falls back, since a
   stale report must not index outside the text.

   Worth stating precisely, because it is easy to overclaim: this saves the diff —
   **13 µs per keystroke on a 5 000-row note** — and not the parse. The widener
   expands whatever damage it is given out to block boundaries, so a one-row report
   and a one-row diff reach the same widened range. The win is skipping the
   comparison, not parsing less.

   Getting the test to prove anything took three attempts, which is the part worth
   remembering. The obvious equivalence test passed even when the report was
   replaced with `0..lines.len()`, because on a 3-row buffer — and then on 12
   uniform paragraphs — widening reached the whole buffer either way. Only a corpus
   with blank lines between blocks makes the widened range depend on the damage
   (`5..8` against `0..12`), and only then does the mutation fail. A test that
   passes whatever the code says is worse than no test.

   **5f — the parse takes a `Text`.** `ParsedBuffer::{parse, placeholder,
   parse_range}` are the door and take `&Text`; `{parse, placeholder,
   parse_range}_lines` are the implementation and stay line-shaped, because
   pulldown-cmark is: the event walk indexes rows and the post-passes classify
   them. The rows are materialised once per full parse — already O(buffer) — and
   never per keystroke, which is the distinction the whole design turns on.

   Two contract corrections fell out, both from the same fact: **an empty
   `Vec<String>` has zero rows and a `Text` always has at least one.**

   - `EditorSnapshot` normalises an empty slice to a single empty row, so its two
     views of the content cannot disagree about how many rows exist. Without that
     the parse read one row while the view indexed none.
   - `try_incremental_parse`'s "no previous state to compare against" guard was
     inferring that from *the parse cache being empty*, which stopped being true
     the moment the initial placeholder was built over an empty `Text` rather than
     an empty slice. It now guards on the precondition its row-by-row loop actually
     has: that the previous content describes the same buffer shape.

   The second was found by instrumenting rather than reasoning — three rounds of
   plausible explanations were all wrong, and one `eprintln!` showed
   `lines_snapshot` at zero rows while everything else had one.

   **5i — the shim is gone.** `RopeBuffer::lines`, its field, and the splice that
   kept it in step are deleted; so is `EditorSnapshot::lines`. Nothing mirrors the
   text into a second representation any more. A caller that wants rows asks
   (`RopeBuffer::rows`) and pays there — the difference from the shim being that
   nothing is maintained between calls.

   Two things fell out of removing the field:

   - **`EditorSnapshot` lost its lifetime.** It borrowed nothing once the rows
     went, so it is an owned value — which is what ADR-0040 was describing all
     along: a snapshot *is* the text, cheap to hold, unable to drift from the
     cursor beside it. `EditorHostSnapshot` and `build_editor_host_snapshot` lost
     theirs with it.
   - **The deferred parse stopped copying the note.** It cloned every row to hand
     a background task; it now clones the `Text`, which shares its structure. A
     5 000-row note costs a pointer instead of 5 000 allocations, on exactly the
     path that exists because the buffer is large.

   `cursor_byte_offset` also stopped summing row lengths and asks the text, which
   refuses a position it cannot represent rather than returning a plausible number.

   What each remaining `&[String]` now is, and why it stays: the **nvim** snapshot
   is genuinely row-shaped (neovim reports lines); `find_bar`'s replace planning
   builds a modified copy, so it wants a vector and takes one explicitly; and
   `ParsedBuffer::*_lines` is pulldown's own shape behind the `&Text` door.

   ~~**Still scaffolded:** `RopeBuffer::lines` and `EditorSnapshot::lines`~~ — the
   record of what used to hold them:

   - ~~**`view.rs` keeps its own third copy**, `lines_snapshot`.~~ **Done (5g).**
     It stores a `Text` now. Render still runs without the frame's snapshot in
     scope, so it still holds *something* — but holding a `Text` costs nothing,
     since a clone shares its structure. The twenty lines that copied changed rows
     into a `Vec<String>` on every edit became one assignment.

     Two consequences worth naming. The render pass materialises the rows for the
     **visible window** — bounded by the pane's height, not the note's length —
     because the spans it builds borrow their row and outlive the closure that
     builds them; previously they borrowed the stored copy. And the diff fallback
     materialises the previous content only inside the branch that compares, so
     that cost sits with the comparison rather than on every edit.
   - **`rendered_cache`** is built per row from `&str`, and the row-shaped helpers
     around it (`rebuild_gutter_insets`, `rebuild_code_box_width`) index `lines`.
   - **`vim.rs`** — **5h, done.** The four hand-rolled WORD walkers and the bracket
     matcher are deleted; `W`, `B`, `E`, `ge`/`gE` and `%` are now variants on the
     adapter's `CursorMove`, so the inclusive-to-exclusive conversion stays in the
     one place that already did it for `e`. ~215 lines of duplicated walking gone,
     and the 192 vim tests pass unchanged — which is the evidence that the crate's
     motions and the hand-rolled ones agreed.

     The file also split. Production is 2 457 lines (was 5 305); the test module
     moved to `vim_tests.rs` as a `#[path]` child, so it still reaches the private
     parse methods that ADR-0016 relies on being exercised from inside. Text
     objects became `vim_objects.rs` — "which span does `iw` name" is a coherent
     question with vim's own conventions, distinct from what an operator does with
     the answer, and its primitives live in the crate.

     **`VimParser` was not extracted**, and should not be: ADR-0016 rules it out on
     line-count grounds specifically, gating it on a second consumer of `Command`
     rather than on file size. The parse seam already exists internally (ADR-0011).

     Honest accounting of the `.lines()` count: 162 → 26 in `vim.rs`, but 130 of
     those moved to `vim_tests.rs` rather than disappearing. The walkers' deletion
     is what actually removed reads from production code.

     **Then the remaining 26 went too — `vim.rs` reads no line vector at all.**
     `RopeBuffer` grew the readers those sites actually wanted (`row`, `row_count`,
     `row_len`, `rows`), and `text_between` — a hand-walked row loop — became a
     span and a slice, which is checked against the text it came from where the
     loop assumed every index was in range. `mod.rs` went the same way, including
     `selection_text_in`, twenty-five lines of row slicing answered in three.

   - **`find_replace`** now takes rows as an iterator rather than a `&[String]`,
     which is what its own module doc always claimed it was: pure over text,
     touching no buffer. `find_bar` hands it `text().lines()`.
   - **autocomplete's exclusion zones** want the whole buffer as one `&str`.

   None of that is hard; it is wide. What remains in `view.rs` is the row-shaped
   work — `rendered_cache`, `rebuild_gutter_insets`, the `len()` checks and
   `try_incremental_parse` — all of which read one row at a time and can read it
   from `snap.text`. That is the slice that stops `view.rs` needing `snap.lines` at
   all; the field itself outlives it, because `vim.rs`, `backend.rs` and
   autocomplete still want rows.
6. `vim.rs` — the largest single port (5 309 lines, ~35 `&mut EditBuffer`
   parameters, 145 `move_cursor` sites). Motions become position-returning; the
   `SpanKind` `+1` conversion is re-examined against that.
7. ~~The **plain** backend's explicit key→operation table.~~ **Done.**
   `plain_keys.rs`: keys are reified into an `Operation` first and applied second,
   the shape ADR-0011 gives the vim engine, for the same reason — the mapping can
   be asserted without a buffer. "Ctrl+Left means a word back, without extending"
   is now a fact about a table rather than something you learn by pressing the key
   and watching the cursor.

   It absorbed **two** inline tables, not one: the main shortcut match and a second
   macOS/Emacs block further up the handler that I only found by reading past the
   first. One table means one place to look, and one place for a collision to be
   visible rather than settled by which match happened to run first.

   The ordering matters and is stated where it is relied on: the table runs *after*
   the component's own claims, because `Tab` indents rows, `Enter` may continue a
   list, and an opening bracket over a selection wraps it — the same keys, and the
   component's reading wins. Putting the table first broke exactly those six tests.

   Also the end of design/adr/0038's fourth surprise, with a test that says so: Ctrl+U and
   Ctrl+R map to nothing here, so no key can step history behind the caller's back.
8. Find bar, autocomplete host, nvim state sync.
9. `editor_backend` migration `textarea` → `plain`; drop `ratatui-textarea` from
   `tui`; drop the crate's dev-dependency on it.

   **The config value is renamed.** `editor_backend` writes `plain`; a config
   still saying `textarea` loads through a `#[serde(alias)]`.

   The plan said "one entry in `config_migration.rs`", and that would not have
   worked: `ConfigMigration::run` executes *after* deserialisation, so an unknown
   variant fails to load before any migration could rewrite it. The alias is the
   only mechanism that can catch it, and it upgrades the file on the next save.
   Both halves are tested — that the old spelling still loads, and that the new
   one is what gets written.

   **The dependency is out of the shipped binary.** `ratatui-textarea`
   is a dev-dependency now and appears nowhere in the normal dependency graph. It
   survives only as the differential oracle, which had to move *into* the lib as a
   `#[cfg(test)]` module to make that possible — an integration test links the lib
   built without `cfg(test)`, so an oracle living in `tui/tests/` forces the
   dependency to be a real one. `edit_buffer.rs` is test-gated with it.

## Gate

- **Render snapshot net: done.** `tui/tests/editor_render_snapshots.rs`, 42 cases,
  captured against today's renderer. A diff is a regression until argued
  otherwise.

  The May corpus was restored (its 37 inputs are the valuable part) but the
  harness was rewritten: it renders through `MarkdownEditorView` into a
  ratatui `TestBackend` and dumps **every painted cell** with its style runs,
  rather than snapshotting `MarkdownSpanner::render_with`'s spans. Cell-level
  covers what span-level structurally could not, and the five cases added to
  exercise exactly that are worth their keep — the code box really is sized to
  its block's widest line and not banded across the pane, the blockquote bar
  really does repeat on wrapped continuation rows, `![alt](pic.png)` really is
  replaced by a synthetic `[pic.png]`, and the cursor's row really does drop to
  raw muted markdown while its neighbours stay styled.

  Two things the harness has to get right, both learned by reading the output:
  the cursor is parked on an appended trailing row, because the row it sits on is
  *revealed* and would otherwise render raw in every case; and the pane is fixed
  at 40 rows rather than sized by logical rows, because a wrapping case then
  overflows and the viewport scrolls its first rows away — which is how
  `snap_nested_blockquote_bars` initially recorded without its `> outer`. A guard
  now refuses to record any snapshot whose content reaches the pane's last row.

  Explicitly *not* covered: overlays the view is told about rather than deriving
  (find-bar matches, the search needle, the replace preview, the selection), and
  anything the drawer or panel layout contributes. A pass is not a claim that the
  editor screen is unchanged, only that the editor's own painting is.
- `cargo test --workspace` green. Note `--lib` alone skips the `app_screen`
  tests; use `--bins` or `--workspace`.
- The existing vim test suite passes with unchanged expectations, except where an
  expectation encodes one of the enumerated behaviour changes.
- Enumerated intended changes, each with a test naming it:
  1. `↑`/`↓` move by visual line. **Delivered.** The move lives on the *view*,
     which is the only thing holding the layout, the hints and the buffer at once
     — the split that made this impossible before. A run keeps its goal cell, and
     any other key ends the run. A layout that no longer describes the buffer's
     text (an edit landing before the frame that re-lays it out) falls back to the
     logical move rather than reading a stale one. Five component tests, verified
     non-vacuous by forcing the fallback and watching them fail.
  2. A typing run coalesces into one **undo group**.
  3. History bounded by retained bytes, not 50 entries.
  4. `3u` takes three groups.
  5. The cursor moves by grapheme cluster.
  6. An unaddressable position is a no-op, not a clamp.
  7. CRLF files round-trip; the editor never sees `\r`. **Delivered late** — the
     crate's half (normalise on construction) shipped with step 1, but core's half
     did not, so for several steps saving a Windows-authored note silently
     rewrote every line of it to LF. `save_note` now reads the existing file's
     first break and writes back what it found; `append_to_note` routes through
     the same place. Pinned by a round-trip test asserting the file is
     byte-identical after open-and-save, and verified non-vacuous by removing the
     conversion and watching it fail.
  8. Vertical motion keeps its goal column, so walking down through a short row
     and out the other side returns to the column it started in.
  9. A tab occupies the cells the renderer draws it in when wrapping, rather than
     the zero `unicode-width` reports for a control character.
  10. An operation that changes nothing leaves the cursor, the history and the
      register alone.
  11. A word motion crossing rows lands on the word, not on the next row's first
      column.
  12. Pasting an empty register does nothing rather than deleting the selection.
  13. Undo returns the cursor to where the action was taken from.
  14. An auto-surround, and a Bold/Italic/Strikethrough over a selection, cost
      **one** undo rather than two. Not planned — it fell out of `insert_str`
      committing `txn.replace(span, text)` as a single transaction, where the
      incumbent had no way to express a delete and an insert as one action. Found
      only because the test that claimed the old behaviour asked for two undos
      and asserted the resulting text: with one entry in the history the second
      undo is a no-op and lands on the same string, so it passed either way. Both
      paths now assert what each undo *returns*, which is the part that
      distinguishes one entry from two.
- Benches: existing `full_parse_5000_lines`, `wrap_5000_lines`,
  `compute_damage_range_*`; new `insert_at_5000_lines`, `undo_5000_lines`,
  `snapshot_clone`, `layout_recompute_5000_lines`. No regression on the parse and
  wrap numbers; the damage bench becomes moot when the diff is deleted.
  **Measured** (`ropetext/benches/edit.rs`, `ropetext/benches/layout.rs`):

  | bench | result |
  |---|---|
  | `insert_at_5000_lines` | 1.77 µs — against the line shim's 1.06 ms per keystroke |
  | `undo_5000_lines` | 509 ns |
  | `snapshot_clone` @ 10 rows | 11.5 ns |
  | `snapshot_clone` @ 5 000 rows | 11.4 ns |
  | `layout_compute_5000_rows` | 10.3 ms |
  | `layout_relayout_one_row_of_5000` | ~3 µs |

  The snapshot pair is the one that had to be measured rather than argued: flat
  across a 500× size difference is the O(1)-clone claim the value semantics rest
  on. A full layout at 10.3 ms is over the sub-millisecond budget `wrap_5000_lines`
  set, which is why `relayout_rows` exists — the full compute runs on resize, not
  on edits.

## Risks

- **`vim.rs`.** Biggest single port and the one with the most behaviour encoded in
  tests. Mitigation: motions land (step 3) before the engine is touched, so the
  engine port is mechanical substitution rather than redesign.
- **Autocomplete host.** `AutocompleteHost` and `ExclusionZones` speak byte
  offsets over a joined buffer string. `Position::byte` covers the first;
  `ExclusionZones` still needs whole-buffer text, so it keeps paying a
  materialisation per keystroke until it is given a range instead. No regression,
  no improvement.
- **nvim sync cost.** Building a `Text` from the lines nvim returns is O(n) —
  the same O(n) as today's `lines.clone()`. Bench it once; if it regresses, the
  sync can splice instead of rebuild.
- **Hints allocation churn.** `&[RowHints]` over 5 000 rows must reuse buffers,
  as `word_wrap`'s `scratch` does today.
- **Big bang.** No intermediate green state across 78 k lines. The differential
  proptest is the substitute for the staged adapter; it exists only while step 2
  and step 3 are in flight, which is when it is worth anything.

## Undo-group policy

The crate holds no policy: a transaction stays open until the backend closes it.
Elapsed time is passed *in*, so the crate keeps no clock and its tests stay
deterministic.

**vim** backend: a group spans an Insert session, opening on `i`/`a`/`o`/`c`/… and
closing on `<Esc>`. Normal-mode operators are each one group.

**plain** backend: close on *both* triggers, because each covers the other's
blind spot.

- **Word boundary.** Deterministic and table-testable, and it matches "undo that
  word". Insert runs and delete runs coalesce *separately* — typing then
  backspacing to fix must never undo as one group. Punctuation-dense text
  (`[[wikilinks]]`, code) fragments into small groups; accepted.
- **Idle gap**, 750 ms. Catches what word boundaries miss: a pause mid-word is a
  new thought, and resuming should not undo back through it.

Neither needs a timer. A group also closes on **any non-insert action** — a
motion, a click, a paste, a find, a save, an undo. Because `Ctrl+Z` is itself a
non-insert action it closes the open group before undoing, so the idle rule can be
checked lazily (on the next inserted character, close the previous group if the
gap exceeded the threshold) and still be correct by the time anyone observes it.

Putting *save* on that list buys a guarantee worth stating in the release notes:
undo never crosses a saved state, so one undo after saving lands on exactly what
is on disk.

## Open items

- None blocking. Verify `ropetext` is free on crates.io before any decision to
  publish.
