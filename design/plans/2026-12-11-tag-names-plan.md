# Tag names with hyphens, slashes and Unicode letters: implementation plan

> For agentic workers: use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to carry out this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: inline tags accept `-`, `/` and letters, digits and marks of any script, and a label search accepts `*` wildcards.

Architecture: one tag-name rule lives in `kimun_core::note::scan`. The core scanner, `is_hashtag_label` and the shared autocomplete trigger call it. Label search terms carry a `wildcard` flag, like property filters, and a wildcard term becomes a `LIKE` lookup.

Tech stack: Rust, the `regex` crate (Unicode classes `\p{L}`, `\p{N}`, `\p{M}`), SQLite through `sqlx`.

Spec: `design/specs/2026-12-11-tag-names-design.md`. Decision record: `design/adr/0081-a-tag-name-is-one-core-rule-and-tags-have-no-hierarchy.md`.

## Global constraints

- The tag regex is exactly `#(?P<ht_text>[\p{L}\p{N}\p{M}_]+(?:[-/][\p{L}\p{N}\p{M}_]+)*)`.
- Digit-only tags stay tags (`#2024`).
- `#sub` finds only the tag `sub`. No prefix matching, no hierarchy, the TAGS view stays flat.
- `site.com/#section` still gives the tag `section`.
- Labels stay stored lowercased.
- In an unquoted label term, `*` is a wildcard. In a quoted label term, `*` is literal. `%`, `_` and `\` in a label are always literal.
- The owner commits. Do not commit. Each task ends at a commit point: stop there and report.
- Test commands: core with `cargo test -p kimun_core`, the TUI with `cargo test -p kimun-notes --lib`, the GUI with `cargo test -p kimun-gui --bin kimun-gui`. Never `--lib` for the GUI.
- Do not hardcode the `.md` extension or `/` as a path separator. The `/` in a tag name is a name character and not a path separator, so the tag rule can name it.

## Review focus

1. A tag next to a combining mark or a non-Latin letter. For example `é#tag` or `#tag` followed by U+0301. The guard must block both, the same way in the scanner and in the trigger. Test in Task 1 and Task 3.
2. A frontmatter label that holds `*`, `%` or `_` (`tags: ["a*b", "50%"]`). A search written for it from the TAGS view, a facet or the query builder must find only that label, not a wildcard set. Test in Task 2.
3. The round trip query text to `SearchTerms` to query text. `#sub/*` stays a wildcard and `#"a*b"` stays literal after `to_query_string`. The query builder keeps a literal-`*` label as a raw row. Test in Task 2.
4. Typing `#sub/` in the editor or the query box. The popup stays open and suggests `sub/...` tags. Typing a second `/` or a `*` closes it. Test in Task 3.
5. A `#` in the middle of a word with a hyphen, for example `well-#known` or `x-#tag`. Today the `-` before `#` does not block a tag. That stays so, in both scanner and trigger. Test in Task 1.

---

### Task 1: The tag-name rule in core

Files:
- Modify: `core/src/note/content_extractor.rs` (`HASHTAG_RX` at line 22, `label_matches_inner` at line 665, test `hashtag_terminates_at_non_label_char` at line 2250)
- Modify: `core/src/note/mod.rs` (`pub mod scan` re-exports at line 62, `is_hashtag_label` doc and doctest at line 104)
- Modify: `core/src/index/mod.rs` (`VERSION` at line 159 and the version comment block above it)
- Review: `core/tests/snapshots/` through `core/tests/extraction_snapshot.rs`

Interfaces:
- Produces, all re-exported from `kimun_core::note::scan`:
  - `pub fn is_tag_name_char(c: char) -> bool`. True for `\p{L}`, `\p{N}`, `\p{M}` and `_`.
  - `pub fn tag_name_end(text: &str, start: usize) -> usize`. The byte end of the longest tag name that starts at `start` (the byte after the `#`). If no name starts at `start`, it returns `start`. If `start` is past the end or not on a char boundary, it also returns `start`.
  - `pub fn is_tag_at_word_boundary(text: &str, hash: usize, name_end: usize) -> bool`. If the char before `hash` is a name char, `#` or `&`, it returns false. If the char at `name_end` is a name char or `#`, it returns false. Otherwise it returns true.

