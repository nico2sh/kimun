# Inline Images in the Read-Only Views Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Three read-only views draw vault images: the facet view, the Preview pane, and the Source reader. Each image replaces a whole-line `![alt](path)` or `![[name]]` embed, as in the note editor.

**Architecture:** The editor's image pieces move into one shared module. A facet chunk is an editor, so it reuses the editor path with its own note path and no Reveal. The preview is a `uniform_list` of fixed-height rows, so an embed line becomes N rows of that height. Each of the N rows paints its own slice of the image.

**Tech Stack:** Rust, GPUI (`Window::paint_image`, `uniform_list`, `canvas`), the existing `ImageStore` in `gui/src/inline_image.rs`.

**Spec:** `design/specs/inline-images-readonly-views.md`. The editor feature it extends is on branch `images` (PR 291). Start from that branch, or from `main` after PR 291 is merged.

## Global Constraints

- Vault images only. A remote `https://` image stays text.
- Formats, size rules, the 20 MB limit, the failure notes, and the cache are the editor's: PNG, JPEG, GIF (first frame), WebP, SVG. Natural size, never wider than the text column, never taller than 60% of the pane height, never scaled up. Device pixels.
- No click, no right-click menu, and no FollowLink on an image in these three surfaces. A hover tooltip is the only interaction. It shows the alt text, or the file name for `![[name]]` or an empty alt.
- The Preview pane and the Source reader stay raw-text surfaces. They never render markdown.
- The preview keeps uniform row height. Its scroll, first-match anchor, and section anchor must not change meaning.
- Match rule (Preview pane): an embed line that holds a search match shows its raw text rows, then the image rows. Any other embed line shows only the image rows.
- Match rule (Source reader): its match is the marked section. An embed line inside the section shows raw text, then the image. An embed line outside it shows only the image.
- A note draws images for its first 100 embeds. Later embeds stay raw text.
- The preview's note cap (256 KB) stays. An embed past the cap is not drawn.
- A facet chunk never has a caret and never reveals raw source (ADR-0062). Every embed line in a chunk shows only the image, or its failure note.
- The row count comes from the image header. A decode never changes a row count, except a failed decode, which turns the image into a one-row note.
- Core owns vault path work and filesystem calls. The GUI only reads files (`.github/scripts/check-host-fs.py`). Never hardcode `.md` or `/`.
- The terminal app does not change.
- A decode completion never causes a request. Visible images are pinned in the cache.
- Never stage or commit `CONTEXT.md` edits made by the user before Task 6. Task 6 edits it on purpose.

## Review Focus

- A preview anchor that lands on the wrong row after image rows are added. Three cases: a match on the line after a tall image, a match inside an embed line, and a section that starts at an embed line.
- A window or pane height change (Collapsed, Context, Full) changes the image row count and the scroll must keep the same text in view.
- An image slice row that scrolls into view alone paints its slice at the right offset (the first slice scrolled off the top).
- A facet chunk from a collection with notes in different folders resolves a bare `![[name]]` by its own note, not the first note's.
- A note with 100 or more embeds, a missing image, a 26 MB file, and a failed decode must not stall or panic. A failed decode shrinks the image to one note row, one time.

---

### Task 1: Shared image core

**Files:**
- Create: `gui/src/image_core.rs`
- Modify: `gui/src/editor_view/images.rs`, `gui/src/editor_element.rs`, `gui/src/main.rs` (module)
- Test: `gui/src/image_core.rs` (`#[cfg(test)]`), existing editor image tests unchanged

