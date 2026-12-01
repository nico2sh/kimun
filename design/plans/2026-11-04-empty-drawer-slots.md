# Empty drawer slots (ADR-0050 follow-up, 2026-11-04)

Decisions (user-approved, see CONTEXT.md "Drawer slot", ADR-0050 last follow-up):

1. Toggling a drawer open that has NO placed view opens it EMPTY (visible, zero shown
   views) with a placeholder hint, instead of filling it via `next_for`. Persisted as
   visible like any drawer; focus stays on the editor (nothing to focus in it).
   Toggling open a drawer that has placed views behaves as today.
2. Split opens an EMPTY SLOT in the focused drawer: a session-only marker
   (`empty_slot: Option<usize>` on the drawer, a slot POSITION so more slots can come later;
   NOT persisted). Replaces the pick order (last-merged-away / next hidden / first nowhere)
   and its session memory: delete that code. Focus stays on the filled slot.
   Marker clears when: a view lands in that slot, Unsplit, the drawer hides, or the
   drawer's other slot empties. Split with no shown view in the drawer does nothing.
   Full drawer (MAX_DRAWER_SLOTS) flash message stays.
3. Hiding a view keeps today's derived behaviour (other view fills the drawer; no marker).
4. Views reach an empty slot ONLY by move:
   a. Alt+Shift+Up/Down on the shown view in the same drawer when an empty slot exists:
      the view moves into the empty slot; the vacated slot becomes the empty one
      (marker follows). Keeps keyboard.
   b. Alt+Shift+Left/Right moving a view into a drawer with an empty marked slot: it takes
      the empty slot first (instead of replacing the shown view in its own slot position).
   c. Alt+Shift+Up/Down with the RAIL cursor on a hidden/unplaced view: goes into the
      focused drawer's empty slot. No empty slot: no-op, key not handled (as now).
   Rail click / Enter never fill the empty slot. Alt+Shift+Left/Right from the rail already
   moves+shows the cursor's view in the drawer (keep; add a test that locks it).
5. Rendering: an empty drawer, and an empty slot, show a themed placeholder
   ("No view here. Move one with Alt+Shift+Right / Alt+Shift+Left, or pick one from the
   rail." — chord text from the keymap-resolved shortcuts, not hardcoded where the GUI
   already resolves chords). Divider/ratio of a split drawer with an empty slot behave as
   a normal split.
6. Layout model lives in `tui/src/logic/layout/` (toolkit-free; no UI crates). Pure logic +
   tests there; GUI wiring in `gui/src/workspace.rs` (`toggle_drawer`, `split_drawer`,
   `move_view`, `move_view_vertically`, `next_for`) and `gui/src/shell_layout.rs` render.
   TUI only uses the top slot: its behaviour and tests must not change.
7. Update CONTEXT.md only if wording drifts (already updated). Do not touch skills-lock.json.

Tests (TDD): layout unit tests per rule 1-4 (incl. marker clearing, marker following,
unsplit, drawer hide, persistence round-trip unaffected/marker not saved), GUI tests in
`gui/src/workspace/drawer_tests.rs` for toggle-empty, split-empty, 4a/4b/4c, rail
Alt+Shift+Right, placeholder rendered, hide-view still derived.
