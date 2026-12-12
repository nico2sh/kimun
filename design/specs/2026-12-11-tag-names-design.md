# Tag names with hyphens, slashes and Unicode letters

Date: 2026-12-11. Status: draft for approval. Decision record: `design/adr/0081-a-tag-name-is-one-core-rule-and-tags-have-no-hierarchy.md`.

## Intent

Kimün must read tags the way other note tools write them, so that imported notes keep their tags. Obsidian is the reference. Its tags hold hyphens (`#my-tag`), slashes for nested tags (`#sub/tag`) and letters of any script (`#café`, `#日本`).

Today an inline tag allows only ASCII letters, digits and `_` (`HASHTAG_RX` in `core/src/note/content_extractor.rs`). So `#tag-with-dash` gives the tag `tag`, and `#café` gives no tag. Frontmatter `tags` can already hold `my-tag`, but `is_hashtag_label` says the user cannot type it inline.

## Goals

- Inline tags accept `-`, `/`, and letters, digits and marks of any script.
- A search can select a group of tags with a wildcard, for example `#sub/*`.
- One rule decides what a tag name is, and core owns it.

## Non-goals

- Tag hierarchy. A `/` is an ordinary name character. `#sub` never finds `#sub/tag`. The TAGS view stays flat, with no tree and no rolled-up counts.
- Obsidian's rule that a tag needs one non-digit character. Digit-only tags such as `#2024` stay tags.
- URL fragments. `site.com/#section` still gives the tag `section`, as today.

## Anti-goals

- An existing digit-only tag disappears after the upgrade.
- The autocomplete suggests or accepts a tag that the indexer then reads differently.
- A search for `#sub` silently finds more than the tag `sub`.

## Approaches

1. Change the core regex, and hand-edit the copied character loop in the autocomplete trigger to match. This is the smallest diff, but it keeps two copies of the rule. The copies already differ: the trigger checks ASCII only, and the core guard checks Unicode.
2. Put the rule in core once, in `note::scan`, and make every user call it. This costs about 40 more lines than the first approach, but a later change happens in one place. It also follows the rule that note-content parsing lives in core.
3. A hand-written scanner in place of the regex. Dropped, because the new shape fits one regex.

The user picked approach 2.

## The tag name rule

A tag is `#` followed by a name.

- A name character is a Unicode letter (`\p{L}`), a Unicode digit (`\p{N}`), a combining mark (`\p{M}`) or `_`.
- A separator is `-` or `/`. A separator is part of the name only between two name characters.
- The name starts with a name character. So `#-x` and `#/route` are not tags.
- A trailing separator stays plain text: "see #todo- later" gives `todo`, and `#a/b/` gives `a/b`.
- A doubled separator ends the name: `#a//b` and `#a--b` give `a`.
- A name of digits only is a tag.

As a regex: `#(?P<ht_text>[\p{L}\p{N}\p{M}_]+(?:[-/][\p{L}\p{N}\p{M}_]+)*)`.

The boundary guard stays as it is. No tag starts after a letter, digit, `_`, `#` or `&`. No tag ends right before a letter, digit, `_` or `#`. The guard must use the same name-character class as the rule, so a mark next to a tag also blocks it. Code spans, fenced blocks, HTML, link text, wikilinks and frontmatter still hold no inline tags.

Labels stay stored lowercased. Rust lowercases Unicode, so `#Café` and `#café` are the same label.

## Where the rule lives

Core exposes the rule once in `kimun_core::note::scan`, next to `label_matches`:

- a predicate for one name character, and
- a helper that gives the end of a tag name from the byte after the `#`.

The exact names and signatures are the builder's call. These callers use the core rule:

- the core scanner (`label_matches_inner`, through the note walk). The indexer, the TUI editor highlight, the GUI editor highlight and the follow action read tags through it.
- `is_hashtag_label`. It now returns true for `my-tag`, `sub/tag` and `café`. The TAGS view (`tui/src/logic/views/tags.rs`) and the autocomplete filter (`hashtag_labels_only` in `tui/src/logic/autocomplete/engine.rs`) then treat such frontmatter tags as typeable.
- the shared autocomplete trigger (`tui/src/logic/autocomplete/trigger.rs`), used by the TUI and the GUI. It keeps its own backward scan for the `#`, its cursor logic and its exclusion zones. It takes the name characters and the word-boundary guard from core.

