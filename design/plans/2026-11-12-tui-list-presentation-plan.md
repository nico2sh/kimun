# TUI list presentation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The TUI lists FIND, SEM and Sources expand their preview with one shared look and one shared set of keys, as the GUI does.

**Architecture:** One small module paints the expand chevron at the right end of the selected row and returns its click target. FIND, Sources and a new SEM preview host use it. FIND and SEM keep focus in the query box, so they step the preview with Alt+Right and Alt+Left through the engine's `intercept` list. SEM gets a `PreviewPane` that opens on the matched section.

**Tech Stack:** Rust, ratatui, crossterm. Package `kimun-notes` (lib `kimun_notes`) in `tui/`. Shared row logic stays in `tui/src/logic`.

**Spec:** `design/plans/2026-11-11-gui-list-presentation-design.md` (decisions D1, D2 and D4 carry over). This plan adds the TUI choices made in chat on 2026-11-12: Enter keeps cycling, Alt+Right grows, Alt+Left shrinks, FIND and SEM and Sources all show the chevron.

## Global Constraints

- Change the TUI only. Do not change `core` or `gui`. Shared code in `tui/src/logic` must keep the GUI building and its tests passing.
- Follow CLAUDE.md. Never hardcode `.md` or `/`.
- TUI click style: use `Theme::action()` and `clickable::register`. Use no underlines and no new glyphs. The glyphs are `›` and `‹`.
- The chevron shows on the selected row only. A mouse hover over the chevron uses the `clickable` hover.
- A click on the chevron steps the preview. It never opens the note.
- Enter keeps cycling the preview in FIND. Enter in SEM keeps opening the note.
- Plain letters stay query text in FIND and SEM. The existing test `plain_letters_stay_query_text_in_find` must pass.
- Run the gates in this order after each task: `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`, then `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `python3 .github/scripts/check-host-fs.py`, `cargo test --workspace`, and last `cargo fmt --all -- --check`.
- One unrelated test is flaky: `note_tests::a_git_workspace_shows_its_summary_and_leader_g_s_flashes_it`. Run it alone again if it fails with "no tokio reactor".

## Review Focus

- Alt+Left and Alt+Right in a terminal that sends `Esc` then `b` or `f`. The query box must not lose text or leave the list. Test the `KeyCode` and modifier pair that crossterm reports, and note the terminal limit in the hint docs.
- A very narrow drawer. The chevron must not cover the title or the score. The row text must stay readable and the score must not vanish.
- An empty list and a list with no selected row. No chevron shows and no key panics.
- A SEM hit with a blank chunk title or an unknown ordinal. The row shows the file name and the preview opens at the top of the note.
- A click on the chevron of a row that is not selected. The click selects that row first and then steps its preview.
- A journal note in SEM. The title does not carry the glued date, as in the GUI fix.

## File Structure

- Create `tui/src/components/expand_chevron.rs`: the shared glyph, the paint function and the click target.
- Modify `tui/src/components/query_panel.rs`: FIND keys, chevron and hints.
- Modify `tui/src/components/ask_sources.rs`: Sources keys, chevron and hints.
- Modify `tui/src/components/semantic_search.rs` and `tui/src/components/query_list_panel.rs`: the SEM row, preview host and keys.
- Modify `CONTEXT.md`: one sentence that the TUI uses the same control.

---

### Task 1: Shared expand chevron

**Files:**
- Create: `tui/src/components/expand_chevron.rs`
- Modify: `tui/src/components/mod.rs`
- Test: in the new module (`TestBackend` buffer tests)

**Interfaces:**
- Produces: `pub enum Reach { Grow, Shrink }` with `Reach::for_state(collapsed: bool, full: bool) -> Option<Reach>`. The caller decides what to show when no row is selected.
- Produces: `pub fn glyph(reach: Reach) -> &'static str` returning `›` for Grow and `‹` for Shrink.
- Produces: `pub fn paint(f: &mut Frame, row: Rect, reach: Reach, theme: &Theme) -> Rect`. It draws the glyph in the last column of `row`, registers the returned rect with `clickable::register`, and returns the rect.
- Produces: `pub fn hint(reach: Reach) -> (String, String)` returning the key and action pair for the hint row, for example `("Alt+→", "Expand")` and `("Alt+←", "Shrink")`.

- [ ] **Step 1: Write the failing tests.** `for_state` gives Grow for Collapsed and Context and Shrink for Full. `paint` puts `›` in the last column of the row and returns a one-column rect at that position. `paint` draws nothing when the row has zero width.
- [ ] **Step 2: Run the tests and make sure they fail.** Run `cargo test -p kimun-notes expand_chevron`. Expect a compile failure.
- [ ] **Step 3: Implement the module.** Use `Theme::action()` for the glyph style. Keep the module free of list and preview types.
- [ ] **Step 4: Run the tests and make sure they pass.**
- [ ] **Step 5: Run the gates and commit.** Message: `feat(tui): shared expand chevron`.

### Task 2: FIND uses the chevron and Alt+Arrow keys

**Files:**
- Modify: `tui/src/components/query_panel.rs`
- Test: the existing test module in that file

**Interfaces:**
- Consumes: `expand_chevron::{Reach, paint, hint}` from Task 1.
- Consumes: `SearchList` builder `.intercept(Vec<KeyCombo>)` and `KeyReaction::Intercepted(KeyCombo)`.

