# Image in the Attachment View Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The attachment view draws a supported image in its preview area, fitted to the whole area.

**Architecture:** The view picks a preview by file kind. A new kind, an image, holds the file path. The render draws it with the shared `ImageStore`, `paint_look`, and pins, in a measured area.

**Tech Stack:** Rust, GPUI, the existing `gui/src/inline_image.rs` and `gui/src/image_core.rs`.

**Spec:** `design/specs/attachment-view-image.md`. This work builds on branch `images-readonly-views` (PR 292), and is on branch `attachment-view-image`.

## Global Constraints

- Formats: PNG, JPEG, GIF (first frame), WebP, SVG. Any other file keeps "No preview" and "Open it externally to view it."
- Natural size, never scaled up. Scaled down only to fit the preview area's width and height, aspect kept, centered. No 60% cap here. No scrolling.
- Device pixels everywhere. The painted size is the fitted size divided by the window scale factor.
- A failed image keeps the "No preview" message, with the failure note (`Failure::note(name, "")`) as its description.
- No tooltip. No change to the header, the "Open externally" button, the FollowLink chord, or the keys. No change for text files.
- The editor's size rule is unchanged: `fit` keeps its signature and result.
- A decode completion never requests anything. The image is pinned while the view shows it, and the pins drop with the view.
- The GUI only reads files. The view gets the file path from `NoteVault::path_to_pathbuf`.
- The terminal app does not change.
- Do not stage or commit `design/specs/inline-images-readonly-views.md`. This plan's spec `design/specs/attachment-view-image.md` is committed with Task 2.

## Review Focus

- A window or pane resize while the image shows must fit it again with no stale size.
- An image whose header reads but whose pixels do not decode must turn into the failure message, one time, with no loop.
- Opening a second attachment, or a note, must drop the first image's pins and decode.
- An SVG, a 1x1 image, a 4000x4000 image, a 100x4000 image, and an EXIF-rotated photo must fit the area without a stretched or clipped picture.
- A file that is replaced on disk while the view shows it must not stay an empty box.

---

### Task 1: The image preview

**Files:**
- Modify: `gui/src/inline_image.rs` (`fit_to`, `can_draw`), `gui/src/workspace/attachment.rs`
- Test: `gui/src/inline_image.rs` (`#[cfg(test)]`), `gui/src/workspace/attachment_tests.rs`

**Interfaces:**
- Produces:
  - `pub fn fit_to(natural: (u32, u32), max_w: f32, max_h: f32) -> (f32, f32)` in `inline_image.rs`: scale `min(max_w / w, max_h / h)` clamped to `0.0..=1.0`, aspect kept. Zero or negative sizes give `(0.0, 0.0)`. `fit` calls it with `(column_px, pane_px * 0.6)`, and its results do not change.
  - `pub(crate) fn can_draw(path: &Path) -> bool` in `inline_image.rs`. It is true if the file's extension is a supported format. It wraps the private `Kind::of`.
  - `Preview::Image { file: PathBuf }` in `attachment.rs`. The function `load` builds it if the content is `AttachmentContent::Binary` and `can_draw(file)` is true. It gets the file with `vault.path_to_pathbuf(&details.path)`.
- Consumes: `ImageStore` with `size_of`, `request`, and `pins`. Also `Pins::set`, `ImageState`, `Failure::note`, `paint_look`, and the theme roles `image_placeholder` and `image_note`.

