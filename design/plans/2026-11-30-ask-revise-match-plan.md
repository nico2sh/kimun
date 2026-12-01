# Ask revise: match the text that the model sees, and sort a group by kind

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A revise that Ask proposes works on a line that holds a link or emphasis. A failed revise no longer stops the safe actions of its group.

**Architecture:** Core gets one pure function that finds the raw span of a line whose rendered form holds the old text. When the exact text is missing, the `ReviseNote` arm of `apply_action` calls it. Then it replaces the raw span through the existing replace code. The server sorts the actions of a group by kind in `proposal::filter`, in one pass that replaces `creates_first`.

**Tech Stack:** Rust workspace (`core`, `server`).

**Spec:** `design/specs/2026-11-29-ask-wiki-actions-design.md`, section "Amendment, 2026-11-30: revise matches the text that the model sees, and one sort by kind".

## Global Constraints

- The second match runs only for the Ask revise action (`VaultAction::ReviseNote`). `replace_in_note`, `preview_replace` and the MCP tool keep their exact match.
- When the exact old text has zero matches in the page, the second match runs. It runs in no other case. One exact match uses the exact path as today. Two or more exact matches fail as today with `ReplaceTextNotUnique`.
- It looks only in the body below the properties block, one line at a time. An old text with a line break gets no second match.
- The markup it ignores is the markup that the indexed text drops. Check that list against `get_content_chunks` (`core/src/note/content_extractor.rs`) and its walker (`core/src/note/walk.rs`). A probe on 2026-11-30 gave these renderings:
  - `[[hive-health]]` gives `hive-health`.
  - `[[a|Alias]]` gives `Alias`, and `[[c#Part]]` gives `c#Part`.
  - `[b](b.md)` gives `b`.
  - `**bold**` and `*it*` give `bold` and `it`.
  - `<https://x.y>` gives `https://x.y`.
  - `![[img.png]]` gives `img.png`.
  - `#tag` gives `tag`.
  - `` `code` `` and `~~st~~` stay as written.
- Exactly one place in the body must match. Zero gives `ReplaceTextNotFound`, and two or more give `ReplaceTextNotUnique`.
- The new text replaces the whole raw span of the matched place. The raw span then goes through the same replace code and checks as the exact path: a backup, the sources-folder refusal, and the properties-block guard in the `ReviseNote` arm. If the raw span is not unique in the whole file, the revise fails with `ReplaceTextNotUnique`.
- The server sorts each group by kind rank: `create_note` is 0. `append_note`, `add_to_list`, `set_property`, `remove_property` and `stamp_sources` are 1. `revise_note` is 2. The sort is stable. It runs separately on each stretch between two `rename_note` items, and a rename never moves. It replaces `creates_first`. The 15-item cap still cuts after the sort.
- Core owns every vault path operation. Do not hardcode `.md` or `/` (CLAUDE.md).
- Run the seven CI gates before the last commit. They are fmt, the module-boundary grep, host-fs, clippy with `-D warnings`, the bench-profile check, rustdoc with `-D warnings`, and `cargo test --workspace`. A public doc comment must not link to a private item. Touch the sources first with `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +` so that clippy and rustdoc really re-run.

## Review Focus

1. The failing case from the hand test. The page line is `Placeholder page, created to resolve the link from [[hive-health]]. The content on counting and treating mites still needs to be written.` The old text is the same line with `hive-health` and no brackets. Expected: the revise replaces the raw line, brackets included.
2. Each markup form in Global Constraints, at the start, in the middle and at the end of the old text. Also an old text that is cut in the middle of a link name. Expected: each form matches.
3. Two places in the body that render to the same text. Expected: `ReplaceTextNotUnique`, and the file is untouched.
4. An old text that matches only inside the properties block, or across two lines. Expected: `ReplaceTextNotFound`, and the file is untouched.
5. Exact text present once. Expected: the exact path, with no second match.
6. A group with a revise, an append, an add, a set, a create and a rename. Expected: inside each stretch between renames, creates come first and revises last, and the others keep their order. Nothing crosses the rename.
7. Every fallback match. Expected: no false match across markup that changes meaning. For example, the old text `a b` must not match `a](x) b`, unless that is how the indexed text renders it.

---

### Task 1: Core second match for a revise

**Files:**
- Create: `core/src/note/rendered_match.rs` (or a name that fits the module, and say which in the report)
- Modify: `core/src/note/mod.rs` (the module, and a `pub(crate)` export unless a wider one is needed)
- Modify: `core/src/vault_actions.rs` (the `ReviseNote` arm)
- Test: inline in the new module, and `core/src/tests/vault_actions.rs`

**Interfaces:**
- Consumes:
  - `text_below_frontmatter` or `frontmatter_lines` (`core/src/note/content_extractor.rs`), to find where the body starts.
  - `get_content_chunks`, for the tie test.
  - The existing `preview_replace` and `replace_in_note` (`core/src/vault_note_edits.rs`).
- Produces:
  - `pub(crate) fn rendered_span(text: &str, old: &str) -> Result<Range<usize>, RenderedMatch>`. It returns the byte range of the raw text whose rendered form is `old`, searched line by line in the body. `RenderedMatch` (or plain errors) tells "none" from "more than one". The implementer chooses the method: a per-line renderer with an offset map, or a markup-tolerant pattern built from `old`. Say which you chose and why.
  - In the `ReviseNote` arm: if the page holds `old` zero times, call `rendered_span`. On one span, take the raw text of that span as the old text and run the existing exact path with it. On none, give `ReplaceTextNotFound`. On more than one, give `ReplaceTextNotUnique`. Everything else in the arm stays as it is.

