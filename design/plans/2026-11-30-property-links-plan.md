# Links in properties: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `[[wikilink]]` inside a property value can be followed from the TUI properties dialog and from the desktop properties dialog, with the same behavior as following a link in the editor.

**Architecture:** One helper in core finds the link targets in a property value. The TUI model gets a small function for a row. The TUI dialog follows a link through the existing `FollowLink` action and the existing `AppMessage::FollowLink`. The desktop dialog draws each link as clickable text and reuses `follow_link_from`. No new resolution code and no new messages.

**Tech Stack:** Rust workspace (`core`, `tui`, `gui`), ratatui, gpui.

**Spec:** `design/specs/2026-11-30-property-links-design.md`.

## Global Constraints

- Only a `[[wikilink]]` is a link: in a text value, or in any item of a list value. The alias (after `|`) is dropped, a heading (after `#`) is kept in the target as the editor keeps it. Markdown links, web addresses, and bare paths are not links.
- Following a link reuses `logic/follow.rs` (`resolve`, `FollowOutcome`) and the existing `AppMessage::FollowLink { target, kind: LinkSpanKind::WikiLink }` in the TUI, and `follow_link_from` in the desktop app. A missing or ambiguous target shows the editor's messages. No new messages.
- TUI: the dialog follows with the `FollowLink` shortcut that the user has bound (default `Ctrl+U`, and `Ctrl+Enter` where the terminal sends it) and with a double-click on the row. No new key. The footer hint shows the key that is really bound, and it follows a rebinding.
- A row with no link ignores the key and the double-click. A row with one link follows it. A row with several links opens a short pick list (arrows, `Enter`, `Esc`).
- After a follow, the dialog closes and the note opens in the current pane.
- Links in properties stay plain text for backlinks, the orphan check, and renames. Nothing in core changes for those.
- Core owns every vault path operation; no hardcoded `.md` or `/` (CLAUDE.md). The TUI calls no filesystem write functions in non-test code.
- TUI style: no underlines and no special glyphs. Use `Theme::action()` for a link and `clickable::register` for hover and clicks.
- Run the seven CI gates from the project memory before the last commit: fmt, the module-boundary grep, host-fs, clippy with `-D warnings`, the bench-profile check, rustdoc with `-D warnings` (a public doc comment must not link to a private item), and `cargo test --workspace`. Touch the sources first so that clippy and rustdoc really re-run.

## Review Focus

1. A value with several links in one text (`see [[a]] and [[b]]`), a list with links and plain items, a link with an alias (`[[a|text]]`), a link with a heading (`[[a#Part]]`), and an empty `[[]]`. Expected: the helper returns the right targets in order, without duplicates, and ignores an empty link.
2. A row that has a link to a note that does not exist, and a link that matches several notes. Expected: the editor's messages, and the dialog closed.
3. A rebound `FollowLink` (for example `Ctrl+O`), and a terminal that sends `Ctrl+Enter`. Expected: the dialog follows the bound key, and the hint shows it.
4. The dialog in edit mode (the add or edit form) and in the delete confirmation. Expected: the follow key does nothing there and does not close anything.
5. A property of a type that cannot hold a link (number, bool, date). Expected: no link, and no crash.
6. The desktop dialog with a very long list of links. Expected: each link is clickable, and the text wraps or clips as the other cells do.

---

### Task 1: Core helper for the links in a property value

**Files:**
- Create: `core/src/note/property_links.rs`
- Modify: `core/src/note/mod.rs` (add `mod property_links;` and re-export)
- Test: inline in `property_links.rs`

**Interfaces:**
- Consumes: `wikilink_char_spans(text) -> Vec<LinkSpan>` and `LinkSpanKind::WikiLink` in `core/src/note/content_extractor.rs`, and `PropertyValue` in `core/src/note/properties/value.rs`.
- Produces:
  - `pub fn wikilink_targets(text: &str) -> Vec<String>`: the targets of the `[[wikilinks]]` in `text`, in order, without duplicates, as `NoteTarget::from_wikilink` expects them (alias dropped, heading kept). An empty link gives nothing.
  - `pub fn property_link_targets(value: &PropertyValue) -> Vec<String>`: for `Text` and for each item of `List`, the targets of their wikilinks, in order, without duplicates. Every other value type gives an empty list.
  - Both are exported from `kimun_core::note` (and from the crate root if the neighbors are).

