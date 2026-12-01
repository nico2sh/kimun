# Cleanup slice — code-review findings 1–4 + shared answer markdown (GUI + TUI)

Behaviour-preserving refactor of the uncommitted tree (R1/N1/R2/G9/G10a/G10b/C1). No new user text, no new features.

## A. Review findings 1–4 (gui/)
1. **Flush-then-leave duplication.** `enter_ask`, `ask_flushed`, `show_ask` (gui/src/workspace/ask.rs) repeat the open-note leave
   sequence of gui/src/workspace/attachment.rs (refusal ladder, stop autosave, flush, block input, clear session path / host note /
   buffer / status). Extract ONE shared helper ("leave the open note for a non-note panel", taking a continuation) in a sensible
   home (note.rs or workspace.rs); both Ask and attachment use it. Same refusal messages, same ordering.
2. **Thread per-frame cost.** `render_answer` rebuilds the joined aria-label every frame; `answer_lines` rescans parsed elements
   per char; `answers: HashMap` duplicates `turn.answer` and goes stale after regenerate. Compute label + per-char flags (or the
   rendered lines) ONCE when `thread.complete()` accepts the answer (accepted only; stale ids do no work), store on the turn's
   view state keyed by turn id, drop on regenerate/clear/rewind. Render only reads.
3. **Deep copies.** Add `selected_id()` to `AskSources`/thread accessor; `selected_sources()` callers that only need the id
   (`after_ask_input`, `ask_data`) use it. `sync_preview` (ask_sources.rs) compares path + ordinal with the loaded one first and
   returns early; no clone of `AskSource` / `Arc<str>` rebuild per list notify.
4. **Small dups.** `refresh()`/`reset()` in ask_sources.rs share one private rebuild fn. `ROW_REMS = 2.75` → reuse `NOTE_ROW_REMS`
   (files.rs) if the value/semantics match, else say why not. `start_rag_sync` (server.rs): drop the redundant `stop()` before
   `replace()` ONLY if `TaskSlot::replace` aborts the old task and the ordering comment's caveat holds; otherwise keep and say why.
   `hosts()` / `rail_views()` (shell_layout.rs): return `&'static [DrawerView]` / const arrays or fixed-size iterators instead of
   allocating a Vec per call, wherever the caps permutations allow (e.g. static slices for each caps combo); no behaviour change.

## B. Shared answer markdown (TUI + GUI)
Today the GUI `answer_lines` (ask.rs) re-implements the block classification (code fence, heading, quote, list, paragraph) that
the TUI has in `tui/src/components/markdown_lines.rs` (`classify_block_kinds`), and the inline emphasis rules differ, so the same
answer renders differently in the two UIs.
- Move the toolkit-free part into `kimun_notes::ask` (tui/src/ask/ — new submodule, e.g. `ask/markdown.rs`): a function that takes
  an answer string and returns lines of typed spans (block kind per line + inline spans with a style enum:
  plain/bold/italic/code/link/citation-aware as needed — citations stay `ask::citations::scan`). One set of inline emphasis rules,
  the superset that both UIs need; resolve differences deliberately and list each resolved difference in the report.
- Build on `logic::editor::markdown::ParsedBuffer` if that is what both already use; do NOT name UI crates or
  `crate::{components,app,app_screen}` inside `tui/src/logic` (check-logic-layer.sh). `kimun_notes::ask` may stay where `ask` lives
  today (tui/src/ask), toolkit-free.
- TUI `markdown_lines.rs` and GUI `answer_lines` become thin mappers from the shared span/style enum to ratatui `Style` /
  gpui `TextRun`. Remove the duplicated classification from both. Keep existing TUI render output identical unless a difference is
  listed in the report; existing TUI tests must pass unchanged or be updated with a stated reason.
- Unit tests in the shared module for each block kind + each inline rule + nesting/edge cases (unterminated fence, empty line,
  `[1]` citation inside bold/code, escaped chars) — table-driven.

## Rules
GUI only reads files. No hardcoded `.md` or `/`. `tui/src/logic` must not name UI crates. Every file read async off UI thread.
Read `.agents/skills/gpui-kit/SKILL.md` + `references/coding-guides.md` first; never invent a GPUI/kit API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). NEVER run git write commands. No subagent
spawning. Don't delete in /tmp or example/. Build on the uncommitted tree; do not revert it. Keep skills-lock.json, config.toml and
example/ out of scope. Do NOT touch FollowLink/keymap.

## Gates (all 7; read exit codes yourself, never claim clean from a truncated tail)
fmt, clippy -D warnings, nextest workspace (known: extraction_snapshot; flaky a_taken_name_cannot_be_confirmed /
a_created_note_refreshes_the_listing), rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh.

## Report
plans/m7/task-cleanup-report.md: per finding what changed (files), list of resolved inline-emphasis differences TUI vs GUI,
shared module API, any item skipped and why, tests added/changed, gate results.
