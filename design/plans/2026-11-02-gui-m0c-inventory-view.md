# M0c inventory — `MarkdownEditorView` (view.rs) + `MarkdownSpanner` (spanner.rs) + `markdown_style.rs`

Branch `gui-m0a` @ d48cdeae. All paths relative to `tui/src/` unless noted. Read-only inventory.

File sizes: `components/text_editor/view.rs` 4131 lines (non-test code 1–2022; `mod tests` 2024–3990; `mod widener_soak` 3992–4131),
`components/text_editor/markdown/spanner.rs` 944 (tests 780–944), `components/text_editor/markdown_style.rs` 561 (tests 77–561).

## 0. Headline findings

1. **The struct holds no ratatui type.** Of 28 fields, 26 are pure logic data; only `applied_cursor_style` (mirror of the
   terminal's global cursor-style state) and `last_cursor_screen` (absolute terminal coords = `rect.x/y + offset`) are
   terminal-flavoured, and neither is a ratatui type.
2. **ratatui enters view.rs through only 5 places**: `update(.., rect: Rect)` (uses only `.width`/`.height`),
   `render(..)` (Frame/Paragraph/Text/Line/Position + crossterm `SetCursorStyle` + `execute!(stdout)`),
   `OverlayKind::restyle` + `cursor_fg` (Theme→Style), `restyle_over_range` (Span/Style), `apply_code_box` (Span/Style/Theme).
3. **Non-ratatui blockers to moving the struct into `logic/`** (the CI grep also forbids `crate::components`):
   - `super::markdown::MarkdownSpanner` — but only `render_with` needs Theme; the 4 mapping fns are Theme-free.
   - `crate::components::preview_highlight::match_ranges` (view.rs:589) — pure fn, also used by note_browser/preview_pane.
   - `super::widener_metrics::{BailReason, METRICS, SuccessPath}` (view.rs:1115) — pure atomics; `app/mod.rs:143` calls `dump_if_enabled`.
4. **Cleanest cut**: replace `Span<'a>`/`Style` in the per-row pipeline with semantic runs `(text: Cow<'a,str>, role, mods mask,
   code_box flag, overlay set)`. All Theme consultation happens in 3 functions (spanner `render_with` 7 sites,
   `span_style` 12 arms + `mask_to_modifier`, view `apply_code_box` 2 sites + `OverlayKind::restyle` 6 arms + `base_style` 1).
   Every style transform downstream of the spanner is a pure function of (previous style, something semantic), and every
   overlay restyle is idempotent, so a bitset of overlay kinds applied in declaration order reproduces painting exactly.
5. **Suspicious code (not a refactor concern, flag only)**: `click_to_logical_u16` view.rs:1828–1832 falls back to
   `self.cursor_vrow` (a visual *row*) as a gutter *column* inset when `gutter_insets` has no entry for the row. Looks like it
   should be `0`. Only reachable on a stale/short `gutter_insets`.
6. **Misplaced doc comment**: view.rs:604–610 (the `note_bulk_edit` doc) sits above `clear_visual_goal` (612); `note_bulk_edit`
   (682) is undocumented. Cosmetic.

## 1. STRUCT `MarkdownEditorView` (view.rs:136–258) — `#[derive(Clone)]`

| # | field (line) | type | class | notes |
|---|---|---|---|---|
| 1 | `layout` (138) **pub** | `ropetext::Layout` | LOGIC | wrap layout; pub only for in-file tests |
| 2 | `viewport` (141) | `ropetext::Viewport` | LOGIC | top/height |
| 3 | `detached` (146) | `bool` | LOGIC | wheel scroll detached from cursor |
| 4 | `last_drawn` (150) | `(u64,(usize,usize),u16)` | LOGIC | (revision, cursor, width) |
| 5 | `text_snapshot` (158) **pub** | `ropetext::Text` | LOGIC | text the caches were built from |
| 6 | `cursor_snapshot` (159) **pub** | `(usize,usize)` | LOGIC | |
| 7 | `fence_ranges` (164) | `Vec<Range<usize>>` | LOGIC | force_raw rows |
| 8 | `code_box_width` (169) | `Vec<Option<u16>>` | LOGIC | per-row code-box width (display cols) |
| 9 | `gutter_insets` (174) | `Vec<usize>` | LOGIC | blockquote-bar inset, 0 on cursor row |
| 10 | `last_cursor_screen` (180) **pub** | `Option<(u16,u16)>` | TERMINAL-ish | absolute screen cell (`rect.x+col`, `rect.y+row`), written in `render`; read 8× in `text_editor/mod.rs` (autocomplete anchor) |
| 11 | `applied_cursor_style` (186) | `Option<CursorShape>` | TERMINAL | mirrors terminal global cursor shape; written by `render` |
| 12 | `parse_state` (190) | `ParseState` (Real/Placeholder `ParsedBuffer`) | LOGIC | |
| 13 | `last_seen_generation` (195) | `u64` | LOGIC | |
| 14 | `last_layout_generation` (199) | `u64` | LOGIC | |
| 15 | `last_layout_width` (200) | `u16` | LOGIC | |
| 16 | `last_layout_cursor` (201) | `(usize,usize)` | LOGIC | |
| 17 | `cursor_vrow` (204) | `usize` | LOGIC | |
| 18 | `rendered_cache` (208) | `Vec<Vec<bool>>` | LOGIC | per-row visibility mask (wrap hints) |
| 19 | `overlays` (212) | `Vec<Overlay>` | LOGIC | overlays as data (kind, logical cols) |
| 20 | `needles` (214) | `Vec<String>` | LOGIC | |
| 21 | `bulk_edit_pending` (220) | `bool` | LOGIC | |
| 22 | `last_parse_was_incremental` (224) | `bool` | LOGIC | diagnostic |
| 23 | `last_splice_path` (230) | `Option<SplicePath>` | LOGIC | diagnostic |
| 24 | `last_text_change` (233) | `TextChangeKind` | LOGIC | |
| 25 | `visual_goal` (240) | `Option<usize>` | LOGIC | curswant |
| 26 | `reported_damage` (248) | `Option<Range<usize>>` | LOGIC | |
| 27 | `layout_pending` (257) | `Option<PendingLayout>` | LOGIC | |

Supporting types in view.rs, all ratatui-free: `Overlay` (22, pub), `OverlayKind` (48, pub, `Ord` = stacking order: TaskBox <
TaskDone < Needle < Match < Selection < CurrentMatch < Preview < PreviewCurrent), `CursorShape` (107, pub, Bar/Block — pure enum,
TERMINAL meaning), `TextChangeKind` (116), `RenderedCacheRebuild` (130), `PendingLayout` (266), `PendingLayoutJob` (275, pub),
`SplicePath` (310, pub), `ParseState` (327). Only `OverlayKind::restyle` (impl, 73) touches Theme/Style.

Name-collision note: `components::overlay::OverlayKind` (popup kinds: NoteBrowser/Dialog/…) is a different type with the same
name; moving the view's `OverlayKind` into `logic` makes the two easier to confuse.

## 2. METHODS (non-test). "ext callers" = outside view.rs (grep over `src`, `tests`, `benches`)

### 2a. Parse / update pipeline
| fn | lines | does | ratatui/Theme | reads → writes | vis | ext callers |
|---|---|---|---|---|---|---|
| `verify_incremental_enabled` | 293–302 | env-gated debug verify flag | none | — | priv (cfg debug) | — |
| `ParseState::buf/is_placeholder/splice_real` | 346–367 | parse-state access/splice | none | parse_state | priv | — |
| `new` | 371–403 | init (empty Layout, Real empty parse) | none | → all | pub | `text_editor/mod.rs:349`, tests/*, benches |
| `last_parse_was_incremental` | 423–425 | diagnostic getter | none | last_parse_was_incremental | pub | `tests/incremental_property.rs` |
| `take_pending_full_parse` | 427–439 | hand out placeholder generation once | none | parse_state (spawned) | pub | `mod.rs:2097`, benches |
| `install_full_parse` | 446–459 | install bg parse if not stale | none | → parse_state, fence_ranges, last_text_change, last_layout_generation | pub | `mod.rs:1993`, benches |
| `note_damage` | 671–680 | accumulate reported damage hull | none | reported_damage | pub | `mod.rs:1378`, benches |
| `note_bulk_edit` | 682–684 | mark bulk edit | none | bulk_edit_pending | pub | `mod.rs:642,1375` |
| **`update`** | 686–1082 | Gate 1 (parse, incremental/full/placeholder, fence_ranges, text_snapshot), Gate 2 (rendered_cache, gutter_insets, layout relayout/rebuild, code_box_width), cursor_vrow, viewport follow/clamp; clears overlays | **`Rect` param only (width,height)** | reads/writes nearly every field except last_cursor_screen, applied_cursor_style, needles, visual_goal | pub | `mod.rs:2032,2040`; tests/editor_render_snapshots.rs, editor_overlay_cells.rs, incremental_property.rs; benches |
| `try_incremental_parse` | 1109–1466 | damage → guards → 2-tier widener → slice parse → verify | none (uses `super::widener_metrics` — components path) | parse_state, text_snapshot, bulk_edit_pending (read) | priv | — |
| `parsed_buffer_kinds` / `parsed_buffer_lines` | 1653–1662 | test accessors | none | parse_state | pub | `tests/incremental_property.rs` |
| `is_in_code_block` | 1682–1689 | row ∈ fence_ranges | none | fence_ranges | priv | — |

### 2b. Layout / viewport / scroll
| fn | lines | does | ratatui | reads → writes | vis | ext callers |
|---|---|---|---|---|---|---|
| `take_pending_full_layout` | 466–479 | hand out bg layout job once | none | layout_pending, text_snapshot, last_layout_width, rendered_cache, gutter_insets | pub | `mod.rs:2129`, benches |
| `install_full_layout` | 488–500 | install bg layout if not stale/resized | none | → layout, layout_pending, detached, last_layout_generation | pub | `mod.rs:1999`, benches |
| `full_layout_rebuild` | 507–525 | sync compute or unwrapped stub + pending | none | rendered_cache, gutter_insets → layout, layout_pending | priv | — |
| `scroll_by` | 1088–1092 | wheel scroll, detach if moved | none | viewport, layout → detached | pub | `mod.rs:1717` |
| `follow_cursor` | 1098–1100 | re-attach | none | → detached | pub | `mod.rs:1692,1748` |
| `rebuild_code_box_width` | 1694–1714 | per-block max raw width capped at width | none (`width: u16`) | parse_state → code_box_width | priv | — |
| `patch_code_box_width` | 1724–1750 | same, only blocks overlapping damage | none | → code_box_width | priv | — |
| `rebuild_gutter_insets` | 1758–1771 | bq depth→inset, 0 on cursor row | none | parse_state → gutter_insets | priv | — |
| `patch_gutter_insets` | 1779–1794 | same for listed rows | none | → gutter_insets | priv | — |
| `row_hints` (free) | 2014–2022 | build `RowHints` from masks+insets | none | — | pub(super) | `mod.rs:2133` (bg layout task) |

### 2c. Hit-testing (screen → logical)
| fn | lines | does | ratatui | reads | vis | ext callers |
|---|---|---|---|---|---|---|
| `click_at_screen` | 1811–1814 | pane-relative (row,col) + viewport.top → logical | none | viewport | pub | `mod.rs:1668,1696,1704` |
| `click_to_logical_u16` | 1816–1866 | vrow/vcol → (row,col): gutter skip, bq sigil skip, reveal col, `rendered_col_to_logical_with`, clamp to vl.chars.end | none | layout, text_snapshot, parse_state, fence_ranges, gutter_insets, cursor_snapshot, (cursor_vrow — see §0.5) | priv | — |
| `click_to_logical_for_testing` | 1868–1871 | test shim | none | | pub(crate) cfg(test) | — |

### 2d. Cursor mapping / motion
| fn | lines | does | ratatui | reads → writes | vis | ext callers |
|---|---|---|---|---|---|---|
| `clear_visual_goal` | 612–614 | reset curswant | none | → visual_goal | pub | `mod.rs:722,1565` |
| `move_cursor_visually` | 627–661 | ↑/↓ by drawn line via `motion::visual_vertical`; mutates `RopeBuffer` (selection + move) | none | layout, rendered_cache, gutter_insets → visual_goal | pub | `mod.rs:1593` |
| (cursor cell) | inside `render` 1609–1638 | `rendered_cursor_col_with` + rect origin → `set_cursor_position`, `last_cursor_screen` | Frame, Position | cursor_vrow, viewport, layout, parse_state, text_snapshot | — | — |

### 2e. Selection / overlay computation
| fn | lines | does | ratatui/Theme | reads → writes | vis | ext callers |
|---|---|---|---|---|---|---|
| `Overlay::new` | 32–39 | ctor | none | — | pub | `mod.rs:2061,2070,2085`; tests/editor_overlay_cells.rs |
| `set_overlays` | 534–537 | store external overlays + derive content ones | none | → overlays | pub | `mod.rs:2088`; editor_overlay_cells.rs |
| `derive_content_overlays` | 546–596 | TaskBox/TaskDone from `- [ ]`/`- [x]` and Needle via `components::preview_highlight::match_ranges`, visible rows only | none (but **components dep**) | viewport, layout, text_snapshot, needles → overlays | priv | — |
| `set_needles` | 600–602 | sticky needles | none | → needles | pub | `mod.rs:2050` |
| `OverlayKind::restyle` | 73–93 | kind → Style transform | **Theme, Style, Modifier** | — | priv | — |
| `cursor_fg` | 98–103 | cursor colour w/ Reset fallback | **Theme, Color** | — | priv | — |

Selection itself is produced outside the view (`mod.rs:2054–2067`, one `Overlay` per row, middle rows `end = usize::MAX`).

### 2f. Row painting (render path)
| fn | lines | does | ratatui/Theme | vis | ext callers |
|---|---|---|---|---|---|
| **`render`** | 1468–1649 | paints visible rows + cursor + cursor shape | Frame, Rect, Paragraph, Text, Line, Position, Theme, `crossterm::cursor::SetCursorStyle`, `execute!(stdout)` | pub | `mod.rs:2157`; tests/editor_render_snapshots.rs:74, editor_overlay_cells.rs:53 |
| `restyle_over_range` (free) | 1904–1964 | split spans at rendered-col range, restyle middle | Span, Style | priv | — |
| `apply_code_box` (free) | 1970–2001 | bg every span + pad to box width | Span, Style, Theme | priv | — |

### 2g. Helpers
| fn | lines | does | ratatui | vis |
|---|---|---|---|---|
| `byte_offset_for_display_width` | 1888–1899 | cluster-aware col→byte | none | priv |
| `Default::default` | 1874–1878 | `new()` | none | pub |
| `*_for_testing` accessors | 1667–1680 | rendered_cache / code_box_width / gutter_insets | none | pub(crate) cfg(test) |

## 3. THE RENDER PATH (`render`, view.rs:1468–1649)

Inputs: `self` caches (from last `update`), `rect`, `theme`, `focused`, `cursor_shape`.

Per frame: `window: Vec<String>` (1492–1497) materialises the logical row text for each visible visual line (spans borrow it).

Per visible visual line `vl` (1499–1592):
1. `cursor_col = Some(cursor.1)` iff `vl.logical_row == cursor.0` (1505–1509) — drives reveal.
2. `force_raw` = row in `fence_ranges` (1510) — re-scans the ranges inline rather than `is_in_code_block`.
3. `parsed = parsed_lines[vl.logical_row]`, `content = logical_line[vl.bytes]` (1515–1516).
4. **`MarkdownSpanner::render_with(content, logical_line, parsed, vl.chars.start, cursor_col, vl.first, force_raw, rect.width, theme)`** (1517–1527) → `Vec<Span<'a>>` *already Theme-styled*. Includes: HR rule (width-dependent `─` repeat), force-raw tab expansion, blockquote bar prefix (every visual row when cursor off row), image placeholders, sigil/expanded/element styling + MOD_* modifiers.
5. **`apply_code_box(spans, bw, theme)`** if `code_box_width[row]` is `Some` (1530–1535): `.bg(code_bg)` on every span + trailing pad span `Style::default().bg(code_bg)`.
6. **Overlays** (1541–1589): `gutter_off = gutter_insets[row]`; `effective_start_col` = `blockquote_sigil_end` when gutter>0 && first row; `to_rendered(col) = rendered_col_with_reveal(.., effective_start_col, col, cursor_col, vl.first, force_raw) + gutter_off`; filter overlays for row, **sort by kind**, for each: `start..end` rendered (zero-width `PreviewCurrent` widened to 1 cell, 1582–1584), `restyle_over_range(spans, start..end, |st| kind.restyle(theme, st))`. Selection, find matches, current match, replace preview, needles, task box/done all go through here — there is no separate selection/needle/link path in render.
7. `Line::from(spans)`.

Then `f.render_widget(Paragraph::new(Text::from(visible)).style(theme.base_style()), rect)` (1595–1598) — **the only Buffer write**. No `.wrap`, so over-long lines are truncated by ratatui.

Cursor (1609–1648): if `focused` and non-empty and `cursor_vrow` visible → `rendered_cursor_col_with(.., vl.chars.start, cursor.1, vl.first, force_raw)` (no gutter added: cursor row always has inset 0), `f.set_cursor_position(rect.x+col, rect.y+vrow-scroll)`, `last_cursor_screen = Some(..)`; then if desired shape changed, `execute!(stdout, SetCursorStyle::…)` and update `applied_cursor_style`.

Link/label highlighting: no dedicated pass — Link/WikiLink/Label are `ElementKind`s styled inside the spanner (`span_style`). Search-needle emphasis = `OverlayKind::Needle`.

### Cut line

Cut **at the output of step 4**: have the spanner emit semantic runs, carry them through steps 5–6 as data, and only map to `Style` in the painter. Logic produces:
```
EditorFrame { rows: Vec<VisibleRow>, cursor: Option<(u16 col, u16 row)> /* pane-relative */ }
VisibleRow  { logical_row, first, runs: Vec<Run<'a>> }
Run<'a>     { text: Cow<'a,str>, role: Role, mods: u8 /* MOD_* */, code_box: bool, overlays: OverlaySet /* u8 bitset */ }
```
Painter: `style = role_style(role, theme).add_modifier(mask_to_modifier(mods))`; `if code_box { style = style.bg(code_bg) }`;
for kind in OverlayKind order present in set: `style = kind.restyle(theme, style)`; then Paragraph + base_style + cursor.
This is exact because (a) the existing order is spanner style → code bg → overlays in kind order, (b) every `restyle` arm is
idempotent (`fg/bg` set, `add_modifier`), so collapsing duplicate same-kind overlays into a bitset changes nothing, and
(c) revealed ("expanded") segments get no mods (spanner 268–269), which the role must encode (Role::Revealed, mods=0).

### Theme/Style consulted before the cut (styling baked early) — 23 sites in 4 functions
- `spanner.rs::render_with`: 171–174 (HR revealed → gray), 176–179 (HR rule → gray), 189 (force_raw → fg), 215 (bar → blockquote_bar), 269 (expanded → gray), 274–275 (`span_style` + `mask_to_modifier`), 320 (image → `span_style(Image)`). **7 sites.**
- `markdown_style.rs::span_style` 20–75: **12 arms** (None/sigil, None/plain, Bold, Italic, Strike, InlineCode, Link, Image, H1|H2 (sigil/non-sigil), H3 (sigil/non-sigil), Blockquote, WikiLink, Label); `mask_to_modifier` 6–18.
- `view.rs::apply_code_box` 1977, 1989, 1997 (code_bg). **after** the cut in the proposal (becomes a flag + pad run).
- `view.rs::OverlayKind::restyle` 73–93 + `cursor_fg` 98–103; `render` 1596 `base_style()`. Painter-side.
- The mapping fns (`rendered_col_with_reveal`, `rendered_cursor_col_with`, `rendered_col_to_logical_with`, `visible_positions_with`) never touch Theme.

## 4. SPANNER (`markdown/spanner.rs`)

`pub struct MarkdownSpanner;` (29) — namespace only. Re-exported `markdown/mod.rs:5`, `pub mod markdown` at `text_editor/mod.rs:4`.

Public API:
- `render_with<'a>(content:&'a str, logical_line:&'a str, parsed:&'a ParsedLine, visual_start_col:usize, cursor_col:Option<usize>, is_first_visual_line:bool, force_raw:bool, available_width:u16, theme:&Theme) -> Vec<Span<'a>>` (156–414) — **only Theme user**.
- `rendered_cursor_col_with(logical_line, parsed, visual_start_col, cursor_col, is_first, force_raw) -> usize` (425–442).
- `rendered_col_with_reveal(logical_line, parsed, visual_start_col, cursor_col, reveal_col:Option<usize>, is_first, force_raw) -> usize` (452–554). Used by `tests/editor_render_snapshots.rs:503`.
- `visible_positions_with(logical_line, parsed, cursor_col:Option<usize>, force_raw) -> Vec<bool>` (556–567).
- `rendered_col_to_logical_with(logical_line, parsed, visual_start_col, rendered_col, reveal_col, is_first, force_raw) -> usize` (662–777). Used by `tests/editor_render_snapshots.rs:504`.
- private: `draws_nothing` (570), `row_reveals_whole` (587), `visible_positions_raw` (602).
- `#[cfg(test)]` pub: `parse_elements` (33), `render` (77, owned `'static` spans), `rendered_cursor_col` (105), `visible_positions` (124), `rendered_col_to_logical` (134).

