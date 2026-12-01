# GUI list presentation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give directory rows a second line, make FIND, SEM and the Sources view expand with one shared chevron control, and add match highlighting, a SEM result count and paging keys to the GUI drawer lists.

**Architecture:** Row heights stay uniform per list (`uniform_list`). A new core query supplies directory note counts. A new GUI module `chevron.rs` owns the expand chevron and the preview header. FIND and SEM share one result-row builder. SEM keeps its matched chunk and reuses `SearchPreview::show_marked` with `Mark::Section`.

**Tech Stack:** Rust, GPUI (`gpui_kit`), sqlx over SQLite (core index), crates `core` (`kimun_core`), `tui` (`kimun_notes`, holds the shared logic) and `gui`.

**Spec:** `design/plans/2026-11-11-gui-list-presentation-design.md`

## Global Constraints

- GUI only. Do not change TUI rendering. Shared logic in `tui/src/logic` may gain items, and the TUI must still compile and pass its tests.
- All filesystem and path work lives in core. Core's public API uses `VaultPath`, never `PathBuf`, for vault paths. Never hardcode `.md` or `/`.
- Paths are case-insensitive and canonical (lowercase). Core keys use `path.canonical()` as the existing index code does.
- Each list keeps one uniform row height: FILES `NOTE_ROW_REMS` (2.75), FIND and SEM `ROW_REMS` (3.75).
- The chevron is `›` when Right grows the preview (Collapsed, Context) and `‹` in Full. The tooltip names the action and its key: `Expand the preview (→)` and `Collapse the preview (←)`.
- The chevron shows on the selected row and on the hovered row only. Clicking it selects its row and steps the preview. It never opens the note.
- Click policy per list does not change: result lists `ClickPolicy::Open`, the Sources view `ClickPolicy::Select`.
- No underlines or fancy glyphs. Use `theme::` colors as the existing rows do.
- A directory row line 2: in FILES the dim text `N notes` (`1 note` for one, `0 notes` for none); in every other list the parent path.
- Gates after every task (from the memory note `ci-gates-before-push`). Touch the sources first (`rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`), because clippy and rustdoc results are cached. Run `cargo fmt --all -- --check` last.

```bash
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
```

## Review Focus

1. A folder name with SQL `LIKE` characters (`100%_done`) must count only its own notes, and must not count a sibling such as `100%_done2`.
2. The user navigates to another folder before the counts for the first one arrive. The late counts must never show on the new folder's rows.
3. A query with no needles, or a context line with multibyte text near the cut, must render without highlight ranges that fall inside a character.
4. A SEM chunk with an empty heading, or two chunks of one note, must give one row, and the preview must still open at a section (or at the top when no section matches).
5. The chevron must not show on a row that is neither selected nor hovered, and a click on it must not open the note or start a double-click.

## File structure

- Modify `core/src/index/mod.rs`, `core/src/lib.rs`: the count query.
- Create `gui/src/workspace/chevron.rs`: `Reach`, `chevron_button`, `preview_header`.
- Create `gui/src/workspace/result_row.rs`: the row FIND and SEM share.
- Modify `gui/src/workspace/{files.rs, drawer_list.rs, find.rs, semantic.rs, ask_sources.rs, search.rs, mod.rs}` and their tests.
- Modify `tui/src/logic/views/{semantic.rs, mod.rs}`: `SemanticHit`.
- Modify `CONTEXT.md`.

---

### Task 1: Core directory note counts

**Files:**
- Modify: `core/src/index/mod.rs` (next to `get_notes`, about line 606)
- Modify: `core/src/lib.rs` (next to `get_notes`, about line 603)
- Test: `core/src/lib.rs` test module (the existing vault tests there)

**Interfaces:**
- Produces: `NoteVault::child_note_counts(&self, parent: &VaultPath) -> Result<HashMap<VaultPath, usize>, VaultError>`. Keys are the immediate child directories of `parent` that hold at least one note at any depth, in canonical form. A child directory with no notes is absent from the map.
- Index helper: `Index::note_counts_by_base(&self, parent: &VaultPath) -> Result<Vec<(String, i64)>, DBError>`.

