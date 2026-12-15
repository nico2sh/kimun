# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.27.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.26.2...kimun-notes-v0.27.0) - 2026-12-15

### Added

- *(core)* [**breaking**] screen helpers move into the toolkit feature
- *(core)* [**breaking**] core opens a Workspace and names its edit origin

### Fixed

- *(tui)* reload the open note after a rename rewrites its links
- *(tui)* a broken workspace table never empties the registry
- *(tui)* Preferences judges a delete by the open workspace
- fix bug on the workspace switcher when two apps have the vault open
- bug in vim visual mode for checkbox cllick
- fixed cursor move at the end of a quote
- proper rendering of tabbed sub-lists

### Other

- *(skill)* say which CLI commands sync the index
- docs fixes
- [**breaking**] the TUI owns its updater and skill installer
- updated documentation
- Check note external changes on save
- Workspace management in core now
- Added tests fixed docs
- Single title check
- ctrl clicking on checkboxes flip them
- core and editor agree on what a task is
- document confusing renders on quotes and nested list
- nested items in list and quotes
- expanded list item elements support and core rule for all markdown markers

### Removed

- removed unused test

## [0.26.2](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.26.1...kimun-notes-v0.26.2) - 2026-12-12

### Added

- tags support hyphens and levels with slashes
- *(gui)* paste a clipboard image as an attachment
- every installer installs the version the user saw
- preferences entry for the updates
- file swap logic
- link resolution
- double click select text, triple click selects lines
- update logic
- update channels
- tables rendering

### Fixed

- *(query)* a builder round trip keeps a term with a prefix and a quote
- *(query)* accepting the open note inside a quote gives a link filter
- no Skip in the update dialog of the desktop channel
- the terminal app install waits for the desktop update restart
- the desktop marker names the install folder as the scripts write it
- *(paste)* a pasted image link goes only into its own note
- *(editor)* a double click in a table selects the pressed word
- *(editor)* a double click selects a word with combining marks
- full clipboard separation between gui and tui
- release assets review findings
- install route review findings
- single install router
- cleanups
- fixes
- module updates
- a window parse resolves references against the note's definitions
- a background layout no longer hides the real parse
- review follow-ups of the row-look store
- a replace preview keeps the frontmatter fold up to date
- render oracle
- patch the insets of every spliced row
- sweep the temp folders that tests keep
- relayout rows whose look changed outside a line-count edit
- bench warm-up leaves no deferred work

### Other

- Merge branch 'main' into cli-notificaiton
- Merge branch 'nico2sh/query-lexer' into nico2sh/typed-filters
- small fixes on filters
- Updated skill and docs for term searches
- Filters are typed and ranking are identified in core
- docs fixes
- query plan
- single module to count tags
- Merge branch 'main' into cli-notificaiton
- name the bundle apps as the host does
- use non-mutable function
- image read wrappers removed
- move clipboard adapter out from the shared logic
- installer review
- release assets glossary entry and module docs
- package update and owned install fetch through the asset seam
- one clipboard per app
- release asset module behind a fetch seam
- gui uses gpui clipboard now
- install route glossary entry and module docs
- clipboard adapter
- terminal app row reads the install route
- footnote peek copy
- new update rule for gui
- update status
- review fixes for click selection (one hand rule, private follow lookups, table and vim drag tests)
- one per-row follow rule behind every follow lookup
- release download address
- no intra-doc link to private items in ParsedBuffer::definitions
- one renumber for the
- the bulk-flag test reads the flag
- the parse tests run on the note parse alone
- the display acts on one parse change
- fences, front matter rows and footnotes move into the note parse
- the note parse owns the parse state
- table stamping clears stale grids only after new spans
- a footnote number refreshes only its own rows
- the row-look store owns the view stamps
- the cell plan reads row facts
- renumber every footnote of a long note
- cleanup
- a background layout catches up by compare
- one apply step lays out the changed rows
- the row-look store finds the changed rows
- one store holds the row looks
- pin the row-look gaps
- the oracle settles large views and skips documented seeds
- closing notes of the fresh-view oracle
- the widener soak checks the whole view
- fuzz a mixed note against the fresh-view oracle
- route the fresh-view helpers through the oracle
- Merge branch 'main' into tables
- Merge branch 'main' into fixes
- Merge branch 'main' into tables

## [0.26.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.26.0...kimun-notes-v0.26.1) - 2026-12-08

### Added

- footnote markers show a superscript number, and one footnote model per revision
- render footnotes
- version check of the tui from the gui with warn

### Fixed

- fix rustdocs
- footnote review round, marker wording and one follow rule
- common peek module for footnotes
- single pass to decide character rendering per row
- follow up after wiki lint

### Other

- Merge remote-tracking branch 'origin/main' into footnotes
- Merge branch 'main' into prompt-fixes
- Merge remote-tracking branch 'origin/main' into versios-check
- fixed the docs on the ai section

## [0.26.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.25.6...kimun-notes-v0.26.0) - 2026-12-07

### Added

- improve ask harness
- *(preferences)* set the API key and the card switch in Preferences
- OKF support in wiki
- *(gui)* ingest a source from Ask
- *(gui)* the Action group card in Ask
- the add_to_list proposal from the server to the TUI card
- *(tui)* follow a link from the properties dialog
- *(tui)* the links of a property row
- *(tui)* links to the notes that lint only explains
- *(tui)* the Ask ingest flow
- *(tui)* client-only actions and the ingest source text
- *(tui)* the ingest wire type and the revise and stamp actions
- *(server)* revise_note and stamp_sources proposals
- *(tui)* the lint wiki leaf and palette entry
- *(tui)* the Ask lint turn
- *(tui)* the lint report builder and the lint wire type
- *(tui)* the Ask action group card
- *(tui)* run a confirmed Ask action group through core
- *(tui)* the Ask action group state and DTOs
- web clip capture
- wiki options in tui
- ask tie in for wiki
- wiki clip warns about thin pages, titles Markdown and text pages, hints on refused requests
- get_chunks takes a section to read one part of a long note
- wiki preferences
- the Wiki section keeps unapplied edits when you leave it
- Wiki section in Preferences and a Set up wiki palette row
- wiki docs page and the kimun-wiki skill
- automatic writes protection

### Fixed

- *(ask)* keep a rename whose old path is taken, close a removed note
- *(test)* Windows and macOS portability of ingest, extract and composer tests
- *(ask)* review fixes for the Ask harness
- *(agent)* no "no card" label on notes that take no card file
- *(tui)* mask the API key with * instead of •
- *(preferences)* say when a workspace change drops an unsaved card change
- *(preferences)* copy fixes for the key field and the reopen note
- *(preferences)* a missing workspace folder disables the card switch
- *(tui)* the debug log never holds typed or pasted text
- *(preferences)* mask the key on every render path and note review changes
- *(preferences)* the card switch stays usable with a broken llm.toml
- *(ask)* a base URL of the provider's own host keeps the env key
- *(find)* the open-quote warning fits beside the sort chip
- *(search)* the search browser chip says Relevance for free text
- *(ask)* flatten paths before the sources-folder filter
- *(ask)* detect a reply cut at the length limit
- *(ask)* never send the environment key to a custom base URL
- *(find)* keep the index's relevance order for free-text queries
- *(tui)* a regroup refused at preview keeps its failure
- guardrails for the classification
- cleanups
- *(ask)* refuse New while busy, and let a i keep focus and the draft
- *(ask)* say why a turn cannot regenerate, and draw the first ingest card
- *(tui)* a card with nothing ticked does not run
- *(tui)* an ingest without a client fails or keeps its follow-up
- *(tui)* ingest accepts a quoted note name of several words
- *(ask)* lint chord refuses while busy, LF prompt snapshots, docs and kind test
- *(ask)* typed lint and ingest start their runs in the desktop app
- *(tui)* Ctrl+Enter follows in the properties dialog; follow key keeps the delete confirmation
- *(tui)* ingest follow-up and notice edge cases
- *(server)* safer ingest and lint prompts
- *(tui)* a revise card shows the change, a review row its note
- *(tui)* a second ingest of a note reuses its source
- *(tui)* a paste reaches the Ask question box
- *(tui)* refuse an Ask regenerate while its actions run
- *(tui)* show what an Ask proposal card will write
- *(tui)* keep the Ask answer when a proposal does not parse
- *(tui)* tell the editor and the file list about confirmed Ask actions
- the frontend decides whether Ask may propose actions
- *(tui)* Ask action paths become note paths
- a late web clip no longer closes the open dialog, and its result stays readable
- MCP get_chunks accepts the heading paths it lists
- Ask keeps stale pages in the wiki summary and shows finding severity
- doc style
- consistency on normalization and other fixes
- wiki check --format paths lists the notes with findings
- stop the terminal app probe test from failing at random
- wiki declarations
- wiki stamp gap

