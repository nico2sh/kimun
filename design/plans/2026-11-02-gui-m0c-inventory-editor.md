# M0c inventory: `TextEditorComponent` and its satellites

Scope: `tui/src/components/text_editor/{mod.rs, find_bar.rs, backend.rs, autocomplete_glue.rs, nvim_host.rs}`,
`components/autocomplete/*` (API only), outside callers. `view.rs` / `markdown/spanner.rs` are covered by the
other agent; only the seams mod.rs uses are listed here. Commit: gui-m0a @ d48cdeae. All line numbers are 1-based.

mod.rs: 5745 lines. Production 1–2285, `mod tests` 2287–5745 (169 tests).

---

## 0. Headline findings

1. **The logic layer cannot hold the editor today for reasons that go beyond `mod.rs`.** It depends on
   - `crate::components::autocomplete::{AutocompleteController, AutocompleteHost, HandleKeyOutcome, AcceptAction}`:
     `controller.rs` itself imports `popup::{handle_key, handle_mouse}` (crossterm, controller.rs:10-12)
     and `crate::components::search_list::SuggestionSource` (controller.rs:15). `state.rs:48` holds
     `rows_rect: ratatui::layout::Rect`.
   - `crate::components::search_list::{SuggestionSource, VaultSuggestions}`. These are in `seams.rs`, which imports
     `ratatui::widgets::ListItem` + `Theme`.
   - `crate::components::{yank, with_clipboard}` (arboard; components/mod.rs:81,113).
   - `crate::components::single_line_input::SingleLineInput` through `FindBar`. It takes crossterm `KeyEvent`
     (single_line_input.rs:145), and 13 files use it.
   - `crate::components::{Component, EventState, events::InputEvent}`.
   - `view::MarkdownEditorView` for *logic* operations, not only painting (see §2 "view seam").
   The check script forbids `crate::components` in `tui/src/logic`, so each of these has to move or be
   split **before** any `Editor` can live in `logic/`.
2. **`AppTx`/`AppMessage` are already terminal-free** (`logic::message`), and so is `redraw_callback`
   (`logic/message.rs:407`: `Arc<dyn Fn()+Send+Sync>`). The editor's message sends (`FlashMessage`,
   `ExecuteLeaderAction`, `Redraw`) **do not need an effect enum**. They can stay `tx.send(..)` inside the logic
   Editor. Only two things need a new seam: the clipboard (arboard, currently in `components`) and
   `wants_context_menu`. The notifier also already exists: `autocomplete::RedrawCallback = Arc<dyn Fn()+Send+Sync>`
   (controller.rs:102).
3. **The view is a logic dependency.** ↑/↓ move by drawn line (`view.move_cursor_visually`, mod.rs:1593),
   clicks map through `view.click_at_screen` (1667,1695,1703), and the wheel scrolls `view.scroll_by` (1717).
   Parse invalidation goes through `view.note_damage/note_bulk_edit` (1375-1378, 642), the goal column through
   `view.clear_visual_goal` (722,1565), and the popup anchor through `view.last_cursor_screen` (7 reads). Whatever
   the other agent extracts as the terminal-free half of `MarkdownEditorView` (layout + viewport + parse cache +
   visual goal) must be **owned by the logic Editor**, with the renderer borrowing it. That is the single biggest
   coupling. Its exact shape is **ambiguous** until the view inventory lands.
4. Tests mostly drive `handle_input(&InputEvent::Key(crossterm KeyEvent))` (85 of 169 tests) and poke
   private fields (91 tests: `get_ta` 75 call sites, `editor.selection` 30, `editor.search` 26,
   `editor.backend` 11). If the TUI wrapper keeps `Component::handle_input(InputEvent)`, the key-driven tests need
   no change. The private-field pokes are concentrated in ~4 helpers plus ~70 assertion sites.

---

## 1. STRUCT `TextEditorComponent` (mod.rs:258-336)