- [ ] **Step 1: Write the failing tests** in `core/src/lib.rs` tests: `child_note_counts_sums_nested_notes` (notes at `a/x`, `a/b/y`, `a/b/c/z`, `d/w`, root `r`: counts `a`=3, `d`=1, root note not counted, `a/b` not a key when `parent` is root), `child_note_counts_ignores_attachments_and_empty_dirs`, `child_note_counts_does_not_mix_like_wildcards` (dirs `100%_done` and `100%_done2`; counts differ), `child_note_counts_is_case_insensitive` (dir created as `Work`, key and lookup lowercase).
- [ ] **Step 2: Run** `cargo test -p kimun_core child_note_counts`. Expected: FAIL, `no method named child_note_counts`.
- [ ] **Step 3: Implement `Index::note_counts_by_base`** as one query: `SELECT basePath, COUNT(*) FROM notes WHERE path LIKE (? || '%') ESCAPE '\' GROUP BY basePath`, binding `escape_like_pattern(&dir_prefix(&parent.canonical()))`, the same helpers `get_notes` uses.
- [ ] **Step 4: Implement `NoteVault::child_note_counts`.** For each `(base, n)` row, find the immediate child of `parent` that contains `base` (the first path segment after `parent`) and add `n` to that child's entry. Use `VaultPath` slicing functions, no string splitting on `/`.
- [ ] **Step 5: Run** `cargo test -p kimun_core child_note_counts`. Expected: PASS.
- [ ] **Step 6: Run the gates, then commit** `feat(core): count notes per child directory`.

---

### Task 2: Directory rows get a second line

**Files:**
- Modify: `gui/src/workspace/files.rs` (`entry_row` at about line 541, `FilesPane` at `navigate` 243 and `enter_dir` 249, `render_row` 498)
- Modify: `gui/src/workspace/semantic.rs`, `picker.rs`, `links.rs` and any other caller of `entry_row` (find them with `rtk grep -n "entry_row(" gui/src`)
- Test: `gui/src/workspace/files_tests.rs`

**Interfaces:**
- Consumes: `NoteVault::child_note_counts` (Task 1).
- Produces: `entry_row(id, row, selected, with_path, dir_line: Option<SharedString>, t)`. For a `FileListEntry::Directory` the second line is `dir_line` when it is `Some`, else the parent path (`path.get_parent_path().0`). For other row kinds the argument is ignored. `pub(super) fn note_count_text(n: usize) -> SharedString` returns `1 note` or `{n} notes`.
- `FilesPane` field `note_counts: (VaultPath, HashMap<VaultPath, usize>)`, the folder the counts belong to and its map.

- [ ] **Step 1: Write failing tests** in `files_tests.rs`: `directory_row_shows_note_count_on_second_line` (FILES row text contains `3 notes`), `directory_row_without_count_keeps_the_second_line_blank` (before the counts land, the row has two lines and the text `notes` is absent), `late_counts_for_a_left_folder_are_dropped` (navigate away before the load ends; no count on the new rows), `mixed_list_directory_row_shows_parent_path` (a picker row for `projects/2026` shows `projects`).
- [ ] **Step 2: Run** `cargo test -p kimun-gui files_tests`. Expected: FAIL on the new names.
- [ ] **Step 3: Change `entry_row`'s signature** as above. Update every caller: FILES passes `Some(count text or empty)`, the others pass `None`. Line 1 of a directory row is unchanged.
- [ ] **Step 4: Load the counts.** In `navigate` and `enter_dir` (and wherever the pane reloads the same folder), spawn on tokio a call to `child_note_counts(dir)` and, on completion, store it only when `dir` still equals `self.model.current_dir()`; then `cx.notify()`.
- [ ] **Step 5: Run** `cargo test -p kimun-gui files_tests`. Expected: PASS.
- [ ] **Step 6: Run the gates, then commit** `feat(gui): second line on directory rows`.

---

### Task 3: The expand chevron, and the Sources view on it

**Files:**
- Create: `gui/src/workspace/chevron.rs`
- Modify: `gui/src/workspace/drawer_list.rs` (remove `RowAction`, `hover_action`, `set_row_actions_enabled`, `render_action`; add the chevron), `ask_sources.rs`, `mod.rs`
- Test: `gui/src/workspace/ask_sources_tests.rs`, new `gui/src/workspace/chevron_tests.rs`