**Interfaces:**
- Produces (moved out of `editor_view/images.rs` and `editor_element.rs`, names kept):
  - `pub(crate) struct ImagePane { column_px, pane_px, row_px }`
  - `pub(crate) struct Embed { row, found, file, name, alt }` with `fn of(&ImageEmbed, Option<VaultPath>, Option<PathBuf>) -> Embed` and `fn tip(&self) -> SharedString`
  - `pub(crate) enum ImageLook { Ready(Arc<RenderImage>, (f32, f32)), Pending((f32, f32)), Note(String) }`
  - `pub(crate) fn embeds_of(text: &str, note: &VaultPath, attachments: &[VaultPath], vault: &NoteVault) -> Vec<Embed>`: the whole-line embeds, at most 100.
  - `pub(crate) fn natural_of(embed: &Embed, store: &mut ImageStore) -> Option<(u32, u32)>`: `None` for a failed or unresolved image.
  - `pub(crate) fn look_of(embed: &Embed, store: &mut ImageStore, pane: ImagePane) -> ImageLook`: `Note` carries `Failure::note(name, alt)`. An unresolved embed is `Failure::Missing`.
  - `pub(crate) fn paint_look(window: &mut Window, rect: Bounds<Pixels>, clip: Bounds<Pixels>, image: Option<&Arc<RenderImage>>, placeholder: Rgba)`: paints the pixels with `paint_image`, or the placeholder fill.
- Consumes: `ImageStore`, `fit`, `rows_for`, `Failure`, and `ImageState` from `inline_image.rs`. Also `image_embeds` and `resolve_image_embed` from core.

- [ ] **Step 1: Write the failing tests** in `image_core.rs`: `embeds_of_stops_at_one_hundred`, `embeds_of_skips_a_note_without_bang_bracket`, `natural_of_is_none_for_a_failed_file`, `look_of_gives_a_note_for_a_missing_file_and_pending_for_a_sized_one`, `tip_prefers_alt_over_name`. Assert exact values (`Failure::Missing.note("nothing.png", "")` text, the cap of 100).
- [ ] **Step 2:** Run `cargo test -p kimun-gui image_core` and make sure that the tests fail.
- [ ] **Step 3:** Move the pieces named above. `editor_view/images.rs` and `editor_element.rs` import them. Behavior stays identical: the editor's existing tests are the proof. Add the 100-embed cap in `embeds_of` only, with a test in the editor suite that a note with 101 embeds draws 100.
- [ ] **Step 4:** Run `cargo test -p kimun-gui` and make sure that every existing editor image test passes unchanged.
- [ ] **Step 5:** Commit `refactor(gui): share the inline image core`.

### Task 2: Shared attachment list

**Files:**
- Create: `gui/src/attachment_index.rs`
- Modify: `gui/src/main.rs`, `gui/src/workspace.rs` (window activation refresh, `workspace.rs` already handles activation for the editor)
- Test: `gui/src/attachment_index.rs`

**Why:** a collection facet view can show 50 chunks, and 50 chunk editors must not each walk the vault.

**Interfaces:**
- Produces: `pub(crate) struct AttachmentIndex` (a GPUI global, one entry per vault). `fn get(&self, vault: &Arc<NoteVault>) -> Option<Arc<Vec<VaultPath>>>`. `fn request(&mut self, vault: &Arc<NoteVault>, cx: &mut App, on_done: impl FnOnce(&mut App) + 'static)`: lists on a background task, sorted, once per vault until `refresh`. `fn refresh(&mut self, vault: &Arc<NoteVault>)`: forgets the list. Several `request` calls while a listing is in flight share one walk and all their callbacks run.
- Consumes: `NoteVault::list_attachments`.

- [ ] **Step 1: Write the failing tests:** `two_requests_share_one_walk` (a counter seam under `#[cfg(test)]`: assert `walks == 1` and that both callbacks ran), `refresh_lists_again`, `a_second_vault_has_its_own_list`, `an_unchanged_list_does_not_replace_the_arc` (the `Arc` is the same, so users do not recompute).
- [ ] **Step 2:** Run `cargo test -p kimun-gui attachment_index` and make sure that the tests fail.
- [ ] **Step 3:** Implement. The workspace calls `refresh` for the vault on window activation, next to the editor's refresh.
- [ ] **Step 4:** Run the tests and make sure that they pass.
- [ ] **Step 5:** Commit `feat(gui): one shared attachment list per vault`.