Imports: `logic::editor::markdown::{ElementKind, ParsedLine, blockquote_gutter, cluster_display_width, cluster_width_at, tab_width_at}` (all logic already) + `Theme` + ratatui Style/Span. So everything except `render_with`'s style choices can move to logic as-is.

Span construction sites → semantic role:
| line | text source | style | role |
|---|---|---|---|
| 171–174 | `content` (borrowed) | gray | `RuleRevealed` (HR row under caret) — same style as Sigil |
| 176–179 | `"─".repeat(available_width)` (owned; **width-dependent**) | gray | `Rule` |
| 189–191 / 206 | `content` borrowed / tab-expanded owned | fg | `CodeText` (force_raw) |
| 215–216 | `blockquote_gutter(d)` owned | blockquote_bar | `BlockquoteBar` |
| 268–269 | segment (owned String) | gray, **no mods** | `Revealed` (expanded element or whole-row reveal) |
| 274–275 | segment (owned) | `span_style(kind, is_sigil)` + mods | `Element{kind: Option<ElementKind>, sigil: bool}` + `mods` |
| 320–322 | `img.placeholder.as_str()` (borrows `parsed`) | `span_style(Image)` | `Element(Image)`, mods 0 |

`span_style` arms (markdown_style.rs): None+sigil 24 gray (`Sigil`); None 26 fg (`Plain`); Bold 29 accent+BOLD; Italic 32 fg_secondary+ITALIC; Strikethrough 35 fg_secondary+CROSSED_OUT; InlineCode 38 aqua on bg_soft; Link 41 accent+UNDERLINED; Image 44 accent+ITALIC; H1|H2 48 (sigil→gray, else fg_bright+BOLD); H3 57 (sigil→gray, else yellow+BOLD); Blockquote 66 fg_secondary; WikiLink 68 blue+UNDERLINED; Label 71 color_tag+BOLD. The `sigil` flag is only significant for None/H1/H2/H3. `ElementKind` has no H4–H6 (logic/editor/markdown/mod.rs:102–115).

