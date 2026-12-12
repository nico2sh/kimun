# 0081. A tag name is one core rule, and tags have no hierarchy

Date: 2026-12-11

## Status

Accepted on 2026-12-11. Spec: `design/specs/2026-12-11-tag-names-design.md`.

## Context

An inline tag (a `#name` in a note body) allows only ASCII letters, digits and `_`. So `#tag-with-dash` gives the tag `tag`, and `#café` gives no tag at all. Obsidian notes use hyphens, slashes and Unicode letters in tags, and slashes mark nested tags such as `#sub/tag`. Frontmatter `tags` can already hold `my-tag`, but the user cannot type it as an inline tag.

The tag rule exists twice: in the core scanner (`HASHTAG_RX` and its boundary guard) and in a hand-made copy in the shared autocomplete trigger. The two copies already differ: the trigger checks ASCII only, and the core guard checks Unicode.

The user wants compatibility with notes from other tools, decided on 2026-12-11.

## Decision

1. A tag name starts with a letter, a digit, `_` or a combining mark, in any script. Inside the name, a single `-` or `/` can stand between two name characters. A trailing separator, a leading separator and a doubled separator end the name. A name of digits only stays a tag (`#2024`), unlike Obsidian.
2. Core owns this rule in one place, in `note::scan`. The core scanner, `is_hashtag_label` and the autocomplete trigger call it. The trigger keeps its own cursor and exclusion-zone logic.
3. Tags have no hierarchy. A `/` is an ordinary name character. A search for `#sub` finds only the tag `sub`, never `sub/tag`. The TAGS view stays a flat list.
4. In an unquoted label search term, a `*` is a wildcard, as in property terms. `#sub/*` finds the tags under `sub/`, `#sub*` also finds `subway`, and `#*` finds every tagged note.

## Considered options

- Keep the rule in two copies and align them by tests. Rejected: the copies already drifted, and each later rule change needs two edits.
- Prefix matching, where `#sub` also finds `#sub/tag`, as Obsidian does. Rejected by the user: a search must be exact, and wildcards already give the hierarchy on request.
- Drop digit-only tags, as Obsidian does. Rejected: users of existing vaults lose tags such as `#1` after the reindex.
- A hand-written scanner in place of the regex. Rejected: the new shape fits one regex.

## Consequences

- The index version goes up, so every vault rebuilds its index once. After that, `#foo-bar` is the tag `foo-bar`, not `foo`.
- A search query `#foo-bar` changes meaning in the same way. A saved search with that text gives other results.
- Frontmatter tags such as `my-tag` become typeable, so the TAGS view and the autocomplete show them like other tags.
- A `site.com/#section` URL fragment still gives the tag `section`, as before.

## Amendment, 2026-12-11: zero-width joiners

Persian and some Indic scripts write a zero-width non-joiner (U+200C) or a zero-width joiner (U+200D) inside a word. Both are Unicode format characters (category Cf), so they are not name characters. Under decision 1, `#نیم‌فاصله` gave only the tag `نیم`, which cut the word in two.

The two joiners are now separators, with the same rule as `-` and `/`. A joiner is part of the name only between two name characters. A joiner at the start or the end of a name is not part of the tag. Two separators in a row, joiners included, end the name. So `#نیم‌فاصله` is one tag.

The joiners are not name characters, so the boundary guard does not change. Core keeps the separator set in one place, and the scanner, `is_hashtag_label` and the autocomplete trigger read it from there. The index version stays 0.21, because 0.21 is not released yet.

## Amendment, 2026-12-12: the trigger keeps the tag-in-progress rule

Candidate 5 of the architecture review of 2026-12-11 proposed one core function for the tag that the user is typing. It was to replace the four tag-name functions that the autocomplete trigger in `tui/src/logic/autocomplete/trigger.rs` combines today. The owner skipped it on 2026-12-12, and decision 2 stands, for three reasons:

1. The trigger is the only caller of these functions outside core. The GUI editor popup runs the same trigger through the shared autocomplete engine, so both frontends already follow one rule. A new core function serves no other caller.
2. The trigger finds the `#` in the same backward loop that finds a `[[` opener. That loop needs the character rules, so the interface only shrinks from four functions to three. A full move needs a second backward scan on every keystroke, on the typing path.
3. The trigger test `an_open_hashtag_popup_names_a_tag_the_indexer_reads` makes sure that each open popup matches a tag that the core scanner reads. So CI catches drift between the two.

If a frontend needs the rule without the shared trigger, for example a GUI popup of its own, review this choice again.
