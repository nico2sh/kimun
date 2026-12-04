# 0051. Wikilinks name a note; markdown links are a path

Date: 2026-11-04

## Status

Accepted. Supersedes the matching bullet of design/adr/0001 ("Consequences", bullet
2). Amends design/adr/0021 (link destinations of *path* links are canonical too).
Plan of record: `design/plans/2026-11-04-core-link-forms.md`.

## Context

One written link had three different readings, depending on who read it.
From `/journal/today.md`, in a vault holding `/dup.md`, `/work/dup.md` and
`/a/work/dup.md`:

| Written | Index row | Backlink of `/work/dup.md`? | Follow (TUI/GUI) |
|---|---|---|---|
| `[[dup]]` | `dup.md` | yes, and of every other `dup` | Ambiguous |
| `[[work/dup]]` | `work/dup.md`, relative, unresolved | **never** (compared to `/work/dup.md`) | resolved against the note's folder: Missing `/journal/work/dup.md` |
| `[x](work/dup.md)` | `/journal/work/dup.md` from the walker, relative when saved with a relative path | only for the absolute form | exact |
| `[x](dup.md)` | `dup.md`, kept bare by `is_note_file` | yes, for every `dup` | Ambiguous (a name lookup) |
| `[x](/work/dup.md)` | `/work/dup.md` | yes | exact |

So a root note's `[[work/dup]]` and `[md](work/dup.md)` were stored alike and
nothing downstream could tell them apart. `[[work/dup]]` was never a backlink
of anything (a bug). A bare markdown `[x](dup.md)` behaved as a wikilink name.
A rename mass-rewrote every bare-name row and every wikilink whose last part
matched: renaming `/work/dup.md` rewrote `[[dup]]` links meant for `/dup.md`,
and dropped the folder part of `[[work/dup]]`. Embeds of non-notes
(`![[pic.png]]`) were indexed as links to the note `pic.png.md`. design/adr/0021 had
canonicalised `notes.path` but left link destinations as written.

## Decision

1. **A note link carries its form.** Core's `NoteTarget` has two values:
   - `Name(suffix)`: a wikilink by name. `[[dup]]` names every note called
     `dup`. `[[work/dup]]` names the notes whose path *ends* with `work/dup`,
     compared component by component (case-insensitive): `/work/dup.md` and
     `/a/work/dup.md`, never `/notwork/dup.md`.
   - `Path(path)`: an exact, canonical note path. Every markdown link,
     relative ones resolved against the linking note's folder, *a bare
     `[x](dup.md)` included* (it is the `dup.md` beside the note, as in
     CommonMark and every other markdown tool). Wikilinks written from the
     root (`[[/work/dup]]`) or from the note's folder (`[[./dup]]`,
     `[[../x/dup]]`) are paths too.

   The bracket style only matters while parsing. Everything downstream sees
   the form.
2. **Fragments never match.** `#section` and `^block` are cut before the
   target is formed. The rename rewriter keeps them.
3. **Non-note embeds are not links.** `![[pic.png]]`, `[[doc.pdf]]` (an image
   or a known attachment extension) are not note links. A dotted name such as
   `[[v1.2]]` is still a note.
4. **Ambiguity is explicit.** A name several notes answer to is a backlink
   of each candidate, and following it lists them. Nothing picks one
   silently.
5. **Resolution happens at query time.** The index stores the form (`links.form`,
   `'name'` or `'path'`), the destination (the relative suffix for a name, the
   canonical path for a path) and `dest_name` (the last component, indexed).
   Whether a link points at a note depends on which notes exist, so it is
   decided when read, never stored.
6. **One predicate.** `NoteTarget::matches(note)` is the rule. The index's
   `link_points_at_sql` is its SQL twin; one test runs one case table through
   both. Backlinks, the `<X` / `lk:X` and `>X` / `fwd:X` filters, follow,
   LINKS Outgoing, the MCP outlinks and the editor's link meta all use it.
7. **The link filters read `X` as a wikilink typed at the root.** A bare `X`
   is a name, a path-qualified `X` a suffix, a leading `/` an exact path. A
   link row matches when it can point at the same note as `X`, so `<work/dup`
   also finds the sources of an ambiguous `[[dup]]` and of `[[a/work/dup]]`.
   A path wildcard matches in one direction only.
8. **Missing targets.** A name that matches no note is created at the vault
   root plus its written folders (`[[work/new]]` → `/work/new.md`). A path is
   created at that exact path.