| field | type | class | notes |
|---|---|---|---|
| `backend` (259) | `BackendState` (Textarea\|Nvim) | LOGIC + NVIM-ONLY | Textarea arm = `TextareaBackend{typing: TypingRun, ta: RopeBuffer, input: InputInterpreter(Direct\|Vim(Box<VimEngine>))}` (backend.rs:80-115). All of that is terminal-free. Nvim arm drops. |
| `note` (265) | `Option<VaultPath>` | LOGIC | reload-vs-switch identity |
| `drag_origin` (268) | `Option<(usize,usize)>` | LOGIC | logical (row,col), not screen |
| `rect` (270) | `ratatui::Rect` | TUI-ONLY | editor interior minus find-bar rows; used by `covers` + `handle_mouse` to make screen coordinates relative |
| `key_bindings` (271) | `KeyBindings` | TUI-ONLY | only `hint_shortcuts` and the empty-note tip (2171-2174) |
| `view` (272) | `MarkdownEditorView` | SPLIT (other agent) | see view seam in §2 |
| `revs` (281) | `Revisions` (logic) | LOGIC | nvim arm adopts the snapshot revision in render (2023) |
| `selection` (284) | `Option<((usize,usize),(usize,usize))>` | LOGIC | painted selection mirror. Also read by the right-click menu decision (1645) |
| `nvim_host` (287) | `NvimHost` | NVIM-ONLY | pending-Z, frame_sync |
| `search` (289) | `Option<FindBar>` | LOGIC (after the find_bar split, §5) | |
| `autocomplete` (293) | `Option<AutocompleteController>` | LOGIC (after moving the controller) | |
| `autocomplete_vault` (297) | `Option<Arc<NoteVault>>` | LOGIC (exists for nvim recovery) | in a textarea-only Editor it collapses into the controller's source |
| `autocomplete_redraw_bound` (302) | `bool` | ASYNC-INFRA | lazy-bind flag |
| `full_parse_task` (309) | `SingleSlotTask<()>` | ASYNC-INFRA | `util::single_slot_task` (tokio only, terminal-free) |
| `layout_task` (316) | `SingleSlotTask<()>` | ASYNC-INFRA | |
| `last_insert_session` (320) | `bool` | LOGIC | undo-group bracketing |
| `wants_context_menu` (323, **pub**) | `bool` | LOGIC → should become an effect/event | read and cleared by editor.rs:967-969 |
| `search_needles` (327) | `Vec<String>` | LOGIC | |
| `full_parse_tx/rx` (328-329) | `mpsc::Unbounded{Sender,Receiver}<(u64, ParsedBuffer)>` | ASYNC-INFRA | |
| `layout_tx/rx` (330-331) | `mpsc::Unbounded…<(u64, ropetext::Layout)>` | ASYNC-INFRA | |
| `redraw_tx` (335) | `Option<AppTx>` | ASYNC-INFRA | used only to post `AppMessage::Redraw` from the two spawned tasks |

**Notifier proposal.** `pub type Notifier = Arc<dyn Fn() + Send + Sync>`. Reuse `autocomplete::RedrawCallback`
(same type) and move it to `logic`. Replace `redraw_tx` + `autocomplete_redraw_bound` + `bind_autocomplete_redraw`
+ `set_redraw_tx` with `Editor::set_notifier(Notifier)`, called once at construction or on note open. The TUI passes
`logic::message::redraw_callback(tx.clone())`. The GUI passes `move || ctx.request_repaint()`. The background parse
and layout jobs go into a terminal-free `BackgroundJobs { full_parse_task, layout_task, *_tx/rx, notifier }` that
travels with whoever owns the view model. Its `pump(&mut view_model)` is the drain at 1992-2000, and
`spawn_pending(&mut view_model, view_lines)` is 2097-2145. Lazy binding today happens because `AppTx` is
unavailable at `new()`. A constructor argument removes the need.

---

## 2. METHODS (non-test, mod.rs)

Legend for the "touches" column: P = pure or logic only; F = Frame/Rect/Theme/ratatui paint; K = crossterm
`KeyEvent`/`KeyCode`; M = crossterm `MouseEvent`; N = nvim arm; C = arboard clipboard; T = `AppTx` send.
"Outside" means a production caller outside text_editor/ (editor.rs prod < 2756, panel_set.rs prod < 752,
editor_input.rs prod < 688).

### Free functions and types (1-253)
| item | lines | touches | notes |
|---|---|---|---|
| `snapshot_from_backend` | 28-49 | P,N | two arms; the nvim arm clones lines |
| `preview_revision` | 59-66 | P | |
| `has_trigger_before_cursor` | 78-88 | P | 6 tests |
| `char_col_to_byte` (pub(super)) | 102-107 | P | used by find_bar |
| `ClipboardImage` | 112-117 | P | data only |
| `LINKABLE_PASTE_SCHEMES`, `WHEEL_SCROLL_ROWS` | 122,125 | P | |
| `linkable_url`, `try_build_markdown_link` | 127-139 | P | ~10 tests |
| `FollowTarget`, `EditorClaim` | 167-188 | P | used by editor.rs / editor_input.rs |
| `EditorHostSnapshot` + `impl AutocompleteHost` | 196-233 | P | `cursor_screen: Option<(u16,u16)>` is screen cells, but plain numbers |
| `build_editor_host_snapshot` | 240-253 | P | returns None on nvim |

### Lifecycle, dirty, revisions
| fn | lines | purpose | touches | fields | outside caller | tests |
|---|---|---|---|---|---|---|
| `new` | 339-370 | construct; spawns nvim via `BackendState::from_settings` | F (`Rect::default`, view), N | all | editor.rs:148, panel_set.rs:770 | `make_editor` (95 calls), `make_vim_editor` |
| `set_vault` | 376-384 | builds `AutocompleteController(VaultSuggestions)` | P | autocomplete, autocomplete_vault | editor.rs:149 | – |
| `ensure_autocomplete_for_textarea` | 390-407 | re-arm after nvim fallback | P (exists only for N) | | – | – |
| `text` | 516-521 | `ropetext::Text` clone | P,N | backend | none in prod (grep) | – |
| `view_snapshot` | 541-543 | atomic snapshot | P,N | backend, revs | editor.rs tests only (4103,4123) | yes |
| `cursor_pos` | 548-550 | status-bar ln/col | P,N | backend | editor.rs:2631 | |
| `set_search_needles` | 555-562 | needles + arm | P | search_needles, revs | editor.rs:414 | yes |
| `open_note` | 570-577 | reload-or-switch | P | note | editor.rs:410 | yes |
| `renamed_to` | 582-584 | | P | note | editor.rs:688 | |
| `set_text` | 597-606 | reload same note | P,N | revs, backend | editor.rs:689,1727 (+many tests) | many |
| `load` | 610-643 | replace the buffer, reset state | P,N; calls `view.note_bulk_edit` | drag_origin, backend, revs, search, selection, view | – | |
| `get_text` | 645-647 | | P,N | backend | editor.rs:552,589; panel_set.rs:531 | many |
| `content_revision` | 655-657 | | P | revs | editor.rs:590; panel_set.rs:527 | |
| `mark_saved_at_revision` | 668-679 | async save completion | P,N | revs, backend | editor.rs:1750 | |
| `mark_saved` | 688-703 | sync save | P,N | revs, backend | editor.rs:562,690,1728 | |
| `is_dirty` | 748-753 | | P,N | backend, revs | editor.rs:551,586,1396,1715,2657; panel_set.rs:735 | |
| `bump_content` | 1182-1184 | `revs.bump()` | P | revs | – | |
| `maybe_recover_from_dead_nvim` | 1187-1194 | fall back to textarea | N | backend | – | – |

