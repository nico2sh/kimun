# 0082. One core rule decides where a tag counts

Date: 2026-12-11

## Status

Accepted on 2026-12-11. Candidate 1 of the architecture review of 2026-12-11. Plan: `design/plans/2026-12-11-tag-placement-plan.md`.

## Context

ADR 0081 made the tag name one core rule: what a `#name` holds. A second question has no single answer: where in a note a `#name` counts as a tag. Three paths answer it, each in its own way.

1. The index walk (`core/src/note/walk.rs`). It parses the body of the whole note with pulldown-cmark and no options. A regex pass over its text blocks adds wikilinks and links with spaces in the destination.
2. `ExclusionZones` (`core/src/note/content_extractor.rs`). It builds code ranges, Markdown link ranges and wikilink ranges from its own scans and regexes. The autocomplete trigger, the autocomplete engine and the image embed finder use it.
3. The editor highlight (`tui/src/logic/editor/markdown/parsed_buffer.rs`). After its window parse, it runs a per-line pass with its own guards. The parse uses `ENABLE_STRIKETHROUGH | ENABLE_TABLES`. The GUI reuses this path.

A probe on 2026-12-11 showed that the three paths disagree. In the table, "drop" means that the path does not read `#x` as a tag, and "tag" means that it does.

| Input | Walk | Zones | Editor |
|---|---|---|---|
| `<div>\n#htmlblock\n</div>` | drop | drop | tag |
| `a <a href="#frag">x</a>` | drop | drop | tag |
| `[#spaced](my note.md)` | drop | drop | tag |
| `[^1]: #footdef` | drop | tag | tag |
| `see [^#fn] x` | tag | tag | drop |
| `[#reflink][r]` | drop | tag | drop |
| `<https://x.com/#autolink>` | drop | tag | drop |
| `[r]: #anchor` | drop | tag | tag |
| Frontmatter `#x` | drop | drop | tag in the parse, hidden at draw time |
| `\#x` | tag | tag | tag |

So the editor can highlight a tag that search does not find, and the `#` popup can open where the index reads no tag.

## Decision

The owner decided on 2026-12-11:

1. The index walk is the reference. The editor and the autocomplete change to match it.
2. The rule covers tags and every caller of `ExclusionZones`, the image embed finder included. Wikilinks, Markdown links and footnotes keep their shared core scanners.
3. Visible changes are allowed. The plan names each changed case and tests it.
4. The walk changes first in two footnote cases. A tag in the body of a footnote definition counts: `[^1]: #footdef` gives `footdef`. A footnote reference label is not a tag: `[^#fn]` gives nothing.
5. `\#x` is not a tag, in the index, in the editor highlight and in the autocomplete.
6. The rule is one core fold over the pulldown events that each caller already makes. The walk feeds it the events of the whole note. The editor feeds it the events of its window, so a keystroke gets no second pulldown pass. The autocomplete calls an entry that parses the whole text once and caches the result per revision, as the zones do today.
7. The three parser configurations stay as they are. The fold gives the same tags under the walk's options and under the editor's options, and a test runs the cases under both.
8. `ExclusionZones` is built from the same fold, for all its callers. The zones path no longer uses `MD_LINK_RX` or `WIKILINK_RX`. So the `#` popup, the `[[` popup and the image embed finder follow the one rule.
9. The fold takes the frontmatter end. The editor passes the end that it already knows. No tag lies in the frontmatter.
10. The index version stays 0.21, because 0.21 is not released yet.
11. The rule is called tag placement. It is separate from the tag-name rule of ADR 0081.

The plan adds two decisions of its own:

- The escape rule lives in `is_tag_at_word_boundary`, next to the `&` rule. An odd run of backslashes right before the `#` blocks the tag. So the trigger, `label_matches` and the walk read the rule from one place.
- A link reference definition that is not a footnote definition, such as `[r]: #anchor`, is a link zone.

## Considered options

- Keep three paths and align them by tests. Rejected: the paths already drifted, and each case needs three fixes.
- Make the editor the reference. Rejected: search results come from the index, so the index must define what a tag is.
- A second pulldown pass over the whole note in the editor, for tags only. Rejected: it costs a full parse per keystroke, which ADR 0079 avoids.
- One parser configuration for all callers. Rejected: the editor needs tables and strikethrough, and the walk and the ask view have their own reasons for their options.

## Consequences

- Visible changes, each one in the case table of the plan:
  - The editor no longer highlights a tag in an HTML block, in an inline HTML attribute, or in link text with a space in the destination. It also no longer highlights one in a link reference definition, in frontmatter, or after a backslash.
  - The index reads a tag in a footnote definition body, and no longer reads one in a footnote reference label or after a backslash.
  - The `#` popup no longer opens in a reference link's text, in an autolink or in a footnote marker. It also no longer opens in a link reference definition or after a backslash. The `[[` popup no longer opens in a link reference definition.
  - A line inside a pulldown link or an HTML block no longer counts as an image embed line.
- A known limit: the editor parses the frontmatter rows with the body, and the walk does not parse the frontmatter. A frontmatter line such as `<div>` can open an HTML block that runs into the body in the editor only. The editor can then hide a tag that the index reads. A test pins this limit.
- The walk reads the body of a footnote definition as a small note of its own. So code, links, autolinks and wikilinks in the body follow the same rules as in the note.
- Two known limits of footnote bodies. These cases gave no tag before this change either:
  - If two footnote definitions have the same label, pulldown keeps only the first. The tags of the second body are lost: `[^1]: #a` and then `[^1]: #b` give only `a`.
  - A footnote body with more than one paragraph loses the later paragraphs. The walk reads `[^1]: #a`, a blank line and `    #b` as a definition and then indented code, so `b` is lost. GFM reads both paragraphs as footnote text.
- ADR 0081 stays as it is. The tag-name rule and the tag placement rule are separate.

## Amendment, 2026-12-12: review notes

A holistic code review of the tag work added two notes.

- Consequence: a typed or deleted fence can move the frontmatter block. Then the editor parses the whole note again, because rows can switch between frontmatter and body.
- Known limit and visible change: a tag can have `_` at the start or end of the name, or next to a separator (`#_private`, `#todo_`, `#2024_`, `#a/_b`). That name passes the name rule of ADR 0081. But pulldown splits the text at that `_`, so the index never read the tag. Since this ADR, the editor does not highlight it either. `is_hashtag_label("_private")` is still true, and the note trigger still opens for `#_priv`. The owner skipped the code fix.
