# Query lexer: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: one core lexer reads the query language. The parser, the query rewriters, the highlighter, the query-box completion and the two TUI scanners all use it.

Architecture: a new core module, `core/src/index/query_lexer.rs`, cuts a query into query tokens. Each token carries its field, negation, value, quoted flag and spans. The lexer owns the prefix table. `SearchTerms::from_query_string` reads the tokens, so the parser stays the reference grammar. A second core entry answers "which token is at the cursor" for the query-box completion. The TUI trigger splits into a note trigger and a query trigger.

Tech stack: Rust. No new crate.

Source of the decisions: the owner's decisions of 2026-12-11, recorded in ADR 0083 by Task 1. Read before you start: `design/adr/0005-query-operator-alphabet.md`, `design/adr/0070-search-ranks-by-bm25-and-relevance-is-the-default-order.md`, decision 4 of `design/adr/0081-a-tag-name-is-one-core-rule-and-tags-have-no-hierarchy.md`, `design/adr/0082-one-core-rule-decides-where-a-tag-counts.md`, and the Query and Search entries in `CONTEXT.md`.

## Global constraints

- Branch `nico2sh/query-lexer`. Do not touch `nico2sh/tags-with-hyphens`.
- The parser of today (`extract_and_consume` in `core/src/index/search_terms.rs`) is the reference grammar. Every other scanner changes to match it.
- `SearchTerms` keeps its 18 fields. The typed filter list (review candidate 3) and the one syntax table (candidate 6) are out of scope.
- `*` keeps its meaning: always a wildcard for `=`, `<`, `>` and `/`, and quote-aware for labels and properties.
- Completion covers only labels, note names and saved searches:
  - Labels: `#` and `lb:`. Note names: `<`, `lk:`, `>`, `fwd:`, `=` and `name:`.
  - Each of these also with `-`, and with or without an open quote.
  - `?` saved searches.
  - No completion for `@`, `/`, `%` or `^`.
- A `*` in a label value still closes the label popup, as the tag names spec says. A wildcard is a search, not a tag name.
- Keep the parse memoised where it is today: `tui/src/components/query_panel.rs:697-703` and GUI `gui/src/workspace/find.rs:530`.
- Visible changes are allowed. The plan names each one, a test pins it, and the final report lists it.
- The owner commits. Do not commit. After each task, stop at its commit point and hand off to the reviewer.
- Test commands: core `cargo test -p kimun_core`, TUI `cargo test -p kimun-notes --lib`, GUI `cargo test -p kimun-gui --bin kimun-gui`. Never `--lib` for the GUI.
- Gates: the CI gate set of `.github/workflows/check.yml`. `round_trip_corpus` and `round_trip_holds_for_random_fragments` stay green. No speed gate: every scan is linear over at most `MAX_QUERY_LEN` (8 KB).

## The grammar the lexer copies

These are the rules of `extract_and_consume`. Keep them exactly, quirks included.

1. Before a token, skip any Unicode whitespace.
2. The token head. Try a negated prefix from `prefix_table()` first (`-name:`, `-=`, and so on). Then try a plain prefix, then an order directive (`-or:`, `or:`, `-^`, `^`). Then try a lone `-`, which makes an excluded term. Otherwise the token is a bare term.
3. A property value or a sort value can carry a quote past a space (`property_term_len`, `quoted_sort_key_len`). Its value is the raw bytes after the prefix, quotes included, and it is not marked quoted.
4. Any other value that starts with `"` or `'` is quoted. It ends at the next quote of the same kind, and the token ends there too, even with no space after it. So `-""q` is the token `-""` and then the token `q`.
5. An unquoted value ends at the next ASCII space only. A tab or a no-break space inside a token is part of it.
6. A quote that never closes makes the token unterminated. It runs to the end of the query.

## Review focus

