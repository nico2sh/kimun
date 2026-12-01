# GUI inline images: spike (Task 0)

Date: 2026-11-23. Branch `images`, worked in place, nothing committed.
The spike code is saved as `plans/2026-11-23-gui-inline-images-spike.diff`
(7 files, +313/-13), and the working tree is restored. All four answers are
below. The plan can go ahead.

## Step 1: paint a PNG over four reserved rows

**Answer: it works.** `Window::paint_image` inside `EditorElement::paint` draws
over reserved pad rows, and the image scrolls with the text. A partly
scrolled-off image is clipped correctly.

How the spike did it:

- `RowHints` gets `reserve: usize`. `VisualLine` gets `pad: bool`.
  `wrap_row` is split. The old body becomes `wrap_text`, and the new
  `wrap_row` adds `reserve` pad lines after the row's last visual line. Each
  pad line has `chars`/`bytes` equal to `end..end`, `first: false`, and
  `pad: true`. A hidden row adds no pads.
- `EditorDisplay` keeps `image_pads: Vec<usize>`. It is rebuilt on every
  update next to `gutter_insets`, and every `row_hints` call passes it in
  (11 call sites plus `PendingLayoutJob`, so the background wrap agrees).
  The spike rule: the row's first parsed element is `ElementKind::Image` at
  column 0, so the row reserves 4 lines.
- `EditorDisplay::pad_lines_on_screen()` returns the pad lines on screen as
  `(frame row, logical row, pad index)`. In prepaint, the GUI puts the image
  top at `y_of(frame_row) - pad_index * line_height`. It clips the image to the
  text rows and passes `(clip, image rect)` to
  `paint_image(clip, rect, Corners::default(), image, 0, false)`.
- How the spike was checked: a headless GPUI test
  (`spike_image_paints_over_pad_rows_and_scrolls_with_text`). It checks
  these points:
  - The pad rows paint empty.
  - The image rect starts at the first pad row.
  - After a 3-row wheel scroll, the rect moves up exactly 3 rows and the clip
    starts at the pane top.
  - When the pads scroll off, no image is painted.
  - `paint_image` returns `Ok` (the spike used `.expect`).
  - The full GUI suite (2085 tests) and the full TUI suite (3580 tests) pass
    with the change.
- **Not verified:** what the image looks like on a real window. GNOME Wayland
  has no screen-capture tool here. A manual look is still owed.

Findings for the real tasks:

1. **Natural size is in device pixels.** `RenderImage::size()` gives device
   pixels. At scale 2, a 40 px PNG draws 20 logical px wide, which is pixel
   exact. To draw "natural size" as CSS-like logical pixels, multiply by the
   scale instead. Decide this in Task 1. Device-pixel-exact is the spike
   default, and it is what GPUI's own `img()` does.
2. **The TUI shares the display.** With the spike, the TUI also reserves
   pad lines under image rows. Reservation must be off by default: the GUI
   turns it on (for example with a display option, or pad counts that the
   frontend supplies), and the TUI never sets it. The existing TUI tests did
   not catch this, because none of them lays out an image row at column 0.
3. **Click mapping has two doors.** `Layout::position_at_cell` and
   `EditorDisplay::click_to_logical_u16` both map a cell to a position. The
   GUI click goes through the second one. Both need the pad rule, or the
   click lands at the row's end.
4. **`Viewport::follow` ignores the pads** (through `visual_row_of`). When the
   cursor is on an embed row at the bottom of the pane, the image below it can
   stay off screen. This is acceptable for v1. Note it for Task 2 polish.
5. Pad count is per row, and the real count comes from image height divided
   by `line_height`, capped at 60% of the pane. So pad counts change on font
   size, pane resize and decode completion, and each change needs a relayout
   of that row. `relayout_rows` already covers a single-row change.

## Step 2: SVG path

**Winner: GPUI's own decode.** It needs no new dependencies. Call
`gpui::Image::from_bytes(ImageFormat, bytes)`, then one of two methods:

- `.to_image_data(cx.svg_renderer())`: synchronous, for a background task.
- `.use_render_image(window, cx)`: GPUI's asset cache, which redraws when the
  image is ready.
 gpui-pre 0.3.12 already brings in `image` 0.25 (png, jpeg,
gif, webp and more) and `resvg`/`usvg` 0.46. GIF and WebP decode all frames,
so "first frame" means frame index 0. Our own `resvg` plus `image` are
the same crates at the same versions, plus glue code. Nothing is gained.