Implementation note: define the class once as a string constant, `[\p{L}\p{N}\p{M}_]`. Build three regexes from it. The first is `HASHTAG_RX`. The second is an anchored name regex for `tag_name_end`, run on `&text[start..]`. The third is an anchored one-char regex for `is_tag_name_char`, run on `c.encode_utf8(&mut [0; 4])`. The regex crate has no other way to test `\p{M}` on a `char`, and this keeps one definition. `label_matches_inner` replaces its two inline closures with `is_tag_at_word_boundary(text, m.start(), m.end())`. The guard now uses `is_tag_name_char` in place of `is_alphanumeric() || '_'`, so a mark next to a tag also blocks it.

- [ ] Step 1: Write the failing tests in the `content_extractor.rs` test module. Add a test helper `fn names(text: &str) -> Vec<&str>` that collects `crate::note::scan::label_matches(text).map(|m| m.name)`.

```rust
#[test]
fn tag_names_take_hyphens_slashes_and_unicode() {
    assert_eq!(names("x #my-tag y"), ["my-tag"]);
    assert_eq!(names("x #sub/tag-name y"), ["sub/tag-name"]);
    assert_eq!(names("#café #日本 #नमस्ते"), ["café", "日本", "नमस्ते"]);
    assert_eq!(names("year #2024"), ["2024"]);
}

#[test]
fn tag_name_separators_at_the_edges_stay_text() {
    assert_eq!(names("see #todo- later"), ["todo"]);
    assert_eq!(names("#a/b/ end"), ["a/b"]);
    assert_eq!(names("#a//b #c--d"), ["a", "c"]);
    assert!(names("#-x #/route").is_empty());
}

#[test]
fn tag_guard_uses_the_unicode_name_class() {
    assert!(names("é#tag").is_empty());
    // A mark is a name char: it continues the tag, and it blocks a tag after it.
    assert_eq!(names("#tag\u{0301}x"), ["tag\u{0301}x"]);
    assert!(names("a\u{0301}#tag").is_empty());
    assert!(names("&#39;").is_empty());
    assert_eq!(names("x-#tag well-#known"), ["tag", "known"]);
    assert_eq!(names("site.com/#section"), ["section"]);
}

#[test]
fn tag_name_end_follows_the_rule() {
    use crate::note::scan::tag_name_end;
    assert_eq!(tag_name_end("#a-b c", 1), 4);
    assert_eq!(tag_name_end("#a-", 1), 2);
    assert_eq!(tag_name_end("#-a", 1), 1);
    assert_eq!(tag_name_end("#é", 1), 3);
    assert_eq!(tag_name_end("#é", 2), 2); // not a char boundary
    assert_eq!(tag_name_end("#", 5), 5);
}
```

Change `hashtag_terminates_at_non_label_char` to expect `["tag-with-dash"]`, and rename it `hashtag_keeps_inner_hyphens`.

- [ ] Step 2: Add the `is_hashtag_label` cases as a doctest in `core/src/note/mod.rs`, in place of the current `assert!(!is_hashtag_label("my-tag"))`:

```rust
assert!(is_hashtag_label("rust_2024"));
assert!(is_hashtag_label("my-tag"));
assert!(is_hashtag_label("sub/tag"));
assert!(is_hashtag_label("café"));
assert!(!is_hashtag_label("a-"));
assert!(!is_hashtag_label("a//b"));
assert!(!is_hashtag_label("big project"));
```

Rewrite the doc comment above it: frontmatter `tags` can hold labels with spaces or doubled and trailing separators, and those cannot be typed inline. The body of `is_hashtag_label` does not change.

- [ ] Step 3: Run `cargo test -p kimun_core --lib content_extractor` and `cargo test -p kimun_core --doc is_hashtag_label`. Expected: the new tests fail, because `HASHTAG_RX` still stops at `-` and has no Unicode class.

