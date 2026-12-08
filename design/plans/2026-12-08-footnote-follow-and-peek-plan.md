# Footnote Follow and Peek Decided Once Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The logic layer decides what a footnote follow does and how an open footnote peek reacts to input. Each app only maps the outcome to its own surfaces.

**Architecture:** Two new logic modules sit beside `tui/src/logic/editor/footnote.rs`. `footnote/follow.rs` turns a follow on a footnote into one outcome: peek, jump or nothing. It also owns the trail, which is the marker that a jump back returns to. `footnote/peek.rs` holds the rules of an open peek. It decides which input closes, scrolls, jumps or passes on. It also decides the stale state, the size in cells and the side of the marker. The terminal app, the desktop editor and the desktop facet view become adapters at these two seams.

**Tech Stack:** Rust, `kimun_core::note::scan::Footnotes`, ratatui (terminal adapter only), gpui-kit (desktop adapter only).

**Spec:** `design/specs/2026-12-07-footnotes-design.md`, rules 8 and 12 to 30, with its amendments. The request is candidates 3 and 4 of the 2026-12-07 architecture review.

## Global Constraints

- Work on the branch `footnotes`. The user opens the pull request later.
- ADR 0075 and its amendments stay as they are.
- No behavior changes, apart from the differences that the user decides (D1 to D6 below).
- Every existing follow and peek test in both apps passes unchanged. A decision that the user approves can make an existing test wrong. In that case, update only that test and name it in the handoff. For any other test change, stop and hand off to leader.
- `bash .github/scripts/check-logic-layer.sh` passes. The two new modules name no UI crate and no TUI layer.
- The developer does not commit. The user commits.
- After each task, the developer hands off to reviewer. The reviewer hands each result back to leader.
- TUI tests run with `cargo test -p kimun-notes --lib`. GUI tests run with `cargo test -p kimun-gui --bin kimun-gui`. A few GUI tests fail at random under load, so re-run a failed GUI test once before you debug it.

## Decisions of the user

Each line names today's behavior in both apps, the recommendation, and the visible change. On 2026-12-08 the user took all six recommendations. The spec records them in its amendment of 2026-12-08. Each task step that depends on a decision names it.

- **D1, the stale rule of an editor peek.** Terminal: the text revision changed, or the caret left the marker. Desktop: the revision changed or the caret moved since the peek opened. The desktop also closes it on a window resize, and on a group that is no longer shown. A facet peek also closes on a new plan. Recommendation: one rule in `peek.rs`, the desktop's: the revision changed or the caret moved (spec rule 19, "any cursor move"). The resize and the shown group stay desktop checks. The terminal needs neither, because it draws the peek at the marker on each frame. No visible change: every key but three closes the peek first, and a press on the text is a press outside it.
- **D2, the row budget.** Both apps show at most 10 rows: the heading, at most 8 definition rows and the "Go to definition" row. The terminal also drops the heading in a pane with fewer than 3 inner rows. Recommendation: `peek.rs` computes the budget with the terminal's rule. The desktop passes `PEEK_MAX_ROWS` as its room, so its numbers stay as they are. No visible change.
- **D3, the width.** Terminal: the box fits its content, up to 60 columns with the border. Desktop: always 60 editor cells. Recommendation: both fit their content, up to 60 cells (spec rule 13, "at most"). Visible change: on the desktop, a short definition gets a narrow box. Risk: the desktop heading and action row use the UI font, not editor cells. The width floor of "Go to definition" in cells keeps that row whole in practice. The hand check covers it.
- **D4, the side near the bottom edge.** Terminal: below the marker. With no room below, it goes above. Desktop: below, then shifted up to stay in the window, so a marker a few rows above the bottom gets covered. Today's desktop test passes only because its marker is on the last line. Recommendation: both flip above (spec rule 12). Visible change: on the desktop, the box no longer covers the marker near the bottom.

  Amendment during the build, 2026-12-08: the desktop already flipped. The app uses `gpui-fast` 0.1.20, and its `Anchored::attach` moves the box to the side of its target that overflows less. The shift described above comes from older gpui. So D4 needs no desktop code, and the desktop does not call `peek_side`. Where both sides overflow, gpui picks the side that overflows less.