- [ ] **Step 1: Write the failing tests.** Alt+Right grows the preview one step. Alt+Left shrinks it one step. Both work while the query box has focus. Enter still cycles. Letters still edit the query. The selected row shows `›` in Collapsed and Context and `‹` in Full. No row shows it when the list is empty. A click on the chevron steps the preview and does not send an open message. Both the key test and the click test follow the Review Focus rows for narrow width and unselected row.
- [ ] **Step 2: Run the tests and make sure they fail.**
- [ ] **Step 3: Add the two Alt combos to `intercept` in `QueryPanel::new`.** Map `KeyReaction::Intercepted` for those combos to `toggle_expand` and `collapse_expand`, then `sync_expand_anchor`. Keep the follow-link combos as they are.
- [ ] **Step 4: Paint the chevron.** After `self.list.render` in the collapsed and context layouts, paint it on the selected row's last column. Find the row's screen position from the list rect, the scroll offset and each row's `visual_height`. Register the click target and route a left press on it to the same step as Alt+Right, before the existing `Activated` handling.
- [ ] **Step 5: Add the chevron to the full-preview header** drawn by `render_full_chrome` in `preview_pane.rs`, and add the hint pair to `hint_shortcuts`.
- [ ] **Step 6: Run the tests, the gates, and commit.** Message: `feat(tui): FIND chevron and Alt+Arrow preview keys`.

### Task 3: Sources uses the chevron and Right/Left

**Files:**
- Modify: `tui/src/components/ask_sources.rs`
- Test: the existing test module in that file

**Interfaces:**
- Consumes: `expand_chevron::{Reach, paint, hint}`.

- [ ] **Step 1: Write the failing tests.** In the Sources list, Right grows the preview and Left shrinks it. The existing `Enter` and `l` and `h` tests keep passing. The selected row shows the chevron. A click on the chevron steps the preview and does not open the note.
- [ ] **Step 2: Run the tests and make sure they fail.**
- [ ] **Step 3: Add the Right and Left keys** next to the `l` and `h` handling in `handle_input`. Paint the chevron on the selected row and add the header chevron through `PreviewPane`. Update `hint_shortcuts` to name Right and Left.
- [ ] **Step 4: Run the tests, the gates, and commit.** Message: `feat(tui): Sources chevron and Right/Left preview keys`.

### Task 4: SEM rows keep the chunk and show the score

**Files:**
- Modify: `tui/src/components/semantic_search.rs`, `tui/src/components/query_list_panel.rs`
- Test: `tui/src/logic/views/tests.rs` and the test module in `semantic_search.rs`

**Interfaces:**
- Consumes: `SemanticHit { entry, heading, chunk, ordinal, score, title }` and the `RowSource<SemanticHit>` impl for `SemanticSource` in `tui/src/logic/views/semantic.rs`.
- Produces: `impl SearchRow for SemanticHit` and `SemanticSpec { type Row = SemanticHit }`. Open, context menu and yank behave as they do for `FileListEntry` today.

- [ ] **Step 1: Write the failing tests.** The SEM panel lists `SemanticHit` rows. A row shows the title, then ` · 87%`, and the file name line. A blank title shows the file name. A journal chunk title has no glued date. Enter still sends the open message for the note. Right-click still sends the file menu message.
- [ ] **Step 2: Run the tests and make sure they fail.**
- [ ] **Step 3: Implement `SearchRow` and `ListRow` for `SemanticHit`** by delegating the shared fields to the existing `FileListEntry` rendering. Switch `SemanticSpec` and `SemanticPanel` to the new row type. Fix the glued journal date in `note_chunks` the same way the GUI fix did, without changing the TUI text for other rows.
- [ ] **Step 4: Run the tests, the gates, and commit.** Message: `feat(tui): SEM rows keep the matched chunk and show the score`.

### Task 5: SEM preview

**Files:**
- Modify: `tui/src/components/semantic_search.rs`, `tui/src/components/query_list_panel.rs`
- Test: the test module in `semantic_search.rs`

**Interfaces:**
- Consumes: `PreviewPane` (`toggle`, `collapse_step`, `sync`, `render_context`, `render_full`), `Highlight::Range`, and the chunk fields on `SemanticHit`.
- Consumes: `expand_chevron` and the `intercept` mechanism, as in Task 2.
- Produces: `SemanticPanel` hosts a `PreviewPane`. Alt+Right grows and Alt+Left shrinks. The preview shows the full note text scrolled to the matched section with the section highlighted. The hint row names the keys. The panel title shows the result count if the other panels do.

- [ ] **Step 1: Write the failing tests.** Alt+Right opens the Context preview on the matched section. Another Alt+Right opens Full. Alt+Left steps back. The preview highlight range equals the matched section of the hit. A hit with ordinal `0` or a blank heading opens the note from the top. Enter still opens the note. A click on the chevron steps the preview. The wheel scrolls the preview content, not the list, as in FIND.
- [ ] **Step 2: Run the tests and make sure they fail.**
- [ ] **Step 3: Let `QueryListPanel` expose what a host needs** (the selected row, the list rect, the content rect setters and the intercept list), without adding SEM code to it. Add the preview host to `SemanticPanel` in the same shape as `QueryPanel`. Load the note text for the selected hit the way Sources does.
- [ ] **Step 4: Run the tests, the gates, and commit.** Message: `feat(tui): SEM preview on the matched section`.

### Task 6: Docs and final check

**Files:**
- Modify: `CONTEXT.md`
- Test: none new

- [ ] **Step 1: Update the Expand chevron entry in `CONTEXT.md`.** Add one short sentence that the TUI shows the same control as `›` and `‹` at the right end of the selected row. Keep the glossary free of code names.
- [ ] **Step 2: Update module docs and hint docs** that still name only Enter and `l` and `h`.
- [ ] **Step 3: Run all gates, then commit.** Message: `docs: TUI expand chevron`.