- [ ] Step 4: Add the constant, the three functions and the regexes in `content_extractor.rs`. Re-export the three functions from `scan` in `core/src/note/mod.rs`. Switch `label_matches_inner` to `is_tag_at_word_boundary`. Update its doc comment to name the Unicode name class.

- [ ] Step 5: Raise `VERSION` in `core/src/index/mod.rs` from `"0.20"` to `"0.21"`. Add a comment in the same style as the earlier bumps, where the latest bump comment sits in that block:

```rust
// 0.21: Tag names take `-`, `/` and Unicode letters, digits and marks
//       (adr/0081). Bump forces a clean reindex so `#foo-bar` is stored as
//       the label `foo-bar`, not `foo`.
```

- [ ] Step 6: Run `cargo test -p kimun_core`. Expected: all pass. If the corpus holds tags with `-`, `/` or non-ASCII letters, `extraction_snapshot` fails.

- [ ] Step 7: If the snapshot fails, run `UPDATE_SNAPSHOT=1 cargo test -p kimun_core --test extraction_snapshot`. Read every changed line with `git diff core/tests/snapshots`. Each change must be a tag that now keeps a `-`, `/` or Unicode letter. List the changed notes in your report. If a change is anything else, stop and report it.

- [ ] Step 8: Run `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. The editor highlights read tags through `label_matches`. Expected: pass. If a TUI or GUI test pinned `#tag-with-dash` as `tag`, change it to the new expectation and name it in your report.

- [ ] Step 9: Commit point. Stop and report.

### Task 2: Wildcards in label search

Files:
- Modify: `core/src/index/search_terms.rs`. Change `QueryTermExtractor` and the label arms near line 752. Change the label fields at lines 645 and 661, and `to_query_string` at line 833. Update the tests that compare `labels`.
- Modify: `core/src/index/mod.rs` (`add_labels_query` at line 1493)
- Modify: `core/src/lib.rs` (re-export `LabelFilter` and `label_query_term` next to `SearchTerms` and `quote_query_term`)
- Modify: `tui/src/logic/query/builder.rs` (`from_query` near line 299, `terms` near line 353)
- Modify: `tui/src/logic/query/emphasis.rs` (label needles)
- Modify: `tui/src/app_screen/editor.rs:1520`, `tui/src/logic/autocomplete/engine.rs:611`, `gui/src/workspace/search.rs:2327` (`label_query`)
- Test: `core/src/index/search_terms.rs` tests, `core/src/index/tests.rs`, `tui/src/logic/query/builder.rs` tests

Interfaces:
- Produces in `kimun_core`:
  - `#[derive(Debug, Clone, PartialEq, Eq, Hash)] pub struct LabelFilter { pub name: String, pub wildcard: bool }`. `name` is lowercased. If the term was unquoted and holds `*`, `wildcard` is true. Otherwise it is false.
  - `impl LabelFilter { pub fn exact(name: impl Into<String>) -> Self; pub fn from_term(term: &str) -> Self }`. `exact` lowercases and sets `wildcard: false`. `from_term` is for an unquoted term typed by a person (a builder row): it lowercases and sets `wildcard` to `term.contains('*')`.
  - `SearchTerms::labels: Vec<LabelFilter>` and `SearchTerms::excluded_labels: Vec<LabelFilter>`.
  - `pub fn label_query_term(label: &str) -> String`. The query text that finds exactly the stored label `label`, written as `#label`. If `quote_query_term` quotes the name, or if the name holds `*`, the name is in quotes.
- Consumes: nothing from Task 1.