1. An excluded quoted phrase. `-"foo bar" baz` is two tokens in every consumer. `expand_bare_note_prefixes("-\"x < y\"", "T")` returns the input unchanged. `with_order_directive("-\"a ^title b\"", FileName, true)` keeps the phrase whole. Task 4 tests all three.
2. A sort set after an unterminated quote. Today the new directive lands inside the open quote, and the parser drops it. Task 4 puts the directive before the open token, so it takes effect.
3. Accepting a suggestion inside an open quote. `<"my no` plus `my note` must give `<"my note"`, with the cursor after the closing quote, not `<""my note"`. Task 5 tests the open and the closed form.
4. A label popup in the query box after a non-space char. `(#fo`, `"#fo` and `-"#fo` open no popup, and `#sub/` keeps it open. Task 5 tests each.
5. A query text with a tab or a no-break space inside a token. The lexer, the highlighter and the parser agree that it is one token. Task 3 tests it.

---

### Task 1: ADR 0083 and the glossary entry

Files:
- Create: `design/adr/0083-one-core-lexer-reads-the-query-language.md`
- Modify: `CONTEXT.md` (next to the Query entry)

- [ ] Step 1: Write the ADR in the format of ADR 0082. Status: accepted on 2026-12-11, candidate 2 of the architecture review of 2026-12-11. Context: the six scanners (A to F of the leader handoff `/tmp/tags-with-hyphens-handoff-leader-to-planner-20261211-172523.md`) and the excluded-phrase bug with its three probe results. Decision: the owner's decisions 1 to 10 in plain words. Add the two choices this plan makes:
  - A sort set on a query with an unterminated quote goes before the open token.
  - A `*` in a label value closes the label popup in the query box, as the tag names spec says.
  Consequences: the visible changes listed in Tasks 4 to 6, and that candidates 3 and 6 can build on the lexer later.
- [ ] Step 2: Add this entry to `CONTEXT.md`, next to Query:

```markdown
**Query token**:
One unit of a query as the core query lexer reads it: an optional `-`, an optional field prefix (`#`, `lb:`, `<`, `or:` and the rest of the operator alphabet), and a value that is plain, quoted, or an unterminated quote. Each token knows its field, its negation, its value, whether the value is quoted, and its place in the query text. The parser, the rewriters, the highlighter and the query-box completion all read query tokens.
_Avoid_: term (only a bare full-text token), word, chunk.
```

- [ ] Step 3: Run the design-records gate that `.github/workflows/check.yml` names. Expected: no findings.
- [ ] Step 4: Commit point. Stop and hand off to the reviewer.

### Task 2: The failing agreement test

Files:
- Modify: `core/src/index/search_terms.rs` (test module)

Interfaces:
- Produces: a test helper `fn parser_token_spans(query: &str) -> Vec<Range<usize>>` in the test module. It runs the parser's own loop (`QueryTermExtractor::extract_and_consume`) and records the byte span of the query text each round consumes, trimmed. Task 3 moves it onto the lexer.

- [ ] Step 1: Write the tests.

```rust
const AGREEMENT_INPUTS: &[&str] = &[
    "-\"foo bar\" baz",
    "-\"x < y\"",
    "-\"a ^title b\"",
    "a #t \"open quote #x",
    "%\"due date\"<2025-01-01 ^%\"due date\" %k=\"in progress\"",
    "-\"\"q w\"",
    "a\tb c\u{a0}d",
    "#\"big project\" -lb:'x y' <\"my note\" name:z",
];

#[test]
fn every_scanner_cuts_tokens_where_the_parser_does() {
    for q in AGREEMENT_INPUTS {
        let want = parser_token_spans(q);
        // B: query_tokens, as spans in q
        // C: query_token_spans grouped into tokens (a token is the run of
        //    spans with no whitespace between them)
        assert_eq!(scanner_b_spans(q), want, "B on {q:?}");
        assert_eq!(scanner_c_spans(q), want, "C on {q:?}");
    }
}

