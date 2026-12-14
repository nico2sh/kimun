# 0088. One core rule finds a note's first heading

Date: 2026-12-13

## Status

Accepted on 2026-12-13. This is candidate 3 of the architecture review of 2026-12-13 on how the code reads Markdown elements. Plan: `design/plans/2026-12-13-first-heading-plan.md`.

## Context

A heading title is the first heading of a text, else a fallback such as the file name. Three frontend functions find the first heading, and none of them uses core:

1. `heading_or` in `tui/src/ask/ingest.rs`. An ingest uses it for the title of its source. The title names the saved note. A saved source also gets the title as its heading (`tui/src/ask/jobs.rs`).
2. `first_heading` in `tui/src/agent/tools/runner.rs`. The duplicate check of a create uses it to compare a new note with the searches of the turn.
3. `first_heading` in `tui/src/clip/extract.rs`. If a Markdown page has no front matter title, the clip uses it for its title.

Functions 1 and 2 have the same rule. They take the first trimmed line that starts with `#` and remove every `#`. The clip reads only `# ` lines, skips fences, reads the first 200 lines, and cleans the result with `clean_title`.

Core already has the full rule. `note_headings` in `core/src/note/mod.rs` gives the headings of a text from the same walk as the outline and the chunk breadcrumbs. The two rules give different results:

| Text | Line rule | Core |
| --- | --- | --- |
| `#tag line`, then `# Real` | `tag line` | `Real` |
| a fence that holds `# code`, then `# Real` | `code` | `Real` |
| `    # indented`, a blank line, then `# Real` | `indented` | `Real` |
| `####### seven`, then `# Real` | `seven` | `Real` |
| `# Title ##` | `Title ##` | `Title` |
| `# **Bold** [[t\|Alias]] #tag` | the markup as written | `Bold Alias tag` |
| `Setext` over `=====` | no heading | `Setext` |
| `- # in list`, then `# Real` | `Real` | `in list` |

The `agent` module must not name a `crate::` item outside itself. So the runner cannot call `heading_or`, and each function must call core.

## Decision

1. `heading_or` and the runner's `first_heading` take the first heading from `note_headings`, at any level. `heading_or` keeps its fallback.
2. The clip takes the first heading of level 1 from `note_headings`. It reads only the first 200 lines and cleans the result with `clean_title`, as before. The clip removes its own front matter first. Core must not read the rest as front matter, so the clip starts the text that it gives core with a blank line.
3. Core gets no new function. Each caller takes the first item of `note_headings`. A core `first_heading` wrapper is one line over a query that exists, so it fails the deletion test.
4. The callers use core's rule as it is. A heading in a list item or a quote counts, as in the outline. A setext heading counts. The heading text is rendered as plain text, and a closing `#` run goes. Lines in code, in front matter and in an HTML block are no heading.
5. `with_heading` in `core/src/wiki.rs` stays as it is. It only asks whether a clip starts with a `# ` line, and the cases where it differs from core are rare.

## Considered options

- Add `first_heading(text)` to core. Rejected: see decision 3.
- Keep the line rule in the frontends. Rejected: an ingest writes a wrong title into the vault, such as `tag line` or a heading from inside a fence.
- Let the clip take a heading at any level. Rejected: a web page often has level-2 headings above its level-1 title, and a test pins the level-1 rule.
- Let the clip read the whole page. Rejected: this candidate changes how a heading is read, not how far the clip looks. The 200-line limit stays as it is.

## Consequences

- Visible changes for an ingest title and for the duplicate check, each one tested by the plan:
  - A `#tag` line, a `#` line in code and a line of seven or more `#` are no heading.
  - A closing `#` run goes, and the markup of a heading is rendered as plain text.
  - A setext heading counts.
  - A heading in a list item or a quote counts.
  - A `#` line in an HTML block is no heading.
- Visible changes for a clip title:
  - A closing `#` run goes, the markup is rendered, and a level-1 setext heading counts.
  - A level-1 heading in a list item or a quote counts.
- `with_heading` adds a `# ` title line unless the text starts with one. If the title comes from a setext heading or from a heading in a list or a quote, the saved note shows the title twice. Before this change, the title was the file name in these cases. Decision 5 keeps `with_heading` as it is.
- The three frontend line readers go. Their tests stay, and the plan adds the cases of the table above.
