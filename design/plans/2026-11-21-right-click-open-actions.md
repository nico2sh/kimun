# Right-click open actions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A right-click on a link opens a new Link menu. A right-click on a note, folder, or attachment row gains open, copy, pin, and reveal actions.

**Architecture:** A placement value (`OpenAt`) replaces the `new_tab: bool` that the follow code passes around. The editor reports a right-click on a link as a new event. The workspace shows a Link menu on the same kind of overlay as the Note menu. Every list row menu goes through one shared function and one shared pick handler.

**Tech Stack:** Rust, GPUI with gpui-kit, headless GPUI tests (`TestAppContext`, `window.right_click`).

**Spec:** `design/specs/2026-11-21-right-click-open-actions-design.md`

## Global Constraints

- GUI only. Do not change the TUI, the Note menu items, or what a right-click does with a selection.
- A note is open in at most one group. New tab and split on an open note focus the existing tab or group.
- Items that cannot act are hidden, never grayed out.
- Do not hardcode `.md` or `/`. Use `VaultPath` and the existing core functions. File and path work stays in core.
- Item labels: `Open`, `Open in new tab`, `Open in split right`, `Open in split down`, `Open in default app`, `Open in browser`, `Search for label`, `Copy link`, `Copy label`, `Copy path`, `Pin note`, `Unpin note`, `Reveal in file browser`, `Rename…`, `Move…`, `Delete…`.
- Split right is `TreeAxis::Horizontal` and split down is `TreeAxis::Vertical`, as in the Note menu.
- The user commits. Write no commit steps and do not commit.
- After each task, run that task's tests and the tests of every file the task touched. Report what you ran for each task.

## Review Focus

- A right-click on the first cell, the last cell, or a wrapped second row of a link: the Link menu opens. Pinned by a test in Task 3.
- A pick after the group shows another note: a flash, and nothing opens. Pinned in Task 5.
- A right-click on a link while a modal is open: no menu. Pinned in Task 4.
- A pick on a row whose note was deleted or moved after the menu opened: an error flash, no crash. Pinned in Task 6.
- A split pick while the shown tab is closing: the existing `TAB_CLOSING` flash. Pinned in Task 5.

---

### Task 1: The `OpenAt` placement value

**Files:**
- Modify: `gui/src/workspace/note/open.rs`, `gui/src/workspace/follow.rs`, `gui/src/workspace/create.rs`, `gui/src/workspace/picker.rs`, `gui/src/workspace/facet_group.rs`
- Test: the existing follow, create, and picker tests. Find them with `rtk grep -rln "follow_link_from\|open_link_chooser\|offer_create_opening" gui/src`.

**Interfaces:**
- Produces, in `note/open.rs`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenAt { Here, NewTab, Split(Axis), Externally }

impl Workspace {
    pub(crate) fn open_note_at(&mut self, path: VaultPath, at: OpenAt, cx: &mut Context<Self>);
    pub(crate) fn open_attachment_at(&mut self, path: &VaultPath, at: OpenAt, cx: &mut Context<Self>);
}
```

`Axis` is the type that `open_note_in_split` already takes.
- `follow_link_from`, `followed_in`, `follow_to`, `offer_create_opening`, `open_create_dialog`, `open_link_chooser`, and `PickerKind::Links` take `at: OpenAt` where they take `new_tab: bool` now.

Mapping for a note: `Here` calls `open_note`, `NewTab` calls `open_note_in_new_tab`, `Split(axis)` calls `open_note_in_split`, and `Externally` falls back to `open_note`. Mapping for an attachment: `Here` calls `open_attachment`, `NewTab` and `Split` call `open_attachment_in_new_tab`, and `Externally` hands the file to `self.opener` as `open_externally` does.

- [ ] **Step 1: Write the failing tests** next to the existing follow tests. Each calls `follow_link_from` or the dialog with `OpenAt` and makes sure that the result is right:
  - `following_into_a_split_opens_the_note_in_a_group_beside_the_active_one`
  - `following_into_a_new_tab_focuses_the_tab_of_a_note_that_is_open`
  - `a_missing_link_followed_into_a_split_creates_the_note_and_opens_it_in_the_split`
  - `an_ambiguous_link_followed_into_a_split_opens_the_chosen_note_in_the_split`
  - `following_an_attachment_externally_hands_the_file_to_the_opener`
- [ ] **Step 2: Run them.** Run `cargo test -p kimun-gui follow -- --nocapture`. Expect a compile error because `OpenAt` does not exist.
- [ ] **Step 3: Add `OpenAt`, `open_note_at`, and `open_attachment_at`** in `note/open.rs` with the mapping above.
- [ ] **Step 4: Replace every `new_tab: bool`** in the functions listed under Interfaces. Every old caller passes `OpenAt::NewTab` for `true` and `OpenAt::Here` for `false`. Use `rtk grep -rn "new_tab" gui/src` to find them all.
- [ ] **Step 5: Run the tests.** Run `cargo test -p kimun-gui`. Expect every test to pass, old and new.

### Task 2: Classify a link target

**Files:**
- Modify: `tui/src/logic/follow.rs` (crate `kimun_notes`, next to `resolve`)

**Interfaces:**
- Produces:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetClass { Note, Attachment, Web }

pub fn classify(target: &str, kind: LinkSpanKind) -> TargetClass;
```