#[test]
fn rewriters_keep_an_excluded_phrase_whole() {
    assert_eq!(expand_bare_note_prefixes("-\"x < y\"", "T"), "-\"x < y\"");
    assert_eq!(
        with_order_directive("-\"a ^title b\"", OrderField::FileName, true),
        "-\"a ^title b\" or:file"
    );
    assert_eq!(strip_order_directive("-\"foo bar\" baz"), "-\"foo bar\" baz");
}

#[test]
fn agreement_inputs_round_trip() {
    for q in AGREEMENT_INPUTS {
        assert_round_trips(q);
    }
}
```

Write `scanner_b_spans` and `scanner_c_spans` as test helpers over today's `query_tokens` and `query_token_spans`. Check the exact text `with_order_directive` writes for `FileName` in `order_directive`, and use it.

- [ ] Step 2: Run `cargo test -p kimun_core search_terms`. Expected: `every_scanner_cuts_tokens_where_the_parser_does` fails for B on the first three inputs, and `rewriters_keep_an_excluded_phrase_whole` fails. Put both failure messages in your report. If `agreement_inputs_round_trip` fails, report that too, because it is a parser bug outside this plan.
- [ ] Step 3: Mark the two failing tests `#[ignore = "passes after Task 4 of design/plans/2026-12-11-query-lexer-plan.md"]`. Run `cargo test -p kimun_core`. Expected: pass.
- [ ] Step 4: Commit point. Stop and hand off to the reviewer.

### Task 3: The core lexer, and the parser reads it

Files:
- Create: `core/src/index/query_lexer.rs`
- Modify: `core/src/index/mod.rs` (declare the module), `core/src/lib.rs` (re-export the public items)
- Modify: `core/src/index/search_terms.rs`. `from_query_string` reads tokens. `prefix_table`, `detect_prefix`, `order_prefix`, `quoted_len`, `property_term_len` and `quoted_sort_key_len` move into the lexer module.

Interfaces:
- Produces, re-exported from `kimun_core`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryField { Term, Heading, Name, Path, Label, LinksTo, LinkedFrom, Property, Order }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryToken {
    /// The whole token, `-` and prefix included.
    pub span: Range<usize>,
    pub negated: bool,
    pub field: QueryField,
    /// The prefix as written (`#`, `lb:`, `^`, `or:`), without the `-`.
    /// Empty for a bare term and for a lone `-`.
    pub prefix: Range<usize>,
    /// The value as the parser reads it: inside the quotes for a quoted
    /// value, the raw bytes after the prefix otherwise (rule 3 included).
    pub value: Range<usize>,
    /// The value is a quoted value (rule 4). False for rule 3 values.
    pub quoted: bool,
    /// The token is an unclosed quote that runs to the end (rule 6).
    pub unterminated: bool,
}

pub fn lex_query(query: &str) -> Vec<QueryToken>;
```

Field names follow the builder rows:

- `Heading` is `@`/`in:`, and `Name` is `=`/`name:`.
- `Path` is `/`/`pt:`, and `Label` is `#`/`lb:`.
- `LinksTo` is `<`/`lk:`, and `LinkedFrom` is `>`/`fwd:`.
- `Property` is `%`/`prop:`, and `Order` is `^`/`or:`.
 For `Order`, ascending is `!negated`. The lexer does not truncate: `from_query_string` truncates to `MAX_QUERY_LEN` first, as today.

- [ ] Step 1: Write the failing lexer tests in `query_lexer.rs`:

```rust
#[test]
fn an_excluded_quoted_phrase_is_one_token() {
    let t = lex_query("-\"foo bar\" baz");
    assert_eq!(t.len(), 2);
    assert!(t[0].negated && t[0].quoted && t[0].field == QueryField::Term);
    assert_eq!(&"-\"foo bar\" baz"[t[0].value.clone()], "foo bar");
}

#[test]
fn a_quoted_value_ends_its_token_at_the_closing_quote() {
    let q = "-\"\"q w\"";
    let spans: Vec<&str> = lex_query(q).iter().map(|t| &q[t.span.clone()]).collect();
    assert_eq!(spans, ["-\"\"", "q", "w\""]);
    assert!(lex_query(q)[2].unterminated);
}

#[test]
fn only_an_ascii_space_ends_an_unquoted_value() {
    let q = "a\tb c\u{a0}d";
    let spans: Vec<&str> = lex_query(q).iter().map(|t| &q[t.span.clone()]).collect();
    assert_eq!(spans, ["a\tb", "c\u{a0}d"]);
}

#[test]
fn property_and_sort_values_carry_their_quotes() {
    let q = "%\"due date\"<2025-01-01 ^%\"due date\"";
    let t = lex_query(q);
    assert_eq!(&q[t[0].value.clone()], "\"due date\"<2025-01-01");
    assert!(!t[0].quoted);
    assert_eq!(t[1].field, QueryField::Order);
    assert_eq!(&q[t[1].value.clone()], "%\"due date\"");
}

#[test]
fn long_and_short_forms_and_negation() {
    for (q, field, negated) in [
        ("lb:x", QueryField::Label, false), ("-#x", QueryField::Label, true),
        ("-lk:x", QueryField::LinksTo, true), ("fwd:x", QueryField::LinkedFrom, false),
        ("-or:title", QueryField::Order, true), ("-", QueryField::Term, true),
    ] {
        let t = &lex_query(q)[0];
        assert_eq!((t.field, t.negated), (field, negated), "{q}");
    }
}
```

- [ ] Step 2: Run `cargo test -p kimun_core query_lexer`. Expected: compile errors.
- [ ] Step 3: Write `lex_query` by the grammar section above. Move the prefix table and the quote helpers into the lexer module.
- [ ] Step 4: Rewrite `from_query_string` to loop over `lex_query`. An unterminated token, and a token whose value the field rejects, goes to `unparsed` as `query[token.span]`, as today. Delete `QueryTermExtractor` and `extract_and_consume`. Move `parser_token_spans` in the tests onto `lex_query`, and keep the old helper's expectations: write them down as literal span lists for the eight inputs first, so the test still compares with the old parser.
- [ ] Step 5: Run `cargo test -p kimun_core`. Expected: pass, the round-trip corpus and the random round trip included. The two tests marked in Task 2 stay ignored.
- [ ] Step 6: Commit point. Stop and hand off to the reviewer.

### Task 4: The rewriters and the highlighter read the lexer

Files:
- Modify: `core/src/index/search_terms.rs`. Change `expand_bare_note_prefixes`, `strip_order_directive`, `with_order_directive`, `query_token_spans` and `query_has_unterminated_quote`. Delete `next_token` and `query_tokens`.

Interfaces:
- Consumes from Task 3: `lex_query`, `QueryToken`, `QueryField`.
- Produces: no signature change. `query_token_spans` keeps `QueryTokenSpan` and `QueryTokenClass`, so `tui/src/components/query_highlight.rs` does not change.

Behavior:
- `expand_bare_note_prefixes`: a bare token has an empty, unquoted value and the field `LinksTo`, `LinkedFrom` or `Name`. Copy the text between tokens as written.
- `strip_order_directive`: drop every `Order` token. Join the other tokens with one space, as today. An unterminated token is kept whole.
- `with_order_directive`: when the last token is unterminated, put the new directive before it. Otherwise append it, as today.
- `query_token_spans`: one span for the `-`, one for the prefix, and one for the value with its quotes. The classes stay as today (`value_class`, `Quoted`, `Unterminated`).

Visible changes in this task:
- An excluded quoted phrase stays whole in the `<` and `>` sugar, in strip and in set sort.
- A sort set on a query that ends in an unterminated quote now takes effect.

- [ ] Step 1: Remove the `ignore` of the two Task 2 tests. Add:

```rust
#[test]
fn a_sort_set_after_an_open_quote_takes_effect() {
    let q = with_order_directive("foo \"bar", OrderField::Title, true);
    assert_eq!(q, "foo or:title \"bar");
    assert_eq!(SearchTerms::from_query_string(&q).order_by.len(), 1);
}

#[test]
fn highlight_spans_follow_the_lexer() {
    // For every input of AGREEMENT_INPUTS and round_trip_corpus, the spans
    // of query_token_spans, grouped into tokens, equal lex_query's spans.
}
```

Check the exact text of the title directive in `order_directive`.

- [ ] Step 2: Run `cargo test -p kimun_core search_terms`. Expected: the four tests fail.
- [ ] Step 3: Rewrite the five functions. Delete `next_token` and `query_tokens`, and the `-` and prefix matching inside `query_token_spans`.
- [ ] Step 4: Run `cargo test -p kimun_core` and `cargo test -p kimun-notes --lib`. Expected: pass. The TUI suite covers `vars.rs`, `find.rs`, `sort.rs` and `pickers/search.rs`, which call these functions.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 5: Token at cursor, and the query trigger

Files:
- Modify: `core/src/index/query_lexer.rs` (add the cursor entry)
- Create: `tui/src/logic/autocomplete/query_trigger.rs`
- Modify: `tui/src/logic/autocomplete/trigger.rs`. Keep only the note trigger. Delete `TriggerOptions`, the `?` branch and the link-filter scan.
- Modify: `tui/src/logic/autocomplete/engine.rs`. Pick the trigger by mode. Drop `trigger_opts` and `with_trigger_opts`. Accept inside a quote.
- Modify: `tui/src/logic/autocomplete/mod.rs`, `tui/src/components/autocomplete/mod.rs`, `tui/src/components/autocomplete/controller.rs`, `tui/src/components/search_list/mod.rs:235`, `gui/src/workspace/input_autocomplete.rs:122` (remove `TriggerOptions`)

Interfaces:
- Produces in core, re-exported from `kimun_core`:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryTokenAt {
    pub field: QueryField,
    pub negated: bool,
    /// The value typed so far: from the value start to the cursor,
    /// without the opening quote.
    pub typed: String,
    /// Bytes of `typed` in the query: value start .. cursor.
    pub span: Range<usize>,
    /// The quote that opens the value, when it is quoted.
    pub quote: Option<char>,
    /// The quote is still open (the token is unterminated).
    pub open: bool,
}

/// The token whose value holds `cursor` (value start <= cursor <= value
/// end), or None. A cursor on the `-` or inside the prefix is in no value.
pub fn query_token_at(query: &str, cursor: usize) -> Option<QueryTokenAt>;
```

- Produces in the TUI:
  - `pub fn detect_query_trigger(text: &str, cursor: usize) -> Option<TriggerContext>` in `query_trigger.rs`.
  - `TriggerContext` gains `pub quote: Option<char>` and `pub quote_open: bool`. The note trigger sets `None` and `false`.
  - `detect_trigger(text, cursor)` and `detect_trigger_with_oracle(text, cursor, oracle)` stay for the note trigger, without options. The note trigger always uses the header rule and the zone vetoes, and never the `?` rule.

Query trigger behavior:
- A leading `?` (only spaces or tabs before it) gives the `SavedSearch` trigger, as today. This check comes first.
- Otherwise ask `query_token_at`. `Label` gives `Hashtag`. `LinksTo`, `LinkedFrom` and `Name` give `LinkFilter`, with `opener` `<`, `>` and `=` for the short and the long form. Any other field gives `None`.
- A `Label` whose typed value holds `*` gives `None`.
- `query` is `typed`, `replace_range` and `anchor_col` come from `span`.

Engine behavior:
- Mode `SearchQuery` calls `detect_query_trigger` and builds no zones. The other modes call the note trigger with the lazy zone oracle, as today.
- Accept in `SearchQuery` mode, for `Hashtag` and `LinkFilter`: when the trigger has a quote, insert the raw name. If `quote_open`, also insert the closing quote, and put the cursor after it. Without a quote, insert `label_query_term` (without the `#`) or `quote_query_term`, as today.