- **D5, the wheel.** Terminal: any wheel step closes the peek, also over the peek, so a long definition cannot scroll with the wheel. Desktop: a wheel step over the peek scrolls it, and one outside closes it. Recommendation: the desktop rule in both. Visible change: in the terminal, the wheel over the peek scrolls it.
- **D6, keys that the terminal screen handles first.** Terminal: the screen acts on some keys before the editor, such as a leader chord or a drawer toggle. Such a key leaves the peek open. Desktop: every key reaches the peek's capture handler first, so it closes. Recommendation: in the terminal, every key that does not reach the editor closes the peek, except the follow shortcut. This is spec rule 18: "every other key closes the peek". Visible change: in the terminal, a global chord closes the peek.

## Review Focus

- A follow on a definition after the marker of the trail is gone. The jump goes to the first marker with that label (rule 22). Task 1 tests it.
- A follow on a link right after a jump to a definition. The trail is forgotten, so a later jump back goes to the first marker (rule 22). Task 1 tests it, and Tasks 3 and 4 route every link follow through the module.
- The follow shortcut while a peek is open, with the caret on another marker. It jumps to the open peek's definition and does not open a new peek (rule 15). Task 6 tests it on the module, and the existing app tests cover both apps.
- A facet peek's jump, with the definition's chunk hidden by the facets. The jump uses the whole-note model (rule 27). Task 5 tests it.
- A double-click whose first press acted in the peek. The second press must not reach the text under the peek. This stays in each app's input translation, because one app counts cells and the other counts pixels. The existing tests in both apps cover it, and no task changes it.

## The interfaces

### `tui/src/logic/editor/footnote/follow.rs`

`footnote.rs` declares `pub mod follow;` and `pub mod peek;`. Their files sit in `tui/src/logic/editor/footnote/`.

```rust
/// The marker a jump to a definition came from: the label key and the
/// marker start. Empty until the first such jump, and after a link follow.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FootnoteTrail(Option<(String, (usize, usize))>);

/// What a footnote follow asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FootnoteFollow {
    /// Open the peek with `content`, hung from the marker that starts at `marker`.
    Peek { content: PeekContent, marker: (usize, usize) },
    /// Go to `to`, a (row, col) of the note: a definition text start or a marker start.
    Jump { to: (usize, usize) },
    /// A footnote with nothing to do: a definition that no marker uses, or a broken marker's jump.
    Nothing,
    /// Not a footnote: a link or a label. The trail is forgotten, and the app follows the target as it does today.
    NotFootnote,
}

impl FootnoteTrail {
    /// The follow on `target`. `positions` gives the marker and definition places,
    /// `facts` gives what a peek shows. Both are the same model, except in an editor
    /// that shows part of a note with a source set.
    pub fn follow(&mut self, positions: &Footnotes, facts: &Footnotes, target: &FollowTarget) -> FootnoteFollow;
    /// The jump to the definition of `label`, from the marker at `from`: the peek's
    /// "Go to definition", the follow shortcut in the peek, and the Link menu item.
    pub fn jump_to_definition(&mut self, positions: &Footnotes, label: &str, from: (usize, usize)) -> FootnoteFollow;
    /// The jump back from the definition of `label` to a marker: the marker of the
    /// trail while it still holds a marker with that label, else the first marker.
    /// A follow on a definition and `Editor::jump_to_footnote_reference` use it.
    pub fn jump_back(&self, positions: &Footnotes, label: &str) -> FootnoteFollow;
    pub fn forget(&mut self);
}
```

The rule, which is today's rule from `Editor::jump_to_footnote_definition` and `Editor::jump_to_footnote_reference`:

- A marker gives `Peek` with `PeekContent::of(facts, label)` and the marker start. The trail does not change.
- A definition gives `Jump` to the trail's marker in one case: the trail key matches, and `positions.marker_at` still finds a marker with that key there. In every other case it gives `Jump` to `positions.first_marker(key)`. With no marker, it gives `Nothing`. The trail does not change.
- A link or a label forgets the trail and gives `NotFootnote`.
- `jump_to_definition` gives `Jump` to the definition text start and sets the trail to the label key and `from`. With no definition, it gives `Nothing` and keeps the trail.

The facet view uses a new `FootnoteTrail::default()` for each call. So its jump back always goes to the first marker (rule 29).

### `tui/src/logic/editor/footnote/peek.rs`

```rust
/// What a peek opened from, which decides when it goes stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekOrigin {
    /// An editor: the marker start, the text revision and the caret when it opened.
    Editor { marker: (usize, usize), revision: NonZeroU64, caret: (usize, usize) },
    /// A facet view: its plan revision when it opened.
    Facet { plan: u64 },
}

/// The state of the host now, to compare with the origin.
pub enum PeekNow { Editor { revision: NonZeroU64, caret: (usize, usize) }, Facet { plan: u64 } }

/// An input while the peek is open, already translated by the app.
pub enum PeekInput {
    /// Esc, Page Up, Page Down, the follow shortcut, or any other key.
    Key(PeekKey),
    /// A press, and what it hit.
    Press(PeekHit),
    /// A wheel step, over the peek or not.
    Wheel { over_peek: bool },
}
pub enum PeekKey { Esc, PageUp, PageDown, Follow, Other }
pub enum PeekHit { Outside, Body, GoToDefinition, Link(FollowTarget) }

/// What the app does with the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekOutcome {
    /// Close the peek. The input is spent.
    Close,
    /// Close the peek. The input goes on to the editor or the view, as usual.
    CloseAndPass,
    /// Scroll the definition one page. The input is spent.
    Page { down: bool },
    /// Let the peek's body scroll by the wheel step. The input is spent.
    ScrollBody,
    /// Close the peek and jump to the definition. The input is spent.
    Jump,
    /// Close the peek and follow this link or label from the peek's note. The input is spent.
    Follow(FollowTarget),
    /// Nothing to do. The input is spent.
    Consume,
}

/// The peek's size in cells. `cols` counts the border, or the padding on the desktop.
pub struct PeekSize { pub cols: u16, pub heading: bool, pub body_rows: u16, pub action: bool }

/// Below or above the marker.
pub enum PeekSide { Below, Above }

/// An open peek, without drawing or toolkit.
pub struct PeekRules { /* content and origin, private */ }

impl PeekRules {
    pub fn new(content: PeekContent, origin: PeekOrigin) -> Self;
    pub fn content(&self) -> &PeekContent;
    pub fn origin(&self) -> &PeekOrigin;
    pub fn input(&self, input: PeekInput) -> PeekOutcome;
    /// Whether the peek still shows what is there.
    pub fn is_fresh(&self, now: &PeekNow) -> bool;
    /// The size for `room_cols` by `room_rows` cells of room.
    pub fn size(&self, room_cols: u16, room_rows: u16) -> PeekSize;
}

/// The side for a box `height` high, with `above` and `below` free beside the marker.
/// Any unit: cells or pixels.
pub fn peek_side(above: f32, below: f32, height: f32) -> PeekSide;
```

The input rule:

- `Esc` gives `Close`. `PageUp` and `PageDown` give `Page`. `Follow` gives `Jump`. `Other` gives `CloseAndPass`.
- A press `Outside` gives `CloseAndPass`. `GoToDefinition` gives `Jump`. `Link` gives `Follow`. `Body` gives `Consume`.
- A wheel step over the peek gives `ScrollBody`, and elsewhere `CloseAndPass` (D5).

The fresh rule (D1): an editor peek is fresh while the revision and the caret are the ones at open. A facet peek is fresh while the plan is the one at open. An editor origin against a facet `PeekNow`, or the reverse, is stale.

The size rule (D2, D3) is the terminal's rule from `FootnotePeek::render`, moved here:

- `cols` is the widest text plus 2. The texts are the definition lines, the heading, and "Go to definition" or the missing message. Measure them with `raw_display_width`. It is at most `PEEK_MAX_COLS` and at most `room_cols`.
- The inner rows are at most `PEEK_MAX_ROWS` and at most `room_rows - 2`. `heading` is true with 3 inner rows or more.
- `body_rows` is the cap for the definition: the inner rows less the action row and the heading, at least 1. For a broken marker it is 1, and `action` is false.

`peek_side` gives `Below` for `below >= height`. Else it gives `Above` for `above >= height`. Else it gives `Below` (D4). The terminal keeps its last-resort clamp in `anchored_rect`.

## File Structure

- Create `tui/src/logic/editor/footnote/follow.rs`: the follow outcome and the trail, with tests.
- Create `tui/src/logic/editor/footnote/peek.rs`: the peek rules, with tests.
- Modify `tui/src/logic/editor/footnote.rs`: declare both modules.
- Modify `tui/src/logic/editor/editor.rs`: the trail field becomes a `FootnoteTrail`, and `follow_footnote` is new.
- Modify `tui/src/app_screen/editor.rs`: the follow executor maps the outcome, and screen keys close the peek (D6).
- Modify `tui/src/components/text_editor/mod.rs` and `footnote_peek.rs`: the terminal peek adapter.
- Modify `gui/src/workspace/follow.rs`, `gui/src/editor_view/pointer.rs`, `gui/src/workspace/footnote_peek.rs`, `gui/src/workspace/facet.rs`: the desktop adapters.
- Modify `CONTEXT.md`, the **Footnote peek** entry, and the two docs pages, only for the decided visible changes.

---

### Task 1: The follow outcome module

**Files:**
- Create: `tui/src/logic/editor/footnote/follow.rs`
- Modify: `tui/src/logic/editor/footnote.rs`

**Interfaces:**
- Consumes: `Footnotes::{marker_at, first_marker, definition}`, `footnote_label_key`, `PeekContent::of`, `FollowTarget`.
- Produces: `FootnoteTrail` and `FootnoteFollow`, as in "The interfaces".

- [ ] **Step 1: Write the failing tests**

Build each model with `note_footnotes(text)`.

```rust
#[test] fn a_marker_gives_the_peek_at_its_start()            // "a [^w] b\n\n[^w]: Woz", marker (0,2): Peek { content: Definition with text "Woz", marker: (0,2) }
#[test] fn a_broken_marker_gives_the_missing_peek()          // "a [^w] b": Peek { content: Missing, .. }
#[test] fn a_jump_to_the_definition_sets_the_trail()         // jump_to_definition("w", (0,2)): Jump { to: (2,6) }, then a follow on the definition: Jump { to: (0,2) }
#[test] fn a_jump_back_goes_to_the_marker_of_the_trail()     // two markers of "w" at (0,2) and (1,0); jump from (1,0), then follow the definition: Jump { to: (1,0) }
#[test] fn a_jump_back_without_a_trail_goes_to_the_first_marker() // Jump { to: (0,2) }
#[test] fn a_gone_trail_marker_falls_back_to_the_first_marker()   // trail at (1,0), model rebuilt without that marker: Jump { to: (0,2) }
#[test] fn an_unused_definition_does_nothing()               // "[^w]: Woz" only: Nothing
#[test] fn a_jump_to_a_missing_definition_does_nothing_and_keeps_the_trail()
#[test] fn a_link_follow_forgets_the_trail()                 // after a jump, follow a Link: NotFootnote, then the definition follow goes to the first marker
#[test] fn the_label_matches_without_case()                  // marker "[^W]", definition "[^w]:": the jump finds it
```

- [ ] **Step 2: Run the tests and see them fail**

Run: `cargo test -p kimun-notes --lib footnote::follow`
Expected: FAIL to compile, because `FootnoteTrail` does not exist.

- [ ] **Step 3: Implement `follow.rs`**

Follow the rule in "The interfaces". Move the trail logic of `Editor::jump_to_footnote_definition` and `jump_to_footnote_reference` here, with no change to it.

- [ ] **Step 4: Run the tests and see them pass**

