# 0084. Search filters are one typed list

Date: 2026-12-12

## Status

Accepted on 2026-12-12. Candidate 3 of the architecture review of 2026-12-11. Plan: `design/plans/2026-12-12-typed-filters-plan.md`.

## Context

`SearchTerms` in `core/src/index/search_terms.rs` holds a parsed query in 18 fields. Six text kinds each have a field and an excluded twin: full-text terms, headings, names, paths, links and forward links. Labels and properties have their own fields and twins. Then come `order_by` and `unparsed`.

The mapping from a query kind to its field is written five times:

- The parser match in `SearchTerms::from_query_string`.
- The writer, `SearchTerms::to_query_string`.
- The seven `add_*_query` functions of the index.
- `BuilderModel::from_query` in the TUI query builder.
- `BuilderModel::terms`, which builds the terms back from the builder rows.

Each kind also decides its own match mode in its index function. For example, `add_filename_query` looks for a `*`, and `path_term_conditions` looks for a `*` and a trailing separator. So the rule for one kind is far from the place where the query is parsed.

Two faults come from this:

- A quoted trailing `*` in a text or `@` term is a prefix, because the index reads the `*` and never sees the quote. `"foo*"` finds `foodie`. A quoted `*` in a label or a property is literal.
- A directory filter keeps the case the user typed, but the index stores `basePath` in lowercase. So `/Work/` finds nothing, while `/work/` and `/Work` find the folder.

## Decision

The owner decided on 2026-12-12:

1. This is a refactor that keeps every search result the same. Visible changes happen only where the owner approved one by name (decisions 6 and 7). Each has its own test.
2. The first task pins the results of today. A corpus of queries runs against a small test vault. The test compares the notes found, their order and the written query text. It passes before the change and after it.
3. Candidate 4 (core says whether a query is ranked) and candidate 6 (one syntax table) stay out. Candidate 4 comes next, on top of this work.
4. The shape is `Filter { kind, negated, value }`. The kind is text, heading, name, path, links to, linked from, label or property. The sort directives and the unparsed tail stay separate lists.
5. Each value carries its match mode, which the parser decides once. Each kind keeps its current rule. Only the place where the rule is decided moves. Decision 4 of ADR 0081 (the label wildcard) stays.
6. Visible change: a quoted trailing `*` in a text or `@` term is literal. `"foo*"` searches the word `foo`, not the prefix. This matches labels and properties.
7. Conditional visible change: if the pinning test proves that `/Work/` misses, the index lowercases a directory value as it stores `basePath`. If it does not miss, this item goes.
8. The case and accent differences between kinds stay out of scope. They are a known follow-up, below.
9. The writer keeps the grouped order of today: positives by kind, then exclusions, then properties, then sort directives in typed order, then the unparsed tail.
10. The fields of `SearchTerms` become private. Its interface is `filters()`, plus a few constructors and the accessors for the sort directives and the unparsed tail. The TUI builder, sort and emphasis read filters by kind.
11. Deduplication stays. Labels, links, forward links and properties are deduplicated. Text, names and paths are not.
12. The seven SQL functions stay, and each one takes the filters of its kind. The SQL text does not change. The one exception is decision 7, and only after the test proves the miss.
13. The unit is called a search filter. `CONTEXT.md` has the entry.

The plan adds choices of its own:

- A filter value has three forms: a pattern (text and a match mode), a `LabelFilter` and a `PropertyFilter`. Labels and properties keep their own public types.
- `Filter::parse(kind, negated, raw, quoted)` is the one place that decides a match mode. The TUI builder calls it too.
- `SearchTerms` stores its filters in the grouped order of the writer. So `a #x` and `#x a` give equal terms, as with the 18 fields.
- The pattern text stays as the user wrote it (`foo*`, `work/`). The index strips what the mode names. So the emphasis needles and the written query do not change.
- For decision 7, only the bound value of a directory filter is lowercased, not the written query.

## Considered options

- Keep the 18 fields and add a match mode beside each one. Rejected: the mapping stays in five places, and a new kind still touches all of them.
- One filter type with the label and property rules folded into a pattern. Rejected: labels and properties already own public types with tests, and their quoting rules differ from text.
- Fix the two faults in the index functions only. Rejected: the mode rule stays split from the parser, and the quote is not visible in the index.

## Consequences

- Visible changes:
  - `"foo*"` and `@"tas*"` search the literal word. `foo*` and `@tas*` stay prefix searches. The writer and the builder Text row keep the quotes, so a literal reads back as a literal.
  - The query builder writes repeated Tag, Links to, Linked from and Property rows once. So two Tag rows `x` give `#x`, not `#x #x`. The search does not change, because the parser already dropped the repeat. Repeated Text, Name, Heading and Folder rows stay.
  - If the pinning test proves the miss, `/Work/` finds the notes in `work`. The test on 2026-12-12 proved it, so this change happens.
- A new filter kind touches the kind enum, the parse rule and one index function.
- Candidate 4 can read the filter list to tell whether a query is ranked.

## Known follow-up

The case and accent rules differ between kinds, and this change keeps them:

- Labels and links do not fold accents. Properties do.
- `=` folds ASCII case only.

## Amendment, 2026-12-12: core says whether a query is ranked

`SearchTerms::is_ranked` answers whether the index orders a query by relevance. It reads the same list of scored filters as the BM25 scoring expression, so the two cannot disagree. The TUI function `ranks_by_relevance` is now a wrapper over it, and the sort chip of the TUI and the GUI reads it. This is candidate 4 of the architecture review of 2026-12-11. Nothing visible changes.

## Amendment, 2026-12-12: review notes

A code review of the branch added three notes.

- Visible change: a literal `"foo*"` gets the stems and the synonyms of the word `foo`, as `foo` does. Before, the synonym lookup got the text with its `*`, so no synonym matched.
- The match mode is not the only place that reads the `*` of a text term. `positive_match` in `core/src/index/match_expr.rs` also checks for a lone `*` (`t != "*"`), because a lone `*` is `Literal` but never had stems. It also drops a trailing `*` before the stem and synonym lookups. If the mode rule for text changes, change these two checks too.
- The list of scored kinds and their stem flags is `SCORED_KINDS` in `core/src/index/search_filter.rs`. So `SearchTerms` does not depend on the SQL builder. The FTS column of each kind stays in `match_expr.rs`.