Implementation notes:
- `QueryTermExtractor` gets a `quoted: bool` field. If the term was read between quote characters (the `sep_char != ' '` branch), it is true.
- `to_query_string` writes a wildcard label bare (`#sub/*`), because a quoted `*` is literal. It writes a non-wildcard label with `label_query_term`. The excluded list gets the same treatment with `-#`.
- `add_labels_query`: a wildcard filter gives `SELECT path FROM labels WHERE name LIKE ?N ESCAPE '\'` with the parameter `like_pattern(&f.name)`. An exact filter keeps `SELECT path FROM labels WHERE name = ?N`, so `label_search_uses_index` stays green.
- `builder.rs` `from_query`: a label filter that holds a literal `*` becomes a raw row. A property value with a literal `*` does the same today. Every other label gives a Tag row with `name` as its value. `terms`: a Tag row gives `LabelFilter::from_term(&tag_name(&row.value))`.
- `emphasis.rs`: only exact labels give a `#name` needle. A wildcard label gives no needle.
- The three call sites that turn a stored label into a query (`editor.rs:1520`, `engine.rs:611` in search-query mode, GUI `label_query`) use `label_query_term`. In `engine.rs`, the inserted text comes after the `#`. So it is `label_query_term(&display)` without its leading `#`. Slice it with `[1..]`, or add a core helper that returns only the term part.

- [ ] Step 1: Write the failing parser tests in `search_terms.rs`:

```rust
#[test]
fn label_terms_carry_their_wildcard() {
    let st = SearchTerms::from_query_string("#sub/* #Sub lb:a*b -#x/* #\"q*\"");
    assert_eq!(st.labels, vec![
        LabelFilter { name: "sub/*".into(), wildcard: true },
        LabelFilter::exact("sub"),
        LabelFilter { name: "a*b".into(), wildcard: true },
        LabelFilter::exact("q*"),
    ]);
    assert_eq!(st.excluded_labels, vec![LabelFilter { name: "x/*".into(), wildcard: true }]);
}

#[test]
fn a_hyphen_inside_a_label_term_is_part_of_the_name() {
    let st = SearchTerms::from_query_string("#foo-bar -#baz-qux");
    assert_eq!(st.labels, vec![LabelFilter::exact("foo-bar")]);
    assert_eq!(st.excluded_labels, vec![LabelFilter::exact("baz-qux")]);
}

#[test]
fn label_wildcards_and_literals_survive_a_round_trip() {
    for q in ["#sub/*", "#\"a*b\"", "-#*", "#\"big project\"", "#café"] {
        let st = SearchTerms::from_query_string(q);
        assert_eq!(SearchTerms::from_query_string(st.to_query_string()), st, "{q}");
    }
}

#[test]
fn label_query_term_finds_only_that_label() {
    assert_eq!(label_query_term("sub/tag"), "#sub/tag");
    assert_eq!(label_query_term("a*b"), "#\"a*b\"");
    assert_eq!(label_query_term("big project"), "#\"big project\"");
    let st = SearchTerms::from_query_string(label_query_term("a*b"));
    assert_eq!(st.labels, vec![LabelFilter::exact("a*b")]);
}
```

Update the existing tests that compare `labels` or `excluded_labels` with strings to compare with `LabelFilter::exact(..)`. Update the lexer-agreement test near line 1372 to read `.name` from the label filters.

- [ ] Step 2: Write the failing index test in `core/src/index/tests.rs`, in the style of `search_by_label_returns_matching_notes`:

```rust
#[tokio::test]
async fn label_wildcards_select_a_group_and_exact_stays_exact() {
    // notes: /a.md "#sub", /b.md "#sub/tag", /c.md "#subway",
    //        /d.md "#sub/x-y", /e.md "plain",
    //        /f.md frontmatter tags = ["a_b", "50%"], /g.md "#axb"
    // "#sub"        -> [/a.md]
    // "#sub/*"      -> [/b.md, /d.md]
    // "#sub*"       -> [/a.md, /b.md, /c.md, /d.md]
    // "#*"          -> every note but /e.md
    // "-#*"         -> [/e.md]
    // "-#sub/*"     -> every note but /b.md and /d.md
    // "#a_b"        -> [/f.md]     (`_` is literal, /g.md's "axb" not found)
    // "#\"50%\""    -> [/f.md]
    // "lb:sub/*"    -> same as "#sub/*"
    // "#\"sub/*\""  -> []          (quoted `*` is literal)
}
```

Write it as real code with sorted `paths(&results)` compares. The comment block gives the fixtures and the expected paths.

- [ ] Step 3: Write the failing builder test in `tui/src/logic/query/builder.rs` tests. `from_query("#\"a*b\" #sub/*")` gives a Raw row with value `#"a*b"` and a Tag row with value `sub/*`. Its `to_query()` parses back to the same `SearchTerms`.