`classify` is pure and does no vault lookup. A wikilink is `Note`. A target with a URL scheme is `Web`. An image kind is `Attachment`. A markdown link is `Attachment` unless its path is a note path by the `VaultPath` rule. Then it is `Note`. Reuse the URL test that `resolve` already uses, so the two cannot disagree.

- [ ] **Step 1: Write the failing tests** in `follow.rs`: `a_wikilink_is_a_note`, `a_markdown_link_to_a_note_path_is_a_note`, `a_markdown_link_to_a_pdf_is_an_attachment`, `an_image_is_an_attachment`, `an_https_target_is_web`, `a_mailto_target_is_web`.
- [ ] **Step 2: Run them.** Run `cargo test -p kimun-notes logic::follow`. Expect a compile error.
- [ ] **Step 3: Implement `classify`.** If `resolve` has its own URL test, make it call the same one.
- [ ] **Step 4: Run the tests.** Run `cargo test -p kimun-notes logic::follow`. Expect a pass.

### Task 3: The editor reports a right-click on a link

**Files:**
- Modify: `gui/src/editor_view.rs` (the `EditorEvent` enum near line 123 and `settle`), `gui/src/editor_view/pointer.rs`, `gui/src/editor_view/read_only.rs`
- Test: the editor view tests. Find them with `rtk grep -rln "ReadOnlyFollow" gui/src`.

**Interfaces:**
- Produces: a new variant `EditorEvent::LinkMenu { at: Point<Pixels>, target: FollowTarget }`, and `EditorView::target_under(&mut self, pointer: &PointerInput) -> Option<FollowTarget>`.

`target_under` returns the follow target under the pointer cell. If there is no target, it must leave the caret and selection where they were. Choose the mechanism: a screen-to-buffer mapping on the logic editor, or place the caret and put it back.

Behavior:
- A right press with no selection on a target emits `LinkMenu` and does not queue `EditorRequest::ContextMenu`.
- A right press with no selection on plain text queues `ContextMenu`, as today.
- A right press with a selection copies it and emits no menu event, as today.
- In a read-only editor, a right press on a target emits `LinkMenu`. A right press elsewhere does nothing, as today.

- [ ] **Step 1: Write the failing tests:**
  - `a_right_click_on_a_link_emits_link_menu_with_its_target`
  - `a_right_click_on_a_label_emits_link_menu_with_the_label`
  - `a_right_click_on_the_first_and_last_cell_of_a_link_emits_link_menu`
  - `a_right_click_on_a_wrapped_second_row_of_a_link_emits_link_menu`
  - `a_right_click_on_plain_text_still_requests_the_note_menu`
  - `a_right_click_on_a_link_with_a_selection_copies_and_emits_no_menu`
  - `a_right_click_that_finds_no_link_leaves_the_caret_where_it_was`
  - `a_read_only_right_click_on_a_link_emits_link_menu`
  - `a_read_only_right_click_on_plain_text_emits_nothing`
- [ ] **Step 2: Run them.** Run `cargo test -p kimun-gui editor_view`. Expect a compile error.
- [ ] **Step 3: Add the event variant and `target_under`.** Handle the right press in `pointer.rs` and `read_only.rs` as listed above. Update the module doc of `editor_view.rs`.
- [ ] **Step 4: Run the tests.** Run `cargo test -p kimun-gui editor_view`. Expect a pass, including the old right-click tests.