### Typing-run, undo, selection and visual sync (all P)
| fn | lines | notes |
|---|---|---|
| `interrupt_typing` | 721-729 | `view.clear_visual_goal()` + `run.end()` (view seam) |
| `sync_insert_session` | 737-746 | |
| `sync_highlight` | 898-905 | |
| `extend_visual_selection_inclusive` | 939-945 | |
| `after_edit` | 1351-1355 | |
| `apply_edit_outcome` | 1367-1381 | `view.note_bulk_edit` / `view.note_damage` (view seam) |
| `undo_grouped` / `redo_grouped` | 1385-1400 | |

### Queries used by the screen and router
| fn | lines | touches | outside |
|---|---|---|---|
| `space_leads` | 763-765 | P | editor.rs:787 (into `InputCtx`) |
| `mouse_drives_cursor` | 774-776 | P (false on nvim) | panel_set.rs:597 |
| `covers` | 787-790 | **F** (`self.rect.contains(ratatui Position)`) | panel_set.rs:598 |
| `claim` | 796-804 | P | editor.rs:788 (into `InputCtx`) |
| `follow_target_at_cursor` | 808-851 | P,N | editor.rs:2086, 2620 |
| `hint_shortcuts` (Component) | 2223-2283 | P apart from `KeyBindings` lookups; mode label from backend | panel_set.rs:546 via `editor_area()` |

### Clipboard, paste and images
| fn | lines | touches | effect | outside |
|---|---|---|---|---|
| `copy_selection_to_clipboard` | 858-889 | C (via `components::yank`), T `FlashMessage("nothing to copy")` | arboard `set_text` + flash | – |
| `paste_from_clipboard` | 910-929 | C (`components::with_clipboard(get_text)`), T Flash ×3 | arboard read | – |
| `paste_text` (pub) | 955-1004 | P, N (`nvim.paste(text, tx)`) | routes into the find bar if open | editor.rs:884 (bracketed paste / `EditorIntent::EditorPaste`) |
| `insert_at_cursor` (pub) | 1010-1030 | P, N | | editor.rs:1806 (`AppMessage::InsertAtCursor`) |
| `take_clipboard_image` (pub) | 1041-1048 | C (`get_image`) | read-only probe | editor.rs:221 (`try_paste_image`, which encodes and saves through the vault on the screen) |
| `take_selection_for_external_paste` (pub) | 1058-1076 | P | | internal + tests only |

arboard is used only through `components::with_clipboard` / `components::yank`: mod.rs:862, 888, 911, 1042, 1843,
1847. It is **not terminal-bound**: eframe itself uses arboard. Image saving already goes through the screen and
`kimun_core` (editor.rs:205+), and the editor never touches the filesystem. See §4.

### Text edits and actions (all P)
`wrap_selection` 1082-1098; `apply_text_action` 1103-1120 (editor.rs:1047); `smart_enter` 1125-1134 (pub,
internal only); `jump_to_row` 1138-1145 (editor.rs:1635); `indent_lines` 1151-1168 (pub, internal only).

### Find and replace
| fn | lines | touches | outside |
|---|---|---|---|
| `open_or_advance_search` | 1220-1235 | P | editor.rs:1037 |
| `open_replace` | 1239-1250 | P | editor.rs:1042 |
| `search_repeat` | 1254-1265 | P (structural `let BackendState::Textarea`) | – |
| `dispatch_bar` | 1269-1292 | P (structural) | – |
| `dispatch_to_find_bar` | 1295-1297 | **K** | – |
| `replace_preview` (cfg test) | 1302-1306 | P | 3 tests |

### Autocomplete sync
| fn | lines | touches | outside |
|---|---|---|---|
| `autocomplete_host_snapshot` | 416-422 | P, `#[allow(dead_code)]` | – |
| `poll_autocomplete` | 426-430 | P (render-time drain) | – |
| `textarea_cursor` | 435-438 | P | – |
| `refresh_autocomplete_if_open` | 440-459 | P | – |
| `sync_autocomplete` | 464-508 | P | – |
| `close_autocomplete` | 1311-1315 | P | panel_set.rs:353, 423, 458 |
| `set_redraw_tx` | 1321-1323 | T (bind) | editor.rs:416 |
| `bind_autocomplete_redraw` | 1333-1344 | T | – |
| `apply_popup_outcome` | 1610-1623 | P (`apply_accept_to_textarea`) | – |