Modifier composition: `ParsedLine::modifiers_at(pos)` (logic, `pub(crate)`, MOD_BOLD/ITALIC/STRIKE consts at logic/editor/markdown/mod.rs:368–370) is a segment-break key in the flush loop (370–373) and OR-ed onto the base role style (275). A role+mask pair is already the exact semantic form — `mods` should stay a `u8` mask (it is already logic-owned).

Post-processing that mutates span styles today (must operate on runs):
- `apply_code_box` view.rs:1970–2001 — `.bg(code_bg)` on all spans + pad span (`Style::default().bg(code_bg)`: **no fg**) → `Run.code_box=true` + `Role::CodeBoxPad` run.
- `restyle_over_range` view.rs:1904–1964 — splits spans by display width (cluster-aware, `byte_offset_for_display_width`), allocates owned prefix/mid/suffix → generic `split_runs_at(cols)` + set overlay bit.
- `OverlayKind::restyle` 73–93 — painter.
- No other post-pass (selection, find, needles, tasks are all overlays).

## 5. TESTS

### view.rs — 74 `#[test]` in `mod tests` (2024–3990) + 1 ignored proptest in `widener_soak` (4094)
Assert on ratatui Style/Span/Buffer (5; stay at painter level or be rewritten over runs):
- `selection_highlight_respects_emoji_cluster_width` 2329 (`restyle_over_range` → `Span.style.bg`)
- `code_box_background_reaches_rendered_cells` 2359 (TestBackend Buffer `.bg`)
- `render_does_not_panic_on_stale_cursor_past_line_count` 2607 (TestBackend render, no-panic)
- `apply_code_box_sets_bg_and_pads_to_width` 3931, `apply_code_box_measures_emoji_cluster_at_full_width` 3943 (Span styles)