### Task 3: Facet view images

**Files:**
- Modify: `gui/src/editor_view/images.rs`, `gui/src/editor_view.rs`, `gui/src/editor_view/measure.rs`, `tui/src/logic/editor/display.rs` (Reveal off), `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet/members.rs`, `gui/src/workspace/facet.rs`
- Test: `gui/src/workspace/facet_image_tests.rs` (new)

**Interfaces:**
- Consumes: the Task 1 and Task 2 items, `ChunkPlan`, and `members.chunk(i)`.
- Produces:
  - `EditorView::set_image_source(&mut self, note: Option<VaultPath>, vault: Option<Arc<NoteVault>>, viewport_px: f32, cx: &mut Context<Self>)`: turns images on in a read-only editor. `note` resolves bare names. `viewport_px` is the pane height in device pixels for the 60% cap. `None` turns them off. A read-only editor ignores `set_image_vault` as before. Only this method turns images on in one.
  - `FacetMembers::note_of(&self, chunk: usize) -> Option<&VaultPath>`: the note a chunk came from. Add it if it does not exist.
  - `EditorDisplay::set_conceal_all_images(&mut self, on: bool)` (or an equivalent flag on `set_image_lines`): when on, every embed row conceals its text even when it holds the cursor, and reserves the full row count. Default off. A facet chunk turns it on.

- [ ] **Step 1: Write the failing tests** in `facet_image_tests.rs` (use `test_vault.rs` and the PNG helper from `inline_image_tests.rs`): 
  - `a_chunk_with_an_embed_draws_the_image_and_grows_by_its_rows`: the chunk's measured height equals text rows plus the image rows.
  - `an_embed_line_in_a_chunk_never_shows_raw_text`: the painted row text is blank for the embed row, with the caret at 0,0.
  - `a_collection_resolves_a_bare_name_by_its_own_note`: two notes in folders `a/` and `b/` hold `![[same.png]]`, each chunk draws its own folder's file (assert the pinned file paths).
  - `a_failed_image_shows_its_note_in_the_chunk`.
  - `a_chunk_drops_its_pins_when_it_is_dropped`.
  - `an_embed_inside_a_prose_chunk_line_stays_text`.
  - `a_read_only_editor_opens_no_image_menu_and_no_follow` (the gate still holds).
- [ ] **Step 2:** Run `cargo test -p kimun-gui facet_image` and make sure that the tests fail.
- [ ] **Step 3:** Implement. `Images` gets an optional `note` override that `prepare_images` uses before `session.note`, and it reads the attachment list from `AttachmentIndex` (no per-chunk walk). `measure.rs` calls `prepare_images` before it measures, so the pad lines count in the chunk height. `chunks.rs` calls `set_image_source` for each chunk with `note_of(i)`, the vault the facet view already holds for `toggle_task`, and the facet scroll viewport height. A new plan for a chunk (`set_text_read_only`) finds the embeds again.
- [ ] **Step 4:** Run `cargo test -p kimun-gui` and `cargo test -p kimun-notes --lib` and make sure that everything passes. The terminal app must not change.
- [ ] **Step 5:** Commit `feat(gui): inline images in the facet view`.

### Task 4: Preview rows with image rows

**Files:**
- Modify: `gui/src/workspace/search.rs`
- Test: `gui/src/workspace/preview_image_tests.rs` (new)

