# Core says whether a query is ranked: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: core answers whether the index ranks a query by relevance. The TUI and the GUI ask core, so the sort chip cannot drift from the index.

Architecture: one list in `core/src/index/match_expr.rs` names the search filters that BM25 scores, each with its column filter and stem flag. `scoring_match_expression` walks that list. The new `SearchTerms::is_ranked` reads the same list. `ranks_by_relevance` in the TUI becomes a one-line wrapper.

Tech stack: Rust. No new crate.

Source of the decisions: the owner's decisions of 2026-12-12 for candidate 4 of the architecture review of 2026-12-11. Read `design/adr/0070-search-ranks-by-bm25-and-relevance-is-the-default-order.md` and `design/adr/0084-search-filters-are-one-typed-list.md` first.

## Global constraints

- Branch `nico2sh/typed-filters`, on top of the uncommitted candidate 3 work. No new branch.
- Do not touch the kimun-cli skill files (`skills/kimun-cli/SKILL.md`, `tui/src/cli/commands/skill/kimun-cli.md`). A separate fix to them is in progress in this working tree.
- No visible change. `core/src/tests/search_pinning.rs` does not change, and no sort chip label changes. `ranks_by_relevance_follows_the_index` in `tui/src/logic/sort.rs` passes unchanged.
- The four callers of `ranks_by_relevance` do not change: `tui/src/components/note_browser/mod.rs`, `tui/src/components/query_panel.rs`, `tui/src/components/sortable.rs` and `gui/src/workspace/sort.rs`.
- No new ADR. Task 1 adds a dated amendment to ADR 0084.
- The SQL text and the bound values do not change.
- Size target: about 40 lines with tests.
- The owner commits. Do not commit. After the task, stop at its commit point and hand off to the reviewer.
- Test commands: core `cargo test -p kimun_core`, TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`. Never `--lib` for the GUI. A random GUI test fails in about one of three full runs under load. Run it again before you debug it.

## Gates

These jobs of `.github/workflows/check.yml` apply: `cargo check --workspace --locked`, the test job, "Format check", "Clippy", "Check benches", "Logic layer names no UI crate" and "Design records stay out of docs". The other jobs cover packaging and release scripts, which this plan does not touch.

## Review focus

1. A query with only excluded text, such as `-foo`. BM25 scores no positive filter, so it is not ranked. Task 1 tests it.
2. A query with text and a sort directive, such as `widget ^title`. It is not ranked, but its scoring expression exists. The test must compare against the order rule as well, not only against the expression.
3. A query with text in an unparsed tail, such as `a "open`. The text `a` is ranked, and the open quote does not count. Task 1 tests it.

---

### Task 1: One list of scored filters, read by the score and by `is_ranked`

Files:
- Modify: `core/src/index/match_expr.rs` (the list, `scoring_match_expression`, a test module)
- Modify: `core/src/index/search_terms.rs` (`SearchTerms::is_ranked`)
- Modify: `tui/src/logic/sort.rs` (`ranks_by_relevance`)
- Modify: `design/adr/0084-search-filters-are-one-typed-list.md` (amendment)

Interfaces:
- Produces in `match_expr.rs`:

```rust
/// The search filters that BM25 scores, each with its column filter and
/// whether its terms also match through their stems. Positive filters only.
pub(super) const SCORED_FILTERS: [(FilterKind, &str, bool); 2] = [
    (FilterKind::Text, TERMS_TARGET, true),
    (FilterKind::Heading, BREADCRUMB_TARGET, false),
];
```

- Produces in `search_terms.rs`, public through `kimun_core::SearchTerms`:

```rust
/// Whether the index orders the results by relevance: no order directive,
/// and at least one positive filter of a kind that BM25 scores (ADR 0070).
pub fn is_ranked(&self) -> bool;
```

- [ ] Step 1: Write the failing tests in a new `#[cfg(test)] mod tests` in `match_expr.rs`:

```rust
#[test]
fn is_ranked_agrees_with_the_scoring_expression() {
    for q in [
        "widget", "#work widget", "@heading", "#work", "<plan %due",
        "widget or:title", "-foo", "-@x", "a \"open", "\"foo*\"", "^title",
        "=plan /work", "", "%k=v widget",
    ] {
        let st = SearchTerms::from_query_string(q);
        let scored = scoring_match_expression(&st, &Synonyms::default()).is_some();
        assert_eq!(st.is_ranked(), st.order_by().is_empty() && scored, "{q:?}");
    }
}

#[test]
fn only_positive_text_and_heading_filters_are_ranked() {
    assert!(!SearchTerms::from_query_string("-foo").is_ranked());
    assert!(SearchTerms::from_query_string("a \"open").is_ranked());
}
```

- [ ] Step 2: Run `cargo test -p kimun_core match_expr`. Expected: compile error, because `is_ranked` does not exist.
- [ ] Step 3: Add `SCORED_FILTERS`. Change `scoring_match_expression` to build one `positive_match` per entry of the list. Add `is_ranked`, which reads `SCORED_FILTERS` and `order_by()`. Change `ranks_by_relevance` to `SearchTerms::from_query_string(query).is_ranked()`, and keep its doc comment, with a pointer to `SearchTerms::is_ranked`.
- [ ] Step 4: Add this section at the end of ADR 0084:

```markdown
## Amendment, 2026-12-12: core says whether a query is ranked

`SearchTerms::is_ranked` answers whether the index orders a query by relevance. It reads the same list of scored filters as the BM25 scoring expression, so the two cannot disagree. The TUI function `ranks_by_relevance` is now a wrapper over it, and the sort chip of the TUI and the GUI reads it. This is candidate 4 of the architecture review of 2026-12-11. Nothing visible changes.
```

- [ ] Step 5: Run `cargo test -p kimun_core`, `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass, with `search_pinning` and `ranks_by_relevance_follows_the_index` unchanged.
- [ ] Step 6: Run the gates listed above. Expected: green.
- [ ] Step 7: Commit point. Hand off to the reviewer. The reviewer hands the final result to the leader.