### Task 4: The Link menu view and its place in the window

**Files:**
- Create: `gui/src/workspace/link_menu.rs`
- Modify: `gui/src/workspace.rs` (a `link_menu` field, the `mod` line, the `on_editor_event` match near line 980, the render call near line 3777), `gui/src/workspace/note_menu.rs` (opening the Note menu closes the Link menu), `gui/src/workspace/modal.rs` and every other place that calls `close_note_menu` or `forget_note_menu` (find them with `rtk grep -rn "note_menu" gui/src/workspace`), `gui/src/workspace/facet/chunks.rs` and `gui/src/workspace/facet_group.rs` (chunk editors report `LinkMenu` to the workspace)
- Test: `gui/src/workspace/link_menu_tests.rs`

**Interfaces:**
- Produces, in `link_menu.rs`:

```rust
pub(crate) const LINK_MENU_ID: &str = "link-menu";
pub(crate) const LINK_MENU_LAYER_ID: &str = "link-menu-layer";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkItem {
    Open, OpenNewTab, OpenSplitRight, OpenSplitDown,
    OpenInBrowser, OpenInDefaultApp, SearchLabel, CopyLink, CopyLabel,
}

pub(crate) struct LinkMenuContext { pub class: Option<TargetClass>, pub facet: bool } // None: a label

pub(crate) fn link_menu_items(ctx: &LinkMenuContext) -> Vec<LinkItem>;
```

Items by class: `Note` gives Open, OpenNewTab, OpenSplitRight, OpenSplitDown, CopyLink. `Attachment` gives Open, OpenNewTab, OpenInDefaultApp, CopyLink. `Web` gives OpenInBrowser, CopyLink. A label gives SearchLabel, CopyLabel. With `facet` true, drop `Open` (my call in the spec).
- `OpenLinkMenu { view, at, group, from: VaultPath, target: FollowTarget, restore, facet }` is the workspace state, as `OpenNoteMenu` is. `from` is the note that holds the link: the group's shown note, or the chunk's source note in a facet view.
- Consumes: `TargetClass` and `classify` (Task 2), `EditorEvent::LinkMenu` (Task 3).

Behavior: the menu is anchored at the pointer, takes the keyboard, and closes on Escape or on a press outside. A modal that is open refuses it. Opening the Link menu closes an open Note menu, and the reverse. Renaming, moving, or deleting `from`, closing its group, or starting a drag closes it, as for the Note menu. Copy the overlay approach of `render_note_menu`.

- [ ] **Step 1: Write the failing tests.** Pure: `link_menu_items_for_a_note_link`, `..._for_an_attachment`, `..._for_a_web_link`, `..._for_a_label`, `a_facet_menu_has_no_plain_open`. Window tests: `right_click_on_a_link_opens_the_link_menu_and_not_the_note_menu`, `right_click_on_plain_text_opens_the_note_menu`, `escape_closes_the_link_menu_and_returns_the_keyboard`, `a_press_outside_closes_the_link_menu`, `no_link_menu_opens_while_a_modal_is_open`, `opening_the_note_menu_closes_the_link_menu`, `a_right_click_on_a_link_in_a_facet_view_opens_the_link_menu`.
- [ ] **Step 2: Run them.** Run `cargo test -p kimun-gui link_menu`. Expect a compile error.
- [ ] **Step 3: Write `link_menu.rs`** with the types above. Add a `LinkMenu` view that emits `LinkMenuEvent::{Picked(LinkItem), Dismissed}`. Add the workspace methods `open_link_menu`, `close_link_menu`, `forget_link_menu`, and `render_link_menu`.
- [ ] **Step 4: Wire it in** at the places under Files. In the editor group case, find the group by editor as the `ContextMenu` arm does.
- [ ] **Step 5: Run the tests.** Run `cargo test -p kimun-gui`. Expect a pass, including every Note menu test.

### Task 5: Link menu picks

**Files:**
- Modify: `gui/src/workspace/link_menu.rs`
- Test: `gui/src/workspace/link_menu_tests.rs`

