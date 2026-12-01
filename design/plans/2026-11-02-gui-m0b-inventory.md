# GUI M0b inventory — `AppEvent` → `AppMessage`

Read-only findings, 2026-11-02, on branch `gui-m0a` (M0a applied). Input to the M0b plan; no code changed.

## 1. What `AppEvent` is today

`tui/src/components/events.rs` (487 lines). One enum, **48 variants**, used in **58 files / 601 sites** (counts below). Only `Input(InputEvent)` is terminal-bound (`InputEvent` wraps crossterm `KeyEvent`/`MouseEvent`).

Two roles share the one type:

1. **App messages** — sent by components and tokio tasks on `AppTx = UnboundedSender<AppEvent>` (everything except `Input`).
2. **The loop's item type** — `EventHandler::next()` merges the crossterm **Input source** and the app channel into `AppEvent` (`app/events.rs`). The input adapter also emits `Redraw` (resize) and `Quit` (hangup, exhausted stream). `EventHandler::from_input(impl Stream<Item = AppEvent>)` is the ADR-0045 seam, so scripted test streams in `tests/app_loop_test.rs` and `app/events.rs` tests are also `AppEvent`.

Usage by variant (all sites incl. tests): CloseOverlay 73, FlashMessage 65, FileOp 46, Redraw 40, OverlayData 30, OpenPath 25, OpenScreen 22, IndexingDone 20, Update 18, SortChanged 17, SavedSearch 16, RagStatus 15, Ask 14, `open()` 12, **Input 11**, ApplyTheme 11, Quit 10, OpenSortDialog 10, ExecuteLeaderAction 10, ServerUpdate 9, NoteReloadFromDisk 9, then ≤8 each for the other 28 variants.

## 2. Proposed shape

```
logic::message::AppMessage      every variant except Input      (terminal-free, shared)
logic::message::AppTx           = UnboundedSender<AppMessage>
app::events::AppEvent           { Input(InputEvent), Message(AppMessage) }   (TUI loop only)
```

