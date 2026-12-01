# M5b-2 D4 + G4 — follow links

Spec: design/adr/0043 (double-click follow), design/adr/0049, design/adr/0050, CONTEXT.md, CLAUDE.md. Inventory: plans/m5b2/inventory.md §1 (follow_link rows, `follow_link_at_cursor`), §5, §6, §7, §8 D4/G4. Slices done: D1–D3, G1–G3 (see plans/m5b2/task-*-report.md).

## Global constraints
- NEVER run git write commands. No subagents. User commits.
- Read first: .agents/skills/gpui-kit/SKILL.md + references/coding-guides.md (+ gpui-kit-design-guides for any visible change). Never invent a GPUI API: grep ~/.cargo/registry/src/*/gpui-pre-0.3.11/ and gpui-kit-0.9.0/.
- CLAUDE.md: GUI only reads files; mutation via core; never hardcode `.md` or `/`. tui/src/logic names no UI crate nor crate::{components,app,app_screen}.
- Gates (all 7): cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- Known: `kimun_core::extraction_snapshot` fails if an untracked example/personal/projects/list.md exists (user's stray test note) — not your concern; do not delete it.
- Reports: plans/m5b2/task-d4-report.md, task-g4-report.md (G4 incl. numbered manual-gate checklist).

## D4 — `logic::follow::resolve(vault, from_note, target) -> FollowOutcome` (TUI only, behaviour unchanged)
Move the resolution part of `EditorScreen::follow_link` into `tui/src/logic/follow.rs`: outcomes `External(url)`, `OpenFile(PathBuf)` (image, relative to the note dir), `Note(VaultPath)`, `Missing(VaultPath)`, `Ambiguous(Vec<..>)`, `Error(String)`. OS handoff (`open::that_detached`) stays at the host edge. `follow_link` becomes "resolve, then act" with identical behaviour; all existing tests keep assertions. New tests: URL, image, `note.md#frag`, relative `../x`, bare name single/multiple/zero hits (index-backed: `validate_and_init` in the fixture). `FollowLabel` stays host-side.

## G4 — GUI follow
- `FollowLink` chord (primary+n, Ctrl+Shift twin per keymap rules, plus primary+enter; Editor scope; update keymap tests and the bound-or-unbound test) → `Editor::follow_target_at_cursor` → resolve (async on tokio, apply via cx.spawn per the G2 pattern) → act.
- ADR-0043 double-click in `EditorView`: same cell, 400 ms, left only, no modifier; a single click only places the cursor.
- User rulings: note → open through the session (save-before-switch, existing path; FILES marker follows); missing target → footer flash "not found" only, never create; ambiguous → open the first match + flash that there were several; attachment → flash "attachments arrive later"; URL → `open::that_detached` + flash; image file → open externally + flash; label (`#tag`) → flash "tag search arrives later". Failure → error flash.
- Tests: GPUI UI tests (chord on a wikilink opens the note; double-click follows; single click does not; missing/ambiguous flashes; URL does not open the editor note), real-vault tests per the current-thread-runtime pattern.