Run: `cargo test -p kimun-notes --lib footnote::follow` and `bash .github/scripts/check-logic-layer.sh`
Expected: PASS.

---

### Task 2: The editor reads the follow module

**Files:**
- Modify: `tui/src/logic/editor/editor.rs`

**Interfaces:**
- Consumes: `FootnoteTrail`, `FootnoteFollow`.
- Produces: `Editor::follow_footnote(&mut self, target: &FollowTarget) -> Option<FootnoteFollow>`. A link or a label forgets the trail and gives `NotFootnote` at once, without waiting for the parse, so a link follow before the first parse still works. For a marker or a definition, `None` while the display's model is of an older text. A `Jump` is done here: the caret moves to `to` and scrolls into view, as `jump_cursor_to` does today. The outcome still says `Jump`, so the app knows something happened. `Editor::jump_to_footnote_definition`, `jump_to_footnote_reference`, `footnote_peek` and `forget_footnote_trail` keep their signatures and call the trail.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn follow_footnote_on_a_marker_moves_nothing()      // Peek, caret unchanged
#[test] fn follow_footnote_on_a_definition_moves_the_caret_to_the_marker()
#[test] fn follow_footnote_on_a_link_forgets_the_trail()
#[test] fn follow_footnote_waits_for_the_display()           // before the first full parse lands: None
```

- [ ] **Step 2: Run the tests and see them fail**

Run: `cargo test -p kimun-notes --lib follow_footnote`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

Replace the field `footnote_trail: Option<(String, (usize, usize))>` with `footnote_trail: FootnoteTrail`. Positions come from `display.footnotes(revision)`, and facts from `display.footnote_facts_at(revision)`, as today.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p kimun-notes --lib`
Expected: PASS, with no existing test changed.

---

### Task 3: The terminal maps the follow outcome

**Files:**
- Modify: `tui/src/app_screen/editor.rs` (`follow_link_at_cursor`)
- Modify: `tui/src/components/text_editor/mod.rs` (`footnote_peek_inside`)

**Interfaces:**
- Consumes: `Editor::follow_footnote`, through a `TextEditorComponent::follow_footnote(&mut self, target: &FollowTarget) -> Option<FootnoteFollow>`. On nvim, which keeps no trail, it gives `NotFootnote` for a link or a label, and `None` for a footnote target.
- Produces: one place in the terminal app that turns a follow into an action.

- [ ] **Step 1: Map the outcome in `follow_link_at_cursor`**

Keep the attachment branch and the open-peek branch first. Then:

- `NotFootnote`: send `AppMessage::FollowLink` or `FollowLabel` for the target, as today.
- `Peek { content, marker }`: `open_footnote_peek(content, marker)`.
- `Jump` or `Nothing`: true. The follow was a footnote's.
- `None`, or no target: false, so a double-click falls back to a press, as today.

Delete the two `forget_footnote_trail` calls there. The module now forgets the trail.

- [ ] **Step 2: Route the peek's link follow through the module**

In `footnote_peek_inside`, a press on a link calls `follow_footnote(&target)`, then sends the message for `NotFootnote`. Delete the `forget_footnote_trail` call.

- [ ] **Step 3: Run the tests**

Run: `cargo test -p kimun-notes --lib`
Expected: PASS, with no test changed. This includes the follow tests in `tui/src/app_screen/editor.rs` and in `footnote_peek.rs`.

---

### Task 4: The desktop editor maps the follow outcome

**Files:**
- Modify: `gui/src/workspace/follow.rs` (`follow_at_cursor`)
- Modify: `gui/src/editor_view/pointer.rs` (the follow on a pressed target)
- Modify: `gui/src/workspace/footnote_peek.rs` (`follow_footnote_in_editor`, `on_footnote_peek_event`, `run_footnote_item_in_editor`)

**Interfaces:**
- Consumes: `Editor::follow_footnote`, `Editor::jump_to_footnote_definition`.
- Produces: the same desktop behavior, with no trail rule in the desktop app.

- [ ] **Step 1: Map the outcome**

