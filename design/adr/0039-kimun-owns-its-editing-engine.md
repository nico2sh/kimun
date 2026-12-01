# 0039. Kimün owns its editing engine; `ratatui-textarea` is dropped

Date: 2026-07-30

## Status

Accepted

Completes the arc of ADR-0037 and ADR-0038, which gave the **edit buffer**
ownership of the buffer, its history, and its contract. This ADR gives it
ownership of the *implementation*, and so retires most of ADR-0038.

Amended by ADR-0042: the engine is no longer a workspace crate. Everything below
holds as written except the packaging — read "a fifth workspace member,
`publish = false`" as `tui/src/ropetext`, with the boundary it describes enforced
by CI rather than by the crate graph.

## Context

ADR-0037 and ADR-0038 landed three weeks apart. Between them they produced 910
lines in `edit_buffer.rs` whose subject is not kimün: it is `ratatui-textarea`'s
behaviour. That is the tell.

Counting what each side already owns makes the split plain:

| concern | owner today |
| --- | --- |
| markdown parse, spans, sigil hiding, reveal, code box, blockquote bar | kimün (`markdown/`, 4 300 lines) |
| word wrap, visual lines, viewport, click mapping | kimün (`word_wrap.rs`, `view.rs`, 3 450 lines) |
| painting, overlays and their paint order, theming | kimün (`view.rs`) |
| find bar, regex, smart case, replace preview | kimün (`find_bar.rs`, `find_replace.rs`) |
| input precedence, key tables, modal state | kimün (`keys/`, `vim.rs`, `editor_input.rs`) |
| **text storage, cursor, selection, history** | **the library** |

The library's own `wrap.rs`, `highlight.rs`, `screen_map.rs` and `widget.rs` are
never called. Under forty of its methods are, and the shape of that usage is
`move_cursor` (~145 call sites, ADR-0037), `lines`, `selection_range`,
`jump_to`, `insert_str` — a text model, nothing more.

Six costs remain. ADR-0038 recorded them as *surprises* and stated invariants to
contain each; what it could not do is remove them, because three are unreachable
from inside an adapter:

| cost | why an adapter cannot fix it |
| --- | --- |
| no transaction API (`push_history` is private) | grouping must be reconstructed from outside — today by hashing a full `Vec<String>` clone on both sides of **every edit** |
| history is one entry per character, bounded at 50 | undo steps letter-by-letter and anything older than 50 keystrokes is unreachable; ADR-0038 §3's all-or-nothing restore exists to survive that eviction |
| the library owns the cursor, kimün owns the layout | `↑`/`↓` move by logical row, so one press skips the whole remainder of a soft-wrapped paragraph — unfixable on either side alone |
| `CursorMove::Jump` takes `u16` and clamps | `checked_jump` plus a `debug_assert` at 41 converted sites, to catch a clamp that had spliced text into the middle of a long line |
| `TextArea::input` maps Ctrl+U/Ctrl+R to undo/redo | contained by refusing to call it, which is a rule to remember |
| `Vec<String>` storage | every consumer needs a copy: `EditorSnapshot.lines` is a `Cow`, the background full parse takes `lines.clone()`, and an edit's damaged range is found by diffing two whole buffers |

The pattern ADR-0038 named — "each surprise was patched where it surfaced rather
than where it came from" — has one remaining instance, and it is the dependency
itself.

## Decision

**Kimün owns its editing engine.** A new workspace crate holds the text, the
cursor, the selection, the history, the motions and the **Layout**;
`ratatui-textarea` is removed.

The crate is a fifth workspace member, `publish = false`, with a name carrying no
`kimun` prefix. The name is the enforcement: anything Kimün-flavoured that tries
to move in looks wrong on sight. A module inside `tui/` was the alternative and
cannot do that — nothing stops `use crate::settings::Theme` inside a module.

What stays in kimün: markdown (ADR-0041), painting, input, the find bar, the vim
engine, autocomplete, and the **nvim** backend, which keeps owning its own
buffer and builds a text value on each state sync.

ADR-0038's six invariants are **not abandoned**. Each becomes a property of the
design rather than a rule the adapter states:

| ADR-0038 invariant | its structural form |
| --- | --- |
| a search never extends a selection | `set_cursor` drops the anchor, `extend_to` keeps it; every caller says which it means, so the defect is unrepresentable for all of them, not patched for search |
| a mutation's effect is measured, not reported | a committed transaction advances the text's revision; "did it change?" is "did the revision advance?" |
| one call is one undo group | a transaction *is* one history entry |
| no key path reaches the library's undo/redo | the crate handles no input at all |
| a position the widget cannot address is refused | `Position` is constructed only by the crate; an unaddressable one has no value |
| a grouped undo is all-or-nothing | one group is one entry, so half of one cannot be evicted or replayed |

## Considered Options

- **Keep adapting.** Rejected: the adapter is already the larger half of the
  problem, and three of the six costs above cannot be reached from inside it.
  Choosing this is choosing to write the seventh entry in ADR-0038's table.
- **Fork `ratatui-textarea`.** Rejected: a fork inherits `Vec<String>`, the
  char-granular bounded history, the `u16` cursor API and the widget rendering —
  that is, every structural cost — and buys the maintenance of four modules we
  already do not call. The costs are its design, not its bugs.
- **Adopt an existing editor core** (`helix-core`, `edtui`, `xi-rope`).
  Rejected: `helix-core` is not maintained as a standalone published API and
  brings helix's multi-selection model into every operation; `edtui` is a widget
  with its own input handling and rendering — the same shape of mismatch we are
  leaving, in a less mature package. Only `ropey` is taken (ADR-0040).