## Autocomplete

- While the user types a tag, the popup stays open through `-` and `/`. Typing `#sub/` suggests the tags that start with `sub/`, through the existing prefix lookup (`suggest_tags_by_prefix`).
- Typing `*` closes the popup, because a wildcard is a search and not a tag name.
- This holds in the editor and in the query box.

## Search

- An exact label term stays exact: `#sub` finds only notes with the tag `sub`.
- In an unquoted label term, each `*` is a wildcard. The existing `like_pattern` helper in `core/src/index/mod.rs` turns the term into a `LIKE` pattern. So `%`, `_` and `\` in a tag name stay literal.
- In a quoted label term (`#"sub/*"`), a `*` is a literal character. This matches the rule for property terms (`search_terms.rs`).
- Examples: `#sub/*` finds the tags under `sub/`. `#sub*` also finds `subway`. `#*` finds every note with at least one tag. `-#*` finds every untagged note. `-#sub/*` leaves out every note with a tag under `sub/`.
- The `lb:` spelling of the operator behaves the same.
- A leading `-` still means "exclude". A `-` inside a term is part of the tag name.

## Editor look and follow

The highlight covers the whole name, for example all of `#sub/tag-name`, in both editors. Following a tag (Ctrl-U, or the mouse action) runs the exact query for the whole name. It does not add a wildcard.

## Index upgrade

Raise the index `VERSION` in `core/src/index/mod.rs` and add a comment line that names this change, as earlier bumps do. Every vault then rebuilds its index once on its next open. After that, `#foo-bar` is the tag `foo-bar`, not `foo`.

## Documentation

- `docs/content/using-kimun/tui.md`: the tag syntax, the wildcard forms, and that tags are flat.
- `skills/kimun-cli/SKILL.md`: the same syntax and wildcard forms.
- A release note under `release-notes/`. It says that `#foo-bar` now gives the tag `foo-bar`, and that a saved search with such text gives other results.
- Update the doc comment and doctest of `is_hashtag_label`, which today assert that `my-tag` is not typeable.

## Tests

- Core scanner, names: hyphens, slashes, Unicode letters, combining marks (`#नमस्ते`) and digit-only tags.
- Core scanner, edges: a separator at the start, at the end or doubled. Also the boundary guard with Unicode neighbors.
- The existing test `hashtag_terminates_at_non_label_char` pins the old behavior for `#tag-with-dash`. Change it to the new expectation.
- `is_hashtag_label` for `my-tag`, `sub/tag`, `café`, `a-`, `a//b` and `big project`.
- Autocomplete trigger: the popup stays open through `-` and `/`, closes on `*`, and agrees with the core scanner on the same inputs.
- Search: exact versus wildcard terms, quoted literal `*`, `#*`, `-#*`, `-#sub/*`, and a tag that holds `_` or `%`.
- The extraction snapshot in `core/tests/extraction_snapshot.rs` changes where the sample notes hold such tags. Review each change.

## Left to the builder

- The names and signatures of the core rule's predicate and helper.
- How the trigger calls the core helper inside its backward scan.
- The new index version number.
- Where in the user docs the tag syntax section goes.

## Amendment, 2026-12-11: zero-width joiners

The owner approved one change to the tag name rule, recorded in `design/adr/0081-a-tag-name-is-one-core-rule-and-tags-have-no-hierarchy.md`.

- A separator is `-`, `/`, the zero-width non-joiner (U+200C) or the zero-width joiner (U+200D). Persian and some Indic scripts write the joiners inside a word.
- A joiner follows the separator rules above. It is part of the name only between two name characters. A trailing, leading or doubled joiner ends the name like `-` does.
- The regex separator group becomes `[-/\x{200C}\x{200D}]`.
- The index version stays 0.21.