- `follow_at_cursor`: after the image branches, call `follow_footnote` on the target. `NotFootnote` follows the link or the label as today. Any other outcome goes to `follow_footnote_in_editor`.
- `follow_footnote_in_editor`: a `Peek` opens the peek as today, with the anchor and the cells it finds today. A `Jump` notifies the editor view. `Nothing` returns false, as today. No caller reads it.
- `pointer.rs`: the link branch calls `follow_footnote` and sends the message for `NotFootnote`. The footnote branch still emits `EditorEvent::FootnoteFollow`.
- `on_footnote_peek_event`: an editor peek's link follow calls `follow_footnote` in place of `forget_footnote_trail`.

Delete every `forget_footnote_trail` call in `gui/src`.

- [ ] **Step 2: Make sure that no trail rule is left in the app**

Run: `grep -rn "forget_footnote_trail\|jump_to_footnote_reference" gui/src`
Expected: matches only in tests.

- [ ] **Step 3: Run the tests**

Run: `cargo test -p kimun-gui --bin kimun-gui`
Expected: PASS, with no test changed.

---

### Task 5: The facet view maps the follow outcome

**Files:**
- Modify: `gui/src/workspace/facet.rs` (`follow`, `footnote_peek_at`, `footnote_jump_line`)
- Modify: `gui/src/workspace/footnote_peek.rs` (`footnote_peek_jump`, `run_footnote_item_in_facet`)

**Interfaces:**
- Consumes: `FootnoteTrail::default().follow(..)` and `.jump_to_definition(..)`, on the member model (`Member::footnotes`) as both positions and facts.
- Produces: `FacetView::footnote_follow(&self, note: &VaultPath, target: &FollowTarget) -> Option<FootnoteFollow>`. It replaces `footnote_jump_line` and the `PeekContent::of` call in `footnote_peek_at`.

- [ ] **Step 1: Write the failing tests in `gui/src/workspace/facet_tests.rs`**

These tests run headless on the view, with no window draw.

```rust
fn a_facet_follow_on_a_marker_gives_the_whole_note_peek()           // footnote_follow: Peek with the definition text
fn a_facet_follow_on_a_definition_jumps_to_the_first_marker_line()  // Jump { to.0 == the first marker line }
fn a_facet_peek_jump_reads_the_whole_note_when_the_definition_is_hidden() // picks hide the definition chunk; jump_to_definition: Jump { to.0 == the definition line }
fn a_facet_follow_on_an_unused_definition_does_nothing()            // Nothing
```

- [ ] **Step 2: Run the tests and see them fail**

Run: `cargo test -p kimun-gui --bin kimun-gui facet`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`follow` maps `Peek` to `FacetEvent::FootnotePeek` with the anchor that `footnote_peek_at` finds today, and `Jump { to }` to `FacetEvent::OpenNote { note, line: to.0 }`. The Link menu items map the same outcomes. A facet peek's jump calls `jump_to_definition` on the member model and opens the note at `to.0`. Today it reads the line from the peek content, and the two lines are the same.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p kimun-gui --bin kimun-gui`
Expected: PASS, with no existing test changed.

---

### Task 6: The peek rules module

**Files:**
- Create: `tui/src/logic/editor/footnote/peek.rs`