Pure data (69; use ratatui only via `Rect` as `update` input through `rect()` 2030 / `update_view` 2276 / `make_view_for_lines` 2312):
- click/hit-testing: 2119 (TUI mapper vs `Layout::position_at_cell` — reads private `text_snapshot`, `layout`, `rendered_cache`, `gutter_insets`), 2204, 2546, 2587, 3963
- viewport/scroll: 2178, 2419–2531 (10 tests)
- layout gating/patching: 2240, 2653, 2844, 2860, 2869, 3172, 3226, 3246, 3293, 3641
- caches: 2391, 2401, 3686, 3714, 3748, 3792
- overlays-as-data: 2914 (`content_overlays_cover_needles_and_tasks`), 2950, 2963
- damage/incremental parse/placeholder: 2057, 2691, 2725, 2741–2836, 2890, 2901, 2972–3157, 3362–3911 (≈35)
Shared helper `pub(super) fn update_view` (2276) is used by `widener_soak`.

### spanner.rs — 10 tests
- Pure mapping (5): 794, 822 (partly: also checks render text), 848, 863, 888.
- Render **text-only** (content, not style) via `render` (5): 822, 902, 916, 926, 934.
None assert on Style.

### markdown_style.rs — 48 tests
- Assert ratatui `Modifier` on span styles (11): `strikethrough_renders_with_crossed_out_modifier` 113, `force_raw_no_styling` 206, `bold_without_cursor_hides_markers` 220, `nested_list_4space_link_rendered` 280, `nested_list_tab_bold_rendered` 305, `nested_list_2space_still_renders_link` 339, `wikilink_without_cursor_hides_brackets` 427, `bold_wikilink_is_bold` 486, `italic_link_is_italic` 499, `bold_italic_wikilink_is_bold_and_italic` 512, `bold_italic_plain_text` 527 → rewrite as role/mods assertions (or keep at painter).
- Parse-only via `parse_elements` (9): 90, 96, 104, 122, 130, 182, 189, 197, 420 (+ part of 454).
- Cursor-col mapping (4): 166, 379, 395, 549 (+ 350, 361 mixed).
- Remaining ≈24: assert only concatenated span **text** — survive any run type that exposes text.