- Components, screens, dialogs and tasks all speak `AppMessage`/`AppTx`. 58 files change by **sed**: `AppEvent::X` → `AppMessage::X` for every variant except `Input` (variant names are unique, so this is safe), and the type name in signatures.
- `AppEvent` survives only where input and messages meet: `app/events.rs` (handler, input adapter, `from_input`), `app/mod.rs` (the loop's `match`), `tests/app_loop_test.rs`. The adapter's `Redraw`/`Quit` become `AppEvent::Message(AppMessage::Redraw/Quit)`.
- `AppScreen::handle_app_message(&mut self, msg: AppMessage, tx: &AppTx)`; `handle_input` keeps `InputEvent`.
- The GUI drains `UnboundedReceiver<AppMessage>` in `update()`/`ui()` and calls `ctx.request_repaint()` from a `redraw_callback`-style hook; no `AppEvent`.
- **Keep every variant in M0b.** Pruning TUI-flavoured ones (`OpenFileBrowser`, `ClosePreferences`, `PreferencesSaved`, …) belongs to the GUI Preferences milestone; deleting now would be guessing.
- `ScreenEvent` (Start/Preferences/Onboarding/Editor/Browse, carrying `Arc<NoteVault>` + `VaultPath`) is terminal-free and shared as-is.

## 3. Payload types: where they live and what blocks the move

| Type | Defined | Terminal-free? | Obstacle / action |
|---|---|---|---|
| `SortTarget`, `SaveSource`, `PinnedRow`, `FileOp`, `OverlayData`, `AskData`, `UpdateFlow`, `SavedSearchFlow`, `ScreenEvent`, `AppTxExt`, `redraw_callback` | `components/events.rs` | yes | move with the file (minus `InputEvent`) |
| `DrawerView` | `components/drawer.rs` | pure enum + `label()` | **move out** of a ratatui file (drawer.rs hosts widgets) |
| `LinksTab` | `components/drawer_views.rs` | pure enum + `ORDER` | **move out**; only needed because `LeaderAction::LinksTab` embeds it |
| `HeadingTarget` | `components/drawer_views.rs:510` | pure struct | **move out** |
| `LeaderAction` | `keys/leader.rs:16` | enum is pure but the file imports `DrawerView`/`LinksTab` from `components` | after those two move, `crate::keys::leader::LeaderAction` is importable; to verify in the plan: the rest of `leader.rs` (tree, `Instant`, display) has no terminal use (grep showed 0 ratatui refs). `keys/mod.rs` itself names crossterm, so logic → `crate::keys::leader` is the same accepted-for-now smell as `TextAction` |
| `SortState` | `components/sortable.rs:73` | struct pure | **move out**; depends on `SortField`/`SortOrder` |
| `SortField`, `SortOrder` | `components/file_list.rs:21,31` | pure enums (+ `From<SortFieldSetting>`) | file_list.rs is a ratatui file (`ListItem`, `Style`): **move the two enums + their `From` impls** out |
| `PropertyWriteError` | `components/dialogs/properties_dialog.rs:32` | pure; `from_vault` uses only `kimun_core` errors | **move out** |
| `UpdateStatus`, `InstallChannel` | `update/` | yes (0 ratatui refs) | none |
| `AskSource` | `ask/mod.rs` | yes | none |
| `RagStatus` | `rag/mod.rs` | yes | none |
| `ServerUpdate` | `server_client/sync.rs` | yes | none |
| `PropertyEntry` | `kimun_core::note` | yes | none |
| `Theme` | `settings/themes/mod.rs` | the struct is plain data, but the module also holds `to_ratatui()` and `Style` helpers | **decision needed** (see §5); `ApplyTheme { theme: Box<Theme>, persist }` is the only user |
| `InputEvent` | `components/events.rs` | **no** (crossterm) | stays in the TUI (`app/events.rs`) |

## 4. Suggested task order for the M0b plan

1. Move the six leaf types (`DrawerView`, `LinksTab`, `HeadingTarget`, `SortField`+`SortOrder`, `SortState`, `PropertyWriteError`) into `logic/` and repoint importers (compiler-guided, no re-export shims — same method as M0a Task 6).
2. Create `logic/message.rs` from `events.rs` minus `InputEvent`/`AppEvent::Input`; define `AppMessage`, `AppTx`, `AppTxExt`, `redraw_callback`, and the other payload enums. Temporarily keep `components::events` as a thin module re-exporting nothing (delete, repoint).
3. Mechanical sweep: `AppEvent::` → `AppMessage::` (except `::Input`), type names in 58 files; screens' `handle_app_message`.
4. Introduce `AppEvent { Input, Message }` in `app/events.rs`, update the input adapter, `EventHandler::{app_sender,next,try_next,from_input}`, the loop in `app/mod.rs`, and `tests/app_loop_test.rs`.
5. Tests: test-name list identical before/after (M0a method); `cargo test -p kimun-notes --lib` 2453 + integration; add a test that a resize still yields a redraw and that an exhausted input stream still quits (ADR-0045 rules).
6. Docs: ADR-0045 wording (`Stream<Item = AppEvent>` stays true), CONTEXT.md **App message** entry already exists; add a line to ADR-0049 §4 recording the wrapper shape. Optional tail: move `TextAction` (from `keys::action_shortcuts`) into `logic` so `markdown_edits.rs` stops importing `crate::keys` (flagged by the M0a final review).

Risk notes: ADR-0045 §"screen generation break" and "app messages are peeked/coalesced, input earns its own draw" rely on the two channels staying distinct — the proposal keeps that (the app channel is already separate; only its element type narrows). The 11 `AppEvent::Input` sites are in `app/events.rs`, `app/mod.rs` and tests only.

## 5. Decisions for the user

1. **Shape:** `AppMessage` (shared) + `AppEvent { Input, Message }` (loop-only) — recommended. Alternative: keep one `AppEvent` and make `InputEvent` a neutral type (touches every `handle_input`, far bigger).
2. **Theme in `ApplyTheme`:** (a) accept `Theme` as-is in the Logic layer — it is data, and the GUI links ratatui through `kimun-notes` anyway (recommended; revisit if the crate is ever split); (b) split `Theme`'s ratatui helpers into an extension trait now — correct but a wider change touching ~60 `.to_ratatui()` call sites.
3. **Variants:** keep all in M0b (recommended) vs prune TUI-only ones now.
4. **`LeaderAction` placement:** leave in `keys::leader` after its two dependencies move (recommended) vs move the enum into `logic` now.
