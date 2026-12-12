# Typed search filters: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: `SearchTerms` holds one list of typed search filters in place of 18 parallel fields. Every search result stays the same, except for two changes that the owner approved by name.

Architecture: a search filter is `Filter { kind, negated, value }`. The value carries its match mode, and the parser decides the mode once, by the rule of today for each kind. `SearchTerms` keeps the filters in the writer's grouped order, plus the sort directives and the unparsed tail. Its fields become private. The parser, the writer, the seven SQL functions and the TUI readers all read the one list.

Tech stack: Rust. No new crate.

Source of the decisions: the owner's decisions of 2026-12-12 for candidate 3 of the architecture review of 2026-12-11. Task 1 records them in ADR 0084. Read before you start: `design/adr/0070-search-ranks-by-bm25-and-relevance-is-the-default-order.md`, decision 4 of `design/adr/0081-a-tag-name-is-one-core-rule-and-tags-have-no-hierarchy.md`, decisions 6 and 7 of `design/adr/0083-one-core-lexer-reads-the-query-language.md`, and the Query token entry in `CONTEXT.md`.

## Global constraints

- Branch `nico2sh/typed-filters`, cut from `0f533559`. It is the third stacked pull request, after `nico2sh/query-lexer`.
- This is a refactor. Every search result stays the same, except for the two named visible changes of Tasks 4 and 5. Each of them has its own test.
- Candidate 4 (core says whether a query is ranked) and candidate 6 (one syntax table) are out of scope.
- The SQL text does not change. The seven `add_*_query` functions stay. The one exception is Task 5, and only after the Task 1 test proves the miss.
- Case and accent rules stay as they are for each kind. ADR 0084 records them as a known follow-up.
- Saved searches are query text. No migration.
- Never hardcode `.md` or `/`. Use `VaultPath::note_path_from` and `PATH_SEPARATOR`.
- `/tmp` is a memory disk. If you need a scratch build, use a target folder inside the worktree, and delete it when the task is done.
- The owner commits. Do not commit. After each task, stop at its commit point and hand off to the reviewer.
- Test commands: core `cargo test -p kimun_core`, TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`. Never `--lib` for the GUI. A random GUI test fails in about one of three full runs under load. Run it again before you debug it.
- Gates: the CI gate set of `.github/workflows/check.yml`. These stay green: the Task 1 pinning test, `round_trip_corpus`, `round_trip_holds_for_random_fragments`, `assert_keeps_meaning` and the other builder tests. No speed gate.

## Review focus

1. Filter order and equality. Today `a #x` and `#x a` parse to equal `SearchTerms`, because each kind has its own field. The new list must keep that, so it stores filters in the writer's grouped order. Task 3 tests it.
2. Deduplication in a mixed order. `#x a #x` keeps one label, and `a a` keeps two text terms. Task 3 tests it.
3. A literal `"foo*"` survives every writer. The query writer and the builder Text row both write it quoted, so it reads back literal. Task 4 tests both.
4. An excluded literal. `-"foo*"` excludes the word `foo`, not every word that starts with `foo`. Task 4 pins it.
5. A lone `*` and `"*"`. Both stay literal text, as today. Task 4 tests it.

---

### Task 1: ADR 0084, the glossary entry, and the pinning test

Files:
- Create: `design/adr/0084-search-filters-are-one-typed-list.md`
- Modify: `CONTEXT.md` (next to Query token)
- Create: `core/src/tests/search_pinning.rs`
- Modify: `core/src/tests/mod.rs` (declare the module)

- [ ] Step 1: Write the ADR in the format of ADR 0083. Status: accepted on 2026-12-12, candidate 3 of the architecture review of 2026-12-11. Context: the 18 fields, and the kind-to-field mapping written five times (parser, writer, seven index functions, `BuilderModel::from_query`, `BuilderModel::terms`). Decision: the owner's decisions 1 to 13 in plain words. Consequences: the two visible changes, the conditional state of the second one, and that candidate 4 builds on this work. Add a "Known follow-up" section with the case and accent rules of today:
  - Labels and links do not fold accents. Properties do.
  - `=` folds ASCII case only.
