# M5b-2 G5 — footer completion (last slice of M5b-2)

Spec: design/adr/0049, design/adr/0050, CONTEXT.md, CLAUDE.md. Inventory §3 (footer_bar.rs, DocState assembly in EditorScreen::render), §8 G5. Existing GUI footer: gui/src/status_row.rs (path breadcrumb, Unsaved/Saved, indexing, read-only, flash). `logic/doc_meta.rs` (DocMeta: backlinks/props/git segments, async) already in logic.

## Constraints
- NEVER run git write commands. No subagents. Read .agents/skills/gpui-kit/SKILL.md + references/coding-guides.md and gpui-kit-design-guides first; never invent a GPUI API (grep ~/.cargo/registry/src/*/gpui-pre-0.3.11 and gpui-kit-0.9.0). CLAUDE.md rules; logic names no UI crate nor crate::{components,app,app_screen}. Theme tokens only.
- 7 gates: cargo fmt --all -- --check; cargo clippy --workspace --all-targets -- -D warnings; cargo nextest run --workspace --no-fail-fast; RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace; cargo check --profile bench --workspace --all-targets; python3 .github/scripts/check-host-fs.py; bash .github/scripts/check-logic-layer.sh.
- Known unrelated failure: kimun_core::extraction_snapshot if an untracked example/personal/projects/list.md exists (user's stray note). Do not delete it.
- Report: plans/m5b2/task-g5-report.md with numbered manual-gate checklist + deviations.

## Task
Complete the GUI footer with what the TUI footer shows that M5b-2 needs, reusing logic where it exists (add a small `tui/src/logic/footer.rs` only if two frontends would otherwise duplicate assembly rules; otherwise GUI-only):
1. Line:col of the editor caret (1-based), only while the editor is focused and no find bar.
2. Backlinks count and properties summary for the open note via `DocMeta` (async, refresh on open, save and rename), omitted when no note is open; check what the TUI shows and match semantics (no clicks/actions yet — M6/M7 — display only).
3. Find matches ("3/12") while the find bar is open, from the Editor's find bar state.
4. Flash expiry/priority already exist; keep. Update/RAG segments are not in scope (M10/M7).
5. Vim mode stays on the editor's mode line (decided earlier); do not duplicate it.
6. Layout: segments priority-truncate sensibly in a narrow window (path ellipsis first); design guides apply.
Tests: GPUI UI tests for each segment (appear/disappear on focus, find bar, note open, save), logic tests if a logic module is added. Existing tests keep assertions.