- [ ] **Step 1: Write the failing tests.**
  - `a_revise_matches_a_line_whose_link_the_model_saw_without_brackets` (Review Focus 1, through `apply_action`)
  - `the_rendered_match_handles_each_markup_form` (each form in Global Constraints)
  - `the_rendered_match_finds_text_cut_inside_a_link_name`
  - `the_rendered_match_refuses_two_places`
  - `the_rendered_match_ignores_the_properties_block_and_line_breaks`
  - `an_exact_match_does_not_use_the_rendered_match` (Review Focus 5: the exact text sits in one place and a rendered twin sits in another, and only the exact place changes)
  - `the_rendered_match_follows_the_indexer`. For a list of sample lines, render each through `get_content_chunks`, and assert that `rendered_span` finds the rendered chunk text in the raw line. Use at least one line for each markup form, plus mixed lines.
  - `a_fallback_revise_still_refuses_a_change_that_breaks_the_properties_block` (if reachable, or say why not)
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun_core rendered` and `rtk proxy cargo test -p kimun_core revise`. Make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun_core`, `cargo clippy -p kimun_core --all-targets -- -D warnings`, and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p kimun_core`.
- [ ] **Step 5: Commit** `fix(core): a revise matches the text that Ask reads`

---

### Task 2: Server sorts a group by kind

**Files:**
- Modify: `server/src/proposal.rs` (`filter`, `creates_first` and their tests)
- Modify: `server/src/agent.rs` (`REVISE_RULE` and its pinned test `REVISE_RULE_TEXT`)

**Interfaces:**
- Consumes: `Proposal`.
- Produces:
  - `fn by_kind(proposals: Vec<Proposal>) -> Vec<Proposal>`: a stable sort by kind rank (Global Constraints) inside each stretch between two `RenameNote` items. A rename keeps its place. It replaces `creates_first`. Remove `creates_first` and the `needs_existing` helper if nothing else uses them.
  - `filter` order: `by_kind`, then the sources filter, then the cap. Update the doc comment of `filter`.
  - `REVISE_RULE` last sentence changes to: "Propose the revise_note calls after the create_note, append_note and add_to_list calls of the same group, because a failed revise stops the group."

- [ ] **Step 1: Write the failing tests, and update the old ones.**
  - Keep and pass: `a_create_moves_before_an_earlier_append_to_the_same_note`, `a_create_moves_before_the_first_earlier_action_on_its_note`, `the_match_ignores_case_a_leading_slash_and_the_extension` (adjust only if the sort changes its expected order, and say so), `a_create_moves_before_an_earlier_revise_of_the_same_page`, `a_create_moves_before_an_earlier_add_to_list_of_the_same_page`.
  - Change on purpose: `a_create_stays_after_actions_on_other_notes` now expects the create first (`[create a, append b, append a]`). Rename it to `a_create_moves_before_actions_on_other_notes`.
  - Keep: `a_create_stays_after_a_rename_from_the_same_path`.
  - New: `a_revise_moves_behind_an_append_an_add_and_a_set`, `actions_of_the_same_rank_keep_their_order`, `nothing_moves_across_a_rename` (a create and a revise on each side of a rename), `stamp_sources_sorts_with_the_middle_rank`.
  - Extend `the_order_is_fixed_before_the_cap_cuts_the_list`: with more than 15 items, a revise is the one that is cut.
  - Update the pinned `REVISE_RULE_TEXT`.
- [ ] **Step 2: Run** `rtk proxy cargo test -p kimun_server proposal` and make sure that the new tests fail.
- [ ] **Step 3: Implement** as in Interfaces.
- [ ] **Step 4: Run** `rtk proxy cargo test -p kimun_server` and clippy with `-D warnings`.
- [ ] **Step 5: Commit** `fix(server): sort a group by kind, revises last`

---

### Task 3: Docs

**Files:**
- Modify: `docs/content/using-kimun/wiki.md` (the revise card text near the ingest list, and the sentence near it about a failed revise)

- [ ] **Step 1: Update `wiki.md`.**
  - Say that a revise also works on a line with a link or bold text, because Kimün matches the text as Ask read it.
  - Say that Kimün orders the changes of a card: new notes first, then the other changes, then the revises. So a failed revise does not stop the other changes. A rename keeps its place.
  - Say that the card shows the changes in that order.
  - Use no internal names.
- [ ] **Step 2: Run** `cd docs && zola build && zola check` and make sure that they pass.
- [ ] **Step 3: Commit** `docs: a revise works on a line with a link`

---

## Self-review

- Spec coverage:
  - Decisions 1 to 5 are Task 1.
  - Decision 6 is Task 2. Task 2 changes one existing test on purpose, because a create now moves in front of actions on other notes too.
  - The docs are Task 3.
  - The controller runs the seven gates after the final review.
- Unknowns that the implementer settles in code: the method for the second match, and the module name.
- Known weak spot: the tie test covers the sample lines only. The hand test is the real check. To run it:
  1. Put quotes around the `summary` value of `wiki/varroa-mites.md` in `~/kimun-notes`.
  2. Run the same `ingest notes/varroa-treatment.md` again.
  3. Make sure that the revise line shows done and the page has the new text.
- ADR 0067 gets a short amendment after the build. It lives outside this tree.