### Integration tests that pin painted cells
- `tests/editor_render_snapshots.rs` — 54 `#[test]`, 51 insta snapshots (`tests/snapshots/editor_render_snapshots__*`). Constructs `EditorSnapshot::borrowed`, `MarkdownEditorView::new()`, `view.update(&snapshot, rect: Rect)`, `view.render(frame, rect, &Theme::default(), false, None)` on a `TestBackend`; dumps per-cell symbol + `(fg, bg, modifier)` runs. One test (`a_click_on_the_revealed_row_lands_where_it_was_clicked`, ~490) calls `MarkdownSpanner::rendered_col_with_reveal` / `rendered_col_to_logical_with` by path `kimun_notes::components::text_editor::markdown::MarkdownSpanner`. Excludes externally-set overlays by design.
- `tests/editor_overlay_cells.rs` — 4 tests. Uses `view::{MarkdownEditorView, Overlay, OverlayKind}`, `update(&snap, rect)`, `set_overlays(vec![Overlay::new(.., OverlayKind::CurrentMatch)])`, `render(frame, rect, &theme, false, None)`; checks the bg ≠ base cell is exactly the `Z` cell.
- Also non-painting users of the public API: `tests/incremental_property.rs` (`new`, `update(.., Rect)`, `last_parse_was_incremental`, `parsed_buffer_kinds/lines`), `benches/editor_parse.rs` (`new`, `update`, `note_damage`, `take_pending_full_*`, `install_full_*`, `clone`), and ~12 component-level render tests in `text_editor/mod.rs` (3896–5260) via `TextEditorComponent::render`.