- [ ] Step 4: Run `cargo test -p kimun_core label` and `cargo test -p kimun-notes --lib query::builder`. Expected: compile errors or failures, because `LabelFilter` does not exist.

- [ ] Step 5: Add `LabelFilter`, `label_query_term`, the `quoted` flag, the parser arms, `to_query_string` and `add_labels_query` in core. Then update `builder.rs`, `emphasis.rs` and the three call sites. Run `cargo build --workspace` to find any other user of the old `Vec<String>` fields.

- [ ] Step 6: Run `cargo test -p kimun_core`, `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass, including `label_search_uses_index`.

- [ ] Step 7: Commit point. Stop and report.

### Task 3: The autocomplete trigger uses the core rule

Files:
- Modify: `tui/src/logic/autocomplete/trigger.rs` (backward scan near line 243, word-boundary guard near lines 310 to 350, the scan comment near line 222)
- Test: `tui/src/logic/autocomplete/trigger.rs` tests

Interfaces:
- Consumes from Task 1: `kimun_core::note::scan::{is_tag_name_char, tag_name_end, is_tag_at_word_boundary}`.
- Produces: no new API. `detect_trigger*` keep their signatures. GUI `gui/src/autocomplete.rs` gets the change through them.

Behavior:
- Backward scan: if `is_tag_name_char(c) || c == '-' || c == '/'`, the char keeps `hash_possible`. Any other char, `*` included, ends it.
- After the `#` is found, the text from `inner_start` to `cursor` must be a tag in progress. Let `end = tag_name_end(text, inner_start)`. If one of these conditions is true, the trigger opens:
  - `cursor == inner_start`. The user just typed `#`. The column-0 rule still applies.
  - `end >= cursor`. The cursor is inside or at the end of a valid name.
  - `end + 1 == cursor` and `end > inner_start`, and the char before the cursor is `-` or `/`. The user types one trailing separator.
- Word-boundary guard: replace both inline closures and the ASCII forward loop with `is_tag_at_word_boundary(text, hash, end)`. When `end == inner_start` (empty name), check only the char before the `#` the same way, so `x#` stays closed and `&#` is now closed too.
- The exclusion-zone veto, the column-0 header rule and the wikilink precedence do not change.

- [ ] Step 1: Write the failing tests, using the module's `ctx` helper (`ctx(text, cursor)` with `cursor = text.len()` unless noted):

```rust
#[test]
fn hashtag_popup_stays_open_through_separators() {
    assert_eq!(ctx("x #sub/", 7).unwrap().query, "sub/");
    assert_eq!(ctx("x #my-", 6).unwrap().query, "my-");
    assert_eq!(ctx("x #sub/ta", 9).unwrap().query, "sub/ta");
    assert_eq!(ctx("x #café", "x #café".len()).unwrap().query, "café");
}

#[test]
fn hashtag_popup_closes_on_a_wildcard_or_a_doubled_separator() {
    assert!(ctx("x #sub*", 7).is_none());
    assert!(ctx("x #sub//", 8).is_none());
    assert!(ctx("x #a--", 6).is_none());
    assert!(ctx("x #-", 4).is_none());
}

#[test]
fn hashtag_guard_matches_the_core_guard() {
    assert!(ctx("é#tag", "é#tag".len()).is_none());
    assert!(ctx("&#tag", 5).is_none());
    assert!(ctx("x-#tag", 6).is_some());
}

#[test]
fn an_open_hashtag_popup_names_a_tag_the_indexer_reads() {
    // For every input and every cursor where the trigger opens with a
    // non-empty query that does not end in `-` or `/`, the core scanner
    // reads a tag that starts at the same `#` and covers the query.
    for text in ["x #sub/tag-a y", "#café-x", "a #b//c", "é#x #y\u{301}z", "x #2024 #t-"] {
        for cursor in boundaries(text) {
            let Some(c) = ctx(text, cursor) else { continue };
            if c.kind != TriggerKind::Hashtag || c.query.is_empty()
                || c.query.ends_with(['-', '/']) { continue; }
            let hash = c.replace_range.start - 1;
            let m = kimun_core::note::scan::label_matches(text)
                .find(|m| m.byte_start == hash)
                .unwrap_or_else(|| panic!("{text:?} at {cursor}: popup open but no tag"));
            assert!(m.name.starts_with(&c.query), "{text:?} at {cursor}");
        }
    }
}
```

Also add a query-box case with `TriggerOptions { disambiguate_header: false, apply_exclusion_zone: false, allow_saved_search: true }`: `-#sub/` at its end gives the query `sub/`, and `#sub/*` gives `None`.

