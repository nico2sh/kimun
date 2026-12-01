# GUI Note Menu Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One pointer-anchored note menu in the GUI that holds the note actions and the layout actions, opened by a right-click in a group, a small button, or the F2 chord.

**Architecture:** The modal `FileOpsMenu` becomes `NoteMenu`, a view that the workspace draws as a deferred, anchored overlay at a point, not as a modal. The items come from one pure function of a small context value, so the rules for hidden items are testable without a window. Every entry point passes a group and a point. The menu makes that group active, then runs the same workspace methods that the chords run.

**Tech Stack:** Rust, GPUI through gpui-kit (`anchored`, `deferred`, `Kbd`, `keymap::chord_label`), crate `kimun-gui` under `gui/`.

**Spec:** CONTEXT.md entry "Note menu" (decided in the grill of 2026-11-13). ADR-0058 for tabs and groups. No new ADR.

## Global Constraints

- The menu lists, in order: Properties…, Rename…, Move…, Delete… (letters p, r, m, d, unchanged), a divider, Split right, Split down, New tab, Close group, Close tab (no letters, each shows its chord as a hint with `keymap::chord_label`).
- Items that cannot act are hidden, never grayed out. An empty group shows only layout actions. Close group needs two or more groups in the tab. Close tab needs two or more tabs. Split right, Split down and New tab always show.
- Properties is always included. The `with_properties` flag and `FileOpKind::menu` are removed.
- A right-click acts on the clicked group and makes it active first. The small button acts on its own group. The F2 chord acts on the active group.
- The F2 chord with an empty active group still opens the menu (layout actions only). It no longer flashes `NO_NOTE`.
- The right-click with a selection keeps copying and opens nothing. This is the editor's current behavior and does not change.
- Up and Down move the selection, Enter picks, Escape or a click outside dismisses. Dismissing returns the keyboard to where it was.
- The menu is refused while a modal is open.
- The FILES row menu (`files.rs` `with_file_menu`, built on the kit's `PopupMenuItem`) is out of scope and stays as it is.
- GUI adoption is zero: rebinding is free, but this plan rebinds nothing.
- Never hardcode `.md` or `/`. Use `VaultPath` and the existing core functions. The GUI does no filesystem work for this feature.

## Review Focus

- A right-click on a group that is not active: the menu must act on the clicked group, and Delete must name that group's note, not the active one's.
- A pick of Close group or Close tab with unsaved text: it must go through the existing flush path (`close_editor_group`, `close_tab`) and never drop text.
- A menu open while the note is renamed, moved or deleted from outside (a file list action in another slot): the menu must close, not act on a stale path.
- The menu near the right or bottom window edge: it must stay inside the window.
- The menu open when the group closes by a chord, or when a drag starts: the menu must close.

---

### Task 1: The menu model and the `NoteMenu` view

**Files:**
- Create: `gui/src/workspace/note_menu.rs`
- Modify: `gui/src/workspace/file_dialogs.rs` (remove `FileOpsMenu`, `MENU`, `FileOpKind::menu`; keep `FileOpKind` and `menu_item_id`), `gui/src/workspace.rs` (module declaration)
- Test: `gui/src/workspace/note_menu_tests.rs`

**Interfaces:**
- Produces: `pub(crate) enum MenuItem { Note(FileOpKind), SplitRight, SplitDown, NewTab, CloseGroup, CloseTab }`
- Produces: `pub(crate) struct MenuContext { pub has_note: bool, pub groups_in_tab: usize, pub tabs: usize }`
- Produces: `pub(crate) fn menu_items(ctx: &MenuContext) -> Vec<MenuItem>`, with `None`-style dividers expressed as the boundary between the last `Note` item and the first layout item (the view draws the divider when both kinds are present).
- Produces: `pub(crate) fn menu_item_element_id(item: MenuItem) -> &'static str` (`note-menu-rename`, `note-menu-split-right`, and so on) and `pub(crate) const NOTE_MENU_ID: &str = "note-menu"`.
- Produces: `NoteMenu` view: `NoteMenu::new(group: GroupId, target: Option<VaultPath>, ctx: MenuContext, workspace: WeakEntity<Workspace>, cx) -> Self`. It emits `NoteMenuEvent::{Picked(MenuItem), Dismissed}` and does not call the workspace itself.
- Consumes: `FileOpKind`, `keymap::chord_label(cx, &ActionShortcuts::X)`, `Kbd`, `theme::*`, `input::key_down_input`.

- [ ] **Step 1: Write the failing tests** in `note_menu_tests.rs`: `an_empty_group_shows_only_layout_actions`, `close_group_needs_two_groups`, `close_tab_needs_two_tabs`, `a_single_note_in_one_tab_shows_note_actions_split_right_split_down_new_tab` (exact vectors from `menu_items`), and `the_note_actions_keep_their_letters` (p, r, m, d map to Properties, Rename, Move, Delete through the view's key handler, emitting `Picked`).
- [ ] **Step 2: Run** `cargo test -p kimun-gui note_menu` and confirm the tests fail to compile or fail.
- [ ] **Step 3: Implement** `menu_items` and the `NoteMenu` view in `note_menu.rs`. Reuse the row look and the `on_key` handling of the old `FileOpsMenu` (rows with `Kbd` letters, selected background, Delete in the error color). A layout row shows its chord with `keymap::chord_label` in the same `Kbd` slot (a missing chord shows nothing). Letters other than p, r, m, d are swallowed only when the matching item is shown; the menu is not modal, so other keys must not stop propagation beyond that. Remove the old menu code from `file_dialogs.rs`.
- [ ] **Step 4: Run** the tests and confirm they pass.
- [ ] **Step 5: Commit** `feat: the note menu model and view`. The workspace still opens the old path until Task 2, so keep `file_ops.rs` compiling by leaving its call sites on a temporary adapter that Task 2 deletes.

### Task 2: The workspace opens the menu at a point; right-click and chord

**Files:**
- Modify: `gui/src/workspace/file_ops.rs` (`open_file_ops_menu`, `choose_file_op`, `file_ops_chord`), `gui/src/workspace.rs` (render the overlay, `EditorEvent::ContextMenu` handler, close-on-change hooks), `gui/src/editor_view.rs` (`EditorEvent::ContextMenu` carries the pointer position), `gui/src/workspace/group.rs` (the menu state field on `Workspace`)
- Modify: `gui/src/workspace/modal.rs` and every use of `ModalKind::FileOps` (remove the kind)
- Test: `gui/src/workspace/note_menu_tests.rs`; migrate `file_ops_tests.rs` and `properties_tests.rs` (they assert `ModalKind::FileOps`)

**Interfaces:**
- Produces: `Workspace::open_note_menu(&mut self, group: GroupId, at: Point<Pixels>, window, cx)` and `Workspace::close_note_menu(&mut self, window, cx)`.
- Produces: field `note_menu: Option<OpenNoteMenu { view: Entity<NoteMenu>, at: Point<Pixels>, restore: Option<FocusHandle> }>`.
- Produces: `EditorEvent::ContextMenu { at: Point<Pixels> }` (still `Copy`).
- Consumes: Task 1's `NoteMenu`, `MenuContext`, `MenuItem`.

- [ ] **Step 1: Write the failing tests** (names exact):
  - `right_click_in_a_group_opens_the_menu_for_that_group` (two groups, right-click the inactive one: the clicked group becomes active and Rename opens the dialog for its note).
  - `right_click_with_a_selection_copies_and_opens_no_menu`.
  - `f2_opens_the_menu_for_the_active_group_and_an_empty_group_gets_layout_actions_only`.
  - `picking_split_right_splits_the_menu_group` and `picking_new_tab_adds_a_tab` and `picking_close_group_goes_through_the_flush_path` (a dirty note: no text lost).
  - `escape_and_a_click_outside_dismiss_and_return_the_keyboard`.
  - `the_menu_closes_when_its_note_is_renamed_or_its_group_closes`.
  - `the_menu_stays_inside_the_window_at_the_bottom_right_corner`.
- [ ] **Step 2: Run** `cargo test -p kimun-gui note_menu` and confirm the failures.
- [ ] **Step 3: Implement.** `EditorView` already knows the pointer position where it emits `EditorRequest::ContextMenu`; carry it in the event. In `Workspace::render`, when `note_menu` is set, draw it as `deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(...))` at the kit's popup priority, over a full-window transparent layer that dismisses on a click (copy the pattern of `DeferredMenu::build_menu` in gpui-component `menu/context_menu.rs`). On `Picked(item)`: close the menu, make the group active (`focus_group`), then call the method each chord calls: `open_file_dialog(kind, target, ...)` for `Note`, `split_focused` for the splits, `new_tab`, `close_editor_group(group)`, `close_tab(active tab)`. Run the pick through `window.defer` so the keyboard is back where it was before a dialog opens (the pattern of `with_file_menu` in `files.rs`). Close the menu from `note_moved`, `note_deleted`, the group-close path, and drag start. `open_note_menu` is refused while `modal::dialog_open`. `file_ops_chord` calls it with the active group and the top-right corner of that group's bounds (use the group rect the drop zones already track). Remove `ModalKind::FileOps` and migrate the old tests to the new ids and flow.
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and `cargo check -p kimun-gui -p kimun-notes --tests` and confirm they pass.
- [ ] **Step 5: Commit** `feat: the note menu opens at the pointer and consolidates the layout actions`.

### Task 3: The small button

**Files:**
- Modify: `gui/src/workspace/group_header.rs` (button in the header, left of the close button), `gui/src/workspace.rs` or `gui/src/workspace/tab_strip.rs` where a lone group's body renders (the floating corner button)
- Test: `gui/src/workspace/note_menu_tests.rs`

**Interfaces:**
- Produces: `pub(crate) const GROUP_MENU_ID: &str = "group-menu"` (per group through `group_element(GROUP_MENU_ID, at)`) and `pub(crate) const CORNER_MENU_ID: &str = "group-menu-corner"`.
- Consumes: `Workspace::open_note_menu(group, at, ...)` from Task 2.

- [ ] **Step 1: Write the failing tests:** `a_group_header_has_a_menu_button_that_opens_the_menu_for_its_group`; `a_lone_group_shows_a_corner_button_and_a_header_hides_it` (one group: the corner button exists; two groups: only the header buttons); `the_button_click_does_not_activate_a_drag_or_close` (stop propagation like the close button); `the_corner_button_is_dim_until_the_pointer_is_near` (check the hover style, not pixels).
- [ ] **Step 2: Run** and confirm the failures.
- [ ] **Step 3: Implement.** Use the "⋯" label and the `ghost().xsmall()` button style of the slot header's "View actions" button in `tree_view.rs`, with the tooltip "Note menu". The click handler stops propagation and opens the menu at the button's bottom-right, anchored top-right. The corner button is absolutely positioned at the top-right of a lone group, low opacity, full opacity on hover of the group or the button. It must not cover text: reserve no space, and verify against the vim line numbers gutter and the find bar (the find bar sits at the same corner, so shift the button left while the find bar shows, or hide it, and say which in the commit).
- [ ] **Step 4: Run** `cargo test -p kimun-gui` and confirm they pass.
- [ ] **Step 5: Commit** `feat: a small button opens the note menu`.

### Task 4: Docs, glossary, and cleanup

**Files:**
- Modify: `docs/content/using-kimun/desktop-app.md`, `CONTEXT.md` (the "Note menu" entry says the file list has no menu; it has one, so fix that sentence), `gui/src/workspace/keyboard_help.rs` if it lists the F2 menu text
- Test: `cargo test -p kimun-gui` for the help text

- [ ] **Step 1:** Update the desktop-app page: one section on the note menu (the three ways to open it, the item order, what hides) in the page's existing style. Do not mention internals.
- [ ] **Step 2:** In `CONTEXT.md`, replace "The file list has no menu of its own yet." with "The file list keeps its own row menu for Rename, Move and Delete."
- [ ] **Step 3:** Run the full gates the project uses before a push (see the memory note on the seven CI gates), and report each result.
- [ ] **Step 4: Commit** `docs: the note menu`.

## Manual gate after Task 3

The user checks, in the real app: right-click in a lone group and in the inactive group of a split; the button in a header and in the corner; F2 in a note and in an empty group; the menu at the bottom-right edge; Escape returns the keyboard to the editor; Rename from the menu still opens its dialog.