### Other

- proposal checks once
- turnkind for defining turns
- cault action with target for all actions
- common effect for vault operations
- Last fixes
- Dices on the llm config
- structural follow-up after the server removal
- *(preferences)* cover a failed card write, the key placeholder and broken files
- fix two stale notes on the default title sort
- [**breaking**] remove the Kimün server
- Cards lifecycle
- renaming cites or links changes the references and other fixes
- move directories from the wiki carry update the wiki definition
- rename and move notes changes source links
- OKF work, links with % encoding
- bugfixes
- better wiki query
- Updated to gpui-kit 0.12, added scrollbars and copy text in answers
- readme and AI disclaimer
- stop tracking the corrupt-config backup
- publish the design records in design/
- *(tui)* no link to a test-only method in the regenerate_run doc
- *(tui)* remove Ask code that only tests reached
- *(ask)* lint and vault context share the wiki check code
- *(ask)* shared question, busy and card helpers; the TUI refuses a typed run while busy
- *(tui)* one options struct for an Ask request
- *(tui)* share the actions-done and regenerate glue
- *(tui)* share the Ask card, lint and ingest glue
- *(tui)* an add_to_list reloads the page after the run
- *(tui)* pin the lint failure paths and the lint request field
- *(tui)* Ask jobs take one job struct
- the [+] menu has three choices, and clip results are explained
- Fix dialogs for broken wiki.toml
- discoverability, better clipboard placement
- link to Karpathy's article
- wiki
- consistency in leader keys, preferences in tui with arrow keys
- update page2md to 0.2.1
- implement use of page2md
- use page2md

## [0.25.6](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.25.5...kimun-notes-v0.25.6) - 2026-11-26

### Added

- better skill installer
- better prompts and tools
- date ranges and semantic search on mcp and skill

### Fixed

- linux test
- properties with accents

## [0.25.5](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.25.4...kimun-notes-v0.25.5) - 2026-11-25

### Added

- workspace name in server
- agentic ask
- *(gui)* Enter on a typed path in the folder chooser
- *(core)* location rules for the folder chooser
- key shortcuts preferences
- *(settings)* the allowed hosts for remote images
- *(gui)* inline images in the facet view
- *(gui)* paint inline images
- *(gui)* reserve rows for inline images
- *(layout)* reserve pad lines under a row

### Fixed

- *(gui)* import takes extra chords, one stat per row, quiet keymap rebuild
- home tilde fix
- *(gui)* the folder chooser follows a typed path and closes inner fields first
- bug scrolling the file chooser
- *(layout)* recompute the caret's visual row after reserves change
- removed autocomplete from open note dialog

### Other

- docs improved
- one AllowedHosts rule for the settings, the store and redirects
- docs, test: inline image glossary fixes and a re-planned chunk test
- cheaper bare-name image lookup, test-only reserve setter
- clean on the tui code

## [0.25.4](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.25.3...kimun-notes-v0.25.4) - 2026-11-23

### Added

- read only view
- display cli app version in gui
- version detection for tui in gui
- rigth click menu on note links
- facet view title, gap rows and design review fixes
- facet view clarity, context-aware counts, undo, plain click
- facet bar as kind menus with picks in their own row
- multiple notes (collection) faceted view
- visual selection of facets in note
- facets from notes
- alt click on macos
- ctrl click in tui
- tui render frontmatters

### Fixed

- unify file operation path validation
- common leader job
- vault conflicts
- fixes
- docs update
- tests in ci
- tests
- bullets instead of asterisks
- checks
- ctrl click with a started selection
- remove hover to reveal

### Other

- updated dependencies and honor reduce motion setting
- updated skill and mcp
- version compare
- Merge remote-tracking branch 'origin/main' into right-click
- Merge remote-tracking branch 'origin/main' into facet-core-slice-1
- better pill selection
- merge origin/bullets into bullets
- Merge branch 'main' into bullets
- Merge branch 'main' into frontmatter-fixes
- Merge branch 'main' into bullets
- base, common rendering of the frontmatter

## [0.25.3](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.25.2...kimun-notes-v0.25.3) - 2026-11-18

### Added

- create new ether note or directory now associatd to ctrl N
- reviewed all chords

### Fixed

- ctrl+enter behavior
- better "not" control
- hints in the query tool
- better behavior with the esc in the builder
- better layout
- fmt
- consistency on new entry between tui and gui
- fixed help text
- reviewed shortcuts
- small bugs on notes ending with double extension

### Other

- Merge branch 'main' into ccr-86f5d7c8-bvd0y9
- Remove the Create row from the desktop search browser
- query builder dialog
- query builder model: import directive_of_query in its tests
- Address review: builder completeness, raw order, shared helpers
- query builder model: fix property order in a test
- query builder model: write raw rows after the sort
- query builder model: BuilderModel is PartialEq only
- query builder model: rows over SearchTerms
- Address review: shared resolve_for_search, Failed state, exact count
- count_query for the builder's live match count
- Address review: exact unparsed text, one quoting and order writer
- 'current open note' label and property key source
- reviewed the leader based keys
- New menu: ignore chords as menu letters, click target covers the chord, doc comment back on the struct
- [+] chip in the FILES header opening a new note / directory menu
- new note and new directory dialogs, + menu in FILES, folder choice
- Directory choice: report a failed load, keep the highlight, fit short terminals
- choose the directory in the new note and directory dialogs
- reveal a new directory, guard double Enter, doc the dialog
- new note and new directory dialogs, Ctrl+N / Alt+N, FollowLink moves to Ctrl+U
- Fix review findings: case-insensitive note extension, .md in directory names, clearer create errors
- Core and shared logic for creating a note or directory from typed input

## [0.25.2](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.25.1...kimun-notes-v0.25.2) - 2026-11-15

### Fixed

- fix tests in the CI
- fixed themes for optional keys

### Other

- themes updated to new format
- theme titles colors
- more flexibility on ui themes
- accent color
- kimun dark and light themes
- Update README.md

## [0.25.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.25.0...kimun-notes-v0.25.1) - 2026-11-14

### Other

- animation on resizing the sidebar

## [0.25.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.12...kimun-notes-v0.25.0) - 2026-11-14

### Added

- [**breaking**] move editor panes with the keyboard in the desktop app
- update seerver from gui app
- EditorRegion to_record and from_record; refuse non-positive split weights
- SessionFile beside HistoryFile for the tab and split arrangement
- move, swap and new-tab moves of editor groups; no group change while zoomed
- split and close editor groups, group header, target marker, zoom
- region shape, widest row and neighbour close for editor groups
- tab strip, tab chords and rebound side and focus chords
- one-copy open rules, open in new tab and in a split
- EditorRegion model for tabs and groups
- zone highlighting for views in sidebar

### Fixed

- merge conflicts
- windows ci check failing
- fixed some race issues on rolling back installs
- guardrails for updates
- close the stale-target, move, delete and restore data paths
- never overwrite a session file that does not load; keep the stored arrangement after a command-line launch until a structural change
- keep the stored arrangement on command-line starts and during a slow restore
- zoom follows the active group; clip the target marker to the rounded panel
- small refactos on duplications
- better logic for view swapping

### Other

- Merge pull request #250 from nico2sh/server-updates
- update docs
- Merge origin/main into editor-tabs-splits
- move split views with arrows
- Merge pull request #247 from nico2sh/worktree-docs-update
- remove leftovers and the unused icon constants
- autosave per group tick and a dirty-flagged session record
- one helper each for the flush fan-out, the group scan and the direction mapping
- updated readme
- Merge branch 'views-mgmt' into editor-tabs-splits
- one editor leaf in the layout tree, groups live in the editor region
- two note sessions coexist over one vault
- close slots with context menu