**Interfaces:**
- Produces in `chevron.rs`:
  - `pub(crate) enum Reach { Grow, Shrink }` with `Reach::of(model: &PreviewModel) -> Reach` (`Shrink` when `model.is_full()`, else `Grow`), `Reach::glyph(self) -> &'static str` (`›`, `‹`), `Reach::tooltip(self) -> &'static str`.
  - `pub(crate) fn preview_header(id: impl Into<ElementId>, title: SharedString, reach: Reach, theme: &Theme) -> Stateful<Div>`. A one-line header: the title on the left (ellipsis), the chevron on the right. The caller adds `on_click`.
- Produces in `drawer_list.rs`: `DrawerList::set_chevron(&mut self, reach: Option<Reach>, cx)`; a list with `Some(reach)` draws the chevron at the right end of the selected row and of the hovered row. A click sends `DrawerListEvent::Verb(row, EXPAND)` after selecting the row. `pub(crate) const EXPAND: VerbId = "expand"`. Element id of the chevron: `chevron_id(row_id: &SharedString) -> SharedString` (`format!("{row_id}:chevron")`).
- The Sources view keeps `Key::Right/Left/Space/Enter` as they are. The old `source_row_expand_id` and `EXPAND_*` text constants go away.

- [ ] **Step 1: Write failing tests.** `chevron_tests.rs`: `reach_is_grow_until_full`, `chevron_shows_on_selected_row_only_at_rest` (render a 3-row list, selected row 1: only row 1 has the chevron element), `chevron_click_selects_row_and_sends_expand_verb`, `chevron_click_does_not_activate_row` (no `Activate` event under `ClickPolicy::Open`). In `ask_sources_tests.rs` replace tests that name `source_row_expand_id` and the `Expand →` text with `sources_row_chevron_grows_reader` and `sources_header_shows_collapse_chevron_in_full`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui chevron ask_sources`. Expected: FAIL (missing module).
- [ ] **Step 3: Implement `chevron.rs`**, then the chevron in `DrawerList::render_row`: reuse the overlay approach of the removed `render_action` (absolute, right end, on the row's own background, `cx.stop_propagation()` so the row click does not fire, `click_count() == 1` guard). Show it when the row is selected, or through `group_hover` on `ROW_GROUP`. Remove the text-label action code and its tests.
- [ ] **Step 4: Move the Sources view** to `set_chevron(Some(Reach::of(&self.model)))` (update it whenever the model changes) and to `preview_header` for the reader header. A `Verb(_, EXPAND)` event calls `header_action` logic (`grow`, or `shrink` in Full).
- [ ] **Step 5: Run** `cargo test -p kimun-gui` for the touched modules. Expected: PASS.
- [ ] **Step 6: Run the gates, then commit** `feat(gui): one expand chevron for drawer lists`.

---

### Task 4: FIND uses the chevron

**Files:**
- Modify: `gui/src/workspace/find.rs` (remove `FIND_EXPAND_ID` and the `expand` button in `render_bar`; set the chevron; add the header over the pane)
- Test: `gui/src/workspace/find_tests.rs`

**Interfaces:**
- Consumes: `Reach`, `preview_header`, `DrawerList::set_chevron`, `EXPAND`.
- `FindView` handles `DrawerListEvent::Verb(_, EXPAND)` like the Sources view: `grow` when `Reach::Grow`, `shrink` when `Reach::Shrink`, then `focus_list`.
- The pane gets `preview_header(FIND_PREVIEW_HEADER_ID, title of the selected note, Reach::of(&self.model), t)` in Context and Full.

- [ ] **Step 1: Write failing tests** in `find_tests.rs`: `find_has_no_toolbar_expand_button`, `find_selected_row_shows_chevron`, `find_chevron_click_opens_context_preview`, `find_header_chevron_steps_context_to_full_then_back`. Delete or rewrite tests that use `FIND_EXPAND_ID`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui find_tests`. Expected: FAIL.
- [ ] **Step 3: Implement.** Remove the button and its id. Call `set_chevron` from `sync_preview`. Add the header to `pane` in `Render for FindView`. Keep Right, Left and Space behavior.
- [ ] **Step 4: Run** `cargo test -p kimun-gui find_tests`. Expected: PASS.
- [ ] **Step 5: Run the gates, then commit** `feat(gui): FIND expands with the chevron`.

---

### Task 5: SEM rows keep the chunk and expand