**Interfaces:**
- Consumes: Task 1 and Task 2 items.
- Produces (in `search.rs`):
  - `enum RowKind { Text, Image { image: usize, index: usize }, Note { image: usize } }` and `PreviewRow.kind`. An `Image` row has empty `text` and no hits. Its `line` is the embed's note line. Its `start` is the line's byte length plus `index + 1`, so `row_of` keeps its order.
  - `struct PreviewImage { file: Option<PathBuf>, name: String, alt: String, fitted: (f32, f32), rows: usize, first_row: usize, failed: Option<Failure> }` and `Wrapped.images: Vec<PreviewImage>`.
  - `fn wrap_lines(lines: &[NoteLine], columns: usize, first_match: Option<(usize, usize)>, images: &ImagePlan) -> Wrapped`, where `ImagePlan { embeds: Vec<Embed>, naturals: Vec<Option<(u32, u32)>>, pane: ImagePane, raw: RawRule }` and `RawRule` is `Hits` (the line holds a needle hit) or `Section(Range<usize>)` (the line lies in the marked byte range).
  - `PreviewText` keeps the `ImagePlan` so a re-wrap at a new width or height is pure and reads no file.
  - The load task already runs on tokio. It lists nothing itself. It takes the attachment list from `AttachmentIndex` and waits on `request` if the list is not there yet. Then it finds the embeds with `embeds_of` on the capped text. Then it reads each header with `natural_of`.
- Rule for one embed line: if the rule says the line is raw, the text rows come first, then the image rows. Otherwise only the image rows follow. A failed image on a raw line adds nothing. On a line that is not raw, it gives one `Note` row in place of the line.

- [ ] **Step 1: Write the failing tests** in `preview_image_tests.rs`:
  - `an_embed_line_with_no_hit_becomes_only_image_rows` (assert the row kinds and `rows == rows_for(...)`).
  - `an_embed_line_with_a_hit_keeps_its_text_rows_then_image_rows`.
  - `first_match_row_lands_on_the_line_after_a_tall_image` (a hit on the line after a 6-row image, assert `first_hit` is the right row).
  - `a_failed_image_is_one_note_row_and_a_raw_failed_one_adds_nothing`.
  - `a_rewrap_at_a_new_height_changes_image_rows_and_reads_no_file` (a file read counter seam, assert 0 reads).
  - `the_hundred_first_embeds_only`.
  - `an_embed_past_the_byte_cap_is_not_drawn`.
  - `row_of_orders_text_rows_before_image_rows_of_the_same_line`.
- [ ] **Step 2:** Run `cargo test -p kimun-gui preview_image` and make sure that the tests fail.
- [ ] **Step 3:** Implement the model and the wrap. Keep `lines_and_hits` and `summary` test helpers working: add `kinds()` for the new tests.
- [ ] **Step 4:** Run `cargo test -p kimun-gui` and make sure that every existing search, SEM, and Ask test passes (a note with no embeds must wrap exactly as before).
- [ ] **Step 5:** Commit `feat(gui): image rows in the preview model`.

### Task 5: Paint the preview's image rows, and the reader's section rule

**Files:**
- Modify: `gui/src/workspace/search.rs`, `gui/src/workspace/ask_sources.rs`, `gui/src/workspace/semantic.rs`, `gui/src/theme.rs` (reuse `image_note`, `image_placeholder`, no new roles)
- Test: `gui/src/workspace/preview_image_tests.rs`, `gui/src/workspace/ask_sources_tests.rs`

**Interfaces:**
- Consumes: Task 4 model, Task 1 `paint_look`, `look_of`.
- Produces:
  - In `search.rs`, the row render for `RowKind::Image`: a `div` of the row height with a `canvas` child. The canvas paints the whole image translated up by `index * row height`, clipped to the row, at `fitted / scale` logical size. A hover tooltip (kit `Tooltip`) covers every image row.
  - `RowKind::Note` renders the muted note text.
  - The visible set: after each render of a range, the files of the image rows in range. When the set changes, `Pins::set` and a decode request for each `Sized` file, with `on_done` calling `cx.notify()` on the preview. A completion requests nothing.
  - A failed decode: the preview re-wraps that image into one note row, once (a counter in `PreviewText`, not a loop).
  - The Source reader passes `RawRule::Section(range)` from `ask::locate::section_range`. SEM and the Query panel and FIND pass `RawRule::Hits`.
  - The wrap inputs (`ImagePane`) come from the pane's pixel width (columns times cell width), the pane height in device pixels, and the row height in device pixels (`LINE_REMS` times the rem size times the scale factor). A height or width change re-wraps and keeps the top line in view (`line`, `start` of the top row).