- [ ] Step 2: Run `cargo test -p kimun-notes --lib autocomplete::trigger`. Expected: the new tests fail.

- [ ] Step 3: Change the backward scan, the open condition and the guard as described. Rewrite the two comments that say the trigger mirrors the core rule by hand: they now say it calls the core rule.

- [ ] Step 4: Run `cargo test -p kimun-notes --lib` and `cargo test -p kimun-gui --bin kimun-gui`. Expected: pass. The GUI autocomplete tests go through the same trigger.

- [ ] Step 5: Commit point. Stop and report.

### Task 4: Documentation and agent guidance

Files:
- Modify: `docs/content/using-kimun/search.md` (section `## Tags`, line 63)
- Modify: `skills/kimun-cli/SKILL.md` and `tui/src/cli/commands/skill/kimun-cli.md` (must stay byte-equal, `check-agent-guidance.py` enforces it)
- Modify: `tui/src/cli/commands/mcp/mod.rs:806` (the search tool description says "Inline label names are ASCII [A-Za-z0-9_]+")

Content to write:
- `search.md`, `## Tags`: say what a tag name holds. That is letters and digits of any script and `_`. It can also hold a single `-` or `/` between them (`#my-tag`, `#sub/tag`, `#café`). A `-` or `/` at the end is not part of the tag. Tags are flat: `#sub` finds only `sub`, never `sub/tag`. Add the wildcard examples to the code block: `#sub/*` (tags under `sub/`), `#sub*` (also `subway`), `#*` (every tagged note), `-#*` (untagged notes). Add one line: to search for a tag that holds `*`, quote it: `#"a*b"`.
- `kimun-cli.md` and `SKILL.md`: edit the operator table row for `#label`. Add the wildcard forms `#sub/*`, `#*` and `-#*`. Add that `#sub` does not find `sub/tag`. Write the same edit to both files.
- MCP description: replace the sentence `Inline label names are ASCII [A-Za-z0-9_]+.` with this text:

```text
Inline label names hold letters and digits of any script, `_`, and single `-` or `/` between them; labels are flat (#sub does not find sub/tag); * is a wildcard in an unquoted label (#sub/*, #*, -#*).
```

- Release note: do not create a file. The owner adds this section to `release-notes/0.26.2.md` on the release PR (#339):

```markdown
## Tags with hyphens, slashes and other alphabets
A tag can now hold `-` and `/` and letters of any alphabet: `#my-tag`, `#project/kimun`, `#café`, `#日本`. Notes from Obsidian keep their tags. Search for a group of tags with `*`: `#project/*` finds every tag under `project/`, `#*` finds every tagged note, and `-#*` finds the notes with no tag.
```

and this line under `## Upgrading`:

```markdown
Kimün rebuilds the index of each vault once when you open it. After that, `#foo-bar` is the tag `foo-bar`, not `foo`. A saved search that holds such text gives other results.
```

- [ ] Step 1: Make the edits above.
- [ ] Step 2: Run `python3 .github/scripts/check-agent-guidance.py`. Expected: no findings.
- [ ] Step 3: Run `cargo test -p kimun-notes --lib mcp`. Expected: pass. If a test pins the description text, update it to the new text.
- [ ] Step 4: Run the full CI gate set from `.github/workflows/check.yml` (fmt, clippy on all three crates, tests, the design-records and agent-guidance scripts, the docs build). Expected: green.
- [ ] Step 5: Commit point. Stop and report, and include the release note text for the owner.