**Interfaces:**
- Consumes: `OpenAt` and `follow_link_from` (Task 1), `follow_label`, `MENU_NOTE_CHANGED` from `note_menu.rs`, the `opener` field of `Workspace`.
- Produces: `Workspace::run_link_menu_pick(&mut self, menu: OpenLinkMenuSnapshot, item: LinkItem, window: &mut Window, cx: &mut Context<Self>)`. The snapshot holds the group, `from`, and the target.

Pick mapping: `Open` is `OpenAt::Here`, `OpenNewTab` is `NewTab`, `OpenSplitRight` is `Split(Axis::Horizontal)`, `OpenSplitDown` is `Split(Axis::Vertical)`, `OpenInDefaultApp` is `Externally`, and `OpenInBrowser` follows with `Here` (the outcome for a URL is already external). `SearchLabel` calls `follow_label`. `CopyLink` and `CopyLabel` write the target string as written to the clipboard with `ClipboardItem::new_string` and flash a short message. Run a pick after the menu closes and the keyboard is back, as `on_note_menu_event` does. A group that now shows another note than `from` gets `MENU_NOTE_CHANGED` and no action.

- [ ] **Step 1: Write the failing tests:**
  - `picking_open_in_new_tab_opens_the_note_in_a_new_tab`
  - `picking_open_in_new_tab_for_an_open_note_focuses_its_tab`
  - `picking_split_right_and_split_down_open_the_note_in_the_matching_split`
  - `picking_open_on_a_missing_link_shows_the_create_dialog`
  - `picking_open_on_an_ambiguous_link_shows_the_chooser`
  - `picking_open_in_default_app_hands_the_attachment_to_the_opener`
  - `picking_open_in_browser_hands_the_url_to_the_opener`
  - `picking_copy_link_puts_the_target_on_the_clipboard`
  - `picking_search_for_label_opens_the_search_on_it`
  - `a_pick_after_the_group_shows_another_note_flashes_and_does_nothing`
  - `a_split_pick_while_the_tab_is_closing_flashes_tab_closing`
  - `a_facet_view_pick_of_open_in_new_tab_opens_the_note_from_the_chunks_source_note`
- [ ] **Step 2: Run them.** Run `cargo test -p kimun-gui link_menu`. Expect failures.
- [ ] **Step 3: Implement `run_link_menu_pick`** with the mapping above. Call it from the `Picked` event handler.
- [ ] **Step 4: Run the tests.** Run `cargo test -p kimun-gui`. Expect a pass.

### Task 6: The row menu

**Files:**
- Create: `gui/src/workspace/row_menu.rs`
- Modify: `gui/src/workspace/files.rs` (replace `with_file_menu`, `FilesEvent::FileOp`, its handler near line 1570, the pin reload near line 293), `gui/src/workspace/drawer_list.rs` (`DrawerListEvent::FileOp`, `render_row`), and the handlers in `find.rs`, `links.rs`, `semantic.rs`, `ask_sources.rs`, `outline.rs`, `tags.rs`. Find every caller with `rtk grep -rn "with_file_menu\|FileOp(" gui/src`.
- Test: `gui/src/workspace/row_menu_tests.rs`, and update the existing tests that name `FileOp`, such as `views_tests.rs` and `semantic_tests.rs`.

**Interfaces:**
- Produces, in `row_menu.rs`:

```rust
pub(crate) enum RowKind { Note, Folder, Attachment }
pub(crate) enum RowAction {
    Open, OpenNewTab, OpenSplitRight, OpenSplitDown, OpenInDefaultApp,
    CopyPath, Pin, Unpin, RevealInFiles,
}
pub(crate) enum RowPick { File(FileOpKind), Act(RowAction) }
pub(crate) enum RowMenuEntry { Item(RowPick), Separator }
pub(crate) struct RowMenuContext { pub kind: RowKind, pub in_files: bool, pub pinned: bool }
pub(crate) fn row_menu_entries(ctx: &RowMenuContext) -> Vec<RowMenuEntry>;

pub(crate) struct PinnedPaths(pub Vec<VaultPath>); // a gpui Global
pub(super) fn with_row_menu<R, T, E>(row: R, path: VaultPath, kind: RowKind, in_files: bool,
    owner: WeakEntity<T>, event: fn(RowPick, VaultPath) -> E) -> AnyElement;
impl Workspace { pub(crate) fn run_row_pick(&mut self, pick: RowPick, path: VaultPath, window: &mut Window, cx: &mut Context<Self>); }
```

