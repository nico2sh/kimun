# One follow lookup for the hand, the press and the Link menu: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: in the GUI editor, one lookup answers "what does a click at this point follow". The hand, the primary-modifier press, the read-only press and the Link menu all ask it, so the hand shows exactly where a click follows.

Architecture: the shared editor gets one per-row rule for links, labels and footnotes, and both of its existing lookups use it. A new GUI module, `follow_map`, joins those text spans with the image embeds and the drawn pictures into one map of window areas. The editor element builds the map in each frame and stores it on the view, as it does with `remote_hits`. The hand areas come from the map, and every press reads the same map.

Tech stack: Rust, GPUI through `gpui-kit` 0.12, the shared `kimun-notes` logic crate in `tui/`.

Spec: `design/specs/2026-12-10-click-select-design.md`, decisions 10 to 14 and the amendment "where a primary-modifier click follows" (decisions 27 to 31). This plan repairs those decisions and reopens none.

Source: candidate 2 of the architecture review of 2026-12-10, chosen by the user. Candidate 1 (one press classifier) has its own plan and comes after this one.

## Global constraints

- The keyboard follow (Ctrl+Enter, `FollowLink`) does not change. It still acts on the caret's line through `follow_at_caret` and `Editor::follow_target_at_cursor`.
- The TUI behavior does not change. Its lookups move onto the shared per-row rule but must return the same targets as today.
- The remote placeholder buttons keep the hand always (decision 14). The task boxes of a read-only view keep the hand.
- Run GUI tests with `--bin kimun-gui`, never `--lib`. Run TUI tests with `--lib`.
- A random GUI test fails in about one of three full runs under load. Run it again alone before you debug it.
- No absolute local paths in any file under `design/`.
- The user commits. Each task ends at a commit point, and the developer reports it. The developer does not run `git commit`.

## Decisions this plan settles

1. The press follows what the last frame drew under the pointer, not what lies under the caret after the press moved it. This is the same frame the hand came from, so they cannot disagree.
2. The map is built in every frame, for editable and read-only views alike. Sometimes no frame was drawn with the modifier held, for example when the window was not active. A press must still find the map then.
3. An embed text span carries both the image and its link. A primary press opens the image. A right press opens the Link menu for the link, as today.
4. A drawn picture carries the image only. A right press on it keeps its own menu (the entry menu or the remote menu on `image_hover`).
5. In a read-only view the map holds text targets only. Images there follow nothing, as today.

## Review focus

These cases can reach a user, and each one has a test in the task named.

1. A link that wraps over two drawn rows shows the hand on both parts, and a click on either part follows. (Task 1)
2. A wide character, such as an emoji or a CJK character, before a link moves the link by two cells. The hand and the click stay on the link. (Task 1)
3. A press past the end of a line that ends in a link shows no hand and follows nothing. (Task 3)
4. A facet chunk scrolled inside its pane keeps the hand on its tags. (Task 3)
5. An image embed whose file is missing follows its link, as today, and shows the hand on the embed text. (Task 3)

## File map

- Modify `tui/src/logic/editor/claim.rs`: `follow_targets_in_line`, and `follow_target_in_line` on top of it.
- Modify `tui/src/logic/editor/editor.rs`: `follow_targets_on_row`, `follow_spans_at_screen`, and `follow_target_at_cursor` and `follow_target_at_screen` on top of them.
- Create `gui/src/editor_view/follow_map.rs`: `Follow`, `FollowMap`, `FollowInputs`. Pure, with unit tests.
- Modify `gui/src/editor_view.rs`: the module, and a `follow_map: FollowMap` field.
- Modify `gui/src/editor_element.rs`: `prepaint` builds the map and takes the hand areas from it. `paint` stores the map on the view and in the test snapshot.
- Modify `gui/src/editor_view/pointer.rs`: the primary press and `link_menu_target` read the map.
- Modify `gui/src/editor_view/read_only.rs`: the read-only press reads the map.
- Tests: `gui/src/workspace/follow_tests.rs`, `gui/src/workspace/inline_image_tests.rs`, `gui/src/workspace/remote_image_tests.rs`, `gui/src/workspace/facet_tests.rs`.