- [ ] **Step 1: Write the failing tests.** `a_text_with_two_links_gives_two_targets_in_order`, `a_repeated_link_is_listed_once`, `an_alias_is_dropped_and_a_heading_is_kept` (`[[a|text]]` gives `a`, `[[a#Part]]` gives `a#Part`; check the real target string that `link_char_spans` gives and what `from_wikilink` accepts, and say in the report which form you chose), `an_empty_link_gives_nothing`, `a_markdown_link_and_a_bare_path_are_not_links`, `a_list_value_gives_the_links_of_its_items`, `a_number_a_bool_and_a_date_give_nothing`, `a_quoted_wikilink_in_a_list_item_is_a_link` (the form that Ask writes: the item text is `[[name]]`).
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun_core property_links` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun_core`, `cargo clippy -p kimun_core --all-targets -- -D warnings`, and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun_core`.
- [ ] **Step 5: Commit** `feat(core): the links in a property value`

---

### Task 2: TUI model function for a row

**Files:**
- Modify: `tui/src/logic/properties/mod.rs`
- Test: inline

**Interfaces:**
- Consumes: Task 1 (`property_link_targets`), and the existing `PropertyEntry` that `row_cells` takes.
- Produces: `pub fn row_links(entry: &PropertyEntry) -> Vec<String>`: the link targets of the entry's value.

- [ ] **Step 1: Write the failing tests.** `row_links_of_a_text_with_a_link`, `row_links_of_a_list`, `row_links_of_a_bare_key_is_empty`, `row_links_of_a_date_is_empty`.
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun-notes --lib logic::properties` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun-notes --lib` and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(tui): the links of a property row`

---

### Task 3: TUI properties dialog follows a link

**Files:**
- Modify: `tui/src/components/dialogs/properties_dialog.rs` (`handle_key` at about l.292, the list mode, the mouse handling, the footer hint, a new pick mode), and whatever builds the dialog so that it knows the bound `FollowLink` shortcut (look at `tui/src/keys/action_shortcuts.rs`, `tui/src/keys/mod.rs` (`KeyBindings`), and how the editor input matches `FollowLink` in `tui/src/app_screen/editor_input.rs` about l.708; and at how other dialogs get the bindings)
- Test: `tui/src/components/dialogs/properties_dialog.rs` tests

**Interfaces:**
- Consumes: Task 2 (`row_links`), `AppMessage::FollowLink { target, kind }` (`tui/src/logic/message.rs`), `LinkSpanKind::WikiLink`.
- Produces:
  - The dialog knows the keys bound to `FollowLink` (a plain list of `KeyEvent`s or the key bindings, passed in at construction). The way it gets them is for you to settle by reading the code; say what you chose.
  - In list mode: the bound `FollowLink` key follows the link of the selected row: 0 links ignores the key; 1 link sends `AppMessage::FollowLink { target, kind: LinkSpanKind::WikiLink }` and closes the dialog; several links open a pick mode (a short list of the targets; arrows move, `Enter` follows, `Esc` returns to the list).
  - A double-click on a row does the same as the key for that row.
  - The footer hint lists the follow key as the bound key (for example `Ctrl+U follow`), only when the selected row has a link.
  - In the add or edit form and in the delete confirmation the follow key does nothing.