- [ ] Step 2: Add this entry to `CONTEXT.md`, next to Query token:

```markdown
**Search filter**:
One condition of a search, as the parser reads it from a query token: a kind (text, heading, name, path, links to, linked from, label or property), whether it is negated, and a value with its match mode (literal, prefix, substring, directory or wildcard). The parser decides the match mode once. The index, the writer and the query builder read search filters. Sort directives and unparsed tokens are not search filters.
_Avoid_: term (only a bare full-text token), field, bucket.
```

- [ ] Step 3: Write the pinning test in `core/src/tests/search_pinning.rs`. Use the `make_vault` pattern of `core/src/tests/vault.rs`, create the notes with `VaultPath::note_path_from`, and call `validate_and_init`. The vault:

| Note | Content |
|---|---|
| `work/plan` | frontmatter `tags: [urgent, sub/one]`, `status: done`, `due: 2026-01-05`. Body: `# Plan`, `## Tasks`, `meeting about the foodie project [[spec]]`, `#draft` |
| `work/spec` | `# Spec`, `foo details, see [[plan]]` |
| `journal/day` | `# Day`, `meeting notes #urgent`, `fool's errand` |
| `ideas` | `# Ideas`, `nothing to see`, frontmatter `status: open` |

The corpus, one row per query:

```text
meeting | foo* | "foo*" | -"foo*" meeting | * | "*" | -foo meeting
@tasks | @tas* | @"tas*" | =plan | =pl* | -=plan
/work | /work/ | /Work/ | /Work | /wo* | -/work
#urgent | -#urgent | #sub/* | #"sub/*" | #urgent #urgent | #x a #x
<spec | -<spec | <work/spec | <sp* | >plan | ->plan
%status=done | %status | -%status | %due>2026-01-01
^title meeting | -^file | ^%due | a a
a "open | # | lk:
meeting #urgent -#draft @tasks =plan /work <spec >plan %status ^title
```

Each row records two things, as literals:
  - the note paths of `vault.search_notes(query)`, in the order returned.
  - `SearchTerms::from_query_string(query).to_query_string()`.

```rust
struct Pin { query: &'static str, paths: &'static [&'static str], written: &'static str }

#[tokio::test]
async fn search_results_and_written_queries_stay_pinned() {
    // For each row: assert_eq!(paths, row.paths, "{}", row.query) and
    // assert_eq!(written, row.written, "{}", row.query).
}
```

Run today's code once to get the literals, and paste them into the table. Read each one: if a result looks wrong, report it, and do not fix it in this plan.

- [ ] Step 4: Run `cargo test -p kimun_core search_pinning`. Expected: pass.
- [ ] Step 5: In your report, give the results of `/work/`, `/Work/` and `/Work`. If `/Work/` finds nothing while `/work/` finds the work notes, the miss of decision 7 is proven, and Task 5 runs. Otherwise Task 5 is dropped.
- [ ] Step 6: Run the design-records gate that `.github/workflows/check.yml` names. Expected: no findings.
- [ ] Step 7: Commit point. Stop and hand off to the reviewer.

### Task 2: The filter types and the match mode rule

Files:
- Create: `core/src/index/search_filter.rs`
- Modify: `core/src/index/mod.rs` (declare the module), `core/src/lib.rs` (re-export)
- Modify: `core/src/index/search_terms.rs` (make `LabelFilter::parsed` `pub(crate)`)