- **A module inside `tui/` now, extracted later.** Rejected: the boundary is
  unenforced during exactly the phase where it is most likely to be crossed, and
  the extraction step is the one that historically does not happen.
- **Build markdown into the crate**, as originally framed. Rejected — ADR-0041.

## Consequences

- We maintain roughly 2 500–4 000 lines that a dependency used to cover. Accepted
  against the 910 lines of adapter, the 650 of wrap and the 2 800 of view that
  exist because we did not own the model.
- **The TUI becomes `Send`.** Not a goal, and not noticed until the migration was
  reviewed. `ratatui-textarea`'s `TextArea` holds a `Block`, which is non-`Send`
  as of `ratatui-widgets 0.3.1` (its shadow effect holds an `Arc<dyn CellEffect>`),
  and that one field propagated outward: every `AppScreen` impl carried
  `#[async_trait(?Send)]`, and `Overlay` declared no `Send` bound because the
  screen hosting it could not have one. With the engine owned, `RopeBuffer` and
  `TextEditorComponent` are `Send`, and so is everything that was relaxed on their
  account — the bounds came off in three edits with no other change. Screens are
  still only ever driven on the main `block_on` future; what changed is that
  nothing now *prevents* spawning one.
- Behaviour changes deliberately, and only in these ways. Anything else that
  changes is a regression:
  - `↑`/`↓` move by visual line, not logical row.
  - Undo coalesces a typing run into one group; the boundary is the backend's
    (Insert-exit for **vim**, word boundary or a typing pause for **plain**).
  - History is bounded by retained bytes, not 50 entries.
  - A counted vim undo (`3u`) takes three **undo groups** rather than three
    entries.
  - The cursor moves by grapheme cluster (ADR-0040).
  - A position the buffer cannot address is a no-op, never a clamp.
- The `editor_backend` config value `textarea` becomes `plain`, with a
  `config_migration` entry. The value named a library; the library is gone.
- Migration is a single branch, not a staged adapter. The gate is a render
  snapshot reproducing byte-for-byte, plus the enumerated list above.
  The snapshot net had to be rebuilt before the swap could start: it was written
  for the abandoned tree-sitter change and survived only on the unmerged
  `treesitter-render` branch, and its recorded outputs predated the blockquote
  bar, the code box, the overlay-kind paint order and the replace preview. Its
  *inputs* were restored; its outputs were re-captured against today's renderer.
  A stale snapshot that passes is worse than no snapshot.
- The rebuilt net snapshots **painted cells**, not one function's spans. That is
  what makes it a contract over the thing this change endangers: the swap moves
  wrapping and cell mapping to another crate, so a net that only pinned
  `render_with`'s output would agree happily while the editor drew in the wrong
  places.
  The crate carries `ratatui-textarea` as a **dev**-dependency for the duration,
  to run a differential proptest against it as an oracle; that dev-dependency is
  removed when the branch lands. **It has been**: the oracle, the superseded
  buffer and the dependency are gone, and `ratatui-textarea` no longer appears in
  `Cargo.lock` at all. It was kept until the branch had been driven by hand, on
  the grounds that a net is worth most just after the thing it guards changes.
- That oracle immediately earned itself, by finding two more entries for the table
  above. Both are the same shape as the six: a caller could not have predicted
  either, and each was one defect away from mattering.
  - **A delete that removes nothing still pushes a history entry.** `delete_str`
    at the end of a buffer finds no character to consume, walks to `start_row + 1`
    — a row that does not exist — calls `delete_range`, and returns `true`. The
    entry removes nothing, so the *next* undo takes back an unrelated edit. This
    is ADR-0037's zero-width-match defect, reachable by a second route.
  - **A forward delete records a cursor the cursor never occupied.**
    `delete_range` sets the live cursor to the near end of the range and then
    passes the *far* end to `push_history` as the position the edit began from. So
    undoing a `Delete`, an `x` or a `dw` leaves the cursor where the deleted text
    ended.
- A second differential test, of the rope-backed **edit buffer** against the
  `TextArea`-backed one, found three more — and these are ours, in
  `edit_buffer.rs`, not the library's. All three come from one habit: `edit()`
  infers what happened by comparing content, and then uses *history* to clean up
  after an operation that appears to have done nothing.
  - **A no-op operation moves the cursor.** The sweep undoes to look for orphaned
    entries, overshoots, redoes — and the redo carries the older edit's recorded
    cursor. Pressing Ctrl+Delete at the end of a line teleports the cursor to
    wherever the last edit finished.
  - **A no-op operation can destroy history.** The sweep undoes until the content
    matches what the operation started from. When an *earlier* state matches
    instead, every entry in between is consumed and never restored. Type a
    character, delete it, then press a key that does nothing: there is nothing left
    to undo.
  - **A no-op delete fills the register** with the text it did not remove.
  Recorded here rather than fixed, because ADR-0037's own reasoning is what makes
  them unnecessary: an edit that changes nothing produces no transaction, so there
  is no orphan to sweep up and nothing to infer.
- `ParsedBuffer`'s **placeholder parse** survives untouched. Parsing is
  CPU-bound in pulldown, and owning the buffer does not make it cheaper — only
  the damaged range it is given gets smaller.
- `ExclusionZones::from_text`'s whole-buffer scan per keystroke becomes the
  largest remaining O(buffer) cost on the typing path. Named here, not fixed
  here.