**Must stay stable** (or be shimmed): path `components::text_editor::view::{MarkdownEditorView, Overlay, OverlayKind}`; `MarkdownEditorView::{new, update(&EditorSnapshot, Rect), render(&mut Frame, Rect, &Theme, bool, Option<CursorShape>), set_overlays, last_parse_was_incremental, parsed_buffer_kinds, parsed_buffer_lines, note_damage, take_pending_full_parse/layout, install_full_parse/layout}`; `Overlay::new`; path `components::text_editor::markdown::MarkdownSpanner::{rendered_col_with_reveal, rendered_col_to_logical_with}`; and the painted cells for `Theme::default()`.

## 6. RISKS & PROPOSAL

### Proposed ordered steps (each: TUI output identical, suite + insta + check-logic-layer green)

**Step 1 — Lift the pure dependencies into `logic/` (no behaviour change).**
- Move the Theme-free half of `MarkdownSpanner` (`rendered_cursor_col_with`, `rendered_col_with_reveal`, `rendered_col_to_logical_with`, `visible_positions_with` + private `draws_nothing`, `row_reveals_whole`, `visible_positions_raw`) to e.g. `logic/editor/markdown/reveal.rs` (free fns or `Reveal` namespace). `MarkdownSpanner` keeps delegating shims so tests/editor_render_snapshots.rs:503–504 and all spanner/markdown_style tests compile unchanged.
- Move `match_ranges` (+ private `collect_needle`) from `components/preview_highlight.rs` to logic (e.g. `logic/text_match.rs`); `preview_highlight` re-exports.
- Move `components/text_editor/widener_metrics.rs` to `logic/editor/widener_metrics.rs`; keep `pub use` at the old path (`app/mod.rs:143`, benches doc).
- Tests: spanner mapping tests can move with the fns.

