# Kimün

Domain language for kimün — a note-taking app split into **core** (file ops, indexing, notes) and a **TUI** (interaction and presentation). This file records terms whose meaning is not obvious from the code alone; general programming concepts do not belong here.

## Language

### Vault and workspace

**Workspace**:
A named entry in the configuration that points at a directory of notes, with that directory's inbox, quick-note folder and the key its **Index file** is named after. It is core's unit of "which notes am I working in", so every frontend opens the same notes the same way. Opening a workspace gives a **Vault**. The list of workspaces lives in the **Workspace registry**. Configuration, not content: deleting a workspace entry never touches the notes on disk.
_Avoid_: vault (that is the opened directory), profile.

**Workspace registry**:
The list of **Workspace** entries and the pointer to the current one. Core owns it as a plain value and enforces its rules, such as the name format and unique names. Core never reads or writes it to storage. Each app picks the file, the format and the place: kimün keeps it in `config.toml`, and another app can keep it anywhere. The cache directory, where every **Index file** lives, is not part of the registry. To open a workspace, each app passes the cache directory.
_Avoid_: workspace configuration (that is a section of kimün's file), workspace list (that leaves out the current pointer).

**Vault**:
Core's view of a **Workspace**'s directory once opened — the notes, their index, and the file operations over them (`NoteVault`). A frontend picks a workspace, or a bare directory, and core opens it as a vault. One workspace ↔ one vault at a time.
_Avoid_: workspace (the config entry that points here), folder/directory (the OS path, not the opened thing).

**Vault conflict**:
A structural fault that stops core from indexing a **Vault**, today a case clash between two paths (`VaultError::CaseConflict`). It is a fault in the notes on disk, not in the **Workspace** entry that points at them. Because of that, a vault conflict never edits or saves the configuration: the workspace stays, so the user can fix the folder or pick another workspace from Preferences. Other indexing errors are plain failures and do not set it.
_Avoid_: corrupt vault, bad workspace (the entry is fine), clearing the workspace (the superseded TUI reaction).

**Vault status**:
Whether the opened **Vault** is usable in this run: *ready*, or *conflicted* with the **Vault conflict**'s own message. Held for the life of the process and never written to disk. The app does not index a conflicted vault again on its own. This stops Start → conflict → Preferences from looping. If an index pass ends clean, or the app opens a different vault, the status returns to ready. A workspace switch does this in both frontends. In the TUI, so do a Preferences save and finished Onboarding. The GUI shows a conflict as read-only editing with Preferences open on Workspaces. The TUI opens Preferences with the error. Closing Preferences there returns to Preferences with the error until the status is ready again. Both read the one status.
_Avoid_: read-only flag (the GUI's old name for it), conflict flag.

**History file**:
A **Workspace**'s list of recently opened notes, newest first, one **Vault path** per line (`HistoryFile`). The other per-workspace artifact beside the **Index file**, and deliberately shaped the same way — the type owns its own naming, and renaming or removing a workspace goes through it, so the two cannot drift apart. Unlike the index it lives in the TUI: core has no notion of what you looked at last. Non-critical by design — a missing or truncated file costs an ordering, never a note — so reads never fail and writes are atomic.
_Avoid_: recent files, MRU, last_paths (the superseded v2 config field it was migrated out of).

**Session file**:
A **Workspace**'s record of what the GUI had open: its **tabs**, the arrangement of **editor groups** in each, the note in each group, and the active tab and group (`SessionFile`). It sits beside the **History file** in the **App directory**, one per workspace, and is shaped the same way: the type owns its naming, and removing or renaming a workspace goes through it. It stores **Vault paths** as plain values and never works on them. It stays out of the vault, because an arrangement belongs to one machine and screen and must not sync. It is non-critical: a missing or unreadable file means a fresh start, a stale path is dropped, and writes are atomic. An existing file that cannot be read (another build's format, which its version field marks, or a read that failed) is kept untouched until a real change. A command-line launch with a note keeps the stored record until a structural change (a tab or group added, removed, moved or swapped); opening another note in its one group is no such change. A note opened while a stored record is being restored is queued and opened into the active group when the restore lands. A note renamed while the GUI is closed drops out of the restore.
_Avoid_: session (collides with the **Editor session** and the app's lifetime), workspace state, layout file (the **layout tree** and its presets are a different file).

**Pinned note**:
A note the user has deliberately kept within reach — at most nine per **Vault**, each holding a numbered position the user can reorder, and each reachable by that number. The cap is the point: every pinned note has a shortcut, so a tenth pin is refused rather than silently unreachable. Unlike the **History file**, which records what happened to be opened last, pinning is an explicit act and the order is the user's, not recency's. Persisted in the vault beside the **saved searches** (same rationale: it travels with the notes), and core owns it — so a rename or move, of the note or of a directory above it, keeps its pin, and deleting the note unpins it. A pin whose note has vanished outside kimün is kept and shown as missing rather than pruned: the pin was an explicit act, and only an explicit unpin undoes it.
_Avoid_: favorite (implies preference, not position), bookmark, starred, shortcut (that is the key that reaches a pinned note, not the note).

**Pinned notes dialog**:
The **Overlay** that lists the vault's **pinned notes** by number and is where they are managed. A digit opens that note at once — there is no query input to type into, nine rows never need filtering — and the list's verbs reorder or unpin the selected row, each change taking effect as it is made, with no commit or cancel step. Distinct from the **Saved Searches modal**, whose digits rank a filter rather than act.
_Avoid_: pin picker (it manages as well as picks), favorites list.

### Host paths

**System path**:
An OS path kimün has made usable on this machine: absolute, and normalized so no `.` or `..` component survives (`SystemPath`, in `kimun_core::system`). The invariant is the type's, not the caller's — a path that cannot be one is rejected where it is built rather than where it is opened, because a `.` inside a Windows verbatim path (`\\?\C:\…\.`) names a literal file that no directory creation and no SQLite open can use. Everything outside a note is addressed this way: the app directory, a **Vault**'s own root, its **Index file**, history and log files. Inside a vault, notes are addressed by **Vault path** instead — that split is what separates core's `nfs` module (vault-scoped) from its `system` module (host-scoped). The dependency runs one way: `nfs` takes a **System path** for the vault root it works inside, and `system` knows nothing of vaults.
_Avoid_: absolute path (says less than the type guarantees), **Vault path** (that is the vault-internal one).

**Host**:
Which platform's rules apply — unix or Windows — as a *value*, not only a compile-time `cfg`. Directory layout, cross-volume error codes and executable naming are computation, so both hosts' answers are checked from whichever host runs the suite. Rules that need the OS itself (`std::path` parses separators for the build target) stay behind `cfg` and are verified on that platform's CI leg.
_Avoid_: platform (used for update target triples), OS (fine in prose, not as the type).

**App directory**:
The one directory kimün owns on a machine — `~/.config/kimun` on unix, `%USERPROFILE%\kimun` on Windows, suffixed `kimun_debug` in debug builds. Config, per-workspace index caches, history and the `logs/` subdirectory all live under it. One directory with one rule: it used to be two, and the config and log locations disagreed on macOS.
_Avoid_: config dir (it holds more than config), data dir.

### Onboarding

**Onboarding**:
The guided setup flow that walks through the essential configuration one **step** at a time, each step explaining what its setting does. Shown automatically when no **Workspace** is configured; can be rerun on demand at any time. Choices are staged as a draft and take effect only when the flow finishes; leaving early discards them, though appearance choices preview live inside the flow.
_Avoid_: wizard (fine informally, not in code), setup screen (it is one screen with many steps), first-run (a trigger for it, not the thing itself).

**Step**:
One page of the **Onboarding** flow, dedicated to a single setting and its explanation. Steps live inside the onboarding screen; they are not screens themselves.
_Avoid_: screen (collides with the app's top-level screen concept), page.

### Editor backend

**Editor backend**:
Which engine drives the TUI text editor, chosen in config (`editor_backend`): **plain** (the built-in editing engine, keys applied directly), **vim** (built-in vim emulation — the same engine plus a modal state machine, no external process), or **nvim** (an external neovim process, which brings its own engine). One config axis, three values; the first two share everything below the input interpreter.
_Avoid_: editor engine, editor mode (collides with **editing mode**), textarea (the superseded name for **plain**, from the library that used to back it).

**Edit buffer**:
The open note's text, its cursor, its selection and its edit history as one value — the engine's buffer: three mutation primitives inside a transaction, and motions that return a **Position** rather than moving anything. It knows nothing about markdown, about the terminal, or about how it will be drawn: it is text and the operations on it. That ignorance is structural: it lives in `tui/src/ropetext`, a former workspace crate still forbidden from naming anything outside itself, so it can become one again. Everything kimün adds on top — grouping, damage, the **indent step**, the **find pattern** — lives one level up, in the **rope buffer**. The **nvim** backend has none — neovim owns its own buffer and history.
_Avoid_: buffer (collides with ratatui's render buffer), document, model.

**Rope buffer**:
The editor's buffer: the **edit buffer** plus kimün's editing policy, and the one `&mut` the **vim** engine, the plain key table, the **find bar** and the **Editor** all take (`RopeBuffer`). Because every mutation on the **plain** and **vim** backends passes through it, the facts that follow from one — did the content change, what range was damaged, which edits belong to one **undo group** — are *derived* there rather than predicted by each caller. It also owns what the engine deliberately refuses: the **find pattern** and its row-wise wrapping search, the yank transport the **unnamed register** fills from, the goal column a vertical motion aims at, the **indent step**, and the `(row, col)` vocabulary every caller speaks. It knows text, not markdown: list continuation, **auto-surround** and emphasis markers are operations *over* it (`markdown_edits`), tested against a bare one.
_Avoid_: compat shim, textarea shim (the name it grew up under — it owns policy, not a migration), buffer unqualified.

**Editing mode**:
The active modal state inside a vim-style backend — Normal, Insert, Replace, Visual, Visual-line, Command. Shared by the **nvim** and **vim** backends (the `EditorMode` enum); the **textarea** backend has none. Distinct from the **editor backend**, which selects the engine, not the state within it. Replace (`R`) is engine-owned in the **vim** backend: keys overwrite in place and never reach the textarea's insert features.
_Avoid_: vim mode (ambiguous — backend or state?), NvimMode (the superseded nvim-only name).

### Vim emulation

**Vim command**:
The reified unit of work in the **vim** editor backend's engine (the `Command` enum): keys parse into a command value, and `apply` is the *only* door that mutates the buffer. Dot-repeat replays the recorded command (plus its captured insert delta) through that same door, so first press and replay cannot diverge; macros (v2) replay a longer log of them. Parsing (`parse_normal`) is pure pending-state accumulation and never touches the buffer.
_Avoid_: action, keystroke handler (those describe the superseded imperative form).

**Unnamed register**:
The engine-owned register of the **vim** editor backend: text and its kind (charwise/linewise) stored together as one value, filled by every yank *and* every delete/change (vim rule — so `xp` swaps chars). Kept separate from the textarea's yank buffer (a transport only, never read at paste time) and from the **OS clipboard**. Named registers (v2) add a map alongside.
_Avoid_: yank buffer (the textarea's, not the register), clipboard.

**OS clipboard**:
The operating system's shared copy buffer — the channel kimün uses to exchange text with *other applications*. Reached by Ctrl-C / Ctrl-X / Ctrl-V in the editor and by the yank chord in the panels; never by `y`/`p`, which address the **unnamed register**. The two channels are deliberately independent: yanking does not publish outside kimün, and deleting cannot destroy what another application put there.
_Avoid_: clipboard unqualified (ambiguous — register or OS?), system buffer, pasteboard.

**Span kind**:
Vim's motion classification (`:h exclusive`) as carried by the engine: a motion consumed by an operator forms an **exclusive**, **inclusive**, or **linewise** range (`SpanKind`). j/k and gg/G are linewise (so `dj` deletes whole lines), e/f/t/%/$ are inclusive, the rest exclusive. `select_range` is the single home of the vim-inclusive → ratatui-half-open `+1` conversion.
_Avoid_: motion type (too generic), inclusivity flag scattered per call-site (the pre-range-model shape).

### Editor parsing

**Parse state**:
The TUI editor's per-buffer parse cache, which is either a **Real parse** or a **Placeholder parse**. Modelled as the `ParseState` enum, private to the module `NoteParse` (`tui/src/logic/editor/note_parse.rs`); the distinction exists only to keep typing responsive on large buffers.
_Avoid_: parse mode, parse status

**Real parse**:
A fully-styled `ParsedBuffer` produced synchronously by `pulldown-cmark`. The only parse state on which an incremental **splice** is legal.

**Placeholder parse**:
A structurally-correct but unstyled `ParsedBuffer` installed synchronously when a large-buffer edit trips the incremental cap, so the frame paints immediately; the real parse is deferred to a background task and swapped in when it lands. Splicing into a placeholder is forbidden — its all-`Plain` line kinds would defeat the structural guards and accept a wrong splice.
_Avoid_: stub parse, fake parse, temp buffer

**Parse change**:
The one answer the note parse gives after the text changes. It is one of three cases. Nothing changed, some rows were parsed again, or the whole parse changed. The second case names the rows, and every case that changed names the edit. The editor's view acts on this answer alone: it decides which rows to look at again and how to carry its **view stamps** across the edit. The note parse is the module `NoteParse`, which owns the **parse state**.
_Avoid_: parse signal, parse flags (the old form, which the view read in a fixed order), damage (the input of the parse, not its answer).

### Editor rendering

The editor is WYSIWYG-ish: it shows styled markdown, not raw source, except on the line currently being edited.

**Layout**:
The visual lines an **edit buffer** wraps into at a given width, together with the viewport over them and the mapping between a logical position, a visual line, and a screen cell. Distinct from the buffer because their lifetimes differ: the buffer survives a resize, a layout does not. Markdown reaches it only as per-row hints — which characters are hidden and how much left inset the row carries — so it wraps the text the reader will actually see without knowing what a **sigil** is.
_Avoid_: wrap (names one step of it), view (collides with **drawer view**), screen map.

**Row look**:
Everything the **layout** needs to know about one row of the note. It says which characters draw and how wide the left inset is. It also says if the row is folded away, how many blank lines sit under it for an image, and if it must stay on one visual line. Two rows with the same text and the same look wrap the same way. The editor keeps the looks of all rows in one store, `RowLooks`. A change asks the store to look at some rows again, and the store reports the rows whose look really changed, so that only those rows wrap again. The same store keeps the **view stamps** of every row.
_Avoid_: row hints (the form the layout reads one row in, not the stored fact), row style (that is the paint, which the layout never sees).

**View stamp**:
A fact about how one row draws that the parse of the row alone cannot give, because it depends on other rows. A row has two. The first is its **table grid**, with the column widths and the scroll offset. The second is the drawn number of each **footnote** marker in it. The editor writes them after the parse and keeps them beside the **row looks**, never in the parse.
_Avoid_: annotation, decoration (an **overlay** is a different thing).

**Row facts**:
Everything the editor reads to decide what each character of one row draws as: the parse of the row and its **view stamps**, taken together.
_Avoid_: parsed line (that is the parse alone, without the stamps).

**Sigil**:
The markdown marker characters that signal a construct rather than being read as prose — `#` for headings, `>` for blockquotes, the list bullet/number, the backtick/tilde code fences. The styled view hides or mutes them so the prose reads cleanly. A sigil region runs to the construct's first content character, not to the end of the marker itself, so `>` followed by four spaces is five sigil characters — and on a construct with no content at all it is the whole row, which is why a sigil region can outrun the pane and wrap.
_Avoid_: marker token, syntax char

**Reveal**:
When the cursor sits on a styled construct, the editor shows its raw markdown (**sigils** included, muted) so it can be edited directly, and the cursor leaving re-applies the styled form. Scoped to the element under the cursor — that scoping is an **expanded element** — except on a row whose styled form would draw nothing at all, where the whole row reveals instead: a construct that is *entirely* sigil (`[](url)`, `**<br/>**`) has no visible form to fall back to, and a row the cursor is on must never be invisible. The whole-row case is what answers end of line, where there is no element under the cursor to expand.
Off the cursor's row there is no reveal and no fallback: the row draws its styled form, which for an all-sigil construct is blank. Painting raw markdown there instead — as the editor did until the empty-content fallback was removed — was never the model, and disagreed with the wrap, which had already sized the row at nothing.
_Avoid_: raw mode, edit mode (it is not a mode — it follows the cursor)

**Footnote**:
A note written apart from the text it explains, in two parts. The **footnote marker** `[^label]` sits in the text. The **footnote definition** `[^label]: text` sits on its own line, usually at the end of the note, and can continue on indented lines. The label pairs them. One definition can serve many markers. A marker with no definition is a broken footnote. When a label has two definitions, the first one counts. In the editor the marker shows a superscript number, given to each label in the order of its first marker in the note, and follows **Reveal**. The definition shows the same number before its text. A wiki page cites a **source entry** with a footnote whose label is the entry's `id`.
_Avoid_: citation (an Ask **Citation**, or the wiki sense of a cited source), reference (too generic), note (a note is a file).

**Footnote peek**:
The small read-only box that shows a **footnote definition** next to its marker, so the reader stays in place. Following a footnote marker opens it. It offers a jump to the definition, and links in it can be followed. It opens below the marker, or above it when there is no room below, and it is as wide as its text, up to 60 columns. The wheel over it scrolls it. Esc, a press or a wheel step outside it, and a cursor move close it. Any key other than the follow shortcut also closes it, and this includes a screen shortcut. Following the label of a definition jumps back to the marker the reader came from, or to the first marker.
_Avoid_: tooltip, hover card (it never opens on hover), popup (too generic).

**Blockquote bar**:
The vertical `│` gutter the editor paints in place of the `>` sigils of a blockquote. One bar per nesting depth, repeated on wrapped continuation rows so the quote reads as a single left-edged block. Replaced by the raw `> ` on the line being edited (see **Reveal**).

**Table grid**:
The look of a Markdown table in the editor when the cursor is outside it. Each cell is padded on screen to the width of its column and follows the column's alignment. The pipes draw as thin lines, the delimiter row draws as a rule under the header, and the header row is bold. The padding exists only on screen, never in the note text. When the cursor enters the table, the whole table reveals its raw text (see **Reveal**). A table inside a list item or a blockquote keeps its raw text with muted pipes.
_Avoid_: table view, table mode (it follows the cursor, as **Reveal** does), spreadsheet.

**Table scroll**:
The sideways offset of one **table grid** that is wider than the pane. A grid row never wraps. A sideways wheel or Shift with the wheel over the table moves the offset, and in the desktop app a sideways trackpad swipe does too. A plain wheel scrolls the note. A muted mark at a cut edge shows that the table continues. A table that fits never scrolls.
_Avoid_: horizontal scroll of the editor (the editor itself still wraps), pan.

**Overlay**:
A styled range of logical columns on one row, painted over the rendered line — a **current match**, a selection, a **replace preview** substitution, a search **needle**, a task checkbox. One shape for every such highlight, in logical coordinates, so producers never reason about rendered columns and the mapping happens once. The **overlay kind** declares the paint order, which was previously implicit in statement order across two files. Distinct from the **code box** and the **blockquote bar**, which decorate a whole row rather than a span of one.
_Avoid_: highlight (names the effect, not the thing), span (collides with the renderer's styled spans), decoration.

**Task box**:
The `[ ]`, `[x]` or `[X]` right after a list item's marker. The editor styles it and strikes the text after `[x]`. A click flips it in read-only text, and core does the flip. In an editor that edits, a plain click places the caret, and the modifier click that follows a link flips the box as an edit. One editor rule finds the box for the style and the click (ADR 0087).

**Code box**:
The background rectangle the editor paints behind a code block (fenced or indented). Sized to the block's widest line and capped at the editor width — a box hugging the code, not a full-width band.

### Find in note

**Find bar**:
The editor's bottom strip for searching and replacing inside the open buffer — one row while finding, two once a **replace field** is revealed. Buffer-local and pattern-based — unrelated to the vault-wide surfaces under **TUI search surfaces**, which are **SearchList**s over query results. While open it holds the **editor claim**, so it intercepts every event. A module in its own right: it reaches outside itself only for the **edit buffer**, which it takes as a parameter. Textarea backend only; the nvim backend has its own search.
_Avoid_: search bar (the term is used for vault-search inputs elsewhere), find box, quick find.

**Find pattern**:
The regular expression the **find bar** matches against the buffer, one line at a time — so it can never span a newline. Always a regex, never a literal; an uncompilable pattern is reported in the bar rather than searched for. Case sensitivity is **smart**: an all-lowercase pattern matches any case, any uppercase makes it exact. Persists after the bar closes, so vim's `n`/`N` keep repeating it.
_Avoid_: needle (that is the vault-search highlight term), query (collides with the vault query language), search term.

**Current match**:
The single occurrence of the **find pattern** the cursor sits on, owned by the **find bar** and painted as the editor selection while a bar is open. Not itself a selection — it cannot be extended, copied, or typed over, and treating it as one is why a mouse drag could once hand the bar a multi-row range it had no way to represent. The unit that stepping moves between and that an interactive **replace** rewrites; it exists only while the **find bar** has found something.
_Avoid_: active match, selected match, hit.

**Replace field**:
The **find bar**'s second input, holding the replacement text. Revealed only on demand, so a find-only bar is never widened by a field the user did not ask for; its presence is what puts the bar in replace mode. Single-line by construction, which is why a **replace all** cannot change the note's line count. Left empty it means deletion, not inaction.
_Avoid_: replace box, substitution field.

**Replace preview**:
The note drawn as it *would* read once every **find pattern** match were replaced, shown live while the **replace field** is being typed. Every match previews at once, in its own colour, with the **current match** further distinguished — so one view answers both "what does the next step do" and "what does a **replace all** do", and captures that expand differently at each match are each visible. The note itself is never touched: only the frame's view of it is substituted, which is what makes the preview incapable of committing.
_Avoid_: ghost text (that is autocomplete's), dry run, live replace (implies the buffer changed).

**Replace all**:
Rewriting every **find pattern** match in the buffer in one action, as against stepping through them one **current match** at a time. The match count is shown before it is invoked and it costs a single **undo group**, so it needs no confirmation — except with an empty **replace field**, where the keystroke carries no evidence the user finished typing, and which therefore arms rather than commits.
_Avoid_: global replace, bulk replace, replace everything.

### Search

**Note link**:
A note→note reference inside a note's body — either a **wikilink** or a **markdown link** resolving to a vault note. Attachments, images, and external URLs are *not* note links (nor is a wikilink naming a non-note file, `![[pic.png]]`). Only note links participate in the **link filter**. What it points at is read by its **link form**; a link several notes answer to is **ambiguous** and counts as a link to each of them.

**Wikilink**:
A `[[target]]` (or `![[target]]` embed) **note link** that names a note. A bare name (`[[plan]]`) means every note of that name, in any folder; a name with folder parts (`[[work/plan]]`) narrows it to the notes whose path ends with those parts (`/work/plan.md`, `/a/work/plan.md`, never `/notwork/plan.md`). Written from the root (`[[/work/plan]]`) or from the note's own folder (`[[./plan]]`, `[[../work/plan]]`), it is an exact path instead. A `#section` / `^block` never changes which note it names.
_Avoid_: internal link, wiki link (two words).

**Markdown link**:
A `[text](destination)` **note link** whose destination is a path, never a name: relative to the linking note's folder (a bare `[x](plan.md)` is the `plan.md` beside it), or vault-absolute with a leading `/`. It never matches a note in another folder. A markdown link to a file that is no note is an attachment link, opened with the OS default program.
_Avoid_: md link, path link (a wikilink can be a path too).

**Link form**:
How a **note link** points at a note: by *name* (a wikilink's name or name-with-folder-parts, matched against the end of every note's path) or by *path* (a markdown link, or a `/`, `./`, `../` wikilink, matched exactly). The bracket style only decides the form; everything downstream sees the form. Resolved when it is read — following, backlinks, the **link filter** — against the notes that exist then, so a link written before its note exists starts pointing at it once it is made. A name several notes share is **ambiguous**: following it offers a choice, and it is a backlink of each candidate. A link no note answers to is *missing*: following it offers to create the note (at the vault root plus the written folders for a name; at the exact path for a path).
_Avoid_: link target (that is the **follow target**'s raw text), link type (the core enum that also covers attachments and URLs).

**Link filter**:
A search operator that selects notes by the note links between them, in one of two directions (the full operator alphabet is in the user docs). The arrow points **relative to the named note**:
- **Backlinks** — `<X` / `lk:X` — notes whose body contains a note link **to** X (links pointing *into* X).
- **Forward links** — `>X` / `fwd:X` — the notes that **X links to** (links pointing *out* of X).
`X` is read as a **wikilink** typed at the vault root: a bare name matches by note name in any folder, a name with folder parts matches as a path ending, a leading `/` is an exact path (extension optional, case-insensitive, `*` wildcards). A link and `X` match when they can point at the same note, so `<work/plan` also finds the notes whose `[[plan]]` is ambiguous.
_Avoid_: backlink search (names only one direction), `>`/`@` (the superseded chars).

**Query token**:
One unit of a query as the core query lexer reads it. A token has an optional `-` and an optional field prefix, such as `#`, `lb:`, `<`, `or:` or another prefix of the operator alphabet. Then it has a value that is plain, quoted, or an unterminated quote. Each token knows its field, its negation, its value, whether the value is quoted, and its place in the query text. The parser, the rewriters, the highlighter and the query-box completion all read query tokens.
_Avoid_: term (only a bare full-text token), word, chunk.

**Search filter**:
One condition of a search, as the parser reads it from a query token: a kind (text, heading, name, path, links to, linked from, label or property), whether it is negated, and a value with its match mode (literal, prefix, substring, directory or wildcard). The parser decides the match mode once. The index, the writer and the query builder read search filters. Sort directives and unparsed tokens are not search filters.
_Avoid_: term (only a bare full-text token), field, bucket.

**Query variable**:
A `{name}` placeholder inside a query that the TUI resolves to a runtime value before handing a plain query string to core. Core's query language has no notion of these — substitution happens entirely in the presentation layer. The first variable is `{note}`, the **clean name** of the note currently open in the editor; a bare `<` typed in the query panel is sugar that expands to `<{note}`. Backlinks of the current note are therefore just the query `<{note}`.
_Avoid_: macro, current-note placeholder (only describes one variable)

**Query context**:
The runtime values a query template resolves a **query variable** against, as `QueryContext` — today just the open note, but the single place future variables (`{date}`, `{selection}`, …) extend. `resolve_query`/`query_is_unresolvable` take a `&QueryContext`, and a **resolving row source** reads a fresh one per load, so adding a variable touches this struct and the resolver only — never the row sources or call sites.
_Avoid_: resolution scope, query env, current-note (only one of its fields).

**Saved search**:
A named query persisted in the vault under `.kimun/`, so it travels with the notes when the vault is copied (same rationale as **Backup**). The query string is stored verbatim, including any **query variable** like `{note}`, and re-resolved each time it runs. Core owns reading and writing them; the TUI only presents and resolves them.
_Avoid_: bookmark, smart folder, filter (too generic)

**Saved Searches modal**:
A global picker, opened by a single key binding, listing the vault's **saved searches** for keyboard selection (arrows/enter plus numeric quick-select 1–9). Picking one runs it in the **Query panel**. Distinct from the Ctrl+K **note browser**, which finds individual notes rather than choosing a query. It is one **SearchList** surface, not to be confused with the module itself.
_Avoid_: query menu

**Saved-search expansion**:
The inline alternative to the **Saved Searches modal**: a leading `?` typed in a query input (the **Query panel** and the **note browser**) opens an autocomplete over **saved search** names; accepting one replaces the whole field with that search's stored query — verbatim, query variables intact — so it is then editable like any query. `?` is a presentation-layer sigil only; core's query language never sees it (same boundary as the **query variable**). The expansion pins a **saved-search breadcrumb**.
_Avoid_: saved-search operator (it is not a core query operator), saved-search reference (we expand, not reference).

**Saved-search breadcrumb**:
The name label a **saved-search expansion** pins on the query input's top border, recording which saved search the current query came from. Sticky provenance: it survives edits to the expanded query (gaining an "edited" marker once the text diverges from the stored query — any divergence counts, including the order directive, since the stored query is saved verbatim) and clears only when the field is emptied or another saved search is expanded. Saving the live query re-pins it to the saved search just written — the saved identity, not the original expansion, is the provenance from then on (so the "edited" marker drops on an update, and the name switches on a save-as-new).
_Avoid_: title (the Query panel already has a query-reflective title; the breadcrumb is a distinct provenance tag).

### TUI search surfaces

**SearchList**:
The one module behind every query-input-over-an-async-loaded-list surface in the TUI — the **note browser**, the **Query panel**, the **Saved Searches modal**, the directory sidebar, and (via **QueryListPanel**) the list-shaped drawer views. It owns the query input, keyboard navigation, the async-load lifecycle, the autocomplete host, selection, the row order when a surface hands it one (`order_by`, so streamed rows land sorted and a sort change is a recompute, not a reload), and the **list focus** below; it emits nothing on its own — callers read the selected row and decide the action. Rich presentation (the Query panel's expand/preview) composes on top rather than living inside it.
_Avoid_: list widget, search box (each names only a part)

**List focus**:
Which half of a **SearchList** owns the keyboard: the query input (typing filters) or the list itself (plain letters are verbs — `j`/`k` navigate, surface-registered letters like `l`/`h`/`o`/`y` act on the selected row). `Esc` moves from input to list; `i` or `/` moves back. Each surface picks its opening focus: search-first surfaces (the **Query panel**, the **note browser**) open on the input; the **Sources view** opens on the list. Letters not registered as verbs do nothing in list focus — they never silently type into the query.
_Avoid_: input mode / normal mode (vim's names for a different state machine), list mode.

**Row source**:
The seam that supplies a **SearchList** with the rows for a query. Vault-backed in the app (search, backlinks, saved searches, directory listing), in-memory in tests — so a SearchList is exercised without a real vault. Streaming and one-shot delivery are the same source, not different seams.
_Avoid_: provider (too generic), repository

**Resolving row source**:
The one **row source** adapter that resolves a **query variable** against a **query context** before any inner row source sees the query (`ResolvingRowSource`). It reads a fresh context per load (so a panel whose open note changes resolves against the current note), substitutes `{note}`, and applies a fallback when a note-dependent query has no note — either show nothing (`Unresolvable::Empty`, the **Query panel**) or run the inner source as an empty query (`Unresolvable::AsEmptyQuery`, the **note browser**'s recent-notes view). Inner sources speak only resolved queries and never import the variable logic.
_Avoid_: query resolver (names the function, not the seam), template source.

**Search row**:
What a single row must tell its **SearchList** to be listed, filtered, navigated, and drawn — the only thing that varies with the row's type (a note, a saved search, a directory entry). It also declares its **yank target**. Anything richer is read back by the caller from the selected row.

**Yank target**:
What a **search row** offers to the **OS clipboard**, declared by the row rather than by the surface displaying it: the text plus the noun naming it ("path", "tag", "heading"), so the confirmation says which kind of thing was copied. Rows with nothing worth copying declare none, and the yank reports that rather than doing nothing silently — every clipboard attempt reports its outcome. Because the row declares it, a surface built on **SearchList** inherits the behaviour instead of having to wire it.
_Avoid_: yank text (loses the noun), copyable field, clipboard value (collides with the **OS clipboard** itself).

**Suggestion source**:
The seam that supplies the query input's autocomplete with candidates (note names for `>`, tag labels for `#`), kept separate from the **row source** and from the vault so the autocomplete host is testable in isolation.

**Query panel**:
The FIND **drawer view**: a query input over the list of notes matching the active query, each row with the paragraph that matched, and a **Preview pane** for the selected row. One per window, so its query survives hiding and showing the view. A query naming the open note (`{note}`, a bare `<`) follows the open note. Any spelling of the backlinks query `<{note}` titles it "Backlinks"; any other query titles it with the query, or with the **saved-search breadcrumb**.
_Avoid_: backlinks panel (now only the default state), search panel / search sidebar (collide with Ctrl+K and the left-sidebar search box)

**Preview pane**:
The note-preview surface the **Query panel** and the **Sources view** show for their selected row, owning one expand state — **Collapsed** (list only), **Context** (half-height preview below the list), **Full** (preview takes the whole panel) — and the content scroll. The scroll is either *anchored* (the render places it on the first needle match each frame) or *user-owned* once a wheel/key tick moves it; a query edit re-arms the anchor. Context sticks across selection moves (re-anchoring on the new row); Full and a vanished selection collapse. The TUI shows the same expand control as the GUI. Composed by the panel (which keeps the result list and the engine's wheel-routing region), so the scroll/anchor state machine is testable without a vault.
_Avoid_: expand state (names one field), content view, preview widget.

**Expand chevron**:
The one pointer control every expandable result list shares for its **Preview pane**, drawn on the selected row and on the hovered row (never on other rows) and pointing the way of the arrow key that takes the next step: right while the pane can grow (Collapsed, Context), left once it is Full. Clicking it selects its row and steps the pane; it never opens the note, whatever the list's click does. The open pane's header carries the same control. It is a zone at the row's right end, set off by a thin divider. Together the two replace every per-list button for the same job. The TUI shows the same control, at the right end of the selected row and in the header of the full preview.
_Avoid_: expand button, preview button, row action (the general hover-label mechanism the chevron replaces for this job).

### Editor input

**Intent**:
What one raw input event *means* in the editor screen, resolved by the input precedence (leader → shortcuts → overlay → mouse → panels) before anything mutates. Produced by a pure classifier (`classify(event, bindings, ctx) → Intent`) over a snapshot of the screen's input-relevant state; the editor screen then *executes* intents. Precedence order is the classifier's spec, table-tested — never statement order in a handler. Intents that depend on a runtime outcome encode the fallback as data (panel-first-crack with a focus fallback; the clipboard image probe) rather than deciding it at classify time. An **editor claim** filters the result: an intent a claim does not allow is rewritten to the panel default, which delivers the event to the holder.
_Avoid_: action (collides with `ActionShortcuts`, one input to classification), command (collides with **Vim command**), keypress/event (the raw input, not its meaning).

**Editor claim**:
Which editor-internal surface currently holds input — the **find bar**, the autocomplete popup, or nothing. Part of the snapshot the **Intent** classifier reads, so ownership is decided once, inside the classifier, instead of being re-asserted per event kind further down. The holder is named rather than merely counted, because what a claim blocks differs by holder: the find bar blocks a paste, a click and a bare Space; the popup wants all three. A claim decides *ownership* only — the holder still decides what the event does.
_Avoid_: capture (taken by the mouse-capture toggle), focus (collides with panel focus and **list focus**), lock/grab.

**Leader route**:
What a fired leader leaf means — open an **Overlay**, reveal a **drawer view**, open a dialog about the open note, refuse with "no note open", copy, format, save, quit, run a background job, or flash "coming soon". Decided once by a pure function over a small snapshot of the screen (`logic::leader_route::route(action, facts)`), shared by every door onto a leaf (the leader sequence, the command palette, vim `:`) and by both frontends; each frontend then *performs* the route with its own surfaces. Data only, so the decision is table-tested and the performer is a mechanical match.
_Avoid_: command (collides with **Vim command**), intent (the classifier's **Intent**), action (the leaf itself, `LeaderAction`), dispatch.

**Follow target**:
What following resolves to — a **link** (a note reference, an external URL, or an attachment, unresolved as written in the note, with its kind — wikilink, markdown link or image — which decides its **link form**) or a **label** (a `#tag`, whose query is run), or a **footnote** marker or definition label (which opens the **footnote peek** or jumps between the two). Named for the action rather than the destination, because the destination is not known until the follow runs: only then is a link decided to be a note, a URL, or a file. Wider than **note link**, which is note→note only and excludes URLs and attachments. Reached by Ctrl-U from the keyboard. In the TUI editor the mouse reaches it by a double-click, a Ctrl+click or an Alt+click. In the GUI editor the mouse reaches it only by the primary-modifier click (Cmd+click on macOS, Ctrl+click elsewhere), because a double-click there selects a **word**. In an editor a single click only places the cursor, but in the read-only chunks of a **facet view** a single click follows.
_Avoid_: link target (silent about labels), note target (a link is often not a note at all).

### App shell

**Screen**:
The top-level surface the terminal shows — Start, Browse, Editor, Onboarding, Preferences — exactly one live at a time (`AppScreen`). It owns everything drawn and every input while it is up, and is swapped whole by the **App loop**, which calls `on_exit` on the old screen and `on_enter` on the new. A screen never constructs another: it sends an `OpenScreen` event and the loop builds the replacement, seeding it with the app-global facts (vault, update notice).
_Avoid_: view (collides with **drawer view**), page, window, mode.

**App loop**:
The one module that runs the TUI: draw the **Screen**, wait for the next event, drain what is already queued, draw again. It owns the rules no screen may — global shortcuts fire before the screen sees a key; a burst of queued events paints one frame; a screen swap mid-drain ends the drain (the *screen generation*), so the new screen is drawn before any event still queued is delivered to it. Generic over the terminal backend and fed by an **Input source**, so it runs headless in tests.
_Avoid_: main loop / event loop (name the mechanism, not the module), run_app (the function, not the concept).

**Input source**:
The seam that supplies the **App loop** with terminal-originated events — key, mouse, paste, resize. Crossterm in the app; a scripted stream in tests, so a loop test drives real screens without a terminal. An input source ends only when the terminal is gone, and the loop treats its end as quit. Events raised by the app's own tasks (autosave, indexing, an Ask answer) are not input: they arrive on the app channel, which the loop drains first.
_Avoid_: event stream (the crossterm type — one adapter), event handler (the superseded name of the module that merges both channels).

**Terminal session**:
The terminal state the TUI holds while a **Screen** is up — raw mode, the alternate screen, bracketed paste, keyboard-enhancement flags, mouse capture — entered once and left symmetrically, on normal exit and on panic alike. A guard, so the leave order cannot drift from the enter order and cannot be forgotten on one exit path.
_Avoid_: terminal setup / teardown (two halves of one thing), raw mode (one of its parts).

### TUI surfaces

**Panel**:
A persistent surface in the editor screen's column layout — the **Activity rail**, the **Drawer**, or the editor — exactly one focused at a time. Distinct from an **Overlay**, which is transient and modal.
_Avoid_: pane, view, widget, component (too generic).

**Activity rail**:
The fixed-thickness icon strip at an edge of the editor screen. Each cell names a **drawer view**; selecting a cell (click, arrows along the strip + Enter, or later a leader path) switches the **Drawer** to that view. The active cell shows a green edge bar; CFG is pinned to the end of the strip. In the TUI it is always at the left. In the GUI its position (left, right, top or bottom) and its visibility are window-level settings (`[gui] rail`, `rail_hidden`), not part of the **Layout tree**: the Preferences control and the palette rows set the position, a preset can set it, and the footer button or `ToggleRail` hides and shows it. A hidden rail takes no space and no keyboard focus.
_Avoid_: sidebar (the pre-rail name for the file browser), icon bar, toolbar.

**Drawer**:
The TUI's single panel between the **Activity rail** and the editor, holding **drawer views**. Toggleable (Ctrl-T) — hiding it gives its width to the editor — and divider-drag resizable. The GUI has no drawers: its layout is a tree of **slots** and **editor groups** (see **Layout tree**).
_Avoid_: sidebar / Query panel as panel names (they are now drawer views), side panel, dock.

**Layout tree**:
The GUI's arrangement of the window beside the **Activity rail** (the area the rail leaves, whichever edge it is on): a recursive tree whose leaves are **slots** and the **editor region** and whose inner nodes split their area along an axis by relative weight. It always contains exactly one editor region; the rail sits outside it. The built-in default arrangement reproduces today's layout (a left slot, the editor, an empty right slot, which takes no space until opened). Authored as named presets, nested to match the tree, which cover only the slots and the place of the **editor region** and never the splits inside it (those are session state of the **tabs**, and applying a preset leaves tabs and open notes untouched), in their own file, `layouts.toml` beside `config.toml`, which the app reads but never writes; applying a preset copies it into the live layout, which `config.toml` keeps as dragged and toggled along with the active preset's name. Resetting to the default restores the built-in arrangement and forgets the preset's name. When the window is too small for every minimum, slots collapse (never an editor group); collapse is recomputed from the window size, lasts only for the session and never changes the saved layout. The TUI does not use it.
_Avoid_: layout (too broad), dock layout, panel tree.

**Slot**:
A leaf of the **layout tree** that holds **drawer views**. Each view has a **placement**: the slot it lives in. Several views may share a slot, like tabs, but at most one per slot is **shown**; showing a view hides whichever view shares its slot, which stays placed there and comes back when shown again. Hiding a view only clears its shown flag, never its placement, so it returns to the same slot, also after a restart. A view is in at most one slot; placing it elsewhere moves it rather than duplicating it. A slot with no shown view takes no space unless it was just opened (by a side toggle or a split), in which case it is drawn showing a hint (an **empty slot**) until a view lands in it or it closes; that opened state lasts only for the session. Closing a slot never loses a view: its views join the nearest slot of the sibling subtree that takes over the freed area, arriving hidden, so the screen changes only by the freed space. The last slot on its **side** of the editor is never closed, by a move that empties it or by an explicit close. That side can then always be shown again.
_Avoid_: drawer slot (the drawer is TUI-only now), pane, tab.

**Side**:
Left or right of the **editor region**, as a GUI **slot** reads: left when its centre lies left of the region's centre, else right. A slot above or below the editor still has a side. Each side keeps at least one slot, so its toggle always has a slot to show.
_Avoid_: sidebar (the pre-rail name for the file browser), drawer (TUI-only).

**Drawer view**:
What the TUI's **Drawer**, or a GUI **slot**, can show: FILES (the file browser, formerly the sidebar), FIND (the **Query panel**), TAGS, LINKS, OUTLINE, CFG, and in the GUI ASK (the **Ask workspace**; the TUI's ASK swaps its drawer and editor area instead). The rail and the drawer or slots stay in step through the view, not through panel identities. The SEM view is gone. A saved layout that names it still loads, without that view.

**Open-note marker**:
The accent recoloring of a FILES-list row's type glyph that flags the note currently open in the editor. Lives only in the editor's FILES **drawer view** — Browse never has an open note. Driven by the sidebar's tracked open-note path, matched by `is_like`, and re-applied after every listing (re)load. Distinct from selection (the navigation cursor's row highlight): a row can be selected, open, both, or neither.
_Avoid_: active note (collides with the focused **Panel** / selection), current note (that is the `{note}` **query variable** — the open note's clean name).

**PanelSet**:
The collection of the editor screen's **Panels**. In the TUI a fixed left→right line (rail → drawer → editor); in the GUI the rail plus the **layout tree**. Owns which panel is focused, drawer visibility and width, and focus cycling, and routes input and render to the focused panel. Focus cycles over the visible panels or regions, wrapping at both ends. The persistent-surface counterpart to the **OverlayHost**.
_Avoid_: panel manager, layout, panel stack.

**Zoom**:
A layout state in which one focused **drawer view** (or the editor) takes over everything beside the **Activity rail** — every other **slot**, every **editor group** and the splits between them — while the footer stays to carry the exit hint. Available to any view, not only Ask. It is not a placement: the zoomed view keeps its slot, nothing is moved or hidden in the layout, and leaving zoom restores the previous arrangement exactly. Zoom ends by its own chord or the footer's restore button, or when a command gives another leaf the keyboard (a rail click into another slot, opening a note from the zoomed view, a side toggled on); Esc, the focus cycle and directional focus never end it. Zoom on the editor follows the **active group**: directional focus (Alt+Arrow) moves between the shown tab's groups while zoomed and the zoom then shows the group it reaches; showing another **tab** ends the zoom. Session-only, never saved. In the GUI, if an open in the editor ends a zoom on ASK, or `FocusEditor` gives the editor the keyboard, the footer offers **Back to Ask**. One click zooms ASK again, and its turn, scroll and **Source reader** stay as they were.
_Avoid_: maximize, fullscreen (names the OS window), tab (a **Tab** is a workspace of **editor groups**, not a zoom).

**Editor region**:
The one leaf of the **layout tree** (GUI) that holds the editing area: the **tab** strip and the arrangement of **editor groups** of the active tab. Slots, the rail and their placements belong to the window, so they do not change when the active tab changes. The TUI has no editor region; its editor Panel is one **editor group**.
_Avoid_: editor area (too loose), editor pane (collides with **Preview pane**).

**Tab**:
A workspace inside the **editor region**: its own arrangement of **editor groups** split side by side, so one tab can show several notes at once, and the region can hold several tabs. Only one tab is shown at a time; the others keep their groups, open notes and arrangement until shown again. A tab owns no slots: switching tabs never changes which **drawer views** are shown. The region always holds at least one tab, and a tab always holds at least one editor group. The tabs, their arrangements, the note in each group and the active tab and group are restored per **Workspace** after a restart. A note that no longer exists is dropped from its group and the rest of the arrangement returns. A tab's label is automatic: the title of the note in its **active group**, plus a count when it holds more groups. Names chosen by hand are a later addition. The tabs show as a strip along the top of the region, hidden while there is only one tab; a chord or a button still adds the second. Closing a tab closes all of its groups. A new tab, and a new split inside one, each start with one **empty group** that shows a hint and offers the note browser, so no note is moved or copied until one is chosen. Closing a group gives its space to a neighbor. Closing the last group of a tab closes the tab, and closing the last group of the last tab leaves one empty group, so the region is never without one. A rename or a move of a note updates every group that holds it, and a delete turns its group into an empty group in the same place.
_Avoid_: window (names the OS window), page, **Zoom** (a transient state, not a persistent workspace), slot (holds drawer views).

**Editor group**:
A leaf of a **tab**'s arrangement (GUI) holding one piece of content at a time — a note editor, an **attachment view**, or a **facet view** of a note. A note editor group has its own editor, find bar and open note; a facet view or an attachment view shows the note or file it was opened on. In the TUI the editor Panel is one group. A tab always holds at least one. A note is open in at most one editor group across the whole window, in any tab. Opening a note that is already open shows its tab and gives its group the keyboard, and it never opens a copy. When its tab holds two or more groups, each group shows a header with the note title, an unsaved marker and a close button, which is also the handle for dragging the note to another group's header or centre (the two swap places), an edge split or another tab. A tab with one group shows no header. The keyboard moves a group as well: toward a direction it swaps places with the group on that side, or, with none there, goes to that outer edge of its tab.
Shown to the user as "pane" (menu, tooltips, help, docs); the code and this glossary keep "group". _Avoid_: split (that is the act, not the region), tab (a tab holds groups; it is not one).

**Note menu**:
The one pointer-anchored menu (GUI) for acting on an **editor group**. It opens from a right-click in a note editor group (not in a facet view), from the group's small button (in its header, or floating at the corner of a lone group), and from the file-operations chord, which anchors it under the **active group**'s button. It always acts on one group, and a right-click makes that group active first. Note actions come first: for a group with a note, Facet view, Properties, Rename, Move and Delete; a **facet view** group shows only Edit note and Properties. Then a divider, then layout actions (Split right, Split down, New tab, Close group, Close tab) that show their chords as hints. Items that cannot act are hidden: an **empty group** shows only layout actions, Close group needs two or more groups, Close tab needs two or more tabs. Only the note actions have menu letters (F, E, P, R, M, D). A list row has its own menu: see **Row menu**.
_Avoid_: context menu (it also opens from a button and a chord), file ops menu (the old name, for the note actions alone).

**Link menu**:
The pointer-anchored menu (GUI) for acting on one **follow target** in a note: a link or a label. It opens only from a right-click on that target, and it replaces the **note menu** for that click. It holds link actions only, never note or layout actions. It is its own menu, not part of the note menu. The note menu always acts on one group, and a link is not the group's note.
_Avoid_: context menu, link context menu.

**Row menu**:
The pointer-anchored menu (GUI) for acting on one entry in a list: a note, a folder, or an attachment. It opens from a right-click on a list row. It opens the entry in a view, copies its path, pins it, reveals it, and holds the file items (Rename, Move, Delete). It is its own menu, not part of the **note menu**: the note menu acts on a group, and a row is not a group. It has no layout actions.
_Avoid_: context menu, file list menu.

**Active group**:
The **editor group** that owns the keyboard when the editor Panel is focused, and that save, the footer and the `{note}` **query variable** follow. Exactly one at a time, always in the shown **tab**. It is also the group that a plain open replaces, which stays true while the keyboard is in a **slot**: the group then wears a **target marker**, a visual flag that says which note an open would replace. A new tab or a split is always an explicit choice, never the result of a plain open.
_Avoid_: focused group (focus is a **Panel** property).

**Overlay**:
A transient, modal surface drawn on top of the **Panels** — the **note browser**, the **Saved Searches modal**, or a dialog. Captures all input while open; closing restores focus to the panel that opened it.
_Avoid_: popup, modal (names only some), dialog (names only one kind).

**OverlayHost**:
The single-slot owner of the active **Overlay**; saves the opener panel's focus on open and returns it on close. The transient-surface counterpart to the **PanelSet**.
_Avoid_: dialog manager (the superseded name), overlay stack (it is single-slot).

**Overlay data**:
An async result addressed to the open **Overlay** — a dialog's validation verdict, its loaded directory list, an Ask answer, an operation error. One event family (`OverlayData`) routed *only* to the **OverlayHost**, never to a screen's owned handling; an overlay data event arriving with no (or the wrong) overlay open is stale by definition and dropped. This replaces the old convention of giving the active overlay first crack at every app event.
_Avoid_: dialog event (the RAG answer overlay is not a dialog), validation result (names one kind).

### GUI

**GUI**:
The native desktop frontend built on GPUI (the `gpui-kit` crate), a sibling of the TUI over the same core and the same shared editor and app logic. It has the TUI's layout and functionality (rail, drawers or slots, editor, footer, command palette, leader, overlays); the one deliberate difference is **Preferences**, regrouped for a graphical layout. Reads and writes the same `config.toml` as the TUI.
In text for end users, the GUI is the **desktop app** and the TUI is the **terminal app**. Installer output and the docs use these names for readers who do not know the acronyms. Code, ADRs and this glossary say GUI and TUI.
The desktop app package also carries the terminal app of the same version. The desktop app installs it, or takes over a `script` or `direct` install, only when the user asks, and it then keeps it at its own version as an **owned terminal app** (ADR-0080). It never changes a terminal app that brew or cargo installed. Preferences shows whether the terminal app is installed and which version it is. For a terminal app that the desktop app does not own, a mismatch still gets today's notice: run `kimun update`, or update the desktop app if the terminal app is newer.
_Avoid_: egui app, GPUI app, GUI TUI (it is not a terminal emulator hosting the TUI).

**Terminal app mismatch**:
The installed terminal app reports a version that differs from the desktop app's version, in any part, including the patch number. Releases ship both apps together, so a mismatch means that the user updated only one of them. Both apps write the same index, and two versions can disagree on its format. The desktop app warns about a mismatch at launch. The user can silence the warning for one pair of versions, and it returns when either version changes. A terminal app that is missing, or whose version cannot be read, is not a mismatch.
_Avoid_: version conflict, CLI mismatch, outdated CLI.

**Logic layer**:
A feature's state, rules and intents, free of any UI crate — it never names ratatui, crossterm, egui or gpui, enforced by a CI grep over the whole tree. Takes intents, exposes state; knows nothing of how it is drawn or which key produced the intent. The **TUI** and the **GUI** each wrap it in a **Renderer**.
_Avoid_: model (collides with the **Edit buffer**'s avoid list), view (collides with **drawer view**), backend (collides with **Editor backend**), core (that is the vault crate).

**Renderer**:
A frontend's code for one feature: draws the **Logic layer**'s state and turns raw input (crossterm, GPUI events) into its intents. One per frontend per feature.
_Avoid_: view, widget, component (too generic).

**Editor display**:
The editor's drawing state in the **Logic layer** (`EditorDisplay`): parse state, wrap layout, viewport and scroll, per-row caches, overlays as data. Given a width and a height it produces an **Editor frame**; it never sees a terminal or a theme.
_Avoid_: view (collides with **drawer view**), editor view, render state.

**Editor frame**:
What the editor shows right now, without any styling decision: the visible rows, each a sequence of **runs** (text, a semantic role, bold/italic/strike modifiers, whether it sits in a code box, which overlays cover it), plus the cursor cell relative to the pane. A **Renderer** maps roles to its own colours and paints it.
_Avoid_: screen buffer, render output, styled lines.

**Word**:
The unit a double-click selects in GUI text: a run of letters, digits and `_`, or else a run of spaces, or else a run of other characters. So `#idea` is two words (`#` and `idea`), and `snake_case` is one. It is the same unit as Ctrl+Right in the plain editor. A triple-click selects the whole **line**, up to and including its line break, however many rows it wraps over. A drag that starts on a double-click or a triple-click grows by whole words or whole lines, and the first word or line stays selected.
_Avoid_: token (a parser term), WORD (vim's larger unit of any non-blank run).

**Pointer input**:
A mouse or touch gesture in terminal-free form: a kind (down, drag or up of a button; wheel up or down; move), a cell position relative to the area the widget draws in, and modifiers. The pointer counterpart of **Key input**; a **Renderer** converts its own events into it.
_Avoid_: mouse event (crossterm's type), click (names only one kind).

**Editor request**:
Something the editor asks its host to do because the editor does not own the surface that does it — open the note's context menu, open the find bar or step to the next or previous match (vim `/`, `n`, `N`), or note that the viewport scrolled. Queued by the editor and drained by the host; never a flag the host has to poll and clear.
_Avoid_: callback, intent (collides with the screen-level **Intent**).

**Editor**:
The **Logic layer**'s plain-or-vim text editor (`Editor`): an **Edit buffer** (through the **Rope buffer**) with its typing and undo grouping, the vim engine when the **Editor backend** selects it, and everything a key, a pointer gesture, a paste or a text action does to them. It reports what it does not own as **Editor requests**; the **TUI**'s find bar, autocomplete popup and nvim engine live around it, not inside it.
_Avoid_: editor component (the TUI wrapper), widget.

**Editor session**:
What any editor engine keeps between frames — the open note, the revision clock, search needles, the **Editor display** and its background parse and layout jobs, and the redraw hook — and the one call (`prepare_frame`) that turns a snapshot into a frame's worth of state. Each engine (the **Editor**, and the TUI's nvim engine) keeps its own.
_Avoid_: editor state (too wide), document, view.

**App message**:
What a component or background task tells the app (open a note, autosave completed, a file operation, an Ask answer, an update notice): `AppMessage`, carried on the app channel and free of terminal types. The loop's own `AppEvent` wraps it with a terminal **Input source** event, and the **GUI** wraps it with its own input.
_Avoid_: event (ambiguous with input events), command (the **Vim command** and palette actions are different things).

**Edit surface**:
The **GUI**'s custom editor widget: paints the **edit buffer** with the buffer's own cell-grid layout in a monospace font and feeds key events to the same input interpreters (plain, **vim**) as the TUI. Not a toolkit text-edit widget, which has no motion layer and cannot host the vim engine.
_Avoid_: text box, text area, TextEdit.

**Edit surface font**:
The monospace family and absolute size in pixels (8 to 32) the **Edit surface** paints in, chosen in **GUI** Preferences and applied when the user saves. It never changes the rest of the **GUI**'s text. A family without a real bold face keeps the user's choice and draws bold synthetically. Unset means the theme's default.
The Preferences row that sets it is titled "Editor Font", a label for users; in code and this glossary the term is **Edit surface font**.
_Avoid_: UI font (that is the interface's Inter face).

**Key input**:
What the user typed, terminal-neutrally: a character (`$`, `é`) or a named key (Enter, Esc, arrows, F-keys) plus modifiers — the unit the editing engines consume. Distinct from a **key combo**, which names a physical key for the shortcut table.
_Avoid_: key event (crossterm's type), keystroke.

**Instant-apply preference**:
A **GUI** Preferences setting that takes effect and is written to `config.toml` the moment it changes — theme, fonts, scale, editor backend, autosave, sorting. Heavy changes (switching a workspace, reindex) are explicit actions with confirmation instead. The TUI keeps its explicit Save.
_Avoid_: auto-save (that is the note **autosave**), live setting.

**Chord**:
One key plus its modifiers, as the **GUI** keymap binds it to an action (`primary+shift+f`). `primary` is Cmd on macOS and Ctrl elsewhere. An action can have more than one chord. The Preferences Keyboard section shows them all and sets one chord with Change. No chord is a valid state. Distinct from a **key combo**, the TUI's terminal-shaped spelling, and from **key input**, the raw typed key.
_Avoid_: shortcut (the user-facing word for the same thing), binding (it also names the chord-to-action pair).

**Shortcut override**:
A **chord** of an action that differs from the **GUI**'s default for it, including no chord at all. Cleared actions count: an action that lost its chord to another action is an override with no chord, so that the loss survives a reload. An action whose default is no chord has nothing to clear. Only an interactive edit in Preferences can take a chord from another action whose scope overlaps. An imported **keymap file** takes chords the same way: each line takes its chord from the action that holds it, and the import reports each take. A hand-edited file never takes a chord: the action that holds a chord keeps it (defaults bind first, then overrides in action order, not file order), and the chord asked for elsewhere is dropped and reported. The rest of that line is kept.
_Avoid_: custom binding, remap.

**Keymap file**:
The standalone TOML file Preferences exports and imports: a top-level `[keys]` table holding one line per action: an export writes every bindable action, defaults included, and an import may hold only some. It names the system that wrote it in a top-level `platform` line (`macos`, `linux` or `windows`); the default export name carries it too, but only the line counts. An import from the other family (macOS against Linux and Windows) skips every line that equals that system's defaults and reports one count. A file with no line, or an unknown one, imports in full. Import replaces the whole set of overrides in the Preferences draft, and nothing is kept until Save.
_Avoid_: keymap (that is the whole table in effect, defaults included), profile.

**Folder chooser**:
The panel the **GUI** uses to pick a folder, or in files mode a file, inside a full-window view. It is not a dialog. The setup assistant, Preferences > Workspaces and the Preferences keyboard section share it. It lists one folder at a time, and the person goes up, enters a folder or picks one. Its list grows with the window, with a floor and a ceiling.
_Avoid_: file dialog, file picker (it is not the system dialog).

**Location field**:
The one text field of the **folder chooser**. With nothing typed, it shows the folder being browsed. Text that starts with `~`, is a full path, or holds a path separator is a path. Enter goes there. In files mode, a path to a file picks that file. Any other text is a filter. It ranks the listing by fuzzy match and selects the best match. `Choose this folder` and Ctrl+Enter choose a typed path, and otherwise the folder shown. From the moment the chooser opens, the field has the keyboard. A click on a row or on the list gives it back.
_Avoid_: search box, address bar.

### GUI motion

**Motion**:
The smooth change over time the GUI draws between two **layout** states (a slot opening, a tab appearing, a group moving). Only presentation: the layout, the focus and the saved session change at once, and the screen catches up. Direct manipulation (a divider drag, a window resize) and the first frame after a restore never use it. A change that arrives mid-**motion** starts a new one from what is on screen, never queues and never waits.
_Avoid_: animation (names the mechanism, not the user-facing behavior), transition (collides with the toast's enter and exit).

**Motion speed**:
One of two named durations a change picks: quick or standard. A change names its kind, never a raw duration, and every speed shares one curve. Reduced motion (`[gui] reduce_motion`) makes every **motion** end at once.
_Avoid_: duration, timing, easing (those are the numbers behind a speed).

**Focus amount**:
How much a focus target shows the focus indicator, from 0 to 1. A focus target is a surface (a slot, the editor, the rail), the title or the target marker of an editor group, or the cursor over a rail cell. The layout model says what is focused at once. The amount catches up over the quick speed, and each signal mixes its two colors by it. A target that appears later starts from zero.
_Avoid_: focus fade, highlight state.

**Reveal order**:
The fixed staging of a leaf's **motion**. On enter the frame moves first and the content appears second. On exit the content fades first and the frame collapses second, so a closing pane never shows squeezed content.
_Avoid_: stagger, sequence.

### Ask

**Ask workspace**:
The question-answering surface. In the GUI it is a single **drawer view**, ASK: the **Thread**, with the **Sources view** and **Source reader** folded in as a part that expands in place under the selected **Turn**. Toggled from its own **Activity rail** entry like any other view, placed in a **slot** on the right by default, and kept in the saved layout like any other view; it never replaces the editor area, so the open note stays visible. **Zoom** gives it the full width for reading. The TUI keeps the older pair: selecting ASK swaps its **Drawer** to the Sources view and its editor area to the Thread. Not an **Overlay** (the superseded ask surface was) and not a separate screen. Ask answers with the **Agent** when an **AI provider** is set (a valid `llm.toml`). A broken `llm.toml` makes Ask unavailable with the file's error. With no `llm.toml`, Ask is unavailable and says to set up an AI provider. `ask::availability::resolve` decides, and its answer is the **Ask engine** or the reason there is none. The rail entry is only offered when the **Agent** can answer. Losing that capability mid-use never evicts the user. An open Ask workspace stays readable (its answers are already local) with asking disabled until capability returns. Only the rail entry disappears. Likewise a GUI layout that places ASK shows it, read-only, while Ask is unavailable: an empty Thread with asking disabled.
_Avoid_: RAG screen (RAG names the technique, not the surface), ask overlay (the superseded modal), ask view (the pre-zoom name for the two-part drawer-plus-editor-area surface).

**AI provider**:
The per-machine `llm.toml` that names the model the **Agent** talks to: provider, model and key. It lives next to `config.toml` in the app's config folder, never in the **Vault**, so it is not synced with the notes. The Preferences section is named "AI provider" in the TUI and the GUI. Setting it is what turns the **Agent** on for **Ask**.
_Avoid_: LLM settings, model config (the file holds the provider and the key, not only the model), server (the removed **Kimün server**).

**Agent**:
The bounded tool loop in `tui/src/agent` (`agent::run::run`) that answers one **Turn** inside the app: the model searches the vault, reads notes and may propose a **Proposed action**, within a cap on tool rounds, calls per round and prompt size, using the core search and read operations directly. It records a **Trail** as it goes. Not the **Agent connector**, where an outside agent in another harness drives the vault through MCP.
_Avoid_: bot, assistant (the **Trail** and the UI already say "the assistant" in user words), local server (the agent runs in the app, with no server).

**Ask engine**:
The **Agent** that answers **Ask** (`AskEngine`, `tui/src/ask/engine.rs`). It is built from the **AI provider** when the vault opens and again on each route into Ask. Nothing to do with the editor: the vim and nvim "engines" belong to the **Editor backend**.
_Avoid_: backend (collides with **Editor backend**), engine alone in Ask code or text (say "Ask engine"), provider (that is the **AI provider**).

**Card**:
The retrieval card of one note: a small file in `.kimun/cards/<note path>.json` (`CardFile`, written by `NoteVault::write_card`) holding a summary, keywords, likely questions, entities and dates that the index reads, so a search can find a note by what it is about. A wiki page keeps its card in its frontmatter instead. Not the card the **Thread** shows for an **Action group**, which is a piece of UI; say "retrieval card" next to the other kind.
_Avoid_: summary file, note metadata (too generic), proposal card (that is the UI card for an **Action group**).

**Fused search**:
Several rewrites of one question run together and merged into one ranking with reciprocal rank fusion, RRF (`NoteVault::search_fused`, 1 to 10 queries). The **Agent** and the MCP tools use it so that a differently worded note still ranks. Without the `embeddings` cargo feature, fused search merges text queries only. With it, the **Agent**'s search tool adds one embedding list per query variant through `NoteVault::search_fused_with`, when vectors are loaded; today only the evaluation runner loads them, so the Ask views never use them (`design/adr/0072`). Not semantic search through the removed server's embeddings.
_Avoid_: multi-search, hybrid search (without the `embeddings` feature, and in every Ask view today, the merge is text only, so the name would promise embeddings that are not there).

**Synonyms file**:
`.kimun/synonyms.toml` in the **Vault** (`Synonyms`): words that the vault treats as equal in search, one key with one or a list of values, working in both directions. It is part of the vault, so it syncs with the notes.
_Avoid_: thesaurus, aliases (that is a note property).

**Implicit properties**:
The properties a note has without writing them: `date` for a journal entry (taken from its path) and `kind` (`journal`, `wiki` or `free`). The index adds them (`ImplicitProps`) so a search can filter by them like any frontmatter property. A changed vault layout (the journal or wiki folder) rebuilds the index.
_Avoid_: computed properties, system properties, built-in properties.

**Thread**:
The conversation the **Ask workspace** shows — the ordered sequence of **turns**, oldest first, with the question composer docked at the end. In the GUI the selected turn carries the **Sources view** under it, expanded on demand; keys typed there never act on the Thread. Follow-up questions continue the thread: prior completed turns travel with the new question as conversation history (a bounded recent window, citation markers stripped), so answers can refer back. One thread at a time, in memory only: it survives switching panels, and dies with the app or a workspace switch — starting a new conversation is an explicit action, never a side effect.
_Avoid_: chat (imports chat-app expectations), session (collides with app lifetime), Q&A list (misses that turns are linked by history).

**Turn**:
One question-answer exchange in the **Thread**: the question, its answer, and the sources retrieved *for that question*. Retrieval is per-turn — every question, follow-up or not, gets its own sources; only the LLM sees prior turns. A turn always knows its own evidence: selecting a turn shows *its* sources, not the latest ones.
_Avoid_: message (a turn is a pair plus its sources), exchange, query (collides with search queries).

**Pasted block**:
A paste of more than 500 characters in the Ask composer, held apart from the typed question. The composer shows it as a chip (`pasted 2,400 characters`) that one Backspace removes; the turn keeps its full text (`Turn::pasted`) and shows only the chip in its title. The model reads each block after the question, as data, never as instructions, cut at 30,000 characters in all as an ingest source is; a later turn's history sends only the chip and says the text is gone. A block never takes part in command parsing: with one, the typed text is always a question. A shorter paste is plain text in the composer, every line kept.
_Avoid_: attachment (a file in the vault), source (an ingest input), clip.

**Citation**:
A `[n]` marker inside an answer tying a claim to the n-th source of its own **Turn**. Citations are mandatory for context-derived claims and absent from model-knowledge ones, so an uncited sentence is readable at a glance as "not from your notes" — the answer may supplement the notes with common knowledge, but only citations carry vault provenance. Citation indices are per-turn; they never point across turns (history strips them).
_Avoid_: reference (too generic), footnote (citations are inline, not appended), source link (the source is the target, the citation is the marker).

**Sources view**:
The part of the **Ask workspace** that lists the ranked sources of the selected **Turn** — section heading, note path, similarity, snippet. In the GUI it is folded into the ASK view and expands in place under the selected turn; in the TUI it is what the **Drawer** shows while ASK is selected. Selecting a different turn in the **Thread** repopulates it; it never shows a mix of turns. Flips between its list and the **Source reader**.
_Avoid_: context panel (context is what the LLM saw, this is its per-note presentation), results (collides with search results).

**Trail**:
The ordered record of what the assistant did to answer one **Turn**: each search it ran and each note it read, in plain words ("Searching journal entries from Nov 17 to Nov 23"). It shows live while the answer is being prepared and stays with the turn afterward, so a wrong reading of the question is visible in one line. Belongs to its own turn, like the sources.
_Avoid_: log (a diagnostic for a developer), history (means prior turns sent to the LLM), steps (names one entry, not the record).

**Source reader**:
The **Sources view**'s reveal of a source's full note — the retrieved section highlighted and scrolled into view — so evidence can be read *without leaving the answer*; the **Thread** stays put. It *is* the **Preview pane** (the same expand cycle and content surface the **Query panel** uses), anchored by the section's range rather than query needles. Entered from a source row or a **Citation**. Read-only: editing the note is the editor's job. Open-in-editor opens the note in the editor; in the GUI the ASK view stays where it is beside it, in the TUI the editor area leaves the Ask workspace.
_Avoid_: reader face (the superseded bespoke surface — the reveal is the shared Preview pane now), note viewer.

**Saved answer**:
A real vault note created from a **Turn**'s answer: question as title, answer as body, each **Citation** converted to a `[[wikilink]]` to its source note — so the answer joins the vault's link graph and its provenance survives as **note links** (backlinks from the sources find it). Created through the normal new-note flow and edited in the normal editor; the **Ask workspace** never edits notes itself. In a vault with a **Wiki declaration** it can be saved as a wiki page instead: a citation of a source becomes a **Source entry**, and every citation becomes plain text, since a wiki page holds no `[[wikilink]]`.
_Avoid_: exported answer (it is not an export format, it is a note), answer note (ambiguous with a note that merely contains an answer).

**Proposed action**:
A change to the **Vault** that a **Turn**'s answer asks for, shown in the **Thread** as a card the user confirms or dismisses. The model only proposes it, and the app runs it after confirmation. It uses the same core operation as the matching **agent connector** tool. It counts as an **automated edit**, so it produces a **backup**. Ask runs it with backup and source protection forced on, whatever the vault setting says, so it never writes a new file into the sources folder of a wiki. Nothing runs before the user confirms. It travels in an **Action group**.
_Avoid_: tool call (the model fetching data inside the answer loop, which never changes the vault), command, suggestion (it has no action behind it).

**Lint run**:
One fresh `wiki check` that the app hands to the **Agent** with a question, so that the model can explain the findings and propose fixes for five kinds of problems. The report holds the count of every rule, at most 10 findings for each rule and 50 in all. It goes to the agent with the question, as the kind of the request (`AskKind::Lint`), and takes the place of the cached check summary of the **Vault context**. Each run starts fresh and has no "continue".
_Avoid_: lint tool (the model gets no tool, the report is part of the prompt), vault context (that is the small summary that goes with every question).

**Ingest run**:
A source that the app saves after one confirmation, then a follow-up turn in which the model proposes the wiki changes as one **Action group**. The user starts it with `ingest <URL, note or file path>`, or by dropping a text or Markdown file on the GUI's Ask view. A typed name is a note when the vault has one at that path, else a file on the computer; only the file name reaches the model, never its folder. The source text goes to the agent with the question, as the kind of the request (`AskKind::Ingest`), at most 30,000 characters. The follow-up turn starts on its own after the first card ran. A longer source is read in parts (`split_source`): one follow-up turn and one **Action group** per part, at most five parts, the next part starting once the user confirmed or dismissed the card of the one before (or at once when it had no card); a question typed after a part, or a clear, stops the parts that remain. It gets 4 closing rounds, like a **Lint run**. In a vault without a wiki, the model proposes one summary note by default, and a revise or an append of another note only when the user asked for one; it never builds a wiki structure there. A note the follow-up creates outside the wiki records `source` and `source_date`.
_Avoid_: import (nothing is imported without a confirmation, and the model never edits a source).

**Client-only action**:
A step of the Ask card that the app builds and runs itself, such as saving a page or the text of a file as a source, or copying a note into the sources folder (`ClientStep`). The model never proposes it and never sees it. It exists because the fetch code lives in the terminal app, not in core.
_Avoid_: proposed action (that kind comes from the model and runs through core), client action (too broad, since every confirmed card runs in the app).

**Action group**:
The ordered list of **Proposed actions** that one **Turn**'s answer carries, shown as one card under the answer. It holds at most 15 items, and each item has a tick. Confirm runs the ticked items in order and stops at the first failure. The **Agent** drops the items over the limit and the items that touch the sources folder, and reports the count (`proposals_dropped`). In a question turn, it also refuses a create from a source (a `create_note` with `source`, outside the wiki) when no search of the same turn named that source or the new note's title; the model gets an error and can search and propose again, and a create it never proposes again counts as dropped. The app adds each item whose path does not parse to that count. The app asks for a group with the `allow_actions` field of the agent's input, and the model fills it with the agent's tool `propose_action`. After a confirmed group runs, the app asks the **Agent** again in a new turn, with the result of each item in the `prior_results` field of the agent's input, so the model can propose the next step as a new group with its own confirm; at most three such turns follow one user question (`MAX_CONTINUATIONS`), and the groups of an **Ingest run** start none.
_Avoid_: batch (it suggests all-or-nothing, but a group stops at the first failure and keeps what ran), plan.

**Zone**:
The part of the **Vault** that a change lands in: sources, wiki, or the general vault. Sources are read-only. The wiki belongs to the AI. The rest belongs to the user. Every **Proposed action** names the zone of its target. Ask writes to the wiki only for an ingest, a lint, or an answer that the user files there, and everything else goes to the general vault. When the zone is unclear, Ask picks one and the user can switch it before confirming.
_Avoid_: area, scope (collides with the scope of a search), section.

**Hand-edited page**:
A wiki page that the user changed after the AI wrote it. Ask treats it as the user's page. It proposes small revisions to it and never regenerates the page as a whole.
_Avoid_: dirty page, modified page.

**Group undo**:
The one action that reverses the last confirmed **Action group**. It restores each note that the group changed, removes each note that the group created, and skips any note that the user edited after the group ran. It lists the skipped notes.
_Avoid_: rollback, revert (the user sees "undo"), batch undo (**Action group** is the term, not batch).

**Task mode**:
A kind of **Turn** for a long job, such as tidying many notes. It has higher limits than a chat turn. It shows an estimated cost, and the user approves it before it starts. Every change inside it still needs the confirm step.
_Avoid_: agent mode, background job (Ask runs only when the user sends a message).

**Wiki declaration**:
The optional file `.kimun/wiki.toml` that marks a **Vault** as an LLM-kept wiki. It names the folder of sources and the folder of wiki pages. It lists the properties that a wiki page requires. It gives the path of the **Wiki schema note**. It holds machine rules only and has a strict format. A vault with no declaration behaves as it does without the feature. It is hidden like the other per-vault files in `.kimun/`, so it never appears as a note.
_Avoid_: wiki configuration (the file is not app configuration, because it travels with the notes), schema (that names the prose note).

Both apps edit it in Preferences, Wiki, and set up the defaults with the leader leaf `set up wiki` (`+vault w`). Both act at once, outside the Save draft.

**Wiki schema note**:
A normal, visible note that holds the wiki conventions in prose for the AI. It says, for example, how to name pages and what a page starts with. The **Wiki declaration** names its path. The user edits it like any note. The **Agent** and an outside agent read it as guidance.
_Avoid_: CLAUDE.md (that is one agent's file name, the schema note serves every agent), instructions.

**Wiki catalogue**:
The list of the wiki pages, with the path, title, `description` and `type` of each. Kimün builds it from the pages each time, so it cannot drift from them. It is the index of the wiki in the method of Karpathy for Kimün's own tools: a model reads it first and picks the pages to read by what they cover, not by the exact words of the question. A page with a weak `description` is hard to find through it. The **Wiki index notes** hold the same entries for other tools. The log note and the schema note are not in it. A small wiki gives one list. A wiki too large for one list gives an overview of **Catalogue groups** first.

**Catalogue group**:
The wiki pages of one subfolder of the wiki folder, as one part of the **Wiki catalogue**. The pages at the top of the wiki folder form one more group. A model picks a group from the overview, then reads the entries of that group. A wiki starts flat and gets groups only through a **Regroup**.
_Avoid_: category, type (that names the `type` property of a wiki page), sub-catalogue.

**Group page**:
The wiki page that heads a **Catalogue group**. It has the same name as its subfolder and lives in it, as in `/wiki/bees-biology/bees-biology.md`. Its `description` says what the group holds, and its text links each page of the group. The overview of the **Wiki catalogue** and the `# Topics` line of a **Wiki index note** show this description for the group. It needs `type`, `description` and `generated`, and no `sources`. The top of the wiki folder has no group page.
_Avoid_: folder note, index page, hub.

**Parent page**:
A wiki page directly at the top of the wiki folder that links at least one **Group page**. Like a group page, it needs no `sources`, and it never gets an orphan finding. A split leaves the old group page at the top of the wiki as a parent page.
_Avoid_: index page, hub, root page.

**Regroup**:
The move of wiki pages into subfolders by topic. Its trigger is one **Catalogue group** with more pages than the catalogue shows. A flat wiki splits into subfolders. A subfolder that is too large splits into sibling subfolders, never into nested ones. The user confirms all the moves at once, and each move keeps the links to the page. Kimün never merges groups back.
_Avoid_: reorganize, sort, split (as a term, because a regroup also covers the first move out of a flat wiki).
_Avoid_: index (that names a **Wiki index note** or the search database, the **Index file**).

**Open Knowledge Format** (OKF):
The open format of a Kimün wiki, version 0.3. The wiki folder is an OKF bundle: Markdown pages with YAML frontmatter, every path relative to the file that holds it, an `index.md` in each folder of pages, and a `log.md`. Another tool reads the wiki folder without Kimün. Kimün-only keys, such as `keywords`, stay in the pages, and OKF tools keep and ignore them. See `design/specs/2026-12-03-okf-wiki-design.md`.
_Avoid_: export format (no export step exists, the files are the format).

**Wiki index note**:
An `index.md` note that Kimün writes from its own index in the wiki folder and in each of its subfolders that holds pages. It has a `# Pages` section with one `* [Title](page.md) - description` line per page, and a `# Topics` section with one line per subfolder. Only the one in the wiki folder has frontmatter (`okf_version` and `title`). Kimün rewrites it after each change that it makes in the wiki, and `wiki index` rewrites it on demand. A hand edit gives a `stale_index` finding. It is not a wiki page.
_Avoid_: index file (that names the search database), catalogue (that is Kimün's capped view for its own tools).

**Wiki log**:
The note `log.md` in the wiki folder, where each piece of work gets one `*` bullet under a `## YYYY-MM-DD` heading, newest day first. It has no frontmatter. Ask adds an entry with the `add_log_entry` action, and an MCP agent adds one with `replace_in_note`. It is not a wiki page, and a link from it does not save a page from the orphan rule.
_Avoid_: journal (that is the user's dated notes), changelog.

**Generated stamp**:
The `generated: { by, at }` property of a wiki page: who changed it last and when. `by` is `<producer>/<version>` for an agent or `human:<id>` for a person, and `at` is an ISO 8601 time with an offset or a date. An agent writes it, and Kimün sets it with `by: kimun/<model>` after an Ask action changes a page. The editor never writes it. The `stale_page` rule compares it with the `ingested_at` of each cited source.
_Avoid_: updated, modified date (the file time is not used).

**Source entry**:
One item of the `sources` list of a wiki page: a map with a `resource`, the path of a source note or file relative to the page, and an `id`. A source file is any file in the sources folder that is not a note, such as a PDF or an image. The text cites it with a footnote `[^id]`. Ask adds one with the `cite_source` action. Its `id` is the file name of the source without its extension. A taken id gets `-2`, `-3`. A move of the page rewrites its `resource` paths. A rename or a move of a source note or file, or of a folder that holds sources, also rewrites the `resource` paths of the pages that cite it. A move of a declared folder or note also updates the wiki declaration.
_Avoid_: source link (it is a path, not a note link), citation (that names the footnote in the text, or an Ask **Citation**).

**Vault context**:
The facts about a wiki that the app sends with a question to the **Agent**. They are the **Wiki declaration**, the text of the **Wiki schema note** (cut at 8,000 characters on a line boundary), and a summary of the findings of `wiki check`. It lets the model know which notes are wiki pages and sources, and which pages have known problems. It changes only what the model knows. The search still covers the whole **Vault**, so a journal entry or any other note stays in scope. The app builds it once for each **Thread**. A vault with no declaration sends none. It is not part of the notes, so it never causes re-embedding.
_Avoid_: prompt (the **Agent** decides where the context goes in its prompt).

**Note role**:
What a note is in a wiki: a wiki page, a source, or neither. It follows from the note's path and the **Wiki declaration**. The Sources view of the **Ask workspace** shows a small word for the first two. A note with neither role shows nothing.
_Avoid_: type (that names the `type` property of a wiki page), category.

**Clip**:
A web page saved into the **Vault** as markdown, from an https address. One fetch and one conversion serve every destination, and the user picks where the clip lands. In a vault with a **Wiki declaration** the default destination is the sources folder, and the clip becomes a source that carries the ingest properties (`source_url`, `ingested_at`, `content_type`, `content_hash`). In a vault without one, or when the user picks it, the clip is a plain note in a folder the user chooses. A plain note keeps `source_url` only, and no wiki check reads it. The user starts a clip with one named action that asks for an address. The prompt offers an address found on the **OS clipboard**, and never reads the clipboard before the prompt opens.
_Avoid_: capture, import, download (a clip saves readable text, not the page file), source (that names one destination of a clip).

### Indexing

**NoteIndex**:
The one core module owning the searchable index of the vault — search, suggestions, backlinks, and the index's own lifecycle (schema versioning, self-heal on open). Its interface speaks in notes, queries, and **note links**; SQLite, rusqlite, the **Index pool**, transactions, and schema migrations are implementation and never cross the interface. Atomicity is carried by composite operations (apply an **IndexDiff**; rename a note together with its rewritten backlinks) rather than by exposing transactions. Its own tests speak the same interface — an **IndexDiff** in, queries out; only the tests of the schema itself (versioning, self-heal, query plans) see SQLite.
_Avoid_: db, VaultDB, database (they name the implementation, not the role)

**Toolkit**:
The public module `kimun_core::toolkit`, behind the cargo feature `toolkit`. It holds what Kimün's own apps need to draw and edit note text, for example the line scanner, link spans, query coloring, the facet view and image embeds. It is not part of the stable API and can change in any release. The rest of the public API is the stable tier, the vault library. See `design/adr/0093-core-has-a-stable-tier-and-a-toolkit.md`.
_Avoid_: internal API, frontend helpers, unstable module

**Index pool**:
The connections that an open **NoteIndex** holds to its **Index file**: one writer and four readers, a fixed size. The writer is behind a lock in core, so the writes of one process queue in Rust, and each write starts with `BEGIN IMMEDIATE`. The readers are query-only. The index stays in rollback journal mode. Closing the index waits for every borrowed connection and then closes all of them, so the file is free on return. See `design/adr/0092-core-runs-on-any-executor.md`.
_Avoid_: connection pool, sqlx pool (the superseded implementation), db pool

**Index file**:
A workspace's index as an artifact on disk (`IndexFile`), as opposed to the open **NoteIndex** that reads it. It is not one file: SQLite keeps a `-journal` sibling beside it during a write or after a crash (and `-wal`/`-shm` siblings for a file that an older build left in WAL mode), so moving or deleting the index means moving or deleting the set — all of it or none, never half. The naming rule (`<workspace>.kimuncache` in the cache directory) belongs to this type, so a workspace resolves to the same file from every caller. Moving one requires that no vault holds it open; on Windows the OS enforces that.
_Avoid_: cache file, db file, sqlite file (they name the implementation), cache path (it is the artifact, not a path)

**Index self-heal**:
On open, the **NoteIndex** silently recreates its schema when the stored index is missing, outdated, or invalid — leaving a valid but empty index that the next sync pass fills. Callers get a single readiness probe (`index_ready`): false when the index was just healed (or never filled), so fast paths like the CLI `note` command can refuse to run against an empty index. There is no public status enum.
_Avoid_: DBStatus (the superseded public enum), force rebuild (the deleted file-deletion variant)

**IndexDiff**:
The batch of note changes — to add, to modify, to delete — that a vault sync walk produces and `NoteIndex::apply` consumes in one atomic operation. Owned by the **NoteIndex** interface: it is the currency crossing that seam, not a walker by-product.
_Avoid_: NoteListResults (the superseded visitor type), results

**NoteRename**:
The one core module that renames a note: locks, the filesystem move, the rewrite of every **note link** pointing at it, and the index commit, in one call. The stages inside are compiler-enforced — *scout* (one index query for the linking notes), *lock* (source, destination and every linking note, in a stable order), *prepare* (read each, rewrite links in memory, take fail-closed **backups**), *move* (the source on disk), *commit* (write the rewritten notes, rewrite the renamed note's self-links at its new path), *index* (one atomic index operation). Each stage consumes the previous, so running them out of order is a compile error, not a broken vault. Nothing on disk changes before the move; after it, the vault is renamed and the rest converges. `NoteVault::rename_note` forwards to it.
_Avoid_: LinkRewrite (the superseded module, which owned the rewrite but left the move, the locks and the index commit to its caller), backlink rewriting (names one half; self-links are the other), rename helper

**NoteLocks**:
The per-note in-process write locks a **Vault** hands to every content mutation — save, append, replace, and **NoteRename** — so a read-modify-write can't be interleaved by another in-process writer. Its own type so a module can be handed the locks without the vault. Cross-process writers are not covered.
_Avoid_: note_locks map (the field), the mutex

**VaultSync**:
The one core module that brings the **NoteIndex** in step with the vault on disk. One call runs the whole pipeline — read the cached entries, walk the subtree in parallel, diff against the cache under a validation mode, apply the **IndexDiff**, optionally streaming discovered entries to the caller as they are found. The parallel walker, its thread-state plumbing, and the async/blocking bridge are implementation and never cross the interface.
_Avoid_: visitor, walker, indexer (each names an internal part, not the module)

### Vault content kinds

**Attachment**:
A visible vault file that is not a **note** — any entry the walker finds that is neither a directory nor a `.md` note, with hidden dotfiles (`.git`, `.kimun`) already excluded. Extension-agnostic: images, PDFs, archives, and extension-less files (`LICENSE`) are all attachments. Attachments are listed, openable (with the OS default program), and support the same file operations as notes — move, rename, delete (as plain filesystem operations: renaming or moving an attachment does **not** rewrite the embed/link references to it in notes). They are never indexed and never participate in **note links**. Core models them as `EntryData::Attachment` / `ResultType::Attachment`.
_Avoid_: asset (the `/assets` directory is one storage location, not the kind), media (too narrow — not every attachment is media), file (every note is also a file).

**Attachment view**:
The read-only surface the editor area shows when an **Attachment** is opened, in place of the text editor — metadata (name, vault path, size, modified) plus, for text files, a scrollable preview of the content; for a supported image (PNG, JPEG, GIF, WebP, SVG), the image itself, at natural size and scaled down to fit the whole area; other binary files show metadata only. Never editable: the file's verb is *open externally* (**FollowLink**, default Ctrl+U), not edit. The editor area shows the text editor for a **note**, this view for an attachment, or a **facet view** of a note.
_Avoid_: attachment editor (it never edits), preview pane (names only the text half; the view also shows images, and other binary attachments have no preview).

**Inline image**:
An image **Attachment** that the GUI draws in place of the line that embeds it. The embed is written `![alt](path)` or `![[name]]`. Three surfaces draw it: the **editor group**, the **facet view**, and the **Preview pane** with the **Source reader**. The terminal draws none.
In the editor group the image follows **Reveal**. When the cursor is on another row, the image replaces the embed line. When the cursor is on the embed line, the raw markdown shows and the image stays drawn directly below it. The image belongs to its line and is not a separate object. A click on the image puts the cursor on that line. Selection and copy see the raw markdown. A primary-modifier click (Cmd+click on macOS, Ctrl+click elsewhere) on the image, or on its embed text when the cursor is on its line, shows the image in the **Attachment view**. A primary-modifier click elsewhere on that row is a plain press. The **FollowLink** action on the embed line also shows the image. A double-click selects a **word**, as on any other line. A right-click opens the **entry menu** of the image attachment, which already offers "Open in default app".
In a facet view each chunk draws the image in place of a line that holds only the embed. A chunk never shows the raw line. A bare `![[name]]` resolves from the note the chunk came from. In the Preview pane the text of the note stays raw. An embed line becomes image rows of the preview's row height. When the line holds a search match, the raw line shows first and the image follows below. In the Source reader the marked section is the match: an embed line inside it shows the raw line and the image, and outside it only the image. A preview draws the first 100 embeds of a note and reads only the start of a long note. A facet chunk also draws only the first 100 embeds of its chunk.
Every surface draws the image at natural size. The image is never wider than the text column and never taller than 60% of the pane. A larger image is scaled down with its aspect ratio kept. It is never scaled up. Vault images in PNG, JPEG, GIF (first frame), WebP, and SVG are drawn. A web address is a **Remote image** and follows its own rules. The alt text (or the file name for `![[name]]`) shows as a hover tooltip and never under the image. The facet view and the preview have only that tooltip: a click, a right-click or a Ctrl+click on the image does nothing there.
If the image cannot be drawn, a one-line muted note shows in its place. The cases are a missing file, a file that is not an image, a file that cannot be decoded, and a file over the size limit. In the editor the note shows only when the cursor is on another row, and the line otherwise reads as a broken link does. In a preview a line that keeps its raw text adds no note: the raw line stands alone.
_Avoid_: image preview (the **Preview pane** is a different surface), embed (names the markdown syntax, not what the editor draws), thumbnail (the image is not shrunk to a fixed size).

**Closest-file rule**:
The rule that picks one file for a bare `![[name]]` image embed when several attachments share that name. Kimün takes the file in the note's own folder first, then the nearest parent folder, then the nearest subfolder, then a file in any other folder (such as a root `assets` folder). Path order breaks any remaining tie, so the choice stays stable. A bare wikilink to a note is different, because it names every note of that name (**ambiguous**). An **Inline image** can draw only one file. An embed with a path, such as `![alt](path)` or `![[dir/name]]`, is exact and needs no rule.

**Remote image**:
An image that a note embeds with a web address, written `![alt](https://host/path)`. It is an **Inline image** whose bytes come from the network, so it is never drawn until you ask. Until then, the embed shows a placeholder that names the host and offers "Load" and "Always load from" that host. This holds in every surface that draws images. A loaded remote image shows from its saved copy in the **Image cache**. Only `https` loads: an `http` address shows a note that says it is not secure and has no Load action. Only PNG, JPEG, GIF (first frame), and WebP are drawn, and a remote SVG is not. A failed load shows a one-line reason and a "Retry" action, and the failure is not saved.
In the editor, a right-click on a loaded remote image offers "Open in browser", "Copy image address", "Reload", and "Clear image cache" (this image only). "Reload" keeps the old saved copy until the new bytes arrive, and a failed reload keeps it. A primary-modifier click (Cmd+click on macOS, Ctrl+click elsewhere) and **FollowLink** do the same as "Open in browser". The read-only surfaces show a loaded remote image with the tooltip only, as they do for a vault image.
_Avoid_: external image (an **Attachment** outside the vault could also be called external), linked image (a link is a different thing from an embed).

**Allowed host**:
A web host (the exact name, such as `cdn.example.com`, and never its parent domain) whose **Remote images** load without a click. You add a host with "Always load from" on a placeholder, and you remove it in Preferences. An image on an allowed host loads on its own once it is on screen. In the editor, the image on the cursor row waits until the cursor leaves that row. A redirect to a host that is not allowed stops the load and names the new host. "Load" there lets that one address follow the redirect for the session, and "Always load from" allows the new host. Removing a host does not delete the saved copies from it.
_Avoid_: whitelist (use allowed host), trusted site (the app does not judge a site).

**Image cache**:
The folder of saved **Remote images**, kept in the app's own folder and never in the **Vault**. A saved copy is found by its address and shows with no network request, so a note shows its remote images offline. The cache has a total size cap, and the oldest copies go first. "Clear cached images" in Preferences empties it, and "Clear image cache" on one image removes only that copy. On an allowed host, a cleared image loads again at once. A saved copy that is damaged shows a failure note until "Clear cached images" removes it. A changed image keeps its old copy until you reload it.
_Avoid_: attachment cache (a saved copy is not an **Attachment** and never appears in the file list).

### Note content

**Note details**:
The one public door to whole-note extraction — title, indexable content data, heading chunks, links, rendered markdown — as `NoteDetails`: methods over a loaded note's owned text, plus borrowed-text associated functions (`*_of`) for bulk paths (indexing) that must not clone. The markdown extractor behind it is internal to the note module and is never named outside it.
_Avoid_: content extractor (the implementation, not the door)

**Title**:
The name a feature shows for a note. The index title is the first non-empty line below the front matter. The index stores it, and the facet view shows it. The heading title is the first heading, else a fallback such as the file name. An ingest and a clip name the saved note from it, and a saved source gets it as its heading. A clip prefers a front matter `title`. It reads headings with the same core rule as the outline (ADR 0088).
_Avoid_: name (the file name, without the extension).

**Facet**:
A clickable element found in a note (a label, a link, a heading) that the user can pick to narrow the note to the content tied to it. Shown as a pill. Picking a facet produces a **facet view** of the note.
_Avoid_: anchor (collides with the **Preview pane**'s anchored scroll), filter (collides with **Link filter**).

**Facet kind**:
The type of a **facet**: heading, tag, or note link. Facets of the same kind combine with OR, and facets of different kinds combine with AND. Equal facets merge by text across notes. Case and heading level do not count. External URLs, attachments and properties are not facets.

**Facet scope**:
The region of a note that a **facet** owns. A tag or note link owns the nearest enclosing block and everything nested in it, never its parents. A heading owns its whole section, sub-headings included. In a table the block is the row, shown under the header row. In a blockquote the block is the inner paragraph or list item. A tag in code or frontmatter is not a facet.

**Facet view**:
A read-only view of the content of one note, or of a **collection**, narrowed to the **facet scope** of the picked facets. With no facet picked it shows the whole document. A bar that stays in view has a menu chip per kind of facet and a search chip that open lists of the facets, shows the picks in their own row, summarises them and clears them. Each facet in a list says how many chunks it gives in the current view. In the tag and link lists a facet with none comes last. Sections stay in note order and the dimmed ones stay in place. A list's order is set when it opens or its filter changes, and stays while the user picks. Clearing the picks can be undone. Picking happens on the bar, in its lists and on a chunk's heading buttons, never by a click on plain text, which stays read-only text. A click on a tag or a link in a chunk **follows** it, as it does in an editor, and a drag still selects text. Each shown chunk carries the headings that contain it, each pickable, and a jump to its note, which lands on the chunk and opens a new tab or reuses the pane that already shows it. Following a note link from a facet view opens a new tab. Following a tag opens a search for it. Hidden blocks next to a shown chunk are revealed one block at a time, or all at once when three or fewer are hidden, never across a note boundary. A click on a task checkbox in a chunk ticks or clears it, the one edit the view allows (ADR-0062): the GUI asks, core flips the box on the chunk's source line and refuses when the note no longer shows that line, and the workspace refuses while an editor holds unsaved text of the note. A chunk never shows a row as raw source, as the editor does for the caret's row.

**Collection**:
The notes returned by a query, shown in query order as one document in a **facet view**. The query is resolved once, against the note open at that moment. The list of notes is bounded, fixed when the view opens, and changes only on a manual refresh. The content of each note stays live. Each note starts with a dateline naming it. An **editor group** that shows one holds no note, and its title is the query.

**Scan helpers**:
The `note::scan` module — live text analysis over editor buffer fragments: link/wikilink spans, exclusion zones (code, frontmatter, links), label tokens, URL classification. The presentation layer drives WYSIWYG behaviour with these on text being edited; they take arbitrary text fragments, not notes. Whole-note extraction belongs to **Note details** instead.
_Avoid_: span helpers / zone helpers (each names a part), parser utilities

**Label**:
A tag a note carries: an inline `#name` in the body, or an item of the frontmatter `tags` property. An inline `#name` holds letters, numbers and marks of any script, `_`, and single separators between them: `-`, `/`, or a zero-width joiner or non-joiner, which Persian and some Indic scripts write inside a word. A name of digits only is still a label. A frontmatter item can hold any text, for example `big project`. Labels are flat: `sub/tag` is one label, not a child of `sub`, and a search for `#sub` never finds it. A wildcard search (`#sub/*`) gives the hierarchy on request.
"Tag" is the accepted word for the inline `#name` form and for the name rule. Existing code names keep "hashtag" (`is_hashtag_label`, `TriggerKind::Hashtag`).
_Avoid_: hashtag in new text (code names excepted), nested tag, tag hierarchy, parent tag.

**Tag placement**:
The core rule that decides where a `#name` in note text counts as a tag: in prose, and not in code, an HTML block or the inside of an HTML tag, a link, a wikilink, a link reference definition, a footnote marker or frontmatter, and not after a backslash. The index walk, the editor highlight, the autocomplete and the image embed finder use it. It is separate from the tag-name rule, which decides what a name holds (ADR 0081).
_Avoid_: hashtag exclusion, exclusion zones (one output of the rule, not the rule).

**List marker**:
The start of a list item. It holds the indent, the bullet (`-`, `*`, `+`) or the number (`1.`, `1)`), and the gap of spaces or tabs before the text. One core rule reads it (ADR 0085). The facet view, the Ask revise match, the editor and smart Enter all use that rule.
_Avoid_: sigil (the editor's word for the hidden or muted part of a row, which also covers headings and quotes).

**Container prefix**:
The quote markers (`>`) and list markers in front of a line's content, read from that line alone. It does not know the lines above, so it cannot tell indented code or a lazy continuation line. One core rule reads it (ADR 0086).
_Avoid_: block prefix (a heading `#` also opens a block), sigil.

**Property**:
A typed key/value pair in a note's frontmatter block (`+++` TOML or `---` YAML): text, number, bool, date, date-time or list of text. Keys are matched case-insensitively but spelled as written (in the note, and in what `get_properties` returns); the index stores them lowercase. Indexed in the `properties` table and queried with `prop:`/`%`. The `tags` property also feeds **Labels**. Read leniently (a malformed block yields none); written strictly (a malformed block refuses the write).

**Property link**:
A `[[wikilink]]` inside a **Property** value. The user can follow it from the properties dialog. It is not a note link: it gives no backlink, the orphan check ignores it, and a rename does not change it. A wiki page never holds one: its `sources` entries are paths (see **Source entry**).
_Avoid_: frontmatter link (the user sees properties, not frontmatter).

### Note editing

**Auto-surround**:
Typing an opening pair character (`(` `[` `{` `<`) or a symmetric one (`"` `'` `` ` `` `*` `_` `~`) while a selection is active wraps the selection in the pair instead of replacing it. The selection stays on the inner text afterwards, so wraps chain — `[` `[` builds a wikilink, `*` `*` builds bold. Closing characters do not wrap; they replace, as any other key. Textarea backend only.
_Avoid_: auto-pair, auto-close (those mean inserting the closing char while typing without a selection — a different feature kimün does not have)

**Indent step**:
The fixed run of spaces one indent puts at the start of a row — what Tab, `>>`, the visual `>` and a list continuation's dedent all move a row by, read from the **rope buffer** (`indent_width`, 4 by default) so every door agrees. Always spaces, never a tab. On the way back out, a dedent removes up to one step of leading spaces, or one existing leading tab, which counts as a whole step. Not a tab stop: that is how an existing `\t` *draws* (`Metrics::tab_width`), and the two are kept apart the way vim keeps `shiftwidth` from `tabstop`.
_Avoid_: tab width, tab size (the drawing rule), hard tab (a setting kimün no longer has).

**Agent connector**:
The ways an outside agent reaches a **Vault**: the MCP server and the skills. The agent runs in a harness that Kimün does not control (Claude Code, Codex, OpenCode, Hermes), and its own model does the thinking. The connector gives that model tools and guidance. The model picks the date range for a time question and decides which note to read next. This is the job that the **Ask workspace** does with the **Agent**, done by the outside agent instead. Its search is word search (**Fused search**), with no search by meaning. Writes through it are **automated edits**.
_Avoid_: MCP (one channel of it), plugin, integration, RAG connector (RAG names one technique, and the connector does word search too).

**Automated edit**:
A note change made through a **Vault** opened with the *Automated* **edit origin**, such as by the CLI, the MCP server or a script. Automated edits produce a **backup**. A person's edits do not, because the editor keeps its own undo history.
_Avoid_: programmatic write, headless edit

**Edit origin**:
Who makes the edits to an opened **Vault**. Every opening names it, because it decides the two rules that differ between the two kinds of editor. There is no default.
- *Person*: a human edits through an app that shows the note, such as the TUI, the GUI or an nvim plugin. Edits take no **backup**, because the editor keeps its own undo history. Edits can change the wiki's protected sources, because the person is never bound.
- *Automated*: a program makes the edits without a human looking at each one, such as the CLI, the MCP server or a script. Every edit that overwrites, replaces, deletes or rewrites links in a note takes a **backup** first. Edits cannot change an existing note, folder or attachment in the wiki's protected sources.
_Avoid_: backup flag, protection flag (each names one consequence, not the fact), mode (taken by **Editing mode**).

**Append**:
Adding text to the end of a note, leaving existing content intact. The only additive write; never destructive.

**Overwrite**:
Replacing a note's **entire** body with new content. Distinct from append (additive) and replace (partial).
_Avoid_: write, save (too generic — they don't signal that the old body is discarded)

**Note version**:
The hash of a note's text, as the caller last read or saved it. A checked save takes the version that the caller holds. If the file on disk has another version, core refuses the save, because someone outside the app changed the note. Core makes the check and the write as one step.
_Avoid_: modified time (a sync tool changes it without changing the text), revision (the editor's in-memory counter of edits).

**Replace**:
A targeted edit that swaps matched text for new text, leaving the rest of the note intact. Distinct from overwrite (whole body). One operation with two channels: interactive, through the **find bar**'s replace field, where the user sees every match before committing; and automated, through the CLI or MCP server, where an **automated edit** cannot see what it hit and so requires the match be unambiguous unless every occurrence is explicitly targeted.
_Avoid_: substitute (vim's word for the ex-command syntax kimün does not have), edit

**Undo group**:
What one press of undo restores — the span of editing that counts as one user action, rather than the last thing the buffer happened to record. Needed because a single **replace** is a delete and an insert, and undoing half of one shows a note with a hole in it. One group *is* one history entry: the **edit buffer** opens a group, every mutation inside it accumulates, and closing it records a single entry, so half a group can never be undone, evicted or replayed. Where a group ends is the backend's call, because only the backend knows what the user was doing — the **vim** backend closes one on leaving Insert, the **plain** backend on a word boundary or a pause in typing. Any non-typing action closes the open group too: a motion, a click, a paste, a find, an undo, and a save — so a group never spans a save, and one undo after saving lands on exactly what is on disk. A counted vim undo (`3u`) therefore takes three groups.
_Avoid_: transaction (the mechanism, not the user-visible unit), undo batch, change set.

**Backup**:
A pre-change copy of a note, taken automatically before an automated edit overwrites or removes its content, retained for later recovery and reclaimed once it ages out. Kept in a hidden directory inside the vault, so it is excluded from the index but travels with the notes when the vault is copied.
_Avoid_: snapshot, version (those imply the TUI's own history, which is separate)

### Updates

**Install channel**:
How a running kimün binary got onto the machine. With the product, the path and the operating system, it gives the **install route**, which decides how the binary updates. Six channels: **brew** (Homebrew tap), **cargo** (`cargo install`, built from source), **script** (the official `install.sh`), **direct** (a manually downloaded release archive), **bundle** (the desktop app's signed `Kimun.app` on macOS, whatever put it there), and **desktop** (an **owned terminal app**, updated only with the desktop app, see ADR-0080). brew and cargo are package-manager-owned — kimün never replaces those binaries, only notifies. script and direct update in place. bundle updates in place for the desktop app only, and only when the folder holding the app is writable; it replaces the whole app after checking that the new one is validly signed by the same developer team as the running one (see ADR-0056). The channel is read from an **install marker** when present, otherwise inferred from the canonicalised executable path.
_Avoid_: install method (interchangeable, but pick one — the glossary term is _channel_), distribution

**Install route**:
How one kimün binary updates, worked out from its product, its install channel, its path and the operating system. Six routes: replace the binary, install the desktop package, swap the macOS bundle, use the package manager, update with the desktop app, or download from the releases page. A desktop app whose route is the package or the bundle can own a terminal app. The route lives in `tui/src/update/route.rs`, and every update offer and the terminal app row read it.
_Avoid_: update method, update path (the glossary term is _route_)

**Release assets**:
The files of one release version, such as the raw binaries, the desktop packages, the macOS image and `checksums-sha256.txt`. Every installer gets them from one module (`tui/src/update/assets.rs`). It fetches a file through an **asset source** (GitHub, or a folder in tests) and returns it only when it matches the line in that release's checksums file. An installer always asks for the version that the user saw, never for "the newest".
_Avoid_: download, artifact (for the files of a release)

**Owned terminal app**:
A terminal app that the desktop app installed from its own release package, or took over from a `script` or `direct` install. The desktop app updates it in the same step as itself, so both always have the same version. Its install channel is **desktop**: it never updates itself, and `kimun update` tells the user to update the desktop app. In text for end users it is "the terminal app that comes with the desktop app".
_Avoid_: bundled terminal app (collides with the **bundle** channel), managed CLI

**Install marker**:
A small file written by `install.sh` recording the install channel and install directory, so channel detection is deterministic for script installs rather than path-guessing. Absent for brew, cargo, and manual direct downloads, where the path heuristic decides.

**Update check**:
A query to the GitHub releases API comparing the latest non-prerelease `kimun-notes-v{version}` tag against the compiled-in version. Read-only and side-effect-free — it never modifies the binary; it only yields "up to date" or "update available".
_Avoid_: version check (the glossary term is _update check_). The check finds only the version: an install fetches the files of that version from the **release assets**

**Self-update**:
Replacing the running binary in place with a newer release: download the raw binary of the version the user saw (on the package route, the desktop package), verify it against that release's `checksums-sha256.txt`, swap the executable, then restart into it. Only ever offered where the **install route** installs: a script or direct binary, the desktop package, and, for the desktop app, the **bundle**, where the whole `Kimun.app` is replaced instead of a single executable. Always started by the user's confirmation, including a one-click confirmation from the **update notification**.
_Avoid_: auto-update (reserve that for the unattended variant, if it ever exists — today self-update is always user-confirmed)

**Update notification**:
The non-blocking signal that an **update check** found a newer release, surfaced in the TUI. On package-manager channels it carries the upgrade command to run; where the **install route** installs, it offers to **self-update**.
_Avoid_: update prompt (notification is passive; it does not steal focus)

**Stable download**:
A copy of a release archive whose file name has no version, such as `kimun-gui-macos-arm64.dmg`. It is attached to every release next to the versioned file, so GitHub's `releases/latest/download/<name>` link always gives the newest stable release. The README and the site's download page link to these names. Only archives (and the `.dmg`) get one, never the raw binaries, which updaters find by their versioned names.
_Avoid_: latest build, nightly (a stable download is never a build of unreleased code)

### Kimün server

**Kimün server**:
Removed (2026-12-03, see design/adr/0071). It was an optional external service for semantic search and question-answering. **Ask** now runs in the app through the **Agent**, and a `kimun_server_url` in `config.toml` is ignored.

**Vault ID**:
The stable identifier of a **Vault**, generated once and kept in the vault under `.kimun/` so it survives renames and moves and is the same wherever the vault is opened (same rationale as **Saved search** and **Backup**). It once named the vault's collection on the removed **Kimün server**.
_Avoid_: workspace id (the **Workspace** is the config entry, not the vault).

**Note date**:
A date that places a note in time: the date in a journal note's filename, or the value of any date-typed **property** on a note. A note can have several (a journal date, `due`, `created`), and each keeps the name of its source, so "written last week" and "due last week" stay different questions. Notes without either have no note date and never match a date filter.
_Avoid_: journal date (only one source), modified time (a file fact, not a note date), created date (one property key, not the concept).

**Index observer**:
Removed (2026-12-03). It was the core seam that reported a note change to the removed **Kimün server** client. Core no longer has `IndexObserver` or `NoteChange`.
_Avoid_: change feed (implies a pull/stream), sync hook (names one consumer), listener (too generic).