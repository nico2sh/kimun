# GUI Inline Images Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The GUI note editor draws vault images in place of the `![alt](path)` and `![[name]]` lines that embed them.

**Architecture:** The GUI editor is a fixed cell grid, so an image takes whole reserved rows. Core finds the embeds and resolves each one to a `VaultPath`. The shared layout gets one new row hint, `reserve`, that adds blank pad lines after a row. The GUI loads the image off the UI thread and paints it over the reserved rows.

**Tech Stack:** Rust, GPUI (`Window::paint_image`), the `image` crate (headers and decoding), an SVG rasterizer (chosen in Task 0).

**Spec:** The agreed design is in `CONTEXT.md`, entries **Inline image** and **Closest-file rule**.

## Global Constraints

- Vault images only. A remote `https://` image stays a styled line.
- Formats: PNG, JPEG, GIF (first frame), WebP, SVG. Any other extension shows the "cannot draw" note.
- Size: natural size, at most the text column wide, at most 60% of the pane height, never scaled up, aspect ratio kept.
- File size limit: 20 MB. Larger files show `image too large`.
- Cache key: path, modified time, and file size. Memory budget about 64 MB, least recently used image dropped first.
- Path work on vault content lives in core and uses `VaultPath`. The GUI never builds a vault path by hand (`CLAUDE.md`).
- Never hardcode `.md` or `/`. Use the existing core functions.
- Only the GUI editor group draws images. If `reserve` is 0, the TUI layout must behave exactly as before.
- The GUI has no nvim backend, so there is nothing to do for nvim.

## Review Focus

- A note with 50 images opens without a visible stall. Text does not jump when pixels arrive.
- A GIF or WebP with an unusual header, or a zero-size SVG, shows the "cannot draw" note and never panics.
- An embed in the middle of a prose line keeps its styled text (assumption A1 below).
- The cursor entering and leaving an embed line changes the row count, and the scroll position stays on the same line.
- A missing file that appears later (restored from sync) draws after the next repaint.
- Two files with the same name in different folders resolve the same way on every run.

## Assumptions to confirm before Task 4

- **A1:** Only a line that holds nothing but the embed (and spaces) becomes an Inline image. An embed inside a prose line stays a styled line. The grill session did not decide this.
- **A2:** The cursor can enter an embed line. Then the line grows from `image_rows - 1` pad lines to `image_rows` pad lines. The layout changes by one row.

## File Structure

- Create `core/src/note/image_embed.rs`: embed detection and the closest-file rule.
- Modify `tui/src/ropetext/layout.rs`: `RowHints.reserve`, pad lines.
- Modify `tui/src/logic/editor/display.rs`: build `reserve` from a list of image heights.
- Create `gui/src/inline_image.rs`: loader, header sizes, cache, size caps.
- Modify `gui/src/editor_view.rs`, `gui/src/editor_element.rs`: hand the image list to the display, paint images, placeholders, notes.
- Modify `gui/src/workspace.rs`: right-click menu and click handling for images.
- Create `docs/` page text for the end-user feature in the existing editor page (Task 7).

---

### Task 0: Spike (gate, no commit to main)

Answer three questions in a short note at `design/plans/2026-11-23-gui-inline-images-spike.md` before any other task starts.

- [ ] **Step 1:** In a scratch branch, paint one PNG over four reserved blank rows with `Window::paint_image` inside `EditorElement::paint` (`gui/src/editor_element.rs:779`). Make sure that it draws and scrolls with the text.
- [ ] **Step 2:** Choose the SVG path. Compare `resvg` plus the `image` crate against GPUI's own SVG support. Record the winner and how it reports the natural size without a full render.
- [ ] **Step 3:** Find out what core offers to list attachments by name. Read `core/src/nfs` and the walker for an existing listing. Record whether a per-vault attachment name index exists, and the cost of walking the vault for one lookup on a 10,000-file vault.
- [ ] **Step 4:** Decide how pad lines behave in motion. Recommendation: skipped by `move_cursor_visually`, and a click on a pad line maps to the row's start. Record the choice.

Expected: the note answers all three questions. If the walk cost is over 50 ms on 10,000 files, Task 1 adds an attachment name cache invalidated by file operations.

### Task 1: Core embed detection and the closest-file rule

**Files:**
- Create: `core/src/note/image_embed.rs`
- Modify: `core/src/note/mod.rs` (export)
- Test: `core/src/note/image_embed.rs` (`#[cfg(test)]`)

**Interfaces:**
- Produces:
  - `pub struct ImageEmbed { pub row: usize, pub alt: String, pub target: String, pub exact: bool }`
  - `pub fn image_embeds(text: &str) -> Vec<ImageEmbed>`: whole-line embeds only (A1), remote URLs excluded.
  - `pub fn resolve_image_embed(embed: &ImageEmbed, note: &VaultPath, attachments: &[VaultPath]) -> Option<VaultPath>`: if `exact` is false, the closest-file rule. Otherwise, the exact path.

- [ ] **Step 1: Write the failing tests.** Names and assertions:
  - `whole_line_markdown_image_is_an_embed`: `"![a](pic.png)"` gives one embed with `alt == "a"`, `exact == true`.
  - `whole_line_wikilink_image_is_an_embed`: `"![[pic.png]]"` gives `alt == ""`, `exact == false`.
  - `embed_inside_prose_is_not_an_embed`: `"see ![a](pic.png) here"` gives none.
  - `remote_url_is_not_an_embed`: `"![a](https://x.com/p.png)"` gives none.
  - `closest_file_prefers_the_notes_own_folder`, `..._then_nearest_parent`, `..._then_nearest_subfolder`, `ties_break_by_path_order`, `exact_path_is_resolved_against_the_note_folder`, `missing_file_resolves_to_none`.
- [ ] **Step 2:** Run `cargo test -p kimun_core image_embed` and make sure that the tests fail.
- [ ] **Step 3:** Implement the two functions in `image_embed.rs`. Reuse `md_link_matches`, `target_looks_like_image`, `markdown_path`, and `resolve_in_folder_of` from `content_extractor.rs` and `link_target.rs`. Do not add new regexes.
- [ ] **Step 4:** Run `cargo test -p kimun_core image_embed` and make sure that the tests pass.
- [ ] **Step 5:** Add `pub fn list_attachments(&self) -> Vec<VaultPath>` on the vault, using the result of Task 0 Step 3. Test: it returns attachments and no notes.
- [ ] **Step 6:** Commit `feat(core): image embed detection and closest-file resolution`.

### Task 2: Layout reserve rows

**Files:**
- Modify: `tui/src/ropetext/layout.rs` (`RowHints`, `VisualLine`, `wrap_row`, motion)
- Modify: `tui/src/ropetext/motion.rs`
- Test: `tui/src/ropetext/layout.rs` tests

**Interfaces:**
- Produces: `RowHints.reserve: usize` (default 0) and `VisualLine.pad: bool`. A pad line has an empty `chars` range at the row's end and `first == false`.

- [ ] **Step 1: Write the failing tests.**
  - `reserve_adds_pad_lines_after_the_row`: a one-line row with `reserve: 3` gives 4 visual lines, the last 3 with `pad == true`.
  - `zero_reserve_changes_nothing`: the existing layout tests pass unchanged.
  - `visual_motion_skips_pad_lines`: Down from the embed row lands on the next logical row.
  - `a_cell_on_a_pad_line_maps_to_the_row_start`.
  - `visual_row_of_a_position_is_the_rows_first_line`.
- [ ] **Step 2:** Run `cargo test -p kimun-notes ropetext` and make sure that the new tests fail.
- [ ] **Step 3:** Implement. `wrap_row` appends `reserve` pad lines. `position_at_cell` and `cell_of` ignore pad lines for text positions. `move_cursor_visually` skips them.
- [ ] **Step 4:** Run `cargo test -p kimun-notes` (the TUI suite, with `--lib`) and make sure that everything passes, because the TUI shares this code.
- [ ] **Step 5:** Commit `feat(layout): reserve pad lines under a row`.

### Task 3: GUI image loader and cache

**Files:**
- Create: `gui/src/inline_image.rs`
- Modify: `gui/Cargo.toml` (`image` features png, jpeg, gif, webp, plus the SVG choice)
- Test: `gui/src/inline_image.rs` (`#[cfg(test)]`, with small fixture bytes written by the test)

**Interfaces:**
- Produces:
  - `pub enum ImageState { Sized { width: u32, height: u32 }, Ready(Arc<RenderImage>, u32, u32), Failed(Failure) }`
  - `pub enum Failure { Missing, NotAnImage, Undecodable, TooLarge }` with `fn note(&self, name: &str, alt: &str) -> String` giving `image not found: pic.png (alt)` and the other messages.
  - `pub struct ImageStore` with `fn size_of(&mut self, path: &SystemPath) -> ImageState` (header only, synchronous, cheap) and `fn request(&mut self, path: &SystemPath, cx: &mut App)` (background decode, redraw callback on completion).
  - `pub fn fit(natural: (u32, u32), column_px: f32, pane_px: f32) -> (f32, f32)`: caps at column width and 60% of pane height, never scales up.
  - `pub fn rows_for(height_px: f32, row_px: f32) -> usize`: the whole rows the image takes, at least 1.

- [ ] **Step 1: Write the failing tests.**
  - `fit_never_scales_up`, `fit_caps_to_column_width_and_keeps_aspect`, `fit_caps_to_sixty_percent_of_pane_height`, `rows_for_rounds_up_and_is_at_least_one`.
  - `header_size_is_read_without_decoding` (a PNG with a corrupt body still reports its size).
  - `a_twenty_one_megabyte_file_is_too_large`, `a_text_file_named_png_is_undecodable`, `a_missing_file_is_missing`, `a_gif_decodes_its_first_frame`, `a_zero_size_svg_is_undecodable`.
  - `cache_key_changes_with_mtime_or_size`, `cache_drops_the_least_recently_used_over_budget`.
- [ ] **Step 2:** Run `cargo test -p kimun-gui inline_image` and make sure that the tests fail.
- [ ] **Step 3:** Implement. Use `image::ImageReader::into_dimensions` for raster headers. Use the SVG choice from Task 0. File reads use `std::fs::metadata` and `File::open`, which the TUI-only rule does not restrict for reading. Run `.github/scripts/check-host-fs.py` to make sure that no forbidden call appears.
- [ ] **Step 4:** Run the tests and make sure that they pass.
- [ ] **Step 5:** Commit `feat(gui): inline image loader and cache`.

### Task 4: Wire embeds to the display (confirm A1 and A2 first)

**Files:**
- Modify: `tui/src/logic/editor/display.rs` (accept a per-row reserve list)
- Modify: `gui/src/editor_view.rs` (compute the list from `image_embeds`, the store, the pane size, and the cursor row)
- Test: `gui/src/ui_tests.rs`

**Interfaces:**
- Consumes: Task 1 `image_embeds`, `resolve_image_embed`. Task 2 `RowHints.reserve`. Task 3 `ImageStore`, `fit`, `rows_for`.
- Produces: `EditorDisplay::set_image_reserves(&mut self, reserves: Vec<(usize, usize)>)` where each pair is a logical row and a pad count. Setting it relayouts only the changed rows (`relayout_rows`).

- [ ] **Step 1: Write the failing tests** (GPUI test setup in `ui_tests.rs`).
  - `an_embed_line_off_the_cursor_reserves_rows_minus_one` and `..._on_the_cursor_reserves_all_rows`.
  - `moving_the_cursor_onto_an_embed_keeps_the_same_line_in_view`.
  - `a_failed_image_reserves_one_row_for_its_note`.
  - `resizing_the_pane_recomputes_the_reserve`.
- [ ] **Step 2:** Run them and make sure that they fail.
- [ ] **Step 3:** Implement. The off-cursor embed row gets `visible` all false, so its text draws nothing.
- [ ] **Step 4:** Run `cargo test -p kimun-gui` and make sure that the tests pass. If a random GUI test fails, run the suite again before debugging (see the test-flakes memory).
- [ ] **Step 5:** Commit `feat(gui): reserve rows for inline images`.

### Task 5: Paint images, placeholders, notes, and the tooltip

**Files:**
- Modify: `gui/src/editor_element.rs` (`prepaint`, `paint`)
- Modify: `gui/src/theme.rs` (a muted note style and a placeholder fill, from existing theme roles)
- Test: `gui/src/ui_tests.rs`

- [ ] **Step 1: Write the failing tests.**
  - `a_ready_image_paints_over_its_reserved_rows` (assert the painted bounds).
  - `a_pending_image_paints_an_empty_box_of_the_reserved_size`.
  - `a_failed_image_paints_the_note_only_off_the_cursor_row`.
  - `hovering_an_image_shows_the_alt_text_and_a_wikilink_shows_the_file_name`.
  - `the_image_never_paints_outside_the_pane`.
- [ ] **Step 2:** Run them and make sure that they fail.
- [ ] **Step 3:** Implement with `Window::paint_image` and the placeholder fill. Reuse the existing hover tooltip mechanism of the workspace. Do not underline or add fancy glyphs (see the TUI clickable-style memory for the TUI. The GUI follows its design guides).
- [ ] **Step 4:** Run the GUI tests and make sure that they pass.
- [ ] **Step 5:** Commit `feat(gui): paint inline images`.

### Task 6: Click, right-click, and FollowLink

**Files:**
- Modify: `gui/src/editor_view.rs` (click on an image row)
- Modify: `gui/src/workspace.rs` (open the attachment entry menu with "Open externally")
- Test: `gui/src/workspace/views_tests.rs`, `gui/src/ui_tests.rs`

- [ ] **Step 1: Write the failing tests.**
  - `a_click_on_an_image_puts_the_cursor_on_its_line`.
  - `selection_across_an_image_line_copies_the_raw_markdown`.
  - `a_right_click_on_an_image_opens_the_entry_menu_with_open_externally`.
  - `ctrl_u_on_an_image_line_opens_the_file_externally` (existing FollowLink behavior, pinned).
  - `rename_from_the_menu_leaves_the_embed_text_and_shows_the_not_found_note`.
- [ ] **Step 2:** Run them and make sure that they fail.
- [ ] **Step 3:** Implement by mapping a hit on an image box to the entry menu of the resolved `VaultPath`. Do not add new file operations. Reuse the menu.
- [ ] **Step 4:** Run the GUI tests and make sure that they pass.
- [ ] **Step 5:** Commit `feat(gui): inline image click and context menu`.

### Task 7: Docs, gates, and manual check

- [ ] **Step 1:** Add the end-user text to the editor page in `docs/` (embeds, sizes, formats, what the note means). No internal content.
- [ ] **Step 2:** Run the full CI gate set from the memory index (all 7 gates, including docs and the bench profile).
- [ ] **Step 3:** Manual check in the real GUI, because the headless tests do not prove the look: a vault with a PNG, a GIF, an SVG, a missing file, a 30 MB file, two same-name files, and a note with 50 images. Report the result per item.
- [ ] **Step 4:** Do not commit for the user beyond the task commits above. Report green.

## Follow-up plans (not part of this plan)

1. The same loader in the facet view, the Preview pane, and the Source reader. This starts right after Task 7.
2. Remote images: async fetch, a privacy decision, and an ADR.