## [0.24.12](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.11...kimun-notes-v0.24.12) - 2026-11-12

### Added

- swapper binary
- restart helper
- rail can be configured position
- *(prefs)* editor font draft fields
- *(gui)* [gui] editor_font_family and editor_font_size keys

### Fixed

- shared cmd actions between findbar and editor
- other macos Cmd actions
- macos Cmd paste and copy
- clippy
- clippy
- clippy
- tweaks on the labels in preferences
- conflicts
- *(gui)* editor font review fixes, second wave
- focus when the rail is hidden bug

### Other

- Merge pull request #243 from nico2sh/mac-paste
- enum for cmd target
- Merge origin/main into worktree-autoupdater
- chore docs

## [0.24.11](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.10...kimun-notes-v0.24.11) - 2026-11-12

### Added

- *(tui)* SEM preview on the matched section
- *(tui)* SEM rows keep the matched chunk and show the score
- *(tui)* Sources chevron and Right/Left preview keys
- *(tui)* FIND chevron and Alt+Arrow preview keys
- *(tui)* shared expand chevron
- *(tui)* SEM hits keep the matched chunk

### Fixed

- *(tui)* one note reader for SEM and Sources
- *(tui)* one expand control for FIND, SEM and Sources
- *(tui)* one grow rule for the preview, Alt keys in Sources, docs for the chevron
- *(tui)* SEM preview never paints another note's text
- *(gui)* SEM title without journal date, single header step, rows clear of the chevron zone
- *(sem)* blank chunk title shows the filename; light TUI path

### Other

- Merge pull request #233 from nico2sh/worktree-list-presentation
- *(tui)* clickable::rect_hit for the list hosts' clicks
- *(tui)* ExpandDir and PreviewPane::reach
- TUI expand chevron
- *(sem)* chunks_to_hits doc names no private item

## [0.24.10](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.9...kimun-notes-v0.24.10) - 2026-11-12

### Added

- one installer for both apps

### Fixed

- better detection on powershell
- windows theme colors fixed in powershell

### Other

- rewording

## [0.24.9](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.8...kimun-notes-v0.24.9) - 2026-11-10

### Added

- *(update)* the updater reads latest.json first, then the GitHub API

## [0.24.8](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.7...kimun-notes-v0.24.8) - 2026-11-09

### Added

- popups on autocomplete in text editor
- *(layout)* place a view in a new slot beside a slot
- *(keymap)* ToggleZoom action, primary+shift+m in the GUI
- *(layout)* name the preset, path and key of a malformed node
- *(layout)* fit the layout tree, leaving out undrawn leaves
- *(gui)* split, close and move commands for the layout tree
- *(layout)* tree shape for drawing and focus over visible leaves
- *(settings)* [gui] live layout and active preset; drop legacy drawer keys
- *(layout)* layout spec serde, build and validate
- *(layout)* regions, geometric focus and zoom
- *(layout)* LayoutTree structure, placement and close
- *(layout)* static view registry
- *(layout)* node weights, absorber and constrained layout
- onboard animation
- update notif
- titlebar
- save default sorting
- theme picker
- new workspaces
- workspace switcher
- onboard
- pinned notes dialog
- sort dialog
- find sidebar
- browse panel with preview
- properties
- which key
- command palette basic
- properties indicator
- files drawer
- footer
- sidebar and rail focus
- find and replace in gui
- text area in pgui

### Fixed

- *(tests)* make the GUI and channel tests portable to macOS and Windows
- failing test on the channel release
- flaky test
- better view placement
- *(layout)* keep the last slot on each side of the editor when vacated
- *(gui)* divider between drawn cells across a hidden slot
- *(gui)* ASK's slot header says Ask, not Sources
- *(layout)* refuse a second editor group and overflowing weights
- clippy redundant closure and unused mut
- *(gui)* retire MoveViewUp/Down, superseded by MoveViewToNeighbour
- *(layout)* directional moves see only the zoomed leaf
- cleanups and fixes
- performance
- better highlights on search and replace

### Other

- install process
- updated docs
- git status and entry animation
- autocomplete engine
- *(gui)* empty slots out, side chooser, open-in-FIND scoped to browser
- leaf layout
- fix rustdoc private links and HTML tags in layout docs
- slot wording in layout node and [gui] table docs
- cargo fmt view_registry
- cleanups
- ask and server-status seams out of the TUI panels
- pickers logic
- layout baseline
- code review
- editor logic outside presentaiton layer
- input decouplment
- foundations for logic separation ui
- Update README.md

## [0.24.7](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.6...kimun-notes-v0.24.7) - 2026-10-10

### Added

- additional themes
- better footer message for server update

### Fixed

- better theme dialog

### Other

- dialog macro
- info dialog

## [0.24.6](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.5...kimun-notes-v0.24.6) - 2026-10-08

### Added

- check updates on server
- preferences mouse friendly
- dialogs are mouse friendly now
- move across properties with arroes
- dialog for sort by property, dialog for property editing
- search by property dates, the dates are stored in UTC, so if you put an offset, keep in mind it may drift from your original date
- mcp and skill now are aware of the properties
- frontmatter properties

### Fixed

- possible crash
- distinct markdown and wikilinks
- multiline links
- cleanups
- possible issues on autocompleting in middle of a sentence
- autosuggest link doesn't removee the remaining of the line
- better test
- if there's no version in the health endpoint, we consider it as an outdated version
- accept links with spaces with the new parser
- inner html is ignored for md links and wikilinks
- regressions
- regressions on the note walker
- changed parsing for a note walked, more efficient
- issues with same name headings
- heading consistency
- outline jumps to the right header when more than one header has the same name
- properly outline headings
- hover issues on preferences
- break words on reproducing enter with .
- dot command properly enters new line continuing lists
- consistent smart enter on vim mode
- solved race condition when reloading note and closing properties dialog
- better sort helper
- search with no terms and sort, displays recents
- better duplicate property errors
- keys with no values are accepted
- properties keep key casing, BOM files, and inline comments
- tags always a list
- accept blank key properties

### Other

- small rules for autocomplete
- cleanup comments
- refactor
- Merge pull request #205 from nico2sh/properties
- fmt

## [0.24.5](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.4...kimun-notes-v0.24.5) - 2026-10-02

### Added

- new preference for timeout of the whichkey hint

### Other

- clippy
- clippy
- lead key changed to ctrl B

## [0.24.4](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.3...kimun-notes-v0.24.4) - 2026-09-30

### Added

- gv repeats selection

### Fixed

- gv works with undo and redo
- right click copy and ctrl+C follow same path
- behavior on last line visual paste
- note identity by path not text
- possible issues with multibyte chars
- image pasting properly replaces selected text
- small bugs
- gv follows text selection
- gv is cleared on switching notes
- visual changes are repeatable with . in vim mode
- repeat visual commands with

### Other

- tests

## [0.24.3](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.2...kimun-notes-v0.24.3) - 2026-09-27

### Added

- fallback through history when not finding a note on startup

### Fixed

- format
- rename also updates history
- small regressions
- scroll doesn't go beyond text boudaries

### Other

- cleanup
- scroll one line pero mousewheel

## [0.24.2](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.1...kimun-notes-v0.24.2) - 2026-09-18

### Added

- kimun doctor

### Fixed

- removed unsafe code for key combo validation
- small bugs on the tui
- regressions
- ctrl I notes and guardrail
- ctrl + H resolves to backspace in old terminals
- clarifying comments for cache location
- windows test on db index

### Other

- consistency on the terminal keys reach
- format shortcuts are now leader-based
- Update README.md

## [0.24.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.24.0...kimun-notes-v0.24.1) - 2026-09-13

### Added

- *(tui)* leader jump, toggle, and dialog for pinned notes
- *(tui)* pinned notes dialog
- *(tui)* leader actions for pinned notes, digit row collapse

### Fixed

- windows test failinig on removing index
- atomic write on pinned notes
- *(core,tui)* enforce pin cap on read, note-only pins, drop redundant close
- *(tui)* guard pinned-notes reorder/unpin against overlapping writes
- *(tui)* pin desired_height's test literal, refresh children() doc
- *(tui)* which-key desired_height sizes off collapsed rows