---

### Task 1: One per-row follow rule in the shared editor

Files:
- Modify: `tui/src/logic/editor/claim.rs`
- Modify: `tui/src/logic/editor/editor.rs` (lookups near lines 338 and 475, tests in its `tests` module)

Interfaces:
- Produces:
  - `pub(crate) fn follow_targets_in_line(line: &str) -> Vec<(Range<usize>, FollowTarget)>` in `claim.rs`: every link span (from `link_char_spans`) and every label span not inside a link, in char columns, in line order. `follow_target_in_line(line, col)` becomes a find over this list, with the same result as today.
  - `pub fn follow_targets_on_row(&self, row: usize) -> Vec<(Range<usize>, FollowTarget)>` on `Editor`: the footnote markers and definitions of the row first (from the display's footnote model, as `footnote_target_at` reads it), then `follow_targets_in_line`. Where a footnote span and a link span overlap, the footnote wins, as in `follow_target_at_cursor` today.
  - `pub struct ScreenFollow { pub cols: Range<u16>, pub buffer_row: usize, pub target: FollowTarget }` in `editor.rs`, with `Debug, Clone, PartialEq`.
  - `pub fn follow_spans_at_screen(&self, row: u16) -> Vec<ScreenFollow>` on `Editor`: the cells of screen row `row` that draw a follow target, grouped into runs of equal targets. It walks the row's cells with `display.text_at_screen` and reads `follow_targets_on_row` once per buffer row. It returns nothing on the frontmatter top row.
  - `follow_target_at_cursor` and `follow_target_at_screen` keep their signatures and find their answer in `follow_targets_on_row`.

- [ ] Step 1: Write the failing tests in the `tests` module of `editor.rs`. Use `lay_out` and the other helpers there.

```rust
#[test]
fn the_screen_spans_agree_with_the_point_lookup() {
    // "see [[bravo]] #tag x[^1]\n\n[^1]: note", laid out 40 wide.
    // For every cell (row, col) of the first 3 screen rows:
    //   follow_target_at_screen(row, col) == the target of the span in
    //   follow_spans_at_screen(row) that holds col, or None when no span holds it.
}

#[test]
fn a_link_under_the_caret_still_has_its_span() {
    // Caret inside [[bravo]] (the row shows raw text):
    // follow_spans_at_screen(0) holds a span for the whole [[bravo]].
}

#[test]
fn a_wrapped_link_has_a_span_on_each_drawn_row() {
    // Width 12, "abcdefgh [[a long name]]": both drawn rows hold a span with
    // the same target, and the spans cover only the link's cells.
}

#[test]
fn a_wide_char_before_a_link_shifts_its_cells() {
    // "表 [[x]]": the span starts at cell 3, not 2.
}

#[test]
fn a_link_in_code_has_a_span() {
    // "`[[x]]`" and a fenced block holding [[y]]: both have spans (spec decision 31).
}

#[test]
fn the_frontmatter_top_row_has_no_span() { /* a note with frontmatter: row 0 is empty */ }
```

In `claim.rs`, add `follow_targets_in_line_lists_links_then_labels_in_order`. Its line holds a wikilink, a markdown link, an image link and a label. It also holds a label inside a link, which must not appear.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-notes --lib follow`. Expected: the build fails, because the new functions do not exist.
- [ ] Step 3: Write the functions, and move the two old lookups onto them.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-notes --lib`. Expected: all pass, the old follow tests included. This shows that the TUI and the keyboard follow see the same targets as before.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `refactor: one per-row follow rule behind every follow lookup`.

### Task 2: The follow map

Files:
- Create: `gui/src/editor_view/follow_map.rs`
- Modify: `gui/src/editor_view.rs` (declare the module)

Interfaces:
- Consumes: Task 1's `ScreenFollow`.
- Produces, all `pub(crate)`:

```rust
pub(crate) enum Follow {
    /// A link, a label or a footnote: the workspace follows it.
    Target(FollowTarget),
    /// A vault image, by its embed text or its picture. `link` is the
    /// embed's link on the text, `None` on the picture.
    Image { path: VaultPath, link: Option<FollowTarget> },
    /// A remote image, by its embed text or its loaded picture.
    Remote { url: String, link: Option<FollowTarget> },
}

pub(crate) struct EmbedFollow { pub buffer_row: usize, pub found: Option<VaultPath>, pub remote: Option<String> }

pub(crate) struct FollowInputs<'a> {
    pub origin: Point<Pixels>,
    pub cells: &'a CellMetrics,
    /// Per screen row, from `Editor::follow_spans_at_screen`.
    pub text: &'a [(u16, Vec<ScreenFollow>)],
    pub embeds: &'a [EmbedFollow],
    /// The visible part of each drawn picture, and its embed's buffer row.
    /// A remote image is here only once it is loaded.
    pub pictures: &'a [(Bounds<Pixels>, usize)],
    pub read_only: bool,
}

#[derive(Default)]
pub(crate) struct FollowMap { /* (Bounds<Pixels>, Follow) entries */ }

impl FollowMap {
    pub(crate) fn build(inputs: &FollowInputs) -> Self;
    /// What a click at `at` follows. A picture wins over text under it.
    pub(crate) fn at(&self, at: Point<Pixels>) -> Option<&Follow>;
    /// The target the Link menu offers at `at`: a `Target`, or the `link` of an embed text.
    pub(crate) fn link_at(&self, at: Point<Pixels>) -> Option<&FollowTarget>;
    /// Every area that follows, for the hand.
    pub(crate) fn areas(&self) -> impl Iterator<Item = &Bounds<Pixels>>;
}
```

Rules for `build`:
- Each text span becomes one area: its cells on its screen row, from `origin` and `cells`.
- Some text spans are image links on the buffer row of an embed. If the embed has `found`, such a span becomes `Image`. If the embed has `remote`, it becomes `Remote`. Its `link` is the span's target. An embed with neither stays a `Target` (Review focus 5).
- Each picture becomes `Image` or `Remote` with `link: None`, by its embed's row. A picture whose embed has neither follows nothing and is left out.
- With `read_only`, only `Target` entries are kept (decision 5 of this plan).

- [ ] Step 1: Write the failing unit tests in `follow_map.rs`, with a fixed `CellMetrics` and hand-made inputs.

```rust
#[test] fn a_text_span_covers_exactly_its_cells() {}
#[test] fn an_embed_text_opens_the_image_and_keeps_its_link() {}
#[test] fn an_embed_with_no_file_follows_its_link() {}
#[test] fn a_picture_opens_the_image_and_offers_no_link() {}
#[test] fn a_remote_picture_opens_the_browser() {}
#[test] fn a_picture_wins_over_text_under_it() {}
#[test] fn a_read_only_map_keeps_text_targets_only() {}
#[test] fn a_point_off_every_area_follows_nothing() {}
```

Each test asserts `at`, `link_at` and the count of `areas` for the points that matter.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui follow_map`. Expected: the build fails.
- [ ] Step 3: Write the module.
- [ ] Step 4: Run the same command. Expected: all pass.
- [ ] Step 5: Stop at a commit point and report it. Suggested message: `feat(gui): a follow map of what a click follows`.

### Task 3: Paint, press and Link menu read the map

Files:
- Modify: `gui/src/editor_element.rs`: `prepaint` (target areas near lines 813-822, the hitboxes, `hand_areas` near line 1082) and `paint` (store the map, as `remote_hits` is stored near line 1270)
- Modify: `gui/src/editor_view.rs`: the field `follow_map: FollowMap`
- Modify: `gui/src/editor_view/pointer.rs`: the primary press and `link_menu_target`
- Modify: `gui/src/editor_view/read_only.rs`: the target of `read_only_press`

Interfaces:
- Consumes: Task 2's `FollowMap`, Task 1's `follow_spans_at_screen`.
- Produces: `EditorView::follow_at(&mut self, follow: &Follow, anchor: Option<Bounds<Pixels>>, cx: &mut Context<Self>) -> bool` in `pointer.rs`. It does what `follow_at_caret` does for each kind: `Image` sends `AppMessage::OpenAttachment`, `Remote` emits `EditorEvent::OpenRemoteImage`, a `Target` follows through `AppMessage::follow` or emits `EditorEvent::FootnoteFollow`. `follow_at_caret` stays for the keyboard and reuses `follow_at` after it looks up the caret's follow.

Changes:
- `prepaint` collects, for each drawn screen row, `editor.follow_spans_at_screen(row)`, the view's embeds and the visible picture rects, and builds the map. It no longer takes hand areas from `paint.targets`. If `hand_over_targets(..)` is true, the target hitboxes are the map's areas. The read-only task boxes and the remote buttons keep their own hand areas.
- `paint` stores the map on the view. `Painted::hand_areas` (test only) holds the map's areas while the hand shows, plus the task boxes and remote buttons, as today.
- The primary press in `pointer_down` places the caret as today, then calls `follow_at` with `self.follow_map.at(event.position)`. If the map has nothing there, it follows nothing (spec decision 29).
- `link_menu_target` reads `self.follow_map.link_at(position)`. It takes the window position instead of the `PointerInput`.
- `read_only_press` takes its target from `self.follow_map.at(position)`, which holds `Target` entries only there. The `on_drawn_image` check before the Link menu stays.

- [ ] Step 1: Write the failing GUI tests. Each test holds the primary modifier and renders a frame. For each point, it asserts that `painted.hand_at(point)` is true exactly where a primary click follows. Write one test per file, as a table of cases.

`follow_tests.rs`, `the_hand_shows_exactly_where_a_modifier_click_follows`. The note holds a wikilink, a markdown link, a `#tag`, a footnote marker and its definition. It also holds `` `[[code]]` `` and a long link that wraps. Cases:
- the middle of each target: hand, and a click follows it.
- the cell right after each target: no hand, no follow.
- the raw link under the caret, with the caret put in it first: hand, and a click follows it (decision 27).
- `[[code]]`: hand, and a click follows (decision 31).
- both drawn rows of the wrapped link: hand, and a click follows.
- past the end of a line that ends in a link: no hand, no follow.
- the find bar open: no hand anywhere, and a click follows nothing.

`inline_image_tests.rs`, `the_hand_shows_exactly_where_a_modifier_click_opens_an_image`. Cases:
- the drawn picture: hand, and a click shows the image in the Attachment view (decision 28).
- the caret on the embed line, a click on `![alt](pic.png)`: hand, and a click opens the image.
- the same row, on text beside the embed: no hand, and a click opens nothing (decision 29).
- an embed whose file is missing: hand on the embed text, and a click follows the link as today.

`remote_image_tests.rs`, `the_hand_shows_exactly_where_a_modifier_click_opens_a_remote_image`. Cases:
- the loaded picture: hand, and a click opens the browser (decision 28).
- the placeholder body of an image not loaded: no hand, and a click opens nothing (decision 30).
- a placeholder button, without the modifier: hand (decision 14).

`facet_tests.rs`, `the_hand_stays_on_tags_in_a_scrolled_chunk`: scroll a long facet chunk, then the hand is on a tag and a plain click follows it.

Also keep the right press: in `follow_tests.rs`, `a_right_press_on_an_embed_text_opens_the_link_menu`.

- [ ] Step 2: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui the_hand_shows`. Expected: the raw link, the picture and the beside-the-embed cases fail.
- [ ] Step 3: Make the changes.
- [ ] Step 4: Run `rtk proxy cargo test -p kimun-gui --bin kimun-gui follow_tests inline_image_tests remote_image_tests facet_tests footnote_peek_tests ui_tests`. Expected: all pass. Run a failing test again alone before you debug it.
- [ ] Step 5: Hand check. Run the GUI on a note with a link, an inline image and a remote image. With Cmd (Ctrl on Linux) held, the hand shows on the link, on the raw link under the caret, on the picture, and on the embed text. It shows nowhere else on the embed line. Each place with the hand follows on a click. If you cannot run the GUI, say so, and leave the check to the user.
- [ ] Step 6: Stop at a commit point and report it. Suggested message: `fix(gui): the hand and the click ask one follow map`.

### Task 4: Records and the full gate set

Files:
- Modify: `CONTEXT.md`, the **Inline image** entry: "A primary-modifier click on the image, or on its embed text when the cursor is on its line, shows the image in the **Attachment view**." Replace the sentence that names the primary-modifier click.
- Modify: `docs/content/using-kimun/desktop-app.md`: in the image section, say that with `Ctrl` (`Cmd` on macOS) held, a click on the picture or on the embed text opens it.

- [ ] Step 1: Edit both files.
- [ ] Step 2: Run the full gate set from `.github/workflows/check.yml`. Read the file again first. Use `rtk proxy` for clippy and the tests. Expected: all pass.
- [ ] Step 3: Stop at a commit point and report it, with the gate results. Suggested message: `docs: where a modifier click opens an image`.

## Self-review record

- Spec coverage: decision 27 is in Tasks 1 and 3. Decisions 28 to 30 are in Tasks 2 and 3. Decision 31 is in Tasks 1 and 3. Decisions 10 to 14 stay true, and Task 3 tests 11, 12 and 14.
- Names used across tasks: `follow_targets_in_line`, `follow_targets_on_row`, `ScreenFollow`, `follow_spans_at_screen`, `Follow`, `EmbedFollow`, `FollowInputs`, `FollowMap`, `follow_at`.

## Amendment, 2026-12-10: the frame asks for a range of rows

The review of Task 1 asked for a measurement before Task 2 builds the map in every frame. On a 3000-character paragraph full of links, drawn 100 cells wide over 40 rows, `follow_spans_at_screen` called once per row took 18.5 ms per frame in a release build. Each call parsed the whole line again and built its cell plan again, once for every cell.

Changes:

- `EditorDisplay::text_cols_on_screen(rows, want)` maps every cell of a range of screen rows. It builds the cell plan of a buffer row once for all the rows it wraps over. It skips the buffer rows that `want` turns down.
- `RowPlan::cols_at` answers `col_at` for every cell of a drawn row in one walk.
- `Editor::follow_spans_on_screen(rows) -> Vec<(u16, Vec<ScreenFollow>)>` reads the targets of each buffer row once. `follow_spans_at_screen(row)` stays, and calls it with one row.
- Task 3 builds `FollowInputs::text` with `follow_spans_on_screen` over the drawn rows, not with one call per row.

The same note now takes 0.7 ms per frame. The test `the_cell_columns_of_a_range_agree_with_the_point_lookup` checks the new mapping against `text_at_screen` cell by cell, on plain, styled, quoted, table, wide-character and list rows.

## Amendment, 2026-12-10: what Task 3 changed from the plan

- The map has one more input, `covered`: the screen rows of each image spot. On those rows the text of the embed is not drawn, so its spans follow nothing. Without it, the body of an unloaded remote placeholder showed the hand and opened the browser, which breaks decision 30. In an editor that edits, a failed image's note is left out of `covered`: its embed text keeps acting as before images were drawn. The test `a_right_click_on_a_failed_image_note_opens_the_link_menu` holds that behavior. A read-only view covers the note too, as `on_drawn_image` does.
- `follow_at_caret` is deleted, not kept. The primary press was its only caller. The `FollowLink` chord already acts on the caret in `Workspace::follow_at_cursor`, which this plan does not touch.
- `prepaint` stores the map on the view, next to `painted`, not `paint`. It is the same frame.
- `EmbedFollow` has `From<&Embed>`, so the copy of the embed's fields lives in one place.
- `follow_tests.rs` has one test per case, not one table test. A follow leaves the note, so each case starts again on a fresh workspace. The shared helpers (`hold_primary`, `hand_at`, `press_at`, `target_points`, `link_to`) are in `start_tests.rs`, because four test files use them.