**Files:**
- Modify: `tui/src/logic/views/semantic.rs`, `tui/src/logic/views/mod.rs`
- Create: `gui/src/workspace/result_row.rs`
- Modify: `gui/src/workspace/find.rs` (`impl DrawerRow for QueryHit` calls the shared row), `semantic.rs`, `mod.rs`
- Test: `tui/src/logic/views/tests.rs`, `gui/src/workspace/semantic_tests.rs`

**Interfaces:**
- Produces in logic: `pub struct SemanticHit { pub entry: FileListEntry, pub heading: String, pub chunk: String, pub ordinal: usize, pub score: f64 }` (`Debug, Clone`), `impl ListRow for SemanticHit` (same `match_text` and `yank_target` as the entry), `pub fn chunks_to_hits(chunks: Vec<ChunkResult>, vault: &NoteVault) -> Vec<SemanticHit>` (dedup rules of `chunks_to_entries`; `ordinal` normalized from 0 to the 1-based position), `impl RowSource<SemanticHit> for SemanticSource`. `chunks_to_entries` becomes `chunks_to_hits(..).into_iter().map(|h| h.entry).collect()`, so TUI behavior is identical.
- Produces in GUI: `result_row::result_row(id: SharedString, selected: bool, title: &str, filename: &str, context: &str, score: Option<String>, marks: &[String], t: &Theme) -> Stateful<Div>` with height `ROW_REMS` (move the constant here and re-export). Line 1: the note icon lane, the title, the score right-aligned when present. Line 2: the filename. Line 3: the context on one line (whitespace joined, ellipsis). `impl DrawerRow for SemanticHit` and `QueryHit` both call it. `marks` is unused until Task 6 (pass `&[]`).
- `SemanticView` gains `model: PreviewModel` and `preview: Entity<SearchPreview>` as `FindView` has them, `grow/shrink/cycle/sync_preview`, keys Right, Left and Space, `set_chevron`, and `preview_header`. Its preview call is `preview.show_marked(Some(path), Mark::Section(SectionMark { ordinal, heading: hit.heading.into(), chunk: hit.chunk.into() }), cx)`. Row type becomes `SemanticHit`; the SEM list is `DrawerList<SemanticHit>`.