One trade-off: GPUI renders an SVG at 2x its natural size
(`SMOOTH_SVG_SCALE_FACTOR`) and stores `scale_factor = 2`. That scale field is
private, so `RenderImage::size()` reports the doubled size. Divide by 2 for
SVG, or measure the size separately (see below).

How to get the natural size without a full decode or render:

- Raster: `image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?.into_dimensions()`
  reads only the header. The GUI already depends on `image` 0.25. That
  dependency is Linux-only today (the window icon) with the `png` feature
  only. Task 1 makes it unconditional and adds `jpeg`, `gif` and `webp`.
  Feature unification already compiles those in through GPUI, so the build
  cost is about zero.
- SVG: `usvg::Tree::from_data(bytes, &usvg::Options::default())?.size()`
  parses the document but does not raster it. This needs a direct
  `usvg = "0.46"` dependency, a crate that is already in the lockfile. GPUI's
  `ParsedSvg` does not expose its tree or its size, so GPUI alone cannot
  answer this.

## Step 3: listing attachments by name

**Answer: core has no attachment name index.** Attachments are never indexed
(`vault_attachments.rs`, and the SQLite schema has only notes, links, labels
and properties). Here is what exists:

- `NoteVault::browse_vault[_stream]` walks the tree and yields
  `SearchResult::attachment` entries. It cannot be used for a lookup: a
  recursive browse from the root runs a full index sync (`VaultSync::run`)
  and marks the index synced.
- `nfs::get_file_walker` (a parallel `ignore::WalkBuilder` with the
  hidden-entry filter) and `nfs::list_directories` are `pub(crate)` building
  blocks. Neither one lists attachments by name.
- `nfs::resolve_path_on_disk[_sync]` resolves an exact path
  case-insensitively. This is enough for `![alt](path)` and `![[dir/name]]`.

So a bare `![[name]]` needs a new core function, for example
`NoteVault::find_attachments_named(name) -> Vec<VaultPath>`, built on the
same walker without the sync. The GUI then applies the **Closest-file rule**
to the result. Alternatively, core applies the rule, given the note's
`VaultPath`. Core is the better owner, because the rule is pure path logic.

Walk cost, measured with `ignore` 0.4.34 (the version core locks), using the
same hidden filter. The test vault has 10,002 files in 200×2 directories
(10,403 entries), on the dev machine (24 cores, btrfs on NVMe, warm page
cache). A cold-cache measurement needs root, so it was not done.

| build   | sequential walk | parallel walk |
| ------- | --------------- | ------------- |
| release | 10–18 ms        | 6–8 ms        |
| debug   | about 12 ms (tmpfs) | about 6 ms (tmpfs) |

**This is under the 50 ms gate, so Task 1 does not need an attachment name
cache.** Recommendation for Task 1: do one walk per note load, off the UI
thread, that resolves all the note's bare names together, not one walk per
embed. Keep the result with the open note. When the note reloads or the user
types a bare-name embed, walk again. A cold cache, a network share or a
cloud-sync folder can be 10 to 100 times slower. Because the walk is off the
UI thread, that makes the image appear late, but it never blocks the editor.

## Step 4: how pad lines behave in motion

**Choice: as recommended, and already built and tested in the spike.**

- Up and Down (`move_cursor_visually` → `motion::visual_vertical`) step over
  pad lines and count only lines that hold text. Down from the embed row lands
  on the next text row. Up from that row lands back on the embed row. If the
  pads are the last lines, the move falls back to the nearest text line.
- A click on a pad line maps to the start of its row (column 0). Both
  click doors do this (see Step 1, finding 3). This matches "a click on the
  image puts the cursor on that line".
- `visual_row_of` never answers with a pad line. So with the cursor at the end
  of the embed row (End, or `$`), the caret stays on the embed line and does
  not drop onto the last pad.
- Not checked in the spike: a drag selection over the image. It maps to the
  row start through the same click door, so a selection snaps to the embed
  row's start. Page Up and Page Down count pad lines as screen rows, which is
  correct for scrolling. Vim `j`/`k` use the same `move_cursor_visually` path.
