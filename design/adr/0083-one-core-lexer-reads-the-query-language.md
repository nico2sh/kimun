# 0083. One core lexer reads the query language

Date: 2026-12-11

## Status

Accepted on 2026-12-11. Candidate 2 of the architecture review of 2026-12-11. Plan: `design/plans/2026-12-11-query-lexer-plan.md`.

## Context

ADR 0005 gave the query language one operator alphabet. But six scanners read query text, and each one cuts it into tokens in its own way.

- A. The parser, `extract_and_consume` in `core/src/index/search_terms.rs`, driven by `SearchTerms::from_query_string`. Search runs on its result.
- B. `next_token` and `query_tokens` in the same file. The query rewriters use them: `expand_bare_note_prefixes` (the bare `<` and `>` sugar), `strip_order_directive` and `with_order_directive` (set sort).
- C. `query_token_spans`, with its own copy of the `-` and prefix matching. The query highlight and `query_has_unterminated_quote` use it.
- D. The autocomplete trigger in `tui/src/logic/autocomplete/trigger.rs`. It scans back from the caret, with query flags in `TriggerOptions` for the query box. The GUI uses the same engine.
- E. The builder `text_terms` in `tui/src/logic/query/builder.rs`. It splits a Text row by hand.
- F. `query_is_unresolvable` in `tui/src/logic/query/vars.rs`. It runs `split_whitespace` on the query, which breaks a quoted phrase.

A probe on 2026-12-11 showed that B splits an excluded quoted phrase at the space. B runs its quote scan on a value that still starts with `-`, so it does not see the quote.

| Input | Result |
|---|---|
| `-"foo bar" baz`, cut into tokens | A and C give `-"foo bar"` and `baz`. B gives `-"foo`, `bar"` and `baz`. |
| `expand_bare_note_prefixes("-\"x < y\"", "T")` | `-"x <T y"`: the `<` inside the phrase is expanded. |
| `with_order_directive("-\"a ^title b\"", FileName, true)` | `-"a b" or:file`: the phrase loses a word. |

## Decision

The owner decided on 2026-12-11:

1. The parser (A) is the reference grammar. The scanners B to F change to match it.
2. The scope is one core lexer, its consumers in core, the query-box completion, and the scanners E and F. The typed filter list (candidate 3) and one syntax table (candidate 6) stay out. The lexer holds the prefix table, so candidate 6 can use it later.
3. Visible changes are allowed. The plan names each one and tests it, and the final report lists it.
4. The first task is a test that fails before the move. A parse, a write back and a second parse give the same `SearchTerms`. Every consumer cuts the same token spans as the parser. The test includes the excluded-phrase inputs above.
5. The lexer move fixes the excluded-phrase bug. There is no separate fix. The plan lists it as a visible change with its own test.
6. Each query token carries its field, its negation, its value, a quoted flag and its span. `SearchTerms` keeps its 18 fields for now.
7. `*` keeps its meaning. It is always a wildcard for `=`, `<`, `>` and `/`. For labels and properties, a `*` inside quotes is literal.
8. Completion covers only the value kinds that the query box completes today, in every form:
   - Labels: `#` and `lb:`. Note names: `<` and `lk:`, `>` and `fwd:`, `=` and `name:`.
   - Each of these also with `-`, and with or without an open quote.
   - Saved searches after `?`.
   - No completion for `@`, `/`, `%` or `^`.
9. `#` in the query box follows the query label rule, with the same token-start check as the link filters. `(#fo`, `"#fo` and `-"#fo` no longer open the popup. `#sub/` keeps it open.
10. Core answers "which token is at the cursor": the field, the value typed so far, its span and the quote. The trigger splits in two. The note trigger keeps the Markdown rules and the tag placement vetoes of ADR 0082. The query trigger asks core. The query flags leave `TriggerOptions`.
11. The unit is called a query token. `CONTEXT.md` has the entry.

The plan adds choices of its own:

- If a query ends in an unterminated quote, set sort puts the new directive before the open token. So the directive takes effect. Before, it landed inside the open quote, and the parser dropped it.
- A `*` in a label value closes the label popup in the query box, as the tag names spec says. A wildcard is a search, not a tag name.
- `TriggerOptions` goes away. The engine picks the note trigger or the query trigger by its mode.
- If the user accepts a suggestion inside a quote, the engine inserts the raw name. If the quote is still open, it also inserts the closing quote.

## Considered options

- Fix the quote scan of B only. Rejected: it fixes one bug, and six scanners stay free to drift again.
- Make the highlighter (C) the reference. Rejected: search results come from the parser, so the parser must define what a token is.
- Move the typed filter list (candidate 3) in the same change. Rejected: it touches every caller of the 18 fields. The lexer comes first, and the filter list can build on it.

## Consequences

- Visible changes:
  - An excluded quoted phrase stays whole in the `<` and `>` sugar, in strip sort and in set sort.
  - A sort set on a query that ends in an unterminated quote takes effect.
  - `(#fo`, `"#fo` and `-"#fo` no longer open the label popup in the query box.
  - The long forms `lb:`, `lk:`, `fwd:` and `name:` complete, also with `-`.
  - A quoted value completes, open or closed: `<"my n`, `#"big p`.
  - A note-name value completes up to the next space, whatever its chars, for example `<a(b`.
  - The query panel and the note browser no longer defer `#` at the start of the query, and no longer use Markdown zones. They kept the editor defaults before.
  - A Text row `#"a b"` in the query builder is one term, not two. A Text row phrase keeps its inner edge spaces.
  - The `{note}` check reads a quoted phrase as one token.
- The typed filter list (candidate 3) and one syntax table (candidate 6) can build on the lexer later.
- The note trigger and the query trigger are separate. A rule for one of them does not leak into the other.

## Amendment, 2026-12-12: review notes

A holistic code review found one visible change that the Consequences list missed. In the query box, the label popup stays open after any character except a space, as in `#foo.` or `#a--`. Before, a character outside the tag-name rule closed it. Suggestions still insert exact labels.

The Consequences list also names a change that did not happen. It says that the query panel and the note browser no longer defer `#` and no longer use Markdown zones. Those hosts already had both turned off at `a6f5bbaa`, so their behavior did not change.

The review found more visible changes that the Consequences list missed:

- A Text row `-"a b"` in the query builder is one term, not two. A prefix is literal in a Text row, so the excluded phrase stays as written.
- Strip sort no longer removes a sort that is inside an open quote. `strip_order_directive("^%\"due")` keeps the text, and `foo "bar ^title` is not stripped. So the search picker runs an empty search for a moment while the user types a quoted sort key.
- In the query box, `##tag` with the cursor after the first `#` opens the label popup. This matches the parser, which reads `##tag` as the label `#tag`.
- A bare `<`, `>` or `=` before trailing whitespace, such as a tab, now expands. `expand_bare_note_prefixes("<\t", "T")` gives `<T\t`. This matches the parser.
- The red underline of an open quote stops before trailing spaces, because `query_lexer.rs` trims the end of the query. While the user types `foo "big `, the underline no longer runs to the end of the line.

The review also found two bugs, and the fixes change what the user sees:

- If the user accepts the current open note inside a quote, as in `<"`, the query box writes `<{note}`. The user's quote goes. Before the fix, it wrote `<"{note}"`. The note name is quoted again when the query runs, so a name with a space gave a full-text search.
- A Text row that the builder reads from a query quotes any term that the lexer does not read back as itself. For example, the query `'#"abc'` gives the row `'#"abc'`, and `'#"x"y'` gives `'#"x"y'`. Before the fix, these rows showed the term without quotes. The row `#"abc` then wrote nothing, and `#"x"y` split into two terms. A row that the user types as `#"x"y` still gives the two terms `#"x"` and `y`, as the lexer reads them.