Visible changes in this task:
- `(#fo`, `"#fo` and `-"#fo` no longer open the label popup in the query box.
- Long forms complete: `lb:`, `lk:`, `fwd:`, `name:` and their `-` forms.
- A quoted value completes, open or closed: `<"my n`, `#"big p`.
- A note-name value completes up to the next space, whatever its chars, for example `<a(b`.
- The query panel and the note browser no longer defer `#` at the start of the query, and no longer use Markdown zones. They had kept the editor defaults.

- [ ] Step 1: Write the failing core tests in `query_lexer.rs`:

```rust
#[test]
fn token_at_cursor_in_every_completion_form() {
    let at = |q: &str| query_token_at(q, q.len()).map(|t| (t.field, t.negated, t.typed, t.quote, t.open));
    assert_eq!(at("#fo"), Some((QueryField::Label, false, "fo".into(), None, false)));
    assert_eq!(at("-lb:fo"), Some((QueryField::Label, true, "fo".into(), None, false)));
    assert_eq!(at("x <\"my n"), Some((QueryField::LinksTo, false, "my n".into(), Some('"'), true)));
    assert_eq!(at("fwd:"), Some((QueryField::LinkedFrom, false, "".into(), None, false)));
    assert_eq!(at("(#fo"), Some((QueryField::Term, false, "(#fo".into(), None, false)));
    assert_eq!(at("x "), None);
}

#[test]
fn token_at_cursor_inside_a_closed_quote() {
    let q = "#\"big pr\" x";
    let t = query_token_at(q, 7).unwrap();
    assert_eq!((t.typed.as_str(), t.quote, t.open), ("big p", Some('"'), false));
}
```

Check the byte offsets in the second test against the string before you run it.

- [ ] Step 2: Write the failing TUI tests in `query_trigger.rs` (tests module), with a helper `q(text) = detect_query_trigger(text, text.len())`:
  - `q("(#fo")`, `q("\"#fo")` and `q("-\"#fo")` are `None`.
  - `q("#sub/")` gives `Hashtag` with query `sub/`. `q("#sub*")` is `None`.
  - `q("-lk:pro")` gives `LinkFilter` with opener `<` and query `pro`.
  - `q("<\"my n")` gives `LinkFilter` with query `my n`, quote `Some('"')`, `quote_open` true.
  - `q("?mor")` gives `SavedSearch` with query `mor`.
  - `q("@sec")`, `q("/dir")`, `q("%k")` and `q("^ti")` are `None`.
  Move the query-box cases from `trigger.rs` tests here. In the engine tests, add `accepting_inside_an_open_quote_closes_it`: the text `<"my no`, the suggestion `my note`, gives `<"my note"` with the cursor at the end. Add `accepting_inside_a_closed_quote_keeps_one_closing_quote` for `<"my no"` with the cursor before the closing quote. It gives `<"my note"`.
- [ ] Step 3: Run `cargo test -p kimun_core query_lexer` and `cargo test -p kimun-notes --lib autocomplete`. Expected: the new tests fail.
- [ ] Step 4: Write `query_token_at`, the query trigger, and the engine changes. Remove `TriggerOptions` and its callers.
- [ ] Step 5: Run `cargo test -p kimun_core`, `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass. A random GUI test fails in about one of three full runs under load. Run it again before you debug it.
- [ ] Step 6: Commit point. Stop and hand off to the reviewer.

### Task 6: The builder text row and the variable check read the lexer

Files:
- Modify: `tui/src/logic/query/builder.rs` (`text_terms`, line 180)
- Modify: `tui/src/logic/query/vars.rs` (`query_is_unresolvable`, line 63)

Interfaces:
- Consumes from Task 3: `lex_query`.

Behavior:
- `text_terms(value)`: read `lex_query(value)`. A quoted bare term gives its value as written, not trimmed. Any other token gives its whole source text (`#draft` stays text, because a Text row's prefixes are literal). An unterminated token gives `None`, as today.
- `query_is_unresolvable`: in place of `split_whitespace`, read the tokens of `strip_order_directive(&expanded)` with `lex_query`, and test each token's source text for `VAR_NOTE`.