**Step 2 — Semantic spanner: `Role` + `Run`.**
- New `logic/editor/markdown/runs.rs` (name open): `enum Role { Plain, Sigil, Revealed, Rule, CodeText, CodeBoxPad, BlockquoteBar, Element(ElementKind), ElementSigil(ElementKind) /* H1–H3 */ }`, `struct Run<'a> { text: Cow<'a,str>, role, mods: u8 }`.
- `render_runs(content, logical_line, parsed, visual_start_col, cursor_col, is_first, force_raw, width) -> Vec<Run<'a>>` = today's `render_with` body with each `Style` replaced by a role (table in §4). Note HR needs `width`.
- TUI: `markdown_style::role_style(role, theme) -> Style` (absorbs `span_style`); `render_with` becomes `render_runs(..).map(|r| Span::styled(r.text, role_style(r.role, theme).add_modifier(mask_to_modifier(r.mods))))`. All 48+10 tests unchanged; add role-level logic tests mirroring the 11 Modifier tests.

**Step 3 — Post-passes over runs; overlays to logic.**
- Move `Overlay`/`OverlayKind` (minus `restyle`) to logic (e.g. `logic/editor/overlay.rs`); `view.rs` re-exports (`mod.rs`, editor_overlay_cells.rs). `restyle` becomes TUI `fn overlay_style(kind, theme, Style) -> Style`.
- Add to `Run`: `code_box: bool`, `overlays: OverlaySet` (u8 bitset over the 8 kinds). Port `apply_code_box` → `box_runs(runs, box_width)` and `restyle_over_range` + `byte_offset_for_display_width` → `mark_overlay(runs, cols, kind)` in logic (same cluster/tab width model — note `apply_code_box` uses `cluster_width_at` with tab stops while `restyle_over_range` uses `string_display_width`; keep each as is).
- TUI paints a run as: role_style → mods → code_bg if `code_box` (pad run: `Style::default().bg(code_bg)`) → overlay kinds in `Ord` order. Rewrite the 3 Span-level unit tests (2329, 3931, 3943) at run level; 2359 stays a painter test.