### Other

- Merge pull request #190 from nico2sh/pinned-notes

## [0.24.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.23.3...kimun-notes-v0.24.0) - 2026-09-10

### Fixed

- re-sort keeps index
- visual regression
- file list reorders on each refresh
- yank on dedent
- tab intents refactor
- correctness

### Other

- added tests for sidebar
- note lock on remname
- streaming file reading
- one app behind run()

## [0.23.3](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.23.2...kimun-notes-v0.23.3) - 2026-08-19

### Fixed

- cursor stays in place when selecting line
- visual full line selection doesn't change column selection

### Other

- Merge pull request #186 from nico2sh/visual_sel
- fmt
- clippy

## [0.23.2](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.23.1...kimun-notes-v0.23.2) - 2026-08-08

### Fixed

- depend on `kimun_core` 0.4.0 with an exact (`=`) version requirement. 0.23.1 and
  earlier used a caret requirement, which let them resolve forward onto a newer
  core; that is why the 0.22.1 tarball stopped building once the breaking core
  0.2.32 was published. No functional change to the app.

## [0.23.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.23.0...kimun-notes-v0.23.1) - 2026-08-08

### Added

- name workspace files after an opaque key, not the workspace

### Fixed

- canonical path in test
- small regression
- bugs
- report what remove could not delete, never fail a launch over the index
- a reused workspace name must not claim another's index
- rename a workspace without moving its index
- wait out Windows file locks, unique test vault dirs
- host-absolute paths in Windows-failing tests
- small bugs
- linux build in ci
- fix test vault close, and unresolved cache fix
- leftover bugs
- winidows issues
- winidows path resolution tests
- helper for absolute path
- issue resolving the home path on the first run
- tests
- expand path tests
- save a llm ask with a proper file name

### Other

- drop a public doc link to a private item
- *(test)* drop mcp_smoke's in-test cargo build
- indeexfile
- use system module for file operations
- index as an artifact
- one single lpace for filesystem operations

## [0.23.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.22.1...kimun-notes-v0.23.0) - 2026-08-06

### Added

- double click on links

### Fixed

- ci build docs
- click boundaries fix
- doc issue with private function
- cursor position on new note on nvim
- small bugs
- double click ignore mouse up events

## [0.22.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.22.0...kimun-notes-v0.22.1) - 2026-08-02

### Other

- updated the following local packages: kimun_core

## [0.22.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.21.0...kimun-notes-v0.22.0) - 2026-08-01

### Added

- undo coalescing
- up and down arrows move on visual lines
- find and replace
- flash actions on key combos

### Fixed

- home path exansion test
- fmt
- image rendering correct
- overlay fix
- tui and engine consistent rendering
- proper click mapper on links
- rendering
- find match scroll
- blockquote final fix
- blockquote unblock
- record numers correctly the changes
- range performance
- fmt
- position panic
- bugs
- no string vectors
- clippy and benches on CI
- selection bug on search
- correctness on bump
- proper rendering full text on replace
- highlight logical text
- visual fixes
- highlights correct on rendered links
- highlight changes on replace
- bugfixes
- paste images in vim mode
- fixed copy paste on vim mode using ctrl C V X

### Other

- unified tab width definition
- context update
- document overlay improvement opportunity
- document decision on no translator mapping
- position_at_cell
- reset regression
- incremental parse on block
- removed bench
- line delta on edits
- newline decouple
- new benches
- micro otimizations
- async render
- removed ?Send requirement
- test for single undo for wrapping words
- removed reference old code
- key table
- ratatui-textarea out from build
- shim removed on text editor
- vim connection
- wired in the view
- markdown tie in
- tests on ropetext
- performance on keystroke
- no textarea
- snapshot
- highlighting code
- find bar
- consolidate undo
- input ownership

## [0.21.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.20.1...kimun-notes-v0.21.0) - 2026-07-20

### Added

- *(tui)* add list focus to SearchList and wire FIND verbs
- *(ask)* distinct turns and hidden emphasis sigils in answers
- *(ask)* converge Sources drawer with FIND's preview and rows
- *(ask)* render answer markdown, thread scrolling, and cleaner sources
- *(tui)* integrate Ask workspace — rail entry, drawer view, editor wiring, keys
- *(tui)* add Ask SourcesPanel drawer view with reader face
- *(tui)* wire ThreadPanel render, input, and ask task
- *(tui)* editor-area third arm for Ask + AskData events
- *(ask)* add note_name_from_title core helper and ask::save module
- *(tui)* add ask domain Thread/Turn/AskSource
- *(tui)* implement ask::citations module with scan, strip, link_sources
- add history parameter to RagClient::ask()

### Fixed

- fmt
- *(tui)* synchronous row-set seam for static Sources list
- *(tui)* box the Sources filter field like FIND's query searchbox
- *(tui)* wire Sources redraw through tx and defer cross-turn citation focus
- *(tui)* strip CR from preview lines on CRLF notes
- *(ask)* resolve 7 holistic-review findings in the Ask workspace
- *(ask)* don't italicize intraword underscores in answers
- *(ask)* no dangling separator on bare-date source rows
- *(ask)* drive SEM rail entry from live RAG status
- *(ask)* correct Ask conversation, provenance, reader wrap, and empty-title prompt
- *(tui)* keep "OpenRagAnswer" parseable as a legacy ActionShortcuts alias
- *(core,tui)* move Ask source-reader heading fallback into core scan
- *(tui/ask)* citations module scanner and rewrite logic

### Other

- Merge branch 'worktree-arch-strong-batch' into ask-rag
- *(tui)* delegate Ask answer block identity to the editor markdown model
- *(tui)* extract shared yank-to-clipboard helper
- *(tui)* rebuild Sources view on the shared list engine
- *(tui)* unify preview pane's needle/range render families
- *(tui)* use ? operator in begin_turn client guard
- *(ask)* make citation↔source pairing an explicit ordinal contract
- *(ask)* single-owner Ask workspace panels
- *(ask)* cleanup batch — dedupe, derive, test gaps
- *(tui)* delete the old Ask (RAG) modal overlay
- *(ask)* confirm Sources footer covers all sources, not just cited ones

## [0.20.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.20.0...kimun-notes-v0.20.1) - 2026-07-15

### Other

- quickstart

## [0.20.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.19.5...kimun-notes-v0.20.0) - 2026-07-15

### Added

- sqlite vector store
- server config in ui
- optional embedding
- semantic search working
- semantic search
- rag wiring

### Fixed

- bug hunt
- no semantic search when no server config
- fmt
- update and publish client
- semantic search collapsing to a single result
- working semantic search
- issues with absolute and relative paths

### Other

- hardening the server
- clippy
- server documentation
- panels deepened
- app events grouped
- renamed client to server reference instead of rag
- rag server renamed to kimun server
- dependencies upgrade

## [0.19.5](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.19.4...kimun-notes-v0.19.5) - 2026-06-18

### Added

- attachments are a first class file in the browser now

### Fixed

- removed duplication

## [0.19.4](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.19.3...kimun-notes-v0.19.4) - 2026-06-17

### Fixed

- better error messages in cli
- small bugs found
- proper count of matches in preview
- clean

### Other

- fmt
- consolidate error messages from mcp and skills/cli
- extract the preview from the query
- added tests for normal mode parsing
- unified highlighting
- single query resolution path

## [0.19.3](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.19.2...kimun-notes-v0.19.3) - 2026-06-16

### Fixed

- reuse function
- bug for zero width clusters
- emoji proof footer
- emoji proof text area
- include selection without changing selection
- more cases excluding cursor on selection
- in vim mode, cursor position is included in selection

### Other

- Merge pull request #154 from nico2sh/cursor_vim
- fmt

## [0.19.2](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.19.1...kimun-notes-v0.19.2) - 2026-06-16

### Added

- mouse option to disable mouse interactions

### Fixed

- preferences with F4

### Other

- fmt
- added instructions to reindex in skills and mcp if a note has been changed externally
- better interdependency definition with core

## [0.19.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.19.0...kimun-notes-v0.19.1) - 2026-06-15

### Fixed

- cleanup nvim
- cleanup

### Other