Visible changes in this task:
- A Text row `#"a b"` is one term, `#"a b"`, in place of two (`#"a` and `b"`).
- A Text row phrase keeps its inner edge spaces: `" a "` gives ` a `, as the parser reads it.
- The variable check reads a quoted phrase as one token. So a phrase that holds `{note}` counts as a token that needs the note.

- [ ] Step 1: Write the failing tests:
  - In `builder.rs` tests, `a_text_row_reads_tokens_as_the_parser_does`: `text_terms("#\"a b\" c")` is `Some(["#\"a b\"", "c"])`, and `text_terms("\" a \"")` is `Some([" a "])`.
  - In `vars.rs` tests, `a_quoted_phrase_with_the_note_variable_is_one_token`: with no note open, `query_is_unresolvable("\"{note} x\"", &ctx)` is true, and `query_is_unresolvable("\"a b\" <", &ctx)` is false.
  Check both `vars.rs` expectations against today's code first. If today already gives the same answer, keep the test as a pin and say so in your report.
- [ ] Step 2: Run `cargo test -p kimun-notes --lib query`. Expected: the new tests fail where today's code differs.
- [ ] Step 3: Make the two changes.
- [ ] Step 4: Run `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass.
- [ ] Step 5: Commit point. Stop and hand off to the reviewer.

### Task 7: Remove what is left, and the final gates

Files:
- Modify: `core/src/index/search_terms.rs`. Delete each helper that the lexer replaced. If nothing reads `ElementType`, delete it. Update the doc comments that name `next_token` or `extract_and_consume`, or that say the lexer follows the parser.
- Modify: `tui/src/logic/autocomplete/trigger.rs` (comments that describe the query box)

- [ ] Step 1: Delete the dead code. Run `cargo build --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: no dead-code warning, no error.
- [ ] Step 2: Search `docs/` and `skills/` for text that describes the query-box popup or the cases this plan changes. If a sentence is now wrong, update it. Leave the others. If you change `skills/kimun-cli/SKILL.md`, make the same change in `tui/src/cli/commands/skill/kimun-cli.md`.
- [ ] Step 3: Run the full CI gate set from `.github/workflows/check.yml`. Expected: green.
- [ ] Step 4: Commit point. Hand off to the reviewer. The reviewer hands the final result to the leader. The final report lists every visible change of Tasks 4, 5 and 6. It also gives this release note text. The owner adds it to the next release note:

```markdown
## Search box
The search box now completes tags and note names in every form: `lb:`, `lk:`, `fwd:` and `name:`, with `-`, and inside quotes (`<"my note`). A tag popup no longer opens after a bracket or a quote, such as `(#tag`. Setting a sort no longer breaks an excluded phrase such as `-"foo bar"`.
```

## Amendment, 2026-12-12: corrections found in the build

The build and the review found three places where the code is right and the plan text above is not. The tasks above stay as written. These corrections take precedence over them.

1. Task 3, test `a_quoted_value_ends_its_token_at_the_closing_quote`. In `-""q w"`, the token `w"` is a plain term, not an unterminated token. Its value starts with `w`, so rule 4 and rule 6 do not apply to it. The parser reads it the same way, so nothing visible changes. The test asserts that the third token is not unterminated.
2. Task 4, `strip_order_directive`. The rule "drop every `Order` token" and the rule "keep an unterminated token whole" conflict for an unterminated sort token such as `-^"b c`. The unterminated rule wins: the token stays, so the user's text stays. The parser does not read it as a sort in either case.
3. Task 5, visible changes. The last item of the list does not happen. At `a6f5bbaa`, `SearchList::assemble` and `gui/src/workspace/input_autocomplete.rs` already turned off the `#` header rule and the Markdown zones. So the query panel, the note browser and the GUI query field never used the editor rules. Removing `TriggerOptions` changes nothing for them.