### Input
| fn | lines | touches |
|---|---|---|
| `handle_nvim_key` | 1200-1215 | K, N, T |
| `handle_textarea_key` | 1403-1605 | **K** throughout (`key.modifiers == KeyModifiers::CONTROL`, `KeyCode::Char`, `KeyCode::Tab/BackTab/Enter`). Plain-keys and typing-run already convert via `keys::crossterm_input::key_input` (1417, 1548) |
| `handle_mouse` | 1626-1731 | **M**, F (`self.rect`, screen→local `mouse.row - r.y`) |
| `Component::handle_input` | 1739-1940 | K, M, `InputEvent`, `EventState` |

### Render
`Component::render` 1942-2221: F everywhere. It mixes in non-paint logic:
- find-bar row split and `self.rect` store (1947-1970);
- nvim `frame_sync` (1982-1985);
- **async drains** (1992-2000);
- overlay assembly, logic that could move (2012-2088);
- `revs.adopt` (2023);
- needles staleness (2046-2050, duplicated 2162-2165);
- **spawning** `full_parse_task` (2097-2124) and `layout_task` (2129-2145);
- cursor shape from `modal_is_insert` (2151-2155);
- the empty-note tip (2170-2191, uses key_bindings);
- find bar paint (2192-2194);
- `poll_autocomplete` + popup anchor + `autocomplete::render` (2203-2220).

**View seam: methods mod.rs calls on `self.view`.** Logic-relevant: `move_cursor_visually` (view.rs:627),
`click_at_screen` (1811), `scroll_by` (1088), `follow_cursor` (1098), `clear_visual_goal` (612), `note_damage`
(671), `note_bulk_edit` (682), `last_cursor_screen` (field, 180). Frame pipeline: `update(&snap, Rect)` (686, takes
a ratatui Rect but only uses its size), `set_needles` (600), `set_overlays` (534), `take_pending_full_parse` (427),
`take_pending_full_layout` (466), `install_full_parse` (446), `install_full_layout` (488). Paint: `render` (1468).

---

## 3. INPUT PRECEDENCE (as coded)

### Key: `handle_input` (1743-1889)
0. `maybe_recover_from_dead_nvim` + `bind_autocomplete_redraw(tx)` (1740-1741). Every event.
1. `view.follow_cursor()` (1748).
2. **Autocomplete popup**, if open: `controller.handle_key(*key /* KeyEvent */, &host)` → `apply_popup_outcome`
   (1756-1769). **Raw crossterm KeyEvent** (popup.rs `handle_key(state, KeyEvent)`).
3. **Find bar**: `dispatch_to_find_bar(key)` → `FindBar::handle_key(&KeyEvent, buf)` → `SingleLineInput::handle_key(&KeyEvent)`
   (1774-1780). The bar consumes every key, including keys that have no `KeyInput`. **Raw KeyEvent.**
   Note: the popup is consulted *before* the bar, but the two cannot coexist (opening the bar closes the popup, 1233).
4. **Vim engine**: `key_input(key)` → `backend.vim_handle_key(&KeyInput)` (1787-1865). It already uses **KeyInput**.
   Host actions: OpenPalette (T `ExecuteLeaderAction(Palette)`), OpenSearch, SearchNext/Prev, ClipboardCopy/Cut
   (C+T via `yank`), ClipboardPaste (C+T). PassThrough falls through.
5. **Nvim**: `handle_nvim_key(key, tx)` (1866). Raw KeyEvent → `key_event_to_nvim_string`.
6. **Direct path** `handle_textarea_key` (1881), wrapped by the autocomplete sync/refresh diff (1879-1887):
   a. typing-run stroke classification, `key_input` → `plain_keys::operation` (1417-1431). KeyInput.
   b. **Clipboard chords** Ctrl+C / Ctrl+V / Ctrl+X, exact `modifiers == CONTROL` (1434-1465). **KeyEvent.**
   c. **Undo/redo** Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z (`Char('Z')`) (1471-1487). **KeyEvent.**
   d. **Tab / Shift+Tab / BackTab** → `indent_lines` (1500-1512). **KeyEvent.**
   e. **Enter** (no mods) → `smart_enter` (1513-1515). **KeyEvent.**
   f. **Auto-surround**: `Char(c)` with mods ⊆ SHIFT and `surround_pair(c)` → `wrap_selection` (1523-1529). **KeyEvent.**
   g. `sync_insert_session` (1536).
   h. **plain_keys** `key_input` → `operation` → ↑/↓ via `view.move_cursor_visually`, else `plain_keys::apply`
      (1547-1600). KeyInput.
   i. Declined keys → `Consumed` with no edit (1604).
- Text actions (bold, italic, strike) are **not** in this path. They arrive as `EditorOp::ApplyText` from the
  screen's keymap (editor.rs:1045-1048) → `apply_text_action`. Same for Find (`EditorOp::FindInBuffer`).
- `KeyEventKind` is never consulted in mod.rs (filtering happens upstream). Ambiguous where: not inventoried.

