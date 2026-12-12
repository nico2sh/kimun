+++
title = "Search"
weight = 12
+++

# Search

Kimün searches every note in your workspace. You can type words, or add filters for the name, the tags, the links, and the properties of a note.

To search, press `Ctrl+K` (or `Ctrl+E` for the FIND panel). In a terminal, you can also run `kimun search "your query"`.

## The basics

![The Find view with the query "<carlos or:title"](/img/gui-find.png)


Type words to find notes that contain all of them. Case and accents do not matter. Use `*` as a wildcard: `kimu*` finds `kimun`. In quotes, a `*` is a plain character: `"kimu*"` finds only the word `kimu`.

Plain words also match other forms of the same word, in English and Spanish. For example, `cafe` also finds `cafes`.

You can add filters. Separate the words and filters with spaces. A note must match all of them.

| To find | Type | Example |
|---|---|---|
| Notes with a tag | `#` | `#finance` |
| Notes with a name | `=` | `=tasks` |
| Text under a heading | `@` | `@meeting` |
| Notes in a folder | `/` | `/journal/2024` |
| Notes with a property | `%` | `%priority>=2` |
| Notes that link to a note | `<` | `<projects` |
| Notes that a note links to | `>` | `>projects` |
| Sorted results | `^` | `^title` |

To leave something out, put `-` before it: `-#draft`, `-@temp`, `-cancelled`.

## Build a query

In the desktop app, you do not have to remember the signs. Click `Build…` next to the query, or press `F7`, to build the query from a list of conditions. It works in the FIND panel and in the search box (`Ctrl+K`).

The window opens with the conditions of the query you already typed. Each condition is one row:

- Tick `Not` to leave out the notes that match.
- Pick what the condition is about: Text, Note name, Heading, Folder, Tag, Links to, Linked from, or Property.
- Type the value. Kimün suggests tags, folders, property keys, and note names under the field as you type. Press `Up` and `Down` to move in the list, and `Enter` to take one.

A Property row has a key, a comparison, and a value. Choose `exists` to find the notes that have the property, whatever its value.

For Links to and Linked from, the first suggestion is "current open note". It uses whichever note you have open when you run the query. This is how you build a query that shows the backlinks of the open note.

Under the rows, you can pick a sort. The `Query` line shows the query that your conditions write, so you can learn the signs as you go. The `Matches` line shows how many notes match, and it changes as you edit.

Press `Enter` in a filled value to add a row. Press `Ctrl+Enter` or click `Apply` to put the query in the search box and run it. Press `Esc` or click `Cancel` to close the window and change nothing.

A few things to know:

- A row with no value is left out of the query until you fill it in.
- A part of a query that has no row, such as a word with an open quote, stays as a Raw row. Kimün writes it back as it was.
- The builder can rearrange the query. It writes the words and filters first, and the ones marked `Not` last. The results do not change.
- The builder has no OR, because a query has none either. A note must match every condition.

The terminal app has no query builder. It has the same signs, so you can still type them.

## Tags

A tag is a word with `#` in front, written in a note: `#finance`. A tag name holds letters, digits and accent marks of any alphabet, and `_`. A name of digits only is a tag too: `#2024`. A name can also hold a single separator between two of those characters: `#my-tag`, `#sub/tag`, `#café`. The separators are `-`, `/`, and the zero-width joiner and non-joiner (U+200D and U+200C), which Persian and some Indic scripts write inside a word. A name cannot start with a separator, and a separator at the end is not part of the tag. Two separators in a row end the name. `#Finance` and `#finance` are the same tag. Tags in the `tags` property of a note count too. A `#name` in code, HTML, link text or a wikilink is not a tag. A `#name` in frontmatter, a footnote marker (`[^#name]`) or a link reference definition (`[r]: #name`) is not a tag either, and neither is one written after a backslash (`\#name`).

Tags are flat. `#sub` finds only the tag `sub`, never `sub/tag`. To find a group of tags, use `*`, which stands for any text:

```
#finance             notes with the tag finance
#finance #q2         notes with both tags
#project -#archived  tagged project, but not archived
#sub/*               tags under sub/, such as sub/tag
#sub*                also finds subway
#*                   every note with a tag
-#*                  notes with no tag
```

To search for a tag that holds a `*`, put it in quotes: `#"a*b"`.

## Properties

Properties are facts at the top of a note:

```
+++
status = "in progress"
priority = 2
due = 2024-03-01
tags = ["work", "q1"]
+++
```

Kimün also reads the YAML style (`---` lines) that other note apps use. To search them:

```
%status=done            status is done
%priority>=2            a number is at least 2
%due<2024-04-01         a date is before April 2024
%tags=work              the list has work
%due                    the note has a due property
-%due                   the note has no due property
%status="in progress"   quote a value that has spaces
```

You can use `=`, `!=`, `<`, `<=`, `>`, and `>=`.

Every note also has two properties that you do not write:

- `date` is the day of a journal entry, taken from its file name. `%date>=2026-03-01` finds the entries from March 2026 on. A `date` that you write in the note replaces it.
- `kind` is `journal` for a journal entry, `wiki` for a wiki page in your wiki folder, and `free` for any other note. The log note and the schema note of the wiki are not wiki pages, so their `kind` is `free`. `%kind=journal` finds the journal entries.

## Links

Use `<` to find the notes that link to a note, and `>` to find the notes that it links to. Both `[[wikilinks]]` and Markdown links count.

```
<projects        notes that link to "projects"
>projects        notes that "projects" links to
<work/projects   links to a "projects" note in a "work" folder
```

A bare `<` or `>` uses the note that you have open. For example, `<` alone shows the backlinks of the open note.

### How a link finds its note

- `[[plan]]` points to any note named `plan`, in any folder. If two notes share the name, Kimün asks which one to open. Add a folder to be exact: `[[work/plan]]`.
- `[[/work/plan]]` points to exactly `/work/plan.md`.
- `[text](plan.md)` points to the `plan.md` that is in the same folder as the current note.
- If a link points to no note, Kimün offers to create it when you follow it.

When you rename or move a note, Kimün updates the links that point to it.

## Sort

Add `^title` to sort by title, `^file` to sort by file name, or `^%due` to sort by a property. Put `-` before it to reverse the order: `-^title`. In the apps, press `Ctrl+R` to pick a sort from a list.

Without a sort, a search that has words or `@` headings lists the best matches first. A note that uses your words often, or in its headings, ranks higher. A search that has only filters, such as `#rust`, lists the notes by title. A `^` sort always wins over the ranking. While the best matches come first, the sort label of the search reads `Relevance`.

## Synonyms

You can tell Kimün that some words mean the same thing. Make the file `.kimun/synonyms.toml` in your vault. Each line gives a word and its synonyms:

```toml
backpressure = ["throttling", "flow control", "contrapresión"]
```

Now a search for `backpressure` also finds notes that say `throttling`, `flow control`, or `contrapresión`. It works both ways: a search for `throttling` also finds `backpressure`. Case and accents do not matter.

A note must still match every word of your query. The search `backpressure kafka` finds a note that says "flow control in kafka". Synonyms do not apply to words with a `*`, to `@` headings, or to words with a `-` in front.

Kimün reads the file at each search, so a change works at once. If the file has a mistake, the search fails and the message names the file.

## Saved searches

Press `Ctrl+D` to save a query under a name. Press `F3` to see your saved searches. In any search box, type `?` and a name to use one.

## Examples

```
#project -#archived @work       tagged project, not archived, under a "Work" heading
/journal @tasks -done           journal entries with a "Tasks" heading and no "done"
=2024 -@draft                   notes with 2024 in the name and no "draft" heading
%status=open ^%due              open notes, sorted by due date
```

## Ask

This page covers search by words. To ask questions about your notes, see [Ask](@/using-kimun/ai.md#ask).
