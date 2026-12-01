# M5b-2 slice 1 — decouple D1 (settings+startup) and D2 (note session), TUI only

Spec: design/adr/0049, design/adr/0050, CONTEXT.md, CLAUDE.md. Inventory (authoritative for design): plans/m5b2/inventory.md — read §0, §1, §4, §6, §7, §8. Rulings from the user (2026-11-03): missing wiki-link target → footer flash only (no creation); ambiguous link → open the first match + flash; attachment link → flash 'attachments arrive later'. (Those are for G4, later; D1/D2 don't need them.)
After this slice (not now): G1 (GUI startup on the vault), G2 (open→edit→save loop), then D3/G3 FILES, D4/G4 links, G5 footer.

## Global constraints
- NEVER run git write commands. No subagents. The user commits.
- TUI behaviour unchanged: every existing test passes with unchanged assertions (moving tests with their code is fine). GUI code untouched (except what must compile).
- tui/src/logic names no UI crate (check-logic-layer.sh). CLAUDE.md rules: file mutation only via kimun_core; never hardcode `.md` or `/`.
- Gates (all 7): cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- Reports: plans/m5b2/task-d1-report.md, task-d2-report.md.

## Task D1 — settings + startup into logic
As inventory §8 D1: `AppSettings::load_read_only_migrated` (in-memory migration + default-binding merge, no write, no .corrupt rename), `App::open_vault` → `logic::startup::open_vault`, `StartScreen::restore_target` → `logic::startup::restore_target` (returns target + optional 'gone' message instead of sending ParkFlash). TUI call sites delegate. Tests: migrated read-only equals `load_from_disk` for an old-version file and writes nothing; restore pruning tests move.

## Task D2 — the note session into logic
As inventory §8 D2 (read §1b/§1c/§6 carefully): `NoteBuffer` trait implemented for the logic `Editor` and `TextEditorComponent`; `AutosaveTimer` and `doc_meta.rs` to logic; `NoteSession` (open / save_now / spawn_autosave / on_autosave_completed / on_reload_from_disk / on_renamed / on_removed / close) returning outcomes as data; sync-prepare / async-vault-call / sync-apply split so a GUI can drive it from `cx.spawn`; SAVE_TIMEOUT moves. EditorScreen keeps behaviour by performing the outcomes (dialogs, sidebar marker/retitle, Browse, doc_meta, drawers). Add `ActionShortcuts::SaveNote` (appended, TUI-unbound, ALL and TUI_UNBOUND updated, config names unaffected). Do NOT move follow_link. Preserve the ordering subtleties the tests pin (abort before retarget, stop timer before Browse, save before switch). Tests as inventory lists, plus all existing editor.rs tests unchanged.