**Step 4 — Frame producer; Rect out of `update`.**
- `MarkdownEditorView::frame(&self, focused) -> EditorFrame<'_>` (rows + pane-relative cursor cell), holding render.rs lines 1479–1593 + 1609–1638 minus ratatui. `render` = `frame()` + paint + cursor position/shape + set `last_cursor_screen = cursor.map(+rect origin)`.
- Add `update_sized(&snap, width: u16, height: u16)`; keep `update(&snap, rect)` as a one-line wrapper (used by 3 integration test files, benches, mod.rs, ~all unit tests).
- The `window: Vec<String>` borrowing problem: `EditorFrame<'a>` must own the row strings (or borrow a `window` owned by the frame) — simplest is `Run.text: Cow<'static,str>`/`String` for rows (copies once per visible cell; same allocations `restyle_over_range` already does), or a self-contained `EditorFrame { rows_text: Vec<String>, runs: Vec<(Range<usize>, …)> }` with byte ranges instead of `&str`. Ambiguous which is preferred; byte ranges avoid the self-borrow.

**Step 5 — Move the state into `logic/`.**
- Move the struct (all LOGIC fields, ParseState, TextChangeKind, PendingLayout(Job), SplicePath, row_hints, try_incremental_parse, click mapping, move_cursor_visually, frame producer) to `logic/editor/<name>.rs`. TUI keeps `MarkdownEditorView { inner, applied_cursor_style, last_cursor_screen }` + `Deref/DerefMut` or explicit delegates, so `mod.rs`, tests/, benches keep compiling. `pub` fields `layout`/`text_snapshot`/`cursor_snapshot` are read only by in-file tests — can become private once tests move.
- ~69 of 74 view.rs tests + `widener_soak` move with the struct (they need private fields); they only need `Rect` replaced by `(w,h)`. The 2 TestBackend tests stay in the TUI file.
- Naming: CONTEXT.md avoids "view" for both **Layout** and **Logic layer**; something like `EditorDisplay`/`DisplayState` needs a grill-with-docs decision. Also decide whether to rename the view's `OverlayKind` given `components::overlay::OverlayKind`.

(Steps 1 and 3's overlay move are independent; 2 must precede 3; 4 needs 2–3; 5 needs 1 and 4.)

### Risks / costly bits
- **No inseparable field**: only `applied_cursor_style` and absolute `last_cursor_screen` stay in the TUI wrapper. `last_cursor_screen` is read 8× in `text_editor/mod.rs` with absolute semantics — keep the TUI field, derive from the pane-relative logic value.
- **`Span<'a>` lifetimes**: spans borrow `window` (frame-local Vec<String>), `logical_line`, and `parsed.image_placeholders[..].placeholder`. Runs as `Cow<'a,str>` keep the same borrow structure inside `render`; returning an `EditorFrame` across a fn boundary needs owned text or byte ranges (Step 4).
- **Per-frame allocation**: unchanged order of magnitude (Vec per visible row already; `restyle_over_range` already allocates owned splits). A role→Style map per run is a match; no extra pass if the painter fuses it. Hot path today is `render_with` per visible row; no extra work proposed.
- **HR width coupling**: `render_with` uses `available_width` = `rect.width` at render; logic must use the width given to `update` (same value in practice since `mod.rs` passes the same `editor_rect` to both; tests do too). If they ever differ, rule length changes — flag.
- **Exactness traps** the semantic form must preserve: revealed segments drop mods (269); pad run has bg only, no fg (1997); zero-width `PreviewCurrent` widened to 1 cell (1582); selection middle rows `end = usize::MAX` clamp via `rendered_col_with_reveal`; overlays on a bq row use `effective_start_col` = `blockquote_sigil_end` + `gutter_off` (1550–1566) while the cursor uses plain `vl.chars.start` (1627); `force_raw` computed inline at 1510 vs `is_in_code_block` elsewhere (same predicate).
- **Theme is ratatui-tainted** (`settings/themes/mod.rs:57 to_ratatui`, `:411 base_style`) — logic must never take `&Theme`; roles are the only interface. GUI will need its own `role → egui` mapping (ADR-0049 §6 `to_egui`).
- **crossterm side effect in render** (`execute!(stdout, SetCursorStyle)` 1646) must remain TUI-only; GUI draws its own caret from `EditorFrame.cursor` + a shape enum (`CursorShape` itself is pure and could move to logic).
- **check-logic-layer.sh** greps for `crate::(components|app::|app_screen)` — Step 1 must land before anything in view.rs moves, or the CI check fails.
- Not impossible anywhere; largest single cost is Step 5's test relocation (≈2000 lines of tests that reach private fields).