9. **Core API.** `LinkType::Note` carries a `NoteTarget`.
   `NoteVault::open_or_search` is replaced by
   `NoteVault::resolve_note_target` → `LinkResolution::{Note, Ambiguous,
   Missing}`. `NoteVault::wikilink_target_for` gives the shortest unique
   wikilink for a note.
10. **Rename and move rewrite by the form.** A name link is rewritten only
    when it led to the renamed note alone. An ambiguous link is left alone,
    and so is a link the move keeps valid (same name). A rewritten name
    keeps its number of written parts, lengthened while ambiguous, absolute
    as a last resort. Path links follow the existing path rules. A moved
    note's own relative path links are rewritten so they keep their targets.
11. **Following an attachment.** A markdown link to a file that is no note
    (`[x](doc.pdf)`) is handed to the OS default program, like an image.
12. **The index schema is 0.19.** It self-heals on open with a full reindex.

## Considered

- **Store the resolved note path at index time.** Resolution depends on
  which notes exist, so every create, delete or rename would have to
  re-resolve other notes' rows. Resolving the stored suffix at query time is
  exact and free.
- **Obsidian's "closest / shortest path wins" for ambiguous names.** It
  silently picks one note. Kimün already lists ambiguity.
- **Keep bare markdown names as name lookups.** It contradicts "a markdown
  link is a path" and every other markdown tool, and it is what made
  `[x](dup.md)` and `[[dup]]` indistinguishable. Kimün's own writers emit
  wikilinks.
- **A side field next to `LinkType::Note(VaultPath)`.** Changing the payload
  made the compiler list every consumer that must decide name vs path.
- **Encode the form in the destination's absoluteness.** It would work, but
  an explicit `form` column keeps the SQL readable.

## Consequences

- Users see behaviour changes:
  - A bare markdown `[x](dup.md)` now means the note beside the linking note.
    A cross-folder one now follows to Missing and is no longer a backlink of
    `dup` notes elsewhere.
  - `[[work/dup]]` now resolves from any folder and is a backlink of the
    notes it names.
  - `<work/x` matches deeper suffixes and the sources of ambiguous names.
- Every vault reindexes once on the first open after the upgrade. This can
  take seconds, or longer on large vaults. No data is lost, because the index
  is derived.
- `kimun_core` has a breaking API change and is released as 0.7.0:
  `LinkType::Note(NoteTarget)`, the `NoteLink` constructors,
  `open_or_search` removed, `replace_note_links` takes namesakes.
- Moves rewrite the moved note's relative links. A moved note's relative
  *attachment and image* links are still not rewritten (follow-up).
- Renaming or moving a directory still rewrites no link text. It breaks path
  links into the folder (pre-existing) and suffix wikilinks naming the folder
  (new exposure). This is a follow-up.
- Wikilink writers ("copy wikilink", Ask citations, `[[` autocomplete) still
  write bare names, so new duplicates keep producing ambiguous links until
  they move to `wikilink_target_for` (follow-up).
- There is no dangling-link view yet. `NoteTarget` and `resolve_note_target`
  make one cheap (follow-up).

## Amendment, 2026-12-03: percent-decoded destinations

The Open Knowledge Format (OKF) wiki writes Markdown links with percent-encoded paths, such as `my%20page.md`. Other Markdown tools do the same. See `design/specs/2026-12-03-okf-wiki-design.md`.

1. A Markdown note-link destination is percent-decoded before it becomes a path. `[x](my%20page.md)` finds the note `my page.md`.
2. A wikilink is not decoded. `[[my%20page]]` names a note with `%20` in its name.
3. A note whose file name holds a literal `%XX` needs `%25` in a Markdown link. `[x](a%2541.md)` finds the note `a%41.md`.
4. The rename rewriter keeps the encoded form of a destination.
5. Attachment links and image links are not decoded yet. This is a follow-up.

## Amendment, 2026-12-03: attachment and image destinations

This closes point 5 of the amendment above.

1. A Markdown link to an attachment is now percent-decoded with the note rule. `[d](my%20doc.pdf)` finds the file `my doc.pdf`.
2. A Markdown image is decoded the same way. `![p](my%20pic.png)` shows the file `my pic.png`.
3. A destination that does not decode to a valid path stays as written. A destination with no `%` reads as before.
4. A wikilink embed is not decoded. `![[my%20pic.png]]` names a file with `%20` in its name.
5. The link keeps its destination as written in `raw_link`. The index and the rendered Markdown use the decoded path.