- [ ] **Step 1: Write the failing tests.** `the_bound_follow_key_on_a_row_with_one_link_sends_follow_link_and_closes`, `a_rebound_follow_key_is_used_and_the_old_key_is_not`, `a_row_with_no_link_ignores_the_follow_key`, `a_row_with_several_links_opens_a_pick_list`, `the_pick_list_follows_the_chosen_link_and_esc_returns`, `a_double_click_on_a_row_with_a_link_follows_it`, `the_follow_key_does_nothing_in_the_form_and_in_the_delete_confirmation`, `the_footer_hint_shows_the_bound_key_only_for_a_row_with_a_link`, `a_row_of_type_date_is_not_followable`.
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun-notes --lib dialogs::properties` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. Make sure that `Ctrl+U` does not clash with a key that the dialog already handles. Keep the style rules: no underline, `Theme::action()` for a link and `clickable::register` for the clicks.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun-notes --lib`, `rtk proxy cargo test -p kimun-gui` (the GUI shares some logic), and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(tui): follow a link from the properties dialog`
- [ ] **Step 6 (hand test, for the owner):** open a wiki page that has a `sources` link, open the properties dialog (`Ctrl+B n p`), select `sources`, press `Ctrl+U`. The source note must open. Also double-click the row.

---

### Task 4: Desktop properties dialog follows a link

**Files:**
- Modify: `gui/src/workspace/properties.rs` (the value cell), and the follow code in `gui/src/workspace/follow.rs` (`follow_link_from`) as needed
- Test: `gui/src/workspace/properties_tests.rs`

**Interfaces:**
- Consumes: Task 1 (`property_link_targets`, through the shared TUI logic from Task 2 if the desktop dialog uses `row_links`), `follow_link_from` in `gui/src/workspace/follow.rs`.
- Produces: in the value cell, each wikilink is drawn as clickable text in the app's link style, with the other text of the value as plain text. A click closes the modal and calls the same follow code as a link in the editor, with the same messages. A list value draws one clickable item for each link.

- [ ] **Step 1: Write the failing tests** (headless, in the style of `properties_tests.rs`): `a_value_with_a_link_draws_a_clickable_link`, `clicking_a_link_closes_the_dialog_and_follows_it`, `a_list_with_two_links_has_two_clickable_items`, `a_missing_target_shows_the_editor_message`, `a_value_with_no_link_draws_as_before`, `the_edit_form_is_not_changed`.
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun-gui properties` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces. Reuse the link style and the click helpers that the Ask view and the link menu use (`InteractiveText` in `gui/src/workspace/ask.rs`, `gui/src/workspace/link_menu.rs`).
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun-gui` (a random GUI test can fail in about one third of full runs under load: re-run a failing test once and report both runs), `rtk proxy cargo test -p kimun-notes --lib`, and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `feat(gui): follow a link from the properties dialog`

---

### Task 5: Docs and glossary

**Files:**
- Modify: `docs/content/using-kimun/tui.md` (the properties text near l.84-88), `docs/content/using-kimun/desktop-app.md` (the properties text near l.189-193), `CONTEXT.md` (a term **Property link**)

- [ ] **Step 1: Update `CONTEXT.md`.** **Property link**: a `[[wikilink]]` inside a property value. The user can follow it from the properties dialog. It is not a note link: it gives no backlink and the orphan check ignores it. `_Avoid_`: frontmatter link (the user sees properties, not frontmatter).
- [ ] **Step 2: Update the docs for end users.** Say that a link in a property value can be followed: in the TUI with the key bound to "Follow link" (default `Ctrl+U`) or a double-click, with a pick list when a row has several links; in the desktop app with a click on the link. Say that the `sources` property of a page that Ask creates holds a link to the source, so this is the way to open the source. Say that a link in a property does not count as a link for backlinks or for the orphan check. No internal names in `docs/`.
- [ ] **Step 3: Run** `cd docs && zola build && zola check` and make sure that they pass.
- [ ] **Step 4: Commit** `docs: links in properties`

---

## Self-review

- Spec coverage: decision 1 is Tasks 1 to 4. Decision 2 is Task 1. Decision 3 is Task 3. Decision 4 is Task 4. Decision 5 is Tasks 3 and 4 (reuse of the follow code). Decision 6 and the open decisions are in the docs (Task 5) and need no code.
- Unknowns that the implementer settles in code: how the dialog gets the bound `FollowLink` keys, the exact target string for a link with a heading, whether the desktop dialog reuses `row_links`, and which refresh message to use if the dialog needs one.
- Names are consistent across tasks: `wikilink_targets`, `property_link_targets`, `row_links`, `AppMessage::FollowLink`, `LinkSpanKind::WikiLink`, `follow_link_from`.
- Known weak spot: the key and mouse handling in the dialogs is tested headlessly only. The plan has a hand test for the TUI (Task 3, Step 6), and the desktop dialog needs one by hand as well: open a page, open the dialog, click the `sources` link.