All of b–f map 1:1 to `KeyInput` (`Key::Char`, `Key::Tab`, `Key::BackTab`, `Key::Enter`, `Mods{ctrl,shift,alt}`).
One behaviour difference to guard: `modifiers == KeyModifiers::CONTROL` (exact) maps to `mods == Mods::CTRL`.
`key_input` returns `None` for META/HYPER and for unknown keys, so stages 2, 3 and 5 currently see keys that a
KeyInput-based path would not. The wrapper must keep "the find bar consumes everything" by returning
`Consumed` when `claim()==FindBar` and `key_input(key)` is None.

### Mouse: `handle_input` (1890-1935) → `handle_mouse` (1626-1731)
1. Popup first: `controller.handle_mouse(&MouseEvent, &host)` (1894-1906). Hit-tests `state.rows_rect: Rect`. **MouseEvent.**
2. `handle_mouse`:
   - `covers(column,row)` against `self.rect` (1631);
   - `interrupt_typing`;
   - **Right-down without a selection** → `wants_context_menu = true` (1644-1649). Backend-independent, works on nvim too;
   - nvim → NotConsumed;
   - right-down with a selection → copy (C+T);
   - **Drag**: `view.click_at_screen(row - r.y, col - r.x)` → `backend.select_dragged(origin,pos)` (vim);
     no origin under vim → Consumed;
   - **Up**: clear `drag_origin`;
   - **Down(any)**: follow_cursor, cancel_selection, click_at_screen, jump_to, start_selection, set drag_origin;
   - **Drag** (plain): jump_to;
   - **ScrollUp/Down**: `view.scroll_by(±1)`, closing the popup if it scrolled.
3. Post: autocomplete sync/refresh diff; **Left-down** → `backend.sync_mouse_selection(false)`; `sync_highlight`.
- Double-click / follow-link is **not** here. `app_screen::click_run` classifies `EditorIntent::FollowLink`
  (comment 1918-1923).
- `InputEvent::Paste` → NotConsumed (1938). The screen intercepts it (editor.rs:877-886) and calls `paste_text`.

### Proposed neutral vocabulary (logic::input)
```rust
pub enum PointerKind { Down(Button), Drag(Button), Up(Button), ScrollUp, ScrollDown, Moved }
pub enum Button { Left, Right, Middle }
pub struct PointerInput { pub kind: PointerKind, pub col: u16, pub row: u16 /* relative to the text area */, pub mods: Mods }
```
- Coordinates are **cells relative to the text area**. The renderer subtracts its own origin (TUI: `self.rect`;
  GUI: `(pos - rect.min) / cell_size`). `covers()` stays a renderer question.
- Double-click is **not** a pointer kind. The screen's `click_run` classifies it today, so keep it there.
- The popup hit-test needs a neutral rect: `rows_rect` → `logic` `CellRect{x,y,w,h}` set by the renderer.
- Keys: the existing `KeyInput`. Add an `Editor::handle_paste(&str)` entry (it already exists as `paste_text`).

---

## 4. EFFECTS