- [ ] **Step 1: Write the failing tests.**
  - In `inline_image.rs`: `fit_to_scales_down_to_the_width`, `fit_to_scales_down_to_the_height`, `fit_to_never_scales_up`, `fit_to_keeps_the_aspect`, `fit_to_a_zero_size_is_zero`, `fit_still_caps_at_sixty_percent_of_the_pane` (the existing `fit` tests must pass unchanged), `can_draw_knows_the_five_formats_in_any_case`, `can_draw_rejects_bmp_txt_and_no_extension`.
  - In `attachment_tests.rs` (use the PNG helper from `inline_image_tests.rs` and `test_vault.rs`):
    - `an_image_attachment_loads_as_an_image_preview`. A `.png` gives `Preview::Image`. A `.bmp`, a `.zip`, and a text file do not.
    - `an_image_attachment_paints_fitted_to_the_whole_area`. A small image paints at its natural size, centered. An image bigger than the area paints at the area's width or height, with the aspect kept, centered. Assert the painted bounds.
    - `a_taller_image_is_not_capped_at_sixty_percent` (an image that needs 90% of the area's height paints at 90%).
    - `the_image_fits_again_after_a_resize` (assert both painted sizes).
    - `a_pending_image_paints_the_empty_box_of_the_fitted_size_then_the_pixels`.
    - `a_failed_decode_shows_no_preview_with_the_failure_note_once`. Use a truncated PNG with a valid header. Assert the message and its description. Assert the same state on later frames and that the decode counter does not grow.
    - `the_image_is_pinned_while_shown_and_the_pins_drop_with_the_view`.
    - `a_finished_decode_requests_nothing` (the decode counter seam, exact counts).
    - `an_image_replaced_on_disk_is_decoded_again` (assert the counter goes up by one and the image paints, not the empty box).
    - `the_header_and_the_open_button_are_unchanged_for_an_image` and `a_text_attachment_and_a_binary_attachment_render_as_before`.
- [ ] **Step 2:** Run `cargo test -p kimun-gui fit_to` and `cargo test -p kimun-gui attachment` and make sure that the new tests fail.
- [ ] **Step 3:** Implement. The `Preview::Image` arm of `render_preview` measures its area. It can use the same way as the preview's `measure()`, or a `canvas` that records its bounds. It converts the area to device pixels with the window scale factor. It asks `ImageStore::size_of`, fits with `fit_to`, and paints centered with `paint_look`. On the first render, and whenever the file or its size changes, it requests the decode of a `Sized` image and pins the file with `Pins::set`. The `on_done` callback calls `cx.notify()` on the view through a weak handle. On `Failed`, the arm renders the existing "No preview" `Empty`, with the failure note as its description. On a `Ready` or `Sized` image it requests nothing more. The pins live in the view and drop with it.
- [ ] **Step 4:** Run the focused tests and the full `cargo test -p kimun-gui`, and make sure that everything passes. If a random GUI test fails, run the suite again before debugging.
- [ ] **Step 5:** Commit `feat(gui): the attachment view draws images`.

### Task 2: Docs, glossary, gates, manual check

- [ ] **Step 1:** In `docs/content/using-kimun/desktop-app.md`, find the part about the attachment view (search the page for "attachment" or "Open externally"). Add that an opened image shows in the view, fitted to the whole area at natural size and never larger, and that other binary files still show "No preview". Write plainly: short sentences, no contractions, no em-dashes, no semicolons.
- [ ] **Step 2:** In `CONTEXT.md`, edit the entry "Attachment view": it says binary files show metadata only. Say that a supported image shows in the view, at natural size, scaled down to fit the whole area. Keep the glossary style (no code names). Edit also the "Inline image" entry only if a sentence became false.
- [ ] **Step 3:** Commit `design/specs/attachment-view-image.md` with the docs. Do not commit `design/specs/inline-images-readonly-views.md` (it is the user's, and untracked).
- [ ] **Step 4:** Run the full CI gate set after a cold lint run (`find core server tui gui -name '*.rs' -exec touch {} +`): `cargo fmt --all -- --check`, the ropetext boundary grep (must print nothing), `python3 .github/scripts/check-host-fs.py`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `cargo test --workspace`. Re-run the fmt check last.
- [ ] **Step 5:** Add a section "Attachment view" to the manual checklist `design/plans/2026-11-23-gui-inline-images-manual-check.md` (gitignored): open `pic.png`, `wide.png`, `tall.png`, `tiny.png`, `anim.gif`, `anim.webp`, `logo.svg`, `rotated.jpg`, `old.bmp`, `broken.png`, and `big.png` from the files list; each fits the area as the spec says; resize the window; replace a file outside the app and click back into the window; the "Open externally" button and Ctrl+Enter still work. Add the known limits: an image replaced outside the app shows after the next open (say what the code does).
- [ ] **Step 6:** Commit `docs: image in the attachment view`.

## Self-Review

- **Spec coverage:** formats and fallback (Task 1 `can_draw`, tests), the fit rule (`fit_to`, tests), loading and pins (Task 1 Step 3 and tests), failure (test), resize (test), unchanged parts (test), docs and glossary (Task 2).
- **Types:** `fit_to`, `can_draw`, and `Preview::Image` are defined in Task 1 and used only there and in Task 2's docs.
- **Left to the builder:** how the area is measured, and the names inside the render.