- [ ] **Step 1: Write the failing tests:**
  - `an_image_row_paints_its_slice_at_the_right_offset` (row index 2 paints with the image origin two row heights above the row).
  - `a_slice_row_scrolled_in_alone_paints_its_slice`.
  - `every_image_row_has_the_tooltip_with_alt_or_name`.
  - `visible_images_are_pinned_and_decoded_once_and_a_completion_requests_nothing` (the decode counter seam, exact counts).
  - `a_failed_decode_makes_one_note_row_and_settles`.
  - `a_height_change_keeps_the_top_line_in_view`.
  - In `ask_sources_tests.rs`: `an_embed_inside_the_marked_section_shows_raw_and_image` and `an_embed_outside_it_shows_only_the_image`, and `the_section_anchor_row_is_right_after_image_rows`.
  - `a_preview_of_a_note_without_embeds_paints_and_scrolls_as_before` (a snapshot of row count and `first_hit`).
- [ ] **Step 2:** Run the focused tests and make sure that they fail.
- [ ] **Step 3:** Implement. The slice offset must use device-to-logical conversion with the window scale, as the editor does, so the image stays pixel exact at fractional scales.
- [ ] **Step 4:** Run `cargo test -p kimun-gui` and make sure that every test passes. If a random GUI test fails, run the suite again before debugging.
- [ ] **Step 5:** Commit `feat(gui): paint inline images in the preview and the Source reader`.

### Task 6: Docs, glossary, gates, manual check

- [ ] **Step 1:** Edit `docs/content/using-kimun/desktop-app.md`: the images also show in the facet view and in the search preview and the Ask source reader, and a preview shows the raw line under the picture when the line holds a search match. Write plainly: short sentences, no contractions, no em-dashes, no semicolons.
- [ ] **Step 2:** Edit the `CONTEXT.md` entry "Inline image": it now covers three surfaces (the editor group, the facet view, the Preview pane and Source reader). Add the preview rules: the embed line becomes image rows of the preview row height, the match rule, the Source reader's section rule. Remove "The editor group only". Keep the entry free of code names.
- [ ] **Step 3:** Run the full CI gate set after a cold lint run (`find core server tui gui -name '*.rs' -exec touch {} +`): `cargo fmt --all -- --check`, the ropetext boundary grep (must print nothing), `python3 .github/scripts/check-host-fs.py`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `cargo test --workspace`. Re-run the fmt check last.
- [ ] **Step 4:** Extend `plans/make-imgvault.py` and the manual checklist (both are in the gitignored `plans/`): a note `search-me.md` with `![[findme-pic.png]]` and a file `findme-pic.png`, a collection of two notes for the facet view, a tall image in a preview, and checks for each surface (facet chunk, search preview, Ask source reader with a section that holds an embed). Add checks for the height change (Collapsed, Context, Full).
- [ ] **Step 5:** Commit `docs: inline images in the read-only views`.

## Self-Review

- **Spec coverage:** facet view (Task 3), Preview pane and Source reader rows (Tasks 4 and 5), shared core (Tasks 1 and 2), the match rules (Tasks 4 and 5), the 100 embed cap (Task 1), height re-wrap with the top line kept (Task 5), no interaction except the tooltip (Task 5), tooltip on every row (Task 5), docs and glossary (Task 6).
- **Types:** `ImagePane`, `Embed`, `ImageLook`, `embeds_of`, `natural_of`, `look_of`, `paint_look` are defined in Task 1 and used with the same names in Tasks 3 to 5. `AttachmentIndex` is defined in Task 2 and used in Tasks 3 and 4. `RowKind`, `PreviewImage`, `ImagePlan`, `RawRule` are defined in Task 4 and used in Task 5.
- **Left to the builder:** module names beyond those listed, the exact clip arithmetic, and the seams for counters in tests.