- [ ] **Step 1: Write failing tests.** Logic: `chunks_to_hits_keeps_chunk_heading_and_score`, `chunks_to_hits_dedups_by_note_keeping_best` (two chunks of one note give one hit with the first chunk), `chunks_to_entries_unchanged_for_tui`. GUI: `sem_row_shows_score_and_chunk_context`, `sem_row_matches_find_row_height`, `sem_right_opens_context_preview_marking_the_section` (the preview's `shown_section()` is `Some`), `sem_chevron_expands_without_opening_the_note`, `sem_click_still_opens_the_note`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes views` and `cargo test -p kimun-gui semantic_tests`. Expected: FAIL.
- [ ] **Step 3: Implement the logic types** and the second `RowSource` impl by extracting the shared load body into a private `async fn hits(&self, query: &str) -> Vec<SemanticHit>`.
- [ ] **Step 4: Implement `result_row.rs`** and move `QueryHit` onto it. Existing FIND row tests must still pass unchanged.
- [ ] **Step 5: Implement the SEM preview, keys and chevron.** Mirror `FindView` (`sync_preview`, `grow`, `shrink`, `cycle`, `capture_key` for Full scrolling). The layout puts the list, then the header and the pane, as `FindView`'s `Render` does.
- [ ] **Step 6: Run** the two test commands. Expected: PASS.
- [ ] **Step 7: Run the gates, then commit** `feat(gui): SEM rows expand to the matched section`.

---

### Task 6: Highlight matched words in FIND rows

**Files:**
- Modify: `gui/src/workspace/drawer_list.rs`, `result_row.rs`, `find.rs`
- Test: `gui/src/workspace/find_tests.rs`

**Interfaces:**
- `DrawerRow` gains `fn render_marked_row(&self, selected: bool, theme: &Theme, marks: &[String]) -> Stateful<Div>` with the default body `self.render_row(selected, theme)`.
- `DrawerList::set_marks(&mut self, marks: Arc<[String]>, cx)`; `render_row` in the list calls `render_marked_row(.., &self.marks)`.
- `result_row` highlights the context line with `kimun_notes::logic::text_match::match_ranges(context, marks)`, drawing the ranges with `HighlightStyle` in the accent color through `StyledText`, as `search.rs` does for the preview.
- `QueryHit` overrides `render_marked_row`; `FindView` calls `set_marks(self.needles(cx))` when the query runs.

- [ ] **Step 1: Write failing tests:** `find_row_context_highlights_matched_words`, `find_row_without_needles_has_no_highlight`, `find_row_highlight_handles_multibyte_context` (needle after `é`/emoji text; no panic, ranges on char boundaries).
- [ ] **Step 2: Run** `cargo test -p kimun-gui find_tests`. Expected: FAIL.
- [ ] **Step 3: Implement** as above. The joined one-line context differs from the original text, so run `match_ranges` on the joined string.
- [ ] **Step 4: Run** the same command. Expected: PASS.
- [ ] **Step 5: Run the gates, then commit** `feat(gui): highlight matches in FIND rows`.

---

### Task 7: SEM result count

FIND already shows `N notes` in its bar (`render_bar`), so FIND needs no change. Only SEM lacks it.

**Files:**
- Modify: `gui/src/workspace/semantic.rs`
- Test: `gui/src/workspace/semantic_tests.rs`

**Interfaces:**
- `SemanticView` renders a one-line bar under the query field: `1 note` or `{n} notes` in muted text, shown only after a search finished. Reuse the same count wording and styling as `FindView::render_bar` (move the formatting to one small shared function if that avoids a copy).

- [ ] **Step 1: Write failing tests:** `sem_bar_shows_result_count_after_search`, `sem_bar_hidden_while_searching_and_for_blank_query`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui semantic_tests`. Expected: FAIL.
- [ ] **Step 3: Implement** the bar from the list's `len()` and loading state.
- [ ] **Step 4: Run** the same command. Expected: PASS.
- [ ] **Step 5: Run the gates, then commit** `feat(gui): result count in SEM`.

---

### Task 8: Page Up and Page Down

**Files:**
- Modify: `gui/src/workspace/drawer_list.rs` (`key`), `files.rs` (the FILES key path)
- Test: `gui/src/workspace/files_tests.rs`, `gui/src/workspace/chevron_tests.rs` (or a new `paging_tests.rs`)

**Interfaces:**
- `pub(super) fn page_rows(viewport: Pixels, row: Pixels) -> usize` returns `max(1, floor(viewport / row))`. Pure.
- Page Down moves the selection down by `page_rows` (clamped to the last row), Page Up up (clamped to the first). Both keep the selection in view through the list's scroll handle. FILES, every `DrawerList`, and the Sources view get the keys. `Key::PageUp` and `Key::PageDown` already exist in `kimun_notes::logic::input`; check that `input::key_down_input` maps the GPUI keys to them.
- In Full preview the Up and Down keys scroll the preview; Page keys do nothing then (they must not move the hidden list).

- [ ] **Step 1: Write failing tests:** `page_rows_is_at_least_one`, `page_rows_floors`, `page_down_moves_one_page_and_clamps`, `page_up_moves_one_page_and_clamps`, `page_keys_are_ignored_in_full_preview`.
- [ ] **Step 2: Run** the tests. Expected: FAIL.
- [ ] **Step 3: Implement** the pure function, the key mapping and the list handlers. Take the viewport height from the list's scroll handle bounds.
- [ ] **Step 4: Run** the tests. Expected: PASS.
- [ ] **Step 5: Run the gates, then commit** `feat(gui): page keys in drawer lists`.

---

### Task 9: Glossary and final check

**Files:**
- Modify: `CONTEXT.md` (the **Preview pane** entry)

- [ ] **Step 1: Edit the Preview pane entry** so it lists the **Query panel**, the **Sources view** and the SEM view as the surfaces that show it, and so SEM's anchor is the matched section.
- [ ] **Step 2: Run the full gates** from a cold cache (touch the sources first).
- [ ] **Step 3: Launch the GUI** (the `run` skill) and look at each change: FILES directory rows, the chevron on a hovered and a selected row in FIND, SEM and the Sources view, the SEM preview at the matched section, highlighted FIND context, paging. State plainly anything that you did not see.
- [ ] **Step 4: Commit** `docs: preview pane covers SEM`.