`FilesEvent::FileOp` and `DrawerListEvent::FileOp` become `Pick(RowPick, VaultPath)`. Each owner's handler calls `run_row_pick`. Handlers of lists with no entry menu keep an ignore arm.

Entries, in order:
- Note: Open, OpenNewTab, OpenSplitRight, OpenSplitDown, a separator, CopyPath, Pin or Unpin, RevealInFiles (only when `in_files` is false), a separator, Rename, Move, Delete.
- Folder: CopyPath, a separator, Rename, Move, Delete.
- Attachment: Open, OpenNewTab, OpenInDefaultApp, a separator, CopyPath, RevealInFiles (only when `in_files` is false), a separator, Rename, Move, Delete. It has no Pin item because only notes pin. This is my call.

`with_row_menu` reads `PinnedPaths` from the `App` handed to the menu closure, and compares with core's `pinned_notes::position_of`. With no global set, it offers `Pin note`. `FilesPane::reload_pins` sets the global after each read.

Pick behavior: `File(kind)` calls `open_file_dialog`. `Open` focuses the editor panel and opens the note or attachment. `OpenNewTab` and `OpenSplit*` call `open_note_at` or `open_attachment_at`. `OpenInDefaultApp` hands the file to the opener. `CopyPath` writes `path` to the clipboard and flashes. `Pin` and `Unpin` run `LeaderJob::TogglePin`. `RevealInFiles` shows the FILES drawer view and calls `FilesPane::reveal`. A path whose note is gone gives an error flash and no crash.

- [ ] **Step 1: Write the failing pure tests:** `a_note_row_has_open_helper_and_file_groups_in_order`, `the_file_browser_row_has_no_reveal`, `a_folder_row_has_copy_path_and_file_items_only`, `an_attachment_row_has_no_split_and_no_pin`, `an_unpinned_note_offers_pin_and_a_pinned_note_offers_unpin`.
- [ ] **Step 2: Write the failing window tests,** one list from FILES and one from FIND: `a_right_click_on_a_file_row_shows_the_new_items`, `a_right_click_on_a_search_row_shows_the_new_items_and_reveal`, `picking_open_in_new_tab_from_a_row_opens_a_new_tab`, `picking_open_in_split_right_from_a_row_opens_a_split`, `picking_copy_path_puts_the_path_on_the_clipboard`, `picking_pin_pins_the_note_and_the_pinned_section_follows`, `picking_reveal_shows_the_note_in_the_file_browser`, `picking_rename_from_a_row_still_opens_the_rename_dialog`, `a_right_click_still_opens_no_row`, `a_pick_on_a_deleted_note_flashes_an_error_and_opens_nothing`.
- [ ] **Step 3: Run them.** Run `cargo test -p kimun-gui row_menu`. Expect a compile error.
- [ ] **Step 4: Write `row_menu.rs`** and move the menu code out of `files.rs`. Rename `with_file_menu` to `with_row_menu`. Pass `RowKind` from the FILES entry kind, and `RowKind::Note` from the drawer lists.
- [ ] **Step 5: Replace the `FileOp` events** and update every handler and old test that named them.
- [ ] **Step 6: Run the tests.** Run `cargo test -p kimun-gui`. Expect a pass.

### Task 7: Glossary, user docs, and the full gates

**Files:**
- Modify: `CONTEXT.md` (the last sentence of **Note menu**, and a new **Row menu** entry), `docs/content/using-kimun/desktop-app.md`, `docs/content/using-kimun/facet-view.md`

- [ ] **Step 1: Add the Row menu term to `CONTEXT.md`.** Define it as the menu on a list row. It opens the entry in a view, copies its path, pins it, reveals it, and holds the file items.
- [ ] **Step 1b: Edit the Note menu entry.** Replace "The file list keeps its own row menu for Rename, Move and Delete." with a pointer to **Row menu**.
- [ ] **Step 2: Update the two user docs.** Read both pages first. Describe the Link menu and the row menu in the language of the page. Put no plan or spec text in `docs/`.
- [ ] **Step 3: Run the seven gates,** after `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +` so clippy and docs run cold. The gates are listed in `.github/workflows/check.yml`. Run `cargo fmt --all -- --check` last.
- [ ] **Step 4: Report the result.** The suite does not run the real window. Say that a manual try of each menu in the desktop app is still open.