- Merge pull request #146 from nico2sh/nvim_indent
- fmt
- ctrl R in nvim
- extract nvim core
- update instructions on script

## [0.19.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.18.0...kimun-notes-v0.19.0) - 2026-06-14

### Added

- generic update provider
- update preference
- update dialog
- update notif
- arm linux builds
- build with correct version
- version check module

### Fixed

- cr

### Other

- Merge pull request #143 from nico2sh/auto-update
- clippy
- fmt
- cleanup for updates

## [0.18.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.17.0...kimun-notes-v0.18.0) - 2026-06-13

### Added

- bouncing umlaut dots in welcome banner
- replace welcome logo with Kimün ascii wordmark
- block-art logo on welcome step, natural text wrapping, aligned summary block
- onboarding welcome step, capped dialog size, centered layout
- route first run (no workspace) to onboarding; handle OnboardingFinished
- onboarding summary step, atomic finish commit, quit/discard flows
- onboarding theme step (live preview) and editor-backend step (nvim probe)
- onboarding nerd-fonts step with glyph self-test and live icon preview
- onboarding workspace step — suggestion, browser with mkdir, rerun list
- OnboardingScreen skeleton — dialog frame, step state machine, navigation
- app.onboarding leader action (guided setup) under +vault, palette-visible
- OpenOnboarding/OnboardingFinished events, default workspace suggestion

### Fixed

- final intro animation
- small bugfixes
- column-align nerd-font glyphs with ascii counterparts
- keep marker-column alignment in nerd-fonts sample rows
- clear stale flash message on onboarding step transitions
- reject path separators in create_dir, honest test name
- hints for focus

### Other

- fmt
- bouncing times fixed and final
- bouncing times
- fmt
- drop stale allow, snap selection off disabled nvim, e2e walkthrough test
- clean up scratch config files in onboarding finish tests
- cover invalid workspace name rejection in onboarding name edit
- extract FileBrowserState into components::dir_browser, add create_dir
- Merge pull request #139 from nico2sh/hints

## [0.17.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.16.1...kimun-notes-v0.17.0) - 2026-06-11

### Added