Interfaces:
- Produces, re-exported from `kimun_core`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterKind { Text, Heading, Name, Path, LinksTo, LinkedFrom, Label, Property }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatchMode { Literal, Prefix, Substring, Directory, Wildcard }

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FilterValue {
    /// Text as written, `*` and separators included. The index reads `mode`
    /// and strips what the mode names.
    Pattern { text: String, mode: MatchMode },
    Label(LabelFilter),
    Property(PropertyFilter),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Filter { kind: FilterKind, negated: bool, value: FilterValue }

impl Filter {
    /// The filter a query value gives, with its match mode. `None` for an
    /// empty value, and for a property value that `PropertyFilter::parse`
    /// rejects.
    pub fn parse(kind: FilterKind, negated: bool, raw: &str, quoted: bool) -> Option<Filter>;
    pub fn label(label: LabelFilter, negated: bool) -> Filter;
    pub fn property(property: PropertyFilter, negated: bool) -> Filter;
    pub fn kind(&self) -> FilterKind;
    pub fn negated(&self) -> bool;
    pub fn value(&self) -> &FilterValue;
    /// The pattern text, or the label name. `None` for a property.
    pub fn text(&self) -> Option<&str>;
    /// The pattern mode. `None` for a label and a property.
    pub fn mode(&self) -> Option<MatchMode>;
}
```

The rule of `Filter::parse`, which is the rule of today for each kind:

| Kind | Mode |
|---|---|
| Text, Heading | If the text ends in `*` and has text before it, `Prefix`. Else `Literal`. The quote does not count yet (Task 4 changes this). |
| Name | If the text holds `*`, `Wildcard`. Else `Substring`. |
| Path | If the text holds `*`, `Wildcard`. If not, and it ends in `PATH_SEPARATOR`, `Directory`. Else `Prefix`. |
| LinksTo, LinkedFrom | If the text holds `*`, `Wildcard`. Else `Literal`. |
| Label | `FilterValue::Label(LabelFilter::parsed(raw, quoted))` |
| Property | `FilterValue::Property(PropertyFilter::parse(raw)?)` |

The rule reads `raw` as given. The index keeps its own normalizing of today, for example the lowercasing in `normalize_link_target`.

- [ ] Step 1: Write the failing tests in `search_filter.rs`. One test per row of the table, named `<kind>_mode_follows_todays_rule`, plus:

```rust
#[test]
fn an_empty_value_gives_no_filter() {
    for kind in [FilterKind::Text, FilterKind::Name, FilterKind::Label, FilterKind::Property] {
        assert_eq!(Filter::parse(kind, false, "", false), None);
    }
}

#[test]
fn a_quote_does_not_change_a_text_mode_yet() {
    let f = Filter::parse(FilterKind::Text, false, "foo*", true).unwrap();
    assert_eq!(f.mode(), Some(MatchMode::Prefix));
}
```

- [ ] Step 2: Run `cargo test -p kimun_core search_filter`. Expected: compile errors.
- [ ] Step 3: Write the types and `Filter::parse`.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: pass.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 3: `SearchTerms` holds the filter list

Files:
- Modify: `core/src/index/search_terms.rs` (struct, parser, writer, doc examples, tests)
- Modify: `core/src/index/mod.rs` (`search_scored` order, `add_filename_query`, `add_path_query`, `path_term_conditions`, `add_labels_query`, tests), `core/src/index/filters.rs` (links, forward links, properties), `core/src/index/match_expr.rs` (FTS branches, scoring)
- Modify: `tui/src/logic/query/builder.rs` (`from_query`, `terms`, `label_row`, `property_row`), `tui/src/logic/sort.rs` (`ranks_by_relevance`, `directive_of_terms`), `tui/src/logic/query/emphasis.rs`, `tui/src/logic/autocomplete/engine.rs` (tests)

Interfaces:
- Consumes from Task 2: `Filter`, `FilterKind`, `FilterValue`, `MatchMode`.
- Produces:

```rust
pub struct SearchTerms { filters: Vec<Filter>, order_by: Vec<OrderBy>, unparsed: Vec<String> }

impl SearchTerms {
    /// Puts the filters in the writer's grouped order (stable inside a
    /// group), and drops repeated labels, links, forward links and
    /// properties inside a group, the first one kept.
    pub fn new(filters: impl IntoIterator<Item = Filter>, order_by: Vec<OrderBy>, unparsed: Vec<String>) -> Self;
    pub fn filters(&self) -> &[Filter];
    pub fn of_kind(&self, kind: FilterKind, negated: bool) -> impl Iterator<Item = &Filter>;
    pub fn order_by(&self) -> &[OrderBy];
    pub fn unparsed(&self) -> &[String];
}
```

The grouped order (decision 9): Text, Heading, Name, Path, Label, LinksTo, LinkedFrom, then the same seven negated, then Property, then Property negated. The writer walks `filters()` in that order, then the sort directives, then `unparsed`. Its output text does not change.

- [ ] Step 1: Write the failing tests in `search_terms.rs`:

```rust
#[test]
fn filter_order_in_the_query_does_not_change_the_terms() {
    assert_eq!(SearchTerms::from_query_string("a #x"), SearchTerms::from_query_string("#x a"));
}

#[test]
fn repeated_labels_collapse_and_repeated_text_stays() {
    let st = SearchTerms::from_query_string("#x a #x a");
    assert_eq!(st.of_kind(FilterKind::Label, false).count(), 1);
    assert_eq!(st.of_kind(FilterKind::Text, false).count(), 2);
}
```

- [ ] Step 2: Run `cargo test -p kimun_core search_terms`. Expected: compile errors.
- [ ] Step 3: Change the struct and `from_query_string`. The parser maps `QueryField` to `FilterKind`, calls `Filter::parse`, and sends an `Order` token to `OrderBy::from_term` as today. A `None` sends the token to `unparsed`, as today. Change `to_query_string` to walk `filters()`.
- [ ] Step 4: Change the index readers. Each of the seven functions reads `s.of_kind(kind, negated)`. Where a function decided a mode, it reads `Filter::mode()` in its place: `add_filename_query` (`*`), `path_term_conditions` (`*` and the trailing separator), `normalize_link_target` (`has_wildcard`) and `positive_match` (the `ends_with('*')` stem gate). The SQL text and the bound values do not change.
- [ ] Step 5: Change the TUI readers to `of_kind`, `order_by()` and `unparsed()`. Build the one-filter raw rows in `label_row` and `property_row` with `SearchTerms::new([Filter::label(..)], vec![], vec![])` and `Filter::property`. `BuilderModel::terms` builds its filters with `Filter::parse`, `Filter::label` and `Filter::property`, and calls `SearchTerms::new`.
- [ ] Step 6: Move the core tests onto the new interface. For the many `st.terms == vec![...]` checks, add a test helper `fn texts(st: &SearchTerms, kind: FilterKind, negated: bool) -> Vec<String>`. Keep each test's expected values.
- [ ] Step 7: Run `cargo test -p kimun_core`, `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass. The pinning test passes with no change to its table.
- [ ] Step 8: Commit point. Stop and hand off to the reviewer.

### Task 4: A quoted trailing `*` is literal in text and `@` terms

Files:
- Modify: `core/src/index/search_filter.rs` (the Text and Heading rule)
- Modify: `core/src/index/search_terms.rs` (`bare_term_token` and the `@` writer)
- Modify: `core/src/index/match_expr.rs` (`fts5_quote` reads the mode)
- Modify: `tui/src/logic/query/builder.rs` (`text_terms` and `text_row_value`)
- Modify: `core/src/tests/search_pinning.rs` (the rows this change moves)

Behavior:
- Text and Heading: if the value is not quoted, ends in `*` and has text before it, the mode is `Prefix`. Else it is `Literal`.
- `fts5_quote` takes the mode. Only `Prefix` writes the FTS5 prefix form (`"foo"*`). A `Literal` value keeps its `*` inside the quotes.
- If a `Literal` text or `@` value reads back as `Prefix` without quotes, the writer quotes it.
- The builder Text row shows such a value quoted. `text_terms` returns `Option<Vec<(String, bool)>>`, the bool being the quoted flag, and `BuilderModel::terms` passes it to `Filter::parse`.

Visible change: `"foo*"` and `@"tas*"` search the literal word, not the prefix. This matches labels and properties.

- [ ] Step 1: Write the failing tests:
  - In `search_filter.rs`, rename `a_quote_does_not_change_a_text_mode_yet` to `a_quoted_trailing_star_is_literal`. It asserts `Literal` for `("foo*", quoted)` and `Prefix` for `("foo*", unquoted)`, for Text and Heading.
  - In `search_terms.rs`, `a_literal_star_term_round_trips`: `from_query_string("\"foo*\" -\"bar*\" @\"tas*\"").to_query_string()` is `"\"foo*\" @\"tas*\" -\"bar*\""`, and parsing it again gives equal terms.
  - In `search_terms.rs`, `a_lone_star_stays_literal`: `*` and `"*"` both give a `Literal` text filter.
  - In `builder.rs`, `a_literal_star_text_row_keeps_its_quotes`: `assert_keeps_meaning("\"foo*\" foo*")`.
  - In `search_pinning.rs`, change the rows `"foo*"`, `-"foo*" meeting` and `@"tas*"` to the new results. The expected results: `"foo*"` finds `work/spec` only, and `-"foo*" meeting` finds `work/plan` and `journal/day`. If a result differs, explain it in your report. Write down each changed row in your report, old and new.
- [ ] Step 2: Run `cargo test -p kimun_core` and `cargo test -p kimun-notes --lib query`. Expected: the new tests fail.
- [ ] Step 3: Make the changes.
- [ ] Step 4: Run `cargo test -p kimun_core`, `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 5 (only if Task 1 proved the miss): a directory path matches in any case

Files:
- Modify: `core/src/index/mod.rs` (`path_term_conditions`, the `Directory` branch)
- Modify: `core/src/tests/search_pinning.rs` (the `/Work/` row)

Behavior: the bound value of a `Directory` filter is lowercased the way the index stores `basePath`. Find the function that writes `basePath` in `core/src/index/mod.rs`, and use the same lowercasing. The SQL text does not change. The written query keeps the case the user typed.

Visible change: `/Work/` finds the notes in `work`.

- [ ] Step 1: Change the `/Work/` row of the pinning table to the result of `/work/`. Add `a_directory_filter_ignores_case` in `mod.rs` tests: `build_search_sql_query("/Work/")` binds the same value as `build_search_sql_query("/work/")`.
- [ ] Step 2: Run `cargo test -p kimun_core`. Expected: the two tests fail.
- [ ] Step 3: Make the change.
- [ ] Step 4: Run `cargo test -p kimun_core`. Expected: pass.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

If Task 1 did not prove the miss, skip this task, and say so in the final report.

### Task 6: Clean up, docs, and the final gates

Files:
- Modify: `core/src/index/search_terms.rs`. Delete `push_nonempty`, `push_label`, `push_some` and each other helper that nothing reads. Update the doc comments that name the old fields.
- Modify: `docs/content/using-kimun/search.md`, the wildcard text (see Step 3).

- [ ] Step 1: Delete the dead code. Run `cargo build --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: no warning, no error.
- [ ] Step 2: Search the code for comments that name a removed field, such as `excluded_labels` or `forward_links`. Update each one.
- [ ] Step 3: Read what `docs/content/using-kimun/search.md` says about `*` in text and `@` terms. If it says that a quoted `*` is a prefix, or says nothing about quotes, add one sentence: a quoted `*` is literal. If you change `skills/kimun-cli/SKILL.md`, make the same change in `tui/src/cli/commands/skill/kimun-cli.md`.
- [ ] Step 4: Run the full CI gate set from `.github/workflows/check.yml`. Expected: green. Delete any scratch target folder.
- [ ] Step 5: Commit point. Hand off to the reviewer. The reviewer hands the final result to the leader. The final report lists the visible changes of Tasks 4 and 5, and says whether Task 5 ran. It also gives this release note text for the owner:

```markdown
## Search
A `*` at the end of a quoted search word is now literal: `"foo*"` finds the word `foo`, and `foo*` still finds every word that starts with `foo`. Labels and properties already worked this way.
```

If Task 5 ran, add this sentence to the release note: "A folder filter that ends in a slash, such as `/Work/`, now finds the folder in any case."