| side effect | where | variant / API |
|---|---|---|
| `AppTx` send | 882, 914, 919, 928 | `AppMessage::FlashMessage` ("nothing to copy", "clipboard is empty", "clipboard: {e}", "pasted") |
| `AppTx` send | 1825 | `AppMessage::ExecuteLeaderAction(LeaderAction::Palette)` (vim `:`) |
| `AppTx` send (via `yank`) | 862, 888, 1843, 1847 | `FlashMessage("copied"/"cut"/"clipboard: …")` |
| `AppTx` send from spawned tasks | 2121, 2142 | `AppMessage::Redraw` (via `redraw_tx`) |
| autocomplete redraw | 1341 | `redraw_callback(tx)` → `Redraw` (from the controller's query task, controller.rs:559) |
| nvim | nvim_host.rs:160,162; backend.rs:573-753 | `Autosave`, `FocusSidebar`, `Redraw`. NVIM-ONLY |
| arboard write | `components::yank` (862, 888, 1843, 1847) | `set_text` |
| arboard read | 911 (`get_text`), 1042 (`get_image`) | |
| tokio spawn | 2115 `full_parse_task.spawn`; 2132 `layout_task.spawn`; autocomplete `in_flight.spawn` (controller.rs:495); nvim tasks | |
| timers | none in mod.rs. `std::time::Instant::now()` for typing-run continuation (1574), autocomplete debounce 80ms (controller) | |
| filesystem | **none in the editor**. Image paste encode/save is in `EditorScreen::try_paste_image` (editor.rs:205+) via the vault | |
| host request flag | `wants_context_menu` (1647) | polled by editor.rs:967 → `FileOp::ShowMenu` |

**Proposed design (minimal):**
- Keep `&AppTx` as the parameter for message sends. It is terminal-free and ADR-0049 says the channel and
  vocabulary are shared. The logic Editor sends `FlashMessage` / `ExecuteLeaderAction` itself, unchanged.
- **Clipboard**: move `with_clipboard` + `yank` (components/mod.rs:81-125) into a terminal-free module
  (`logic::clipboard` or `util::clipboard`). arboard is allowed by the check script, and the GUI can use the same
  arboard. Optional for testability: `trait ClipboardPort { fn get_text(&mut self)->Result<String,String>;
  fn set_text(&mut self,String)->Result<(),String>; fn get_image(..) }` injected as `Box<dyn ClipboardPort>`, with
  a default arboard impl. GUI caveat: egui turns Ctrl+V into `Event::Paste(text)` (and Ctrl+C/X into Copy/Cut
  events), so the GUI renderer maps those onto `paste_text` / a copy command rather than sending the raw chord.
  This matches ADR-0049 §7.
- **Host requests** go in a small drained queue, not a pub bool: `pub enum EditorRequest { ContextMenu }`, with
  `Editor::take_requests() -> Vec<EditorRequest>` replacing `wants_context_menu`. Only editor.rs:967-969 and
  ~3 tests change. If other requests show up (e.g. `OpenPalette` instead of a tx send), they join this enum.
- **Async completion**: the `Notifier` from §1.
- Tests affected: only the right-click tests that read `wants_context_menu`. The clipboard tests already go through
  the real arboard (headless-tolerant, they assert a Flash arrives either way), and moving the helper keeps that.

---

## 5. find_bar.rs (663 lines, no tests of its own)

| part | lines | class |
|---|---|---|
| imports | 13-18 ratatui (Frame, crossterm event, Rect, Style/Modifier, Line/Span, Paragraph); 21 `SingleLineInput`; 24 `Theme` | 5 render imports + 1 input import (14) |
| `KeyOutcome` | 26-31 | LOGIC |
| `BarOverlay` | 33-40 | LOGIC |
| `Default for FindBar` | 42-46 | LOGIC |
| `BarFocus` | 50-54 | LOGIC |
| `FindBar` struct | 56-81 | LOGIC, but fields `input`/`replace` are `SingleLineInput` (TUI-bound type) |
| `new`, `reveal_replace`, `paste`, `after_history_step`, `overlay`, `current_match`, `pattern`, `is_replacing`, `replacement`, `focused_input_mut` | 83-191 | LOGIC |
| `SearchStatus` + `from_found` | 193-204 | LOGIC (rendered as a status) |
| prompt/hint consts | 206-211 | RENDER strings |
| `render_bar_row`, `render_tail` | 215-253 | RENDER |
| `rows()` | 258-260 | LOGIC (1 or 2; the component uses it for layout) |
| `render` | 262-332 | RENDER (4 `to_ratatui` mentions 264-268) |
| `refresh_pattern`, `advance`, `plan_replace_current`, `replace_current`, `replace_all`, `replace_all_key`, `refresh_match_count`, `preview`, `highlight_current_match` | 334-568 | LOGIC (RopeBuffer + `logic::editor::find_replace`) |
| `handle_key(&KeyEvent, buf)` | 577-662 | LOGIC with an INPUT type: KeyCode::Tab, Ctrl+A, Ctrl+Z/Y/Shift-Z, then `SingleLineInput::handle_key(KeyEvent)` |

The 10 ratatui-mention lines: 9 rendering (13,15-18,264,265,267,268) and 1 input (14).

**Blocker: `SingleLineInput`** (components/single_line_input.rs, 540 lines, 13 users). Its editing state and
`handle_key(&KeyEvent)` (145-~200) are logic. `render`/`render_line` (205-240) are paint. Recommended: add a
terminal-free `logic::line_input::LineInput` (state + `handle_key(KeyInput) -> InputOutcome`). Keep
`SingleLineInput` as a TUI wrapper that converts `KeyEvent` via `key_input` and owns render, so the other 12
users do not change. Then `logic::editor::find_bar::FindBar` holds `LineInput`, `handle_key(KeyInput, buf)`, and
the renderer `components/text_editor/find_bar_view.rs` paints from `&FindBar` (needs read access to the input
value, cursor and status).

---

## 6. backend.rs / BackendState, and carving the Editor

- `BackendState` (backend.rs:122-433) is an enum per ADR-0009. Inherent methods: `is_textarea`, `is_vim`,
  `as_textarea(_mut)`, `as_textarea_parts_mut`, `as_nvim`, `text`, `cursor`, `recover_from_dead_nvim`, plus vim-only
  delegations (`sync_mouse_selection`, `visual_range`, `selection_as_shown`, `visual_is_empty`, `copy_visual`,
  `select_dragged`, `adopt_host_selection`, `conclude_visual`, `space_leads`, `is_visual_line`,
  `reset_input_state`, `vim_handle_key`, `pending_input_hint`, `mode_label`, `modal_is_insert`), and `from_settings`.
- `TextareaBackend` + `InputInterpreter` (76-115) are **terminal-free** and could move to logic now. The only
  ratatui/crossterm in backend.rs is nvim (`NvimBackend::handle_key(&KeyEvent)` 732, `nvim_rpc`).
- Usage in mod.rs production (whitespace-normalised count): 59 `self.backend.*` calls. `as_textarea_mut` 14,
  `is_textarea` 6, `as_textarea` 6, `as_nvim` 4, `as_textarea_parts_mut` 4, `modal_is_insert` 3,
  `sync_mouse_selection` 3, `selection_as_shown` 2, `conclude_visual` 2, and 1 each of 14 others. There are
  **18 structural `BackendState::` mentions** (10 Textarea, 8 Nvim): match sites 30/34, 517, 613, 749, 809, 966,
  978, 1255, 1273, 1975. There is **no `is_nvim`**. The nvim test is `matches!(…, BackendState::Nvim(_))` at 1011.
- Nvim-specific code in mod.rs: 34-47, 519, 600-602, 617-619, 676-678, 692-694, 751, 815-820, 994-997, 1011-1014,
  1187-1194, 1200-1215, 1866-1868, 1982-1985, plus `ensure_autocomplete_for_textarea` and `autocomplete_vault`.
  About 80 lines in total.

**Cleanest carve (ADR-0009-consistent: still an enum with inherent methods, no trait):**
```rust
// logic::editor::Editor  — textarea (plain|vim) only
pub struct Editor { buf: TextareaBackend, note, drag_origin, revs, selection, search: Option<FindBar>,
                    autocomplete: Option<AutocompleteController>, last_insert_session, search_needles,
                    requests: Vec<EditorRequest>, viewmodel: <view-model from other agent>, jobs: BackgroundJobs }
// tui components/text_editor
enum EditorEngine { Logic(Editor), Nvim(NvimSession) }       // NvimSession = NvimBackend + NvimHost + revs + note + needles
pub struct TextEditorComponent { engine: EditorEngine, painter: <TUI half of MarkdownEditorView>, rect: Rect, key_bindings }
```
- Each pub method in §2 becomes a two-arm delegation (`Logic(e) => e.foo()`, `Nvim(n) => …`). Most nvim arms are
  `None`/no-op, because nearly every textarea-only method early-returns on nvim today.
- Nvim death recovery becomes `EditorEngine::Nvim(n) if n.is_dead() => Logic(Editor::from_text(n.text(), carry
  note/needles/revs, vault))`.
- Inside `Editor`, every `as_textarea()?` / `let Some(ta) = … else return` guard disappears. That is ~30 guard
  sites deleted, which is the real simplification.
- Wrinkle: `revs`, `note` and `search_needles` exist in both arms (duplicated, small). The view is shared by both
  backends (nvim renders through the same `MarkdownEditorView` with `EditorSnapshot::owned`). So the nvim arm needs
  the same view model, and the view model **cannot** live solely inside `Editor` unless `NvimSession` owns its own
  copy. Alternative: keep the view model on the component and pass `&mut ViewModel` into the `Editor` methods that
  need it (input, mouse, `apply_edit_outcome`, `interrupt_typing`). Choosing between those two is **ambiguous**
  until the view split is fixed. Lean: the component owns it and `Editor` takes `&mut impl EditorLayout`. A small
  trait or concrete type exposing `move_cursor_visually`, `click_at`, `scroll_by`, `follow_cursor`,
  `clear_visual_goal`, `note_damage`, `note_bulk_edit`, `cursor_screen()` keeps the GUI free to supply its own
  layout owner.

---

## 7. TESTS (mod.rs 2287-5745)

- **169 tests** (1 `#[tokio::test]`: `clicking_an_autocomplete_suggestion_inserts_it` 2306). 52 tests never call
  `handle_input`/`render`/the press helpers (pure helpers, `set_text`/dirty, direct API).
- Fixtures: `make_editor()` (2292, 95 calls; `KeyBindings::empty()` + default settings → plain), `make_vim_editor()`
  (~5240, settings `EditorBackendSetting::Vim`; 59 tests are vim), `rendered_vim_editor(text)` (renders 30×4 to set
  `rect`/layout), `dummy_tx()` (98 tests), `get_ta(&mut editor)` (2360; structural `BackendState::Textarea`; 45
  tests, 75 calls).
- Drive helpers: `send_char`, `key(code,mods)` (crossterm KeyEvent), `press(&mut editor, "keys")`, `type_out`,
  `mouse(kind, col)` (crossterm MouseEvent), `test_support::mouse_down_at`.
- Style counts (tests containing ≥1): handle_input 85; raw crossterm `KeyCode`/`KeyEvent` 87; press/type_out/send_char
  42; mouse 10; render/TestBackend 17; **assert rendered cells** 7 (`term.backend().buffer()`, `top_row`);
  direct `handle_textarea_key` 4; `replace_preview` 3; `wants_context_menu` few; FlashMessage via rx 1.
- Private-field access: 91 tests. `get_ta(` 75 calls, `editor.selection` 30, `editor.search` 26 (asserting
  `FindBar` internals: `match_count`, `armed_empty`, `focus`, `input.value()`, `current_match()`), `editor.backend`
  11, `editor.rect` 2, `ed.revs` 2, `editor.autocomplete` 1 (sets a fake controller).
- No nvim tests in mod.rs (nvim_host.rs has its own 10 classifier tests, which stay TUI).

**Mechanical change estimate under §8:**
- Steps 1-2 (neutral input at the edge, clipboard move): ~0 tests (the wrapper keeps `handle_input(InputEvent)`),
  plus the 4 `handle_textarea_key` callers and the right-click/context-menu tests (~3).
- Step 5 (Editor carve): the `get_ta` helper body (1 site) and the `make_*` fixtures. ~70 field-access lines
  (`editor.selection`/`search`/`backend`/`rect`/`revs`) become accessors such as `editor.logic().selection()`. A
  `#[cfg(test)]` accessor set on the component keeps the edits mechanical. Roughly **60-90 tests touched, all by
  search-and-replace**. The 17 render tests and 7 cell-asserting tests stay TUI and change only if render's
  signature does.
- Optional: move the ~52 pure tests and the find-bar-internal tests next to the logic types (`logic/editor/*`) once
  `Editor` exists. Not required for green.

---

## 8. PROPOSAL (ordered, each step green, TUI behaviour unchanged)

1. **Neutral input inside the component.**
   - Convert at the top of `handle_input` with `key_input(key)`.
   - Rewrite `handle_textarea_key` 1434-1529 on `KeyInput`.
   - Add `LineInput` (logic) under `SingleLineInput` (TUI shim) and make `FindBar::handle_key` take `KeyInput`.
   - Add `logic::input::{PointerInput, PointerKind, Button}` and convert `MouseEvent` → `PointerInput` (relative to
     `self.rect`) at the edge. `handle_mouse` takes `PointerInput`.
   - Popup: `popup::handle_key`/`handle_mouse` decision logic on `KeyInput`/`PointerInput`; `rows_rect` → neutral
     `CellRect`.
   - Guard: unmapped keys (`key_input`=None) with the find bar open still return Consumed.
   - Tests: 4 `handle_textarea_key` callers.
2. **Clipboard and host requests.** Move `with_clipboard`/`yank` to `logic::clipboard` (keep the `components::`
   re-export for other users). Replace `pub wants_context_menu` with `EditorRequest::ContextMenu` + `take_requests()`.
   Introduce `Notifier` and `set_notifier`, replacing `set_redraw_tx`/`bind_autocomplete_redraw`/`redraw_tx`. The TUI
   passes `redraw_callback(tx)`.
3. **Move the autocomplete core to logic.**
   - `components/autocomplete/{controller,state,trigger,host}.rs` → `logic::autocomplete`, with popup key/mouse
     decisions as pure fns on KeyInput/PointerInput.
   - `popup::render` stays in components.
   - `SuggestionSource` + `SuggestionItem` + `VaultSuggestions` move out of `search_list/seams.rs` (which imports
     `ListItem`/`Theme`) into `logic::suggestions`, with re-exports for the search box.
   - `autocomplete_glue::apply_accept_to_textarea` → logic. `cursor_screen_pos` is dead code apart from its tests.
4. **Split find_bar.rs**: logic `logic::editor::find_bar` (lines 26-204, 258-260, 334-662) and a TUI
   `find_bar_view.rs` (206-332). Requires `LineInput` from step 1.
5. **Move `TextareaBackend`/`InputInterpreter` to logic and carve `logic::editor::Editor`** (needs the view-model
   decision from the other agent).
   - Move every textarea-only method of §2 into `Editor`, taking `&AppTx`, `&mut <layout/view-model>`, `KeyInput`,
     `PointerInput`.
   - Introduce `EditorEngine { Logic(Editor), Nvim(NvimSession) }` in the TUI.
   - `TextEditorComponent` keeps `rect`, `key_bindings`, the painter, render, `covers`, `hint_shortcuts` (the
     mode-label part could become `Editor::mode_label()`), and nvim.
   - Update the test fixtures and accessors (§7).
6. **Move render-time logic out of `render`.** Overlay assembly (2012-2088), needles staleness, the `revs.adopt`
   nvim arm, and the background parse/layout spawn and drain (`BackgroundJobs`) become an `Editor::prepare_frame(width,
   height) -> FrameModel` (or whatever the view agent names it). `render` keeps only painting. This step is where the
   GUI renderer gets a ready-to-paint model.

**Risks and hard parts**
- **The view model is the critical path.** Logic needs layout (↑/↓ by drawn line, click mapping, scroll) and parse
  invalidation. Until the view split defines a terminal-free layout/viewport owner, step 5 cannot finish. The
  `update(&snap, Rect)` signature (view.rs:686) needs only `(width, height)`.
- **`render` currently has side effects that logic relies on.** It sets `self.rect`, adopts nvim revisions (2023),
  clears stale needles, spawns background jobs, polls autocomplete results, and re-anchors the popup. Several tests
  render only to get `rect`/layout populated (`rendered_vim_editor`). A logic Editor without a frame will see an
  unlaid-out view, and ↑/↓ falls back to logical movement (1593 comment). That fallback works, but GUI parity
  depends on calling `prepare_frame` before input.
- **Autocomplete move ripples into the search box** (the other `AutocompleteHost` user) and into `search_list`. It is
  the largest file move (controller.rs 67k, trigger.rs 36k).
- **`SingleLineInput`** has 13 users. The shim approach avoids touching them, but the `KeyEvent`→`KeyInput` change
  alters handling of META/HYPER keys (they become None). The shim should forward those unchanged.
- **Borrow-splitting idioms** (free fns `snapshot_from_backend`, `build_editor_host_snapshot`) exist because
  `backend`, `autocomplete` and `view` are sibling fields. If the view model leaves `Editor`, methods that need both
  get an extra parameter, not a borrow fight.
- **The clipboard paste flow on vim `ClipboardPaste`** (1854-1860) depends on synchronous read-then-paste with the
  selection kept live. A request/response effect would break that atomicity. Prefer a synchronous clipboard port.
- **Empty-note tip** (2170-2191) needs `KeyBindings` → stays TUI (GUI: its own string).
- Cannot move without redesign: nothing absolutely. The nvim arm stays TUI by design. `covers` stays a renderer
  query. Ambiguous: where `revs`/`note`/`needles` live for nvim (duplicate them in `NvimSession` vs keep them on the
  component).