- new vim commands
- vim Visual p/P replaces selection with register
- mouse-drag enters vim Visual mode
- Space as vim Normal-mode leader (intrinsic, pending-safe)
- vim : / ? n N route to palette + find bar
- command palette resolves exact vim Ex aliases (:w/:q)
- note.save + app.quit leader actions with vim aliases
- vim pending-command footer hint + indent >>/<<
- vim dot-repeat (.) with insert-delta capture
- vim Visual + Visual-line modes
- vim % matching-pair jump (single-line)
- vim text objects iw/aw/i"/a"/i(/a( (single-line)
- vim find-char f/F/t/T + ;/,
- vim edits x/X/s/S/r/J/~ + u/Ctrl-r
- vim operators d/c/y, dd/cc/yy, D/C/Y, paste p/P
- reified vim command model, counts, motion resolution
- reset vim mode to Normal on note open
- block cursor in normal mode, bar in insert (SetCursorStyle)
- generalize footer mode label to vim backend
- route keys through VimEngine in handle_input
- VimEngine skeleton — normal motions, insert entry, esc
- TextareaBackend + InputInterpreter, vim settings variant

### Fixed

- concurrent tests fix
- cursor on focus change in vim mode
- horizontal scroll on text input
- indent cursor behavior corrected
- proper indent with >>
- motion issues
- small bug fixes
- vim search Enter confirms+closes bar; n/N navigate persisted pattern
- route keys to find bar before vim engine (vim / search input)
- vim visual-p yanks replaced selection; Esc in Normal clears stray selection
- vim yank leaves cursor at selection start; charwise p never wraps to next line
- charwise Visual selection inclusive of cursor char (operators + highlight)
- vim e/de/ce land on last word char (was off by one)
- vim dot-repeat captures full multi-line insert delta at Esc (was single-line/fragile)
- vim text-object nesting/quote-gap, df newline, cc single-line, r no-op
- drop command-palette Ex-alias layer (overrode selected row); keep real save/quit entries
- vim object-range panic on empty line + Esc clears pending in Normal

### Other

- Merge pull request #137 from nico2sh/vim
- cluppy
- clippy and fmt
- vim mode in docs
- better vim structure
- Jump-based vim motions, alloc-free cursor-shape classify, shared motion table
- clean up unused vim Command variants and lint warnings
- rename NvimMode to shared EditorMode

## [0.16.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.16.0...kimun-notes-v0.16.1) - 2026-06-10

### Fixed

- avoid using Send on appscreen
- upgrade dependencies

### Other

- clippy

## [0.16.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.15.0...kimun-notes-v0.16.0) - 2026-06-09

### Added

- *(editor)* retarget-in-place on open-note rename, targeted sidebar row update
- *(editor)* mark open note on open, retitle sidebar row on save
- *(sidebar)* track open note, stamp marker, targeted title/rename row updates
- *(file_list)* is_open flag, display_title helper, accent glyph for open note
- *(search_list)* add update_rows in-place mutation seam

### Fixed

- *(search_list)* refresh leading row on query change for reload sources; dedupe sidebar test helpers
- *(editor,sidebar)* refresh drawers + journal_date on rename, guard reload failure
- *(editor)* abort in-flight autosave on open-note rename to avoid resurrecting old path
- *(sidebar)* collapse if-lets (clippy), restore hit-test comment, assert renamed filename
- small correctness
- new note refreshes browse sidebar
- create journal from browse screen

### Other

- cargo fmt
- *(search_list)* recompute display only when poll drains new rows
- *(file_list)* assert open-note glyph is accent-colored
- *(search_list)* cover update_rows re-filter of the visible view
- Update README.md
- updated shortcuts in readme

## [0.15.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.14.0...kimun-notes-v0.15.0) - 2026-06-08

### Added

- mouse actions
- command palette
- hint on leader key
- leader key
- sections enabled for strip
- activity rail stub

### Fixed

- multiline selection indent fixed
- mouse position cursor correctly continue lists and indents
- editor small refactor
- open drawer at current dir
- small fixes
- ghostty option arrow nav
- small desig improvements
- icons in results
- fixed preferences shortcuts
- better open by search highlights
- bugfixes
- settings from keys
- ctrl+enter on preview notes
- vault icon

### Other

- cargo fmt
- screenshot width
- query text help and correct space behavior in search
- config icon
- Merge pull request #127 from nico2sh/revamp
- screenshot size
- updated readme with screenshot
- tunued shortcuts
- cargo fmt
- renamed rail labels
- settings to preferences
- texteditor backend separation
- better panels
- window chrome
- custom leader keys
- colors in themes
- Merge branch 'main' of github.com:nico2sh/kimun

## [0.14.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.13.0...kimun-notes-v0.14.0) - 2026-06-04

### Added

- new themes
- scrolling the preview, scrolls the content

### Fixed

- correctness
- clicking on header collapses preview

### Other

- small restructure of themes definition

## [0.13.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.12.0...kimun-notes-v0.13.0) - 2026-06-04

### Added

- autosurround with closing characters on selection

### Fixed

- fixes for autosurround
- scrol anywhere in single place
- fmt
- code review
- proper {} relacement
- consistency
- small fixes
- saved search works
- fmt
- focus on panels
- fmt and clippy
- code review 2

### Other

- bare note operator expands to current open note
- docs references in code
- drop remaining ADR references from tui comments
- NoteDetails revamp
- refactor the db layer

## [0.12.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.11.3...kimun-notes-v0.12.0) - 2026-06-03

### Added

- *(tui)* inline ?name saved-search expansion with sticky breadcrumb
- *(tui)* open sort dialog and route sort events from editor
- *(tui)* register ActiveDialog::Sort variant
- *(tui)* add SortDialog overlay component
- *(tui)* query panel sort via query rewrite; drop sort override
- *(tui)* sidebar directory grouping + apply_sort via dialog
- *(tui)* add SortTarget and sort dialog events
- *(tui)* add group_directories setting; bind OpenSortDialog to Ctrl+N
- *(tui)* replace sort field/order actions with OpenSortDialog
- *(tui)* add reverse SortField/SortOrder setting conversions
- *(tui)* save query from the Ctrl+K note browser; add save/searches hints
- *(tui)* ActiveDialog impls Overlay; migrate dialog app-message handling; rename CloseDialog->CloseOverlay
- *(tui)* add CloseOverlay event; modals impl Overlay and emit it
- *(tui)* add OverlayHost + Overlay trait (single-slot, focus save/restore)
- *(tui)* note-name autocomplete on </>/= operators (query operator alphabet)
- *(core)* query operator alphabet + forward-links filter
- *(tui)* SearchList .intercept + render/render_query/render_autocomplete + handle_mouse
- *(tui)* autocomplete host inside SearchList (one canonical snapshot)
- *(tui)* SuggestionSource port (SuggestionItem) — autocomplete decoupled from the vault
- *(tui)* SearchList Filter enum (SourceOrder/Fuzzy/Rank) + display indices
- *(tui)* SearchList keyboard nav + KeyReaction verdict
- *(tui)* SearchList requery aborts the prior load (generation guard)
- *(tui)* SearchList engine skeleton + generation-stamped one-shot load
- *(tui)* SearchList seams — SearchRow, RowSource, Emit, Loaded
- *(tui)* open saved searches modal; apply selection to query panel
- *(tui)* saved searches modal — filter + numeric quick-select + virtual backlinks entry
- *(tui)* SaveCurrentQuery opens save dialog; persist SaveSearchConfirmed via core
- *(tui)* save-search name dialog
- *(tui)* rename ToggleBacklinks->ToggleQueryPanel (+legacy alias); add OpenSavedSearches & SaveCurrentQuery actions
- *(tui)* query panel — editable query line sourced from search_notes
- expose SearchTerms; generalise context preview to query-needle highlighting
- *(tui)* SearchQuery autocomplete mode — > suggests note names + {note}
- *(tui)* LinkFilter (>/->) autocomplete trigger detection
- *(tui)* {note} query-variable resolution
- --preview / preview dry-run for note replace
- regex support for note replace
- *(mcp)* add overwrite_note/replace_in_note/delete_note tools
- *(cli)* add note overwrite/replace/delete with backups
- *(core)* add link query operator (>/lk:) and search optimizations
- *(editor)* draw blockquote bar gutter, reveal raw '> ' on edit
- *(editor)* compute blockquote gutter insets and feed them to wrap
- *(editor)* per-row left inset in word wrap for the blockquote gutter
- *(editor)* reveal blockquote marker in wrap mask only on cursor row
- *(editor)* store blockquote depth + sigil end on ParsedLine
- *(editor)* paint code_bg box behind fenced and indented blocks
- *(editor)* cache per-row code-box width at the view layer
- *(editor)* add code_block_ranges_from_kinds (fenced + indented)
- *(theme)* add blockquote_bar and code_bg colors

### Fixed

- expand spaces on notes placeholder
- cargo fmt
- resolve relative path on note check
- fmt
- better event management
- hints on the sidebar focus
- *(tui)* use sort_by_key for directiveless query order (clippy)
- *(tui)* correct sort defaults, query ordering, saved-search title, render cost
- *(tui)* sync query input bar on programmatic query change
- *(tui)* resolve {note} query variable in the Ctrl+K note browser
- *(tui)* rebind SaveCurrentQuery to Ctrl+D (Ctrl-only; Ctrl+Shift unreliable on some terminals)
- *(tui)* suppress overlay-openers under capture-all; drop redundant modal CloseOverlay; remove dead OverlayMsg::Close
- *(tui)* keep Query-panel focus after saved-search select (guard CloseOverlay restore)
- *(tui)* log sidebar listing failures; skip QueryPanel startup search on empty note
- *(tui)* SearchList leading_row works for streamed sources, query-fresh and pinned
- code-review low — forward-link highlight, dedup link normalization, trigger scan, prefix-table tests
- code-review high+medium — stale CLI docs/skill alphabet, popup operator sigil, forward-link indexes
- *(tui)* Enter accepts autocomplete in the query panel
- *(tui)* saved-search delete ordering, note-browser preview refresh, sidebar dir filtering
- *(tui)* restore interactive sort-cycling in the sidebar (CycleSortField/SortReverseOrder)
- *(tui)* SearchList mouse hit-test honours visual_height; close popup on mouse
- *(tui)* order saved-search delete before reload; drop stale dead_code allow
- apply bold/italic to nested links and wikilinks
- render wikilinks and inline formatting inside headers
- close review holes — rename locking, atomic append, fail-closed backup, MCP polish
- *(core)* atomic backups, once-daily purge, backups via shared vault
- *(core)* back up rename/move backlink victims; harden index exclusion
- *(editor)* a less-indented line ends the indented code block
- *(editor)* exclude trailing blank line from indented code blocks
- *(theme)* give the ANSI theme a visible code-block background
- *(workspace)* deterministic config serialization order
- *(editor)* blockquote selection/click + code-block tab alignment
- *(editor)* draw blockquote bar on lazy-continuation lines
- *(editor)* account for blockquote gutter in mouse click mapping
- *(editor)* cursor no longer sticks on the blockquote '>' marker

### Other

- Merge pull request #115 from nico2sh/rel_paths
- *(tui)* SidebarComponent::from_settings, shared by both screens
- *(tui)* symmetric overlay dismissal (close-side of Candidate B)
- *(tui)* centralize overlay presentation; fix OpenJournal overlay
- *(tui)* deepen persistent panels behind a Panel seam
- *(tui)* tidy sort dialog plumbing (review items 5-8)
- cargo fmt
- *(tui)* persist sort default only for sidebar; test journal branch
- *(tui)* fix stale BacklinkSource doc comment after sort removal
- cargo fmt
- *(tui)* move Overlay trait to components; make OverlayHost generic over focus (store Focus, drop u8 token)
- *(tui)* OverlayKind::label, ActiveDialog Show* constructors, fold Show*/CloseOverlay into owned match (drop path clones)
- *(tui)* remove CloseNoteBrowser/CloseSavedSearches/CloseDialog; drop redundant Component impls
- *(tui)* EditorScreen routes overlays through OverlayHost; collapse Focus enum; delete DialogManager
- *(tui)* code-review cleanup — debounce builder knob, dedup centered_rect, drop dead search_str/list_rect, consistent mouse-rect contract
- *(tui)* robust poll_until_idle for vault-backed loads (fix parallel-suite flake)
- *(tui)* collision-free temp_vault nonce (atomic counter + pid)
- *(tui)* sweep remaining refs to the query operator alphabet (virtual entry, CLI/MCP help, docs)
- rustfmt SearchList refactor
- *(tui)* retire FileListComponent — list engine absorbed by SearchList
- *(tui)* sidebar hosts SearchList (streamed source + Filter::Fuzzy)
- *(tui)* Query panel hosts SearchList; expand/preview compose on top; drop BacklinksLoaded
- *(tui)* saved searches modal hosts SearchList (Filter::Rank + leading_row)
- *(tui)* note browser hosts SearchList; providers are RowSources
- rustfmt across saved-searches feature files
- *(tui)* regression tests for {note}-gated query-panel refresh on navigation
- cargo fmt for note-modify/backup code
- *(mcp)* cover overwrite/replace/delete tools
- Merge pull request #100 from nico2sh/feat/editor-bq-code-styling
- *(editor)* simplify tab-width, code-box rebuild, indented-blank trim
- *(editor)* fenced code text uses fg, matching indented code
- *(editor)* dedup + single-source the blockquote/code-block helpers
- *(editor)* cargo fmt blockquote + code-box changes

## [0.11.3](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.11.2...kimun-notes-v0.11.3) - 2026-05-29

### Fixed

- *(editor)* recompute spliced region's reset_boundaries
- *(editor)* drop slice sentinels when merging reset_boundaries
- *(editor)* wrap on grapheme-cluster boundaries by display width
- *(editor)* run incremental-splice verify in release for non-provable tiers
- *(editor)* guard async-parse placeholder + redraw on first open
- *(editor)* clear last_splice_path on full-rebuild + cleanup post-soak debt
- *(editor)* narrow §3.0 to ListMarker + lazy_depth==1 after 100k soak
- *(editor)* abort the autosave handle on try_save timeout
- *(editor)* empty-stack undo/redo/delete is a true no-op
- *(editor)* text_revision starts at 1 and skips 0 on wraparound
- *(editor)* drop dead cursor_code_block field + obsolete test
- *(editor)* guard parsed_cache + visual_lines on stale cursor
- *(editor)* cap try_save awaits at 5s to prevent quit hang
- *(main-loop)* drain-break uses screen_generation, not ScreenKind
- *(editor)* only drop autosave_task on completion when it's finished
- *(editor)* mark_saved_at_revision no-ops on stale completion
- *(editor)* nvim path bumps text_revision so autosave loses no edits
- *(event-handler)* try_next panics on channel disconnect
- *(editor)* nvim path bumps cursor counter, not text_revision
- *(main-loop)* break event drain when screen identity changes
- *(editor)* autosave completion uses revision, not text equality
- *(autocomplete)* abort in-flight query on close + drop
- *(editor)* clear dirty marker on set_text no-op reload
- *(editor)* only bump text_revision when buffer truly changes
- *(editor)* serialize autosave + recover from panicked tasks
- *(editor)* don't clear Nvim dirty flag on divergent mark_saved
- *(editor)* render every fenced code block with code-block style
- *(editor)* split fence cache into text-keyed list + cursor lookup
- *(editor)* track is_dirty against text_revision, not edit_generation

### Other

- *(autocomplete)* cargo fmt lazy-zone changes
- *(autocomplete)* compute exclusion zones lazily
- *(editor)* collapse nested ifs into let-chains (clippy)
- *(editor)* cargo fmt parse_state accessor call sites
- *(editor)* expose last_parse_was_incremental via accessor
- *(editor)* assert reset_boundary Blank invariant in splice
- *(editor)* shrink MarkdownEditorView interface
- *(editor)* model parse cache as ParseState enum
- *(editor)* drop write-only widener telemetry counters
- *(editor)* consolidate block-opener heuristics into one classifier
- *(editor)* linear-merge reset_boundaries on splice instead of re-sort
- *(editor)* collapse widener to two tiers, drop IntraConstruct
- cargo fmt
- *(editor)* demote IntraConstruct verify to debug+env-only (PR 3)
- *(editor)* three-tier widener + lazy-guard relax (PR 2 of 2)
- *(editor)* intra_construct_boundaries field + tracking (PR 1 of 2)
- *(editor)* ship parse-reset-boundaries-v2 hybrid widener
- fix clippy warnings
- cargo fmt
- *(editor)* typing-path overhaul — review fixes, async parse, snapshot, task slot
- tui benches
- *(editor)* fast-path bail in sync_autocomplete
- *(editor)* full-cycle bench for view.update + Clone on MarkdownEditorView
- *(editor)* incremental WordWrapLayout in Gate 2
- *(editor)* add WordWrapLayout::splice_range for damage-based wrap
- *(editor)* incremental rendered_cache rebuild on text changes
- *(editor)* use iter_batched for incremental bench
- *(editor)* criterion benches for parse + wrap
- *(editor)* structural-marker fallback + proptest harness
- *(editor)* explicit tests for G1 (nested list), G3 (hashtag in fence), G8 (empty/1-line)
- *(editor)* lock in correctness for structural-edit shapes
- *(editor)* debug-only correctness assertion for incremental parses
- *(editor)* wire try_incremental_parse into Gate 1
- *(editor)* store ParsedBuffer in view; derive fence_ranges from kinds
- *(editor)* derive fence ranges from LineConstructKind
- *(editor)* fix widen_up over-pull across blank-separated lists
- *(editor)* add widen_to_safe with cap-aware widening
- *(editor)* tighten compute_damage_range fast path to O(window)
- *(editor)* add compute_damage_range with cursor-row hint
- *(editor)* harden ParsedBuffer::splice invariants + tests
- *(editor)* add ParsedBuffer::parse_range and splice
- *(editor)* tidy ParsedBuffer::parse kinds-population
- *(editor)* populate LineConstructKind during ParsedBuffer::parse
- *(editor)* convert ParsedBuffer to a struct with lines + kinds fields
- *(editor)* scaffold parse_incremental module
- close the three remaining low-priority coverage gaps
- *(editor)* pin NoOp shortcut + nonzero initial text_revision
- *(editor)* document the mark_saved vs mark_saved_at_revision asymmetry
- *(event-handler)* try_next panic message names the right sender
- *(autocomplete)* tighten DEFAULT_DEBOUNCE comment
- *(editor)* document NvimBackend::set_text TOCTOU contract
- *(autocomplete)* skip cache write on revision==0 sentinel
- *(autocomplete)* cache buffer text alongside exclusion zones
- *(autocomplete)* cache exclusion zones per buffer revision
- *(main-loop)* coalesce queued events between draws
- *(autocomplete)* debounce refinement queries by 80ms
- *(editor)* slice-bounded grapheme walk in render_with
- *(editor)* gate view caches on text_revision, not edit_generation
- *(editor)* avoid per-keystroke buffer snapshots
- *(editor)* make periodic autosave non-blocking
- *(editor)* cache is_dirty via saved_generation

## [0.11.2](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.11.1...kimun-notes-v0.11.2) - 2026-05-26

### Fixed

- added benches, ignore hashtags with double ##

## [0.11.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.11.0...kimun-notes-v0.11.1) - 2026-05-25

### Added

- *(autocomplete)* wire hashtag popup into search box
- *(autocomplete)* wire wikilink + hashtag popup into editor
- *(autocomplete)* host trait + controller wiring
- *(autocomplete)* popup state machine, key handling, ratatui widget
- *(autocomplete)* trigger detection + core exclusion-zone helper

### Fixed

- *(autocomplete)* batch 4 — round-3 low-severity cleanup
- *(autocomplete)* batch 3 — popup hardening + wikilink in code
- *(autocomplete)* batch 2 — host integration + focus
- *(autocomplete)* batch 1 — controller behavior + redraw + cancellation
- *(autocomplete)* activate after nvim → textarea fallback
- *(autocomplete)* disable exclusion-zone check in search box
- *(autocomplete)* tight clamp + fresh anchor at render time
- *(autocomplete)* split sync (on edit) from refresh-if-open (on move)
- *(autocomplete)* close popup when find bar opens
- *(autocomplete)* empty popup is not interactive
- *(autocomplete)* consume stale wikilink target on accept
- *(autocomplete)* disable column-0 header rule in search box
- *(autocomplete)* detect text edits by buffer length, not edit_generation
- *(autocomplete)* only open on text edit, dismiss on note open

### Other

- collapse nested ifs to fix clippy warnings
- cargo fmt --all
- *(autocomplete)* collapse nested ifs, drop dead code, use saturating_sub
- exclusions now use the prefix - before the operators in search

## [0.11.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.10.0...kimun-notes-v0.11.0) - 2026-05-25

### Added

- *(cli)* add `kimun labels` command to list vault labels with note counts
- *(tui/editor)* follow-link on #label opens search modal pre-filled
- *(tui/note_browser)* accept pre-filled initial query on open
- *(tui/editor)* highlight #hashtag spans as Label elements

### Fixed

- *(cli/metadata)* lowercase frontmatter tags for case parity with body labels
- *(cli/metadata)* delegate hashtag extraction to core for parity with index
- *(core)* symmetric word-boundary check + sync spec/MCP docs with extraction rules
- *(tui/editor)* delegate label detection to core, skip labels inside links/code/fences, widen elem_index to u16
- *(tui/note_browser)* single schedule_load in with_initial_query, eliminating empty-load race
- bad shortcuts config don't break config

### Other

- cargo fmt --all
- tasks in readme
- *(mcp)* include [[wikilink]] in search_notes hashtag-exclusion list
- *(mcp)* mention #label / lb:label syntax in search_notes tool description

## [0.10.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.9.0...kimun-notes-v0.10.0) - 2026-05-18

### Added

- text find

### Other

- Merge pull request #87 from nico2sh/new_ta
- simplify
- format
- refactor
- updated textarea

## [0.9.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.8.0...kimun-notes-v0.9.0) - 2026-05-09

### Added

- *(themes)* add ANSI dark and light built-in themes

### Fixed

- reset on panel
- mapping of ansi colors to ratatui's

### Other

- Merge pull request #77 from MGross21/feat/ansi-colors
- *(themes)* simplify ANSI theme — built-in only, not a color format
- Merge remote-tracking branch 'origin' into feat/ansi-colors

## [0.8.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.7.3...kimun-notes-v0.8.0) - 2026-05-05

### Added

- *(tui)* omit last_paths from config writes
- *(tui)* v2->v3 migration moves DB and extracts history
- *(tui)* place SQLite cache in config dir per workspace
- *(tui)* add per-workspace history file module
- *(tui)* validate workspace name on add_workspace
- *(tui)* add cache_dir and history_dir to AppSettings
- *(core)* NoteVault::new accepts VaultConfig

### Fixed

- *(tui)* workspace rename/remove relocate cache and history files
- *(tui)* wire cache_path_for through every NoteVault::new
- *(tui)* lowercase workspace names + back up config before v3 migration
- *(tui)* clean up tmp file on history write failure
- better chunk separator and other refactors
- fixed sidebar focus on click

### Other

- cargo fmt
- gitignore *.kimuncache and untrack existing ones
- updated the example config
- *(tui)* extract path-extension constants and join helper
- *(tui)* polish history + migration internals
- cargo fmt + clippy fix in app.rs vault construction
- *(tui)* route add_path_history through history file
- align all config filename references with actual written filename
- small refactor

## [0.7.3](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.7.2...kimun-notes-v0.7.3) - 2026-04-21

### Added

- use ParsedBuffer in view; delete detect_list_marker
- add ParsedBuffer::parse for whole-buffer markdown parsing

### Fixed

- detect list marker by scanning from col 0

### Other

- fix pre-existing clippy 1.95 lints
- collapse match guards in ParsedBuffer::parse
- cargo fmt
- explain line_starts sentinel intent
- extract shared list_marker_len helper
- pin setext heading and multi-line blockquote behaviour
- read list_sigil_end from ParsedLine instead of re-detecting
- add list_sigil_end field to ParsedLine
- add nested list rendering tests (currently failing)

## [0.7.2](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.7.1...kimun-notes-v0.7.2) - 2026-04-11

### Other

- cleanup release flow

## [0.7.1](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.7.0...kimun-notes-v0.7.1) - 2026-04-11

### Added

- version cli

### Other

- Merge pull request #69 from nico2sh/docs

## [0.7.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.6.0...kimun-notes-v0.7.0) - 2026-04-11

### Added

- relative paths in config workspaces
- multiple workspaces
- *(tui)* add type-ahead directory jumping to file browser
- *(tui)* replace VaultSection with WorkspacesSection in Settings
- *(tui)* add WorkspacesSection settings component
- *(tui)* wire workspace switcher into editor and main loop
- *(tui)* add WorkspaceSwitcherModal dialog
- *(tui)* add SwitchWorkspace shortcut (F4) and WorkspaceSwitched event
- *(tui)* wire BacklinksPanel into EditorScreen with Ctrl+E toggle
- *(tui)* add BacklinksPanel rendering
- *(tui)* add BacklinksPanel input handling and expand logic
- *(tui)* add ToggleBacklinks shortcut and backlinks events
- *(tui)* add BacklinksPanel component with context extraction
- quick note
- *(mcp)* add triage_inbox prompt for organizing inbox notes
- *(mcp)* add quick_note tool
- *(tui)* wire QuickNote shortcut (Ctrl+W) to editor screen
- *(tui)* add QuickNoteModal dialog component
- *(cli)* add kimun note triage command to list inbox notes
- *(cli)* add kimun note quick command
- *(config)* add inbox_path to workspace config

### Fixed

- small refactor
- init vault on workspace switch
- efficiency

### Other

- fixed docs
- gif of the app in action
- readme features
- examples
- workspace info
- clean up SharedSettings migration, remove workarounds
- update SettingsScreen to use SharedSettings
- update EditorScreen to use SharedSettings
- introduce SharedSettings, update App, events, StartScreen, BrowseScreen
- updated readme
- fixed docs
- tags
- added more about the quick note

## [0.6.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.5.0...kimun-notes-v0.6.0) - 2026-04-09

### Added

- *(editor)* open HelpDialog on F1; consume all unbound F-keys
- *(dialogs)* add HelpDialog and ActiveDialog::Help variant
- *(keys)* add ShortcutCategory, category(), and label() to ActionShortcuts
- *(tui)* replace simplelog with tracing; add init_logging and always-on log file
- *(tui)* render vault conflict error as a styled close-only dialog
- *(tui)* handle VaultConflict — clear vault path and show settings with error
- *(tui)* emit VaultConflict on CaseConflict instead of IndexingDone
- *(tui)* wire ScreenEvent::OpenSettingsWithError in switch_screen
- *(tui)* add VaultConflict event and SettingsScreen::new_with_error
- *(tui)* add AppSettings::clear_workspace for vault conflict handling

### Fixed

- improve shortcut consistency
- *(editor)* wire SearchNotes to open the note browser
- *(logging)* remove stderr log layer that corrupted the TUI display
- *(dialogs)* mention PgUp/PgDn in help modal footer hint
- address code review findings
- *(core,tui)* detect case conflicts in recreate_index and all settings reindex paths

### Other

- refactor dialogs
- one more todo item
- *(tui)* migrate log:: calls to tracing::
- *(tui)* swap simplelog for tracing ecosystem
- *(tui)* clarify VaultConflict and new_with_error doc comments
- improve clear_workspace() test coverage
- small cleanup removing hardcoded .md reference in the tui

## [0.5.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.4.0...kimun-notes-v0.5.0) - 2026-04-05

### Added

- mcp research

### Other

- improve the mcp prompts

## [0.4.0](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.3.9...kimun-notes-v0.4.0) - 2026-04-04

### Added

- *(mcp)* add link_suggestions prompt
- *(mcp)* add weekly_review prompt
- *(mcp)* implement rename_note and move_note tools
- *(mcp)* implement get_outlinks tool
- *(mcp)* implement brainstorm prompt
- *(mcp)* implement research_note prompt
- *(mcp)* implement find_connections prompt
- *(mcp)* implement daily_review prompt
- *(mcp)* implement MCP resources (list and read)
- *(mcp)* implement get_backlinks and get_chunks tools
- *(mcp)* implement journal tool
- *(mcp)* implement search_notes and list_notes tools
- *(mcp)* implement create_note, show_note, append_note tools
- *(mcp)* scaffold KimunHandler with all tool stubs and CLI wiring

### Fixed

- save note doesn't mess with path cases, plus tests
- no sidebar refresh on note load
- *(mcp)* distinguish domain errors from I/O failures in rename_note/move_note
- *(mcp)* use VaultPath methods instead of hardcoded .md and slash trimming
- *(mcp)* address code review — remove unused import, use .values(), propagate brainstorm errors
- *(mcp)* advertise resources capability; fix portable binary path in smoke test
- *(mcp)* remove unnecessary clone, strengthen append test assertion

### Other

- update MCP docs with new tools/prompts, add MCP section to README
- *(mcp)* update smoke tests for 11 tools and 6 prompts
- *(mcp)* add prompts/list smoke test asserting all 4 prompt names
- *(mcp)* split mcp.rs into mcp/ directory, scaffold prompt infrastructure
- *(mcp)* integration smoke test for tools/list over stdio
- *(deps)* add rmcp 1.3 for MCP server
- Update README.md
- Update README.md
- Update README.md

## [0.3.9](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.3.8...kimun-notes-v0.3.9) - 2026-04-02

### Added

- emoji support, not breaking lines

### Fixed

- tabs are properly rendered in nvim mode
- redraw on terminal resize
- *(test)* drain channel before asserting CloseDialog in esc test

### Other

- readme
- gihooks
- add shareable commit-msg hook and contributing docs

## [0.3.8](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.3.7...kimun-notes-v0.3.8) - 2026-04-01

### Other

- Merge pull request #49 from nico2sh/warns

## [0.3.7](https://github.com/nico2sh/kimun/compare/kimun-notes-v0.3.6...kimun-notes-v0.3.7) - 2026-04-01

### Other

- logo
- logo
- improved docs
- Merge branch 'main' of github.com:nico2sh/notes
- badge
- Update README.md
- Update README.md