**Interfaces:**
- Consumes: `PeekContent`, `PEEK_MAX_COLS`, `PEEK_MAX_ROWS`, `GO_TO_DEFINITION`, `missing_message`, `markdown::raw_display_width`.
- Produces: the items of `peek.rs` in "The interfaces": `PeekRules`, `peek_side` and their types.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn esc_closes_and_spends_the_key()                   // Close
#[test] fn page_keys_scroll()                                // Page { down: true }, Page { down: false }
#[test] fn the_follow_shortcut_jumps()                       // Jump
#[test] fn any_other_key_closes_and_passes()                 // CloseAndPass
#[test] fn a_press_outside_closes_and_passes()
#[test] fn a_press_on_the_action_row_jumps_and_on_a_link_follows()
#[test] fn a_press_in_the_body_is_consumed()
#[test] fn a_wheel_over_the_peek_scrolls_it_and_elsewhere_closes() // D5
#[test] fn an_editor_peek_goes_stale_on_an_edit_or_a_caret_move()  // D1
#[test] fn a_facet_peek_goes_stale_on_a_new_plan()
#[test] fn the_size_fits_the_content_up_to_sixty_cells()     // "[^w]: Woz": cols == raw_display_width("Go to definition") + 2; a 100-char line: cols == 60
#[test] fn the_size_keeps_ten_rows_with_the_heading_and_the_action_row() // room 80x40: heading, body_rows 8, action
#[test] fn a_short_room_drops_the_heading()                  // room_rows 4: heading false
#[test] fn a_broken_marker_has_one_row_and_no_action()
#[test] fn the_peek_flips_above_near_the_bottom()            // peek_side(20., 3., 10.) == Above; (20., 12., 10.) == Below; (2., 3., 10.) == Below
```

- [ ] **Step 2: Run the tests and see them fail**

Run: `cargo test -p kimun-notes --lib footnote::peek`
Expected: FAIL to compile.

- [ ] **Step 3: Implement `peek.rs`**

Follow the rules in "The interfaces". Move the size arithmetic out of `FootnotePeek::render` with no change to it.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p kimun-notes --lib footnote::peek` and `bash .github/scripts/check-logic-layer.sh`
Expected: PASS.

---

### Task 7: The terminal peek reads the rules

**Files:**
- Modify: `tui/src/components/text_editor/footnote_peek.rs`
- Modify: `tui/src/components/text_editor/mod.rs`
- Modify: `tui/src/app_screen/editor.rs` (`apply_classification`)

**Interfaces:**
- Consumes: `PeekRules`, `peek_side`.
- Produces: the terminal peek as an adapter. It keeps the drawing and the hit test (`press_at`). It also keeps the record of a press it took, and the input translation.

- [ ] **Step 1: Hold a `PeekRules` in `FootnotePeek`**

`FootnotePeek::new` takes a `PeekOrigin::Editor`. `content`, `marker` and `revision` read from it.

- [ ] **Step 2: Translate input and map the outcome**

`footnote_peek_key` turns the key into a `PeekKey`. `footnote_peek_mouse` turns the event into a `PeekHit` or a wheel step, with `over_peek` from the last drawn `rect`. Then both map the outcome:

- `Close` and `Consume` return `Some(EventState::Consumed)`. `CloseAndPass` closes and returns `None`.
- `Page` pages the body.
- `ScrollBody` scrolls the body by the editor's own wheel step (D5).
- `Jump` calls `footnote_peek_jump`.
- `Follow` follows as in Task 3.

`settle_footnote_peek` builds a `PeekNow::Editor` from the current revision and caret. A false `is_fresh` closes the peek (D1).

- [ ] **Step 3: Size and place from the rules**

`render` takes `cols`, `heading`, `body_rows` and `action` from `size(screen.width, screen.height)`. It keeps `anchored_rect`, which flips above with the rule of `peek_side`.

- [ ] **Step 4: Close the peek on keys that do not reach the editor (D6)**

In `apply_classification`, a key whose intent is neither `EditorIntent::Panel { .. }` nor `EditorIntent::FollowLink` closes the peek before the intent runs.

- [ ] **Step 5: Write the tests for D5 and D6 in `footnote_peek.rs` and `tui/src/app_screen/editor.rs`**

```rust
fn a_wheel_over_the_peek_scrolls_the_definition()   // long definition: the first shown body row changes, the peek stays open
fn a_screen_chord_closes_the_peek()                 // a drawer toggle chord with the peek open: the peek closes
```

- [ ] **Step 6: Run the tests**

Run: `cargo test -p kimun-notes --lib`
Expected: PASS. `a_press_outside_and_a_wheel_scroll_close_the_peek` scrolls outside the peek, so it passes unchanged.

---

### Task 8: The desktop peek reads the rules

**Files:**
- Modify: `gui/src/workspace/footnote_peek.rs`

**Interfaces:**
- Consumes: `PeekRules`, `PeekOrigin`, `peek_side`.
- Produces: the desktop peek as an adapter. It keeps the drawing, the capture handlers, `swallow_press_at` and `PRESS_SLOP`.

- [ ] **Step 1: Hold a `PeekRules` in `OpenFootnotePeek`**

`PeekSource` goes. `PeekRules::origin()` gives the marker, the revision and the caret, or the plan.

- [ ] **Step 2: Translate input and map the outcome**

`footnote_peek_key` turns the key into a `PeekKey`, with `Follow` from the keymap as today. `Follow` maps to `Jump`, and the follow handler still does the jump, so the key goes on as today. The press-outside handler and the wheel probe map `PeekHit::Outside` and `Wheel { over_peek: false }` to `CloseAndPass`. `settle_footnote_peek` uses `is_fresh` for the revision, the caret and the plan. It keeps its own checks for a resize and for a group that is not shown.

- [ ] **Step 3: Size and place from the rules (D3, D4)**

The width is `size(..).cols` editor cells, from a room of `PEEK_MAX_COLS` by `PEEK_MAX_ROWS + 2`. The size rule takes off 2 rows for the terminal border, which the desktop does not draw. The `+ 2` keeps the 8 lines of the definition (D2). The body's maximum height is `body_rows` lines plus the pane padding.

The heading and the action row draw in the UI font, which the cell count does not measure. So the box has a minimum width of `size.cols` cells and a maximum of 60 cells, and the action row does not wrap.

The side needs no change (D4). The box attaches at the anchor's bottom-left with its top-left corner, as before, and `Anchored::attach` moves it above the anchor when it does not fit below.

- [ ] **Step 4: Write the tests in `gui/src/workspace/footnote_peek_tests.rs`**

```rust
fn a_short_definition_gets_a_narrow_peek()                 // D3: width < 60 cells and >= the "Go to definition" row
```

Also change the existing test `the_peek_opens_above_the_marker_near_the_bottom_edge` (D4). Its marker is on the last line, where today's shift also clears the marker. Put the marker one row above the last line, where the box does not fit below, and keep the assertion `peek.bottom() <= anchor.top()`. At 3 rows above, the box fits below. The test passes before and after Step 3, because gpui already flips the box. Name it in the handoff.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p kimun-gui --bin kimun-gui`
Expected: PASS. `the_peek_is_sixty_cells_wide_at_most_and_ten_lines_high_at_most` can fail only because of D3. In that case, make its definition wider than 60 cells. Name the test in the handoff.

---

### Task 9: Docs and the hand check

**Files:**
- Modify: `CONTEXT.md`, the **Footnote peek** entry
- Modify: `docs/content/using-kimun/tui.md`, `docs/content/using-kimun/desktop-app.md`

- [ ] **Step 1: Update the text for the decided changes**

Write only the decided visible changes. They are the wheel over the peek (D5) and screen chords in the terminal (D6). They also include the narrow desktop box (D3) and the side near the bottom (D4).

- [ ] **Step 2: Run every gate**

Run: `cargo test -p kimun-notes --lib`, `cargo test -p kimun-gui --bin kimun-gui`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, `bash .github/scripts/check-logic-layer.sh` and `python3 .github/scripts/check-design-records.py`
Expected: PASS.

- [ ] **Step 3: Give the user the hand check list in the handoff**

In both apps, on a wiki page with footnotes:

- A follow on a marker opens the peek, and a follow on its definition jumps back to that marker.
- After a link follow, a follow on a definition goes to the first marker.
- The follow shortcut in the peek jumps to the definition.
- The wheel over a long peek scrolls it, and the wheel elsewhere closes it.
- In the terminal, a leader chord closes the peek.
- On the desktop, a short definition gets a narrow box.
- On the desktop, a marker near the bottom gets the box above it.
- In a facet view, these work as before: a click on a marker, "Go to definition", and a click on a definition label.
- On the nvim backend of the terminal app, Ctrl+U on a link and on a tag still follows.
