# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.12.1](https://github.com/nico2sh/kimun/compare/kimun_core-v0.12.0...kimun_core-v0.12.1) - 2026-12-14

### Fixed

- proper rendering of tabbed sub-lists

### Other

- Added tests fixed docs
- core and editor agree on what a task is
- nested items in list and quotes
- expanded list item elements support and core rule for all markdown markers

## [0.12.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.11.1...kimun_core-v0.12.0) - 2026-12-12

### Added

- tags support hyphens and levels with slashes
- link resolution
- file swap for updates
- tables rendering

### Fixed

- the desktop marker names the install folder as the scripts write it

### Other

- Merge branch 'main' into cli-notificaiton
- small fixes on filters
- Filters are typed and ranking are identified in core
- query plan
- single module to count tags
- Merge branch 'main' into tables

## [0.11.1](https://github.com/nico2sh/kimun/compare/kimun_core-v0.11.0...kimun_core-v0.11.1) - 2026-12-08

### Added

- footnote markers show a superscript number, and one footnote model per revision
- render footnotes
- core foot model

## [0.11.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.10.0...kimun_core-v0.11.0) - 2026-12-07

### Added

- improve ask harness
- *(preferences)* set the API key and the card switch in Preferences
- OKF support in wiki
- *(core)* the add_to_list action
- *(core)* the links in a property value
- *(core)* revise and stamp actions for Ask
- lint command
- *(core)* apply an Ask action as an automated edit
- web clip capture
- wiki_configure replaces the declaration and keeps notes in place
- automatic writes protection

### Fixed

- *(ask)* keep a rename whose old path is taken, close a removed note
- *(test)* Windows and macOS portability of ingest, extract and composer tests
- *(ask)* review fixes for the Ask harness
- *(agent)* no "no card" label on notes that take no card file
- *(core)* a move that rewrites the wiki declaration keeps page cards
- *(wiki)* follow a moved target of a resource with a leading slash
- *(search)* stop flagging agreeing fused results as weak
- *(cards)* re-index the card of a note moved across the wiki border
- *(wiki)* rewrite a moved source's resource in place
- *(core)* refuse a split that does not empty the old group's folder
- guardrails for the classification
- *(core)* revise matches tab-indented nested list items
- *(core)* an append that creates a note checks its frontmatter
- *(core)* a revise reads the index bullet of a list item
- *(core)* a revise matches the text that Ask reads
- *(core)* add_to_list refuses a list with a non-scalar item instead of deleting it
- *(tui)* refuse an Ask regenerate while its actions run
- *(core)* Ask actions never create a new source
- a clip skips an indexed note whose file is gone
- consistency on normalization and other fixes
- wiki declarations
- wiki stamp gap

### Other

- cault action with target for all actions
- common effect for vault operations
- Last fixes
- Dices on the llm config
- structural follow-up after the server removal
- Failing test with cards
- [**breaking**] remove the Kimün server
- Cards lifecycle
- renaming cites or links changes the references and other fixes
- move directories from the wiki carry update the wiki definition
- rename and move notes changes source links
- OKF work, links with % encoding
- bugfixes
- better wiki query
- publish the design records in design/
- *(core)* shared frontmatter check, property update and link spans
- *(core)* add_to_list gives a note without a block a TOML block
- Fix dialogs for broken wiki.toml
- use page2md

## [0.10.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.9.1...kimun_core-v0.10.0) - 2026-11-26

### Added

- better skill installer
- date ranges and semantic search on mcp and skill

### Fixed

- properties with accents

## [0.9.1](https://github.com/nico2sh/kimun/compare/kimun_core-v0.9.0...kimun_core-v0.9.1) - 2026-11-25

### Added

- *(core)* location rules for the folder chooser
- *(core)* the image cache
- *(core)* find remote image embeds
- *(core)* image embed detection and closest-file resolution

### Fixed

- home tilde fix
- *(core)* keep the temporary file of a running save when the image cache is cleared
- *(gui)* fail a remote image over 64 megapixels before it is saved or decoded
- *(core)* eviction keeps the temp files of saves in flight
- small systemtime panic
- *(core)* name the lock in poisoned-mutex panics

### Other

- *(core)* one line walker for image embeds
- one AllowedHosts rule for the settings, the store and redirects
- cheaper bare-name image lookup, test-only reserve setter
- config and results
- vault browse and search
- entry moves and deltes in its own file
- attachments extracted in core
- *(core)* move note edits and journal out of lib.rs
- *(core)* split lib.rs tests, properties, saved searches, pins

## [0.9.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.8.0...kimun_core-v0.9.0) - 2026-11-23

### Added

- read only view
- call when schma version is out of date
- facet view clarity, context-aware counts, undo, plain click
- multiple notes (collection) faceted view
- visual selection of facets in note
- facets from notes

### Fixed

- fixes
- fixes
- keep nested list and indented code shape in facet chunks
- test failing extraction snapshot

### Other

- removed unused dependencies
- updated dependencies and honor reduce motion setting
- pin note is in core now
- Merge remote-tracking branch 'origin/main' into facet-core-slice-1
- base, common rendering of the frontmatter

## [0.8.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.7.1...kimun_core-v0.8.0) - 2026-11-18

### Fixed

- better layout
- small bugs on notes ending with double extension

### Other

- Address review: builder completeness, raw order, shared helpers
- query builder model: rows over SearchTerms
- Address review: exact unparsed text, one quoting and order writer
- 'current open note' label and property key source
- SearchTerms::to_query_string and unparsed tokens
- Fix review findings: case-insensitive note extension, .md in directory names, clearer create errors
- Core and shared logic for creating a note or directory from typed input

## [0.7.1](https://github.com/nico2sh/kimun/compare/kimun_core-v0.7.0...kimun_core-v0.7.1) - 2026-11-12

### Added

- *(core)* count notes per child directory

### Other

- *(core)* make the LIKE wildcard test discriminating

## [0.7.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.6.0...kimun_core-v0.7.0) - 2026-11-09

### Added

- onboard
- properties

### Fixed

- protect from deadlocks
- changed unwrap() to or_else variants with a poison error

### Other

- pickers logic

## [0.6.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.5.2...kimun_core-v0.6.0) - 2026-10-08

### Added

- dialog for sort by property, dialog for property editing
- search by property dates, the dates are stored in UTC, so if you put an offset, keep in mind it may drift from your original date
- property searches ignore accents
- mcp and skill now are aware of the properties
- check for properties present in queries
- frontmatter properties

### Fixed

- possible crash
- distinct markdown and wikilinks
- multiline links
- better renaming
- long wikilink lines perfoermance
- removed workarounds for parsing wikilinks
- possible crash from pulldown cmark
- image links with spaces fixed
- accept links with spaces with the new parser
- inner html is ignored for md links and wikilinks
- empty wikilinks render
- regressions
- regressions on the note walker
- changed parsing for a note walked, more efficient
- issues with same name headings
- heading consistency
- outline jumps to the right header when more than one header has the same name
- properly outline headings
- search with no terms and sort, displays recents
- better duplicate property errors
- keys with no values are accepted
- proper date sorting on properties
- properties keep key casing, BOM files, and inline comments
- tags always a list
- accept blank key properties
- search properties with quotes

### Other

- cleanup comments
- tighten property key helpers; fix folded-key index collisions
- property searches ignore case, including multibyte text

## [0.5.2](https://github.com/nico2sh/kimun/compare/kimun_core-v0.5.1...kimun_core-v0.5.2) - 2026-10-02

### Other

- fix doc

## [0.5.1](https://github.com/nico2sh/kimun/compare/kimun_core-v0.5.0...kimun_core-v0.5.1) - 2026-09-18

### Fixed

- comments correctness

## [0.5.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.4.1...kimun_core-v0.5.0) - 2026-09-13

### Added

- *(core)* rename/delete keep pinned notes in step
- *(core)* NoteVault pinned-note API
- *(core)* pinned-notes storage and list rules

### Fixed

- atomic write on pinned notes
- *(core,tui)* enforce pin cap on read, note-only pins, drop redundant close
- *(core)* cover pinned-note no-ops and fix test-filter visibility
- *(core)* canonicalize pinned-note paths at every module boundary

### Other

- Merge pull request #190 from nico2sh/pinned-notes
- unlink the private canonical() reference in pinned_notes
- cargo fmt across the pinned-notes work

## [0.4.1](https://github.com/nico2sh/kimun/compare/kimun_core-v0.4.0...kimun_core-v0.4.1) - 2026-09-10

### Fixed

- bugs on streaming notes
- yank on dedent
- correctness

### Other

- clippy
- note lock on remname
- streaming file reading
- improve the search index

## [0.4.0](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.32...kimun_core-v0.4.0) - 2026-08-08

### Changed

- **BREAKING**: re-release of the 0.2.32 API under a correct semver version. 0.2.32
  changed `VaultConfig::new` to take a `SystemPath`, and removed `ensure_dir_exists`
  and `VaultConfig::with_db_path`, but shipped as a patch bump. Any 0.2.x consumer
  with a caret requirement resolved onto it and stopped compiling. 0.2.32 is yanked;
  use 0.4.0. (0.3.x is skipped: 0.3.1 was published and yanked earlier.)

## [0.2.32](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.31...kimun_core-v0.2.32) - 2026-08-08

### Added

- *(system)* name the process holding a locked file

### Fixed

- small regression
- bugs
- cap the file-lock wait at 3s, not 60s
- measure the file-lock wait instead of guessing its ceiling
- raise the Windows file-lock wait to ~9s
- wait out Windows file locks, unique test vault dirs
- host-absolute paths in Windows-failing tests
- small bugs
- linux build in ci
- leftover bugs
- winidows issues
- winidows path resolution tests
- tests
- expand path tests
- save a llm ask with a proper file name

### Other

- moved utilities functions
- indeexfile
- use system module for file operations
- index as an artifact
- one single lpace for filesystem operations

## [0.2.31](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.30...kimun_core-v0.2.31) - 2026-08-02

### Fixed

- folded client and ropetext into tui

### Other

- removed reference documents

## [0.2.30](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.29...kimun_core-v0.2.30) - 2026-08-01

### Fixed

- fmt
- position panic
- line breaks are not changed on save

## [0.2.29](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.28...kimun_core-v0.2.29) - 2026-07-20

### Added

- *(ask)* add note_name_from_title core helper and ask::save module

### Fixed

- *(core,tui)* move Ask source-reader heading fallback into core scan

### Other

- apply the five confirmed review findings
- *(core)* split nfs mod.rs into vault_path and backup
- *(ask)* cleanup batch — dedupe, derive, test gaps

## [0.2.28](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.27...kimun_core-v0.2.28) - 2026-07-15

### Added

- sqlite vector store
- webserver ui
- embedding server
- events on store and delete notes that can be subscribed on

### Fixed

- bug hunt

### Other

- hardening the server
- clippy
- clippy

## [0.2.27](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.26...kimun_core-v0.2.27) - 2026-06-18

### Added

- attachments are a first class file in the browser now

### Fixed

- removed duplication

### Other

- updated core readme

## [0.2.26](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.25...kimun_core-v0.2.26) - 2026-06-17

### Fixed

- better error messages in cli

### Other

- fmt
- consolidate error messages from mcp and skills/cli

## [0.2.25](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.24...kimun_core-v0.2.25) - 2026-06-16

### Other

- update Cargo.toml dependencies

## [0.2.24](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.23...kimun_core-v0.2.24) - 2026-06-16

### Other

- update Cargo.toml dependencies

## [0.2.23](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.22...kimun_core-v0.2.23) - 2026-06-15

### Other

- update Cargo.toml dependencies

## [0.2.22](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.21...kimun_core-v0.2.22) - 2026-06-14

### Other

- update Cargo.toml dependencies

## [0.2.21](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.20...kimun_core-v0.2.21) - 2026-06-13

### Other

- update Cargo.toml dependencies

## [0.2.20](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.19...kimun_core-v0.2.20) - 2026-06-11

### Other

- update Cargo.toml dependencies

## [0.2.19](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.18...kimun_core-v0.2.19) - 2026-06-10

### Fixed

- upgrade dependencies

## [0.2.18](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.17...kimun_core-v0.2.18) - 2026-06-09

### Fixed

- new note refreshes browse sidebar

### Other

- cargo fmt

## [0.2.17](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.16...kimun_core-v0.2.17) - 2026-06-08

### Added

- command palette

### Other

- cargo fmt

## [0.2.16](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.15...kimun_core-v0.2.16) - 2026-06-04

### Other

- update Cargo.toml dependencies

## [0.2.15](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.14...kimun_core-v0.2.15) - 2026-06-04

### Fixed

- fmt
- code review
- proper {} relacement
- consistency
- fmt and clippy
- code review 2
- code review

### Other

- docs references in code
- drop ADR references from rustdoc
- refresh core README against current API
- document all public items in core (28% → 100% coverage)
- fix unresolved intra-doc links in core
- improve rewrite link pipeline
- NoteDetails revamp
- refactor the db layer

## [0.2.14](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.13...kimun_core-v0.2.14) - 2026-06-03

### Added

- *(core)* saved-search prefix suggestion lookup
- *(tui)* query panel sort via query rewrite; drop sort override
- *(core)* add with_order_directive query rewrite helper
- *(core)* wildcard (*) support for the / path operator
- *(core)* wildcard (*) support for the = / name: filename operator
- *(core)* query operator alphabet + forward-links filter
- expose SearchTerms; generalise context preview to query-needle highlighting
- *(core)* NoteVault saved-search list/save/delete/rename API
- *(core)* SavedSearch model + .kimun/saved-searches.toml read/write
- *(core)* add FSError::SerializationError for saved-search (de)serialization
- --preview / preview dry-run for note replace
- regex support for note replace
- *(mcp)* add overwrite_note/replace_in_note/delete_note tools
- *(core)* note overwrite/replace/delete with automated-edit backups
- *(core)* add link query operator (>/lk:) and search optimizations

### Fixed

- clippy
- expand spaces on notes placeholder
- resolve relative path on note check
- *(tui)* correct sort defaults, query ordering, saved-search title, render cost
- code-review low — forward-link highlight, dedup link normalization, trigger scan, prefix-table tests
- code-review high+medium — stale CLI docs/skill alphabet, popup operator sigil, forward-link indexes
- close review holes — rename locking, atomic append, fail-closed backup, MCP polish
- *(core)* serialize per-note writes to prevent lost updates
- *(core)* atomic backups, once-daily purge, backups via shared vault
- *(core)* back up rename/move backlink victims; harden index exclusion

### Other

- *(tui)* tidy sort dialog plumbing (review items 5-8)
- cargo fmt
- *(core)* derive both order prefixes from ORDER_LETTER; test multi-directive strip
- rustfmt across saved-searches feature files
- cargo fmt for note-modify/backup code

### Added

- *(core)* link query operator `>` / `lk:` (and exclusion `->` / `-lk:`) to filter notes by the notes they link to (backlinks); matches by note name with optional extension, path disambiguation, and `*` wildcards
- *(core)* indexed `dest_name` column on the `links` table so the link filter matches by name with an index lookup instead of a full-table scan; bumps the cache version (existing vaults reindex on next launch)

### Fixed

- *(core)* search: multiple same-type filename/path filters (`@a @b`, `/x /y`) now AND together like the other operators and the documented precedence, instead of OR-ing
- *(core)* search: combining a section filter with a section exclusion (`<work -<draft`) no longer returns zero results — breadcrumb exclusions now use a robust `NOT IN` subquery instead of an unreliable in-MATCH negation

## [0.2.13](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.12...kimun_core-v0.2.13) - 2026-05-29

### Fixed

- *(core)* ExclusionZones contains* guards out-of-range offsets

### Other

- *(autocomplete)* cache exclusion zones per buffer revision

## [0.2.12](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.11...kimun_core-v0.2.12) - 2026-05-26

### Fixed

- *(indexing)* suppress hashtag extraction inside images + wikilink display text
- added benches, ignore hashtags with double ##

### Other

- cargo fmt
- *(indexing)* single-walk get_chunks_and_links — 39-57% faster

## [0.2.11](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.10...kimun_core-v0.2.11) - 2026-05-25

### Added

- *(autocomplete)* trigger detection + core exclusion-zone helper
- *(core)* add prefix-search APIs for note/tag autocomplete

### Fixed

- *(autocomplete)* batch 3 — popup hardening + wikilink in code

### Other

- cargo fmt --all
- exclusions now use the prefix - before the operators in search

## [0.2.10](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.9...kimun_core-v0.2.10) - 2026-05-25

### Added

- *(cli)* add `kimun labels` command to list vault labels with note counts
- *(core/db)* label-join in search SQL with INTERSECT semantics
- *(core/search)* parse #label and lb:label query syntax
- *(core)* NoteVault::list_labels and NoteVault::notes_with_label
- *(core/db)* persist hashtag labels via NoteBatch and delete on note removal
- *(core/note)* exclude code spans from hashtag extraction
- *(core/note)* add code_char_ranges helper for hashtag exclusion
- *(core/db)* add labels table and bump schema to 0.6

### Fixed

- *(cli/metadata)* delegate hashtag extraction to core for parity with index
- *(core/note)* skip hashtag extraction inside wikilinks + document all exclusion zones
- *(core)* symmetric word-boundary check + sync spec/MCP docs with extraction rules
- *(core)* Unicode-aware label word boundary + cover bare-label-prefix test gap
- *(core/search)* drop empty terms in from_query_string to prevent FTS4 empty-phrase error
- *(core/db)* sanitize FTS4 metacharacters in user-supplied search terms
- *(core)* CRLF frontmatter detection + ESCAPE on filename LIKE search
- *(core)* extend LIKE escape to all path queries, skip frontmatter hashtags, cap query input
- *(core/search)* dedupe labels and excluded_labels in from_query_string
- *(tui/editor)* delegate label detection to core, skip labels inside links/code/fences, widen elem_index to u16
- *(core/db)* escape LIKE patterns, drop redundant index, narrow ON CONFLICT, refactor NOTE_COLUMNS
- *(core/note)* skip hashtag extraction inside links, HTML, and after label chars
- *(core/db)* keep labels in sync on rename/delete operations
- *(core/db)* use slice::from_ref for clippy::cloned_ref_to_slice_refs

### Other

- cargo fmt --all

## [0.2.9](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.8...kimun_core-v0.2.9) - 2026-05-18

### Other

- update Cargo.toml dependencies

## [0.2.8](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.7...kimun_core-v0.2.8) - 2026-05-09

### Added

- paste images

### Other

- better url detection

## [0.2.7](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.6...kimun_core-v0.2.7) - 2026-05-05

### Added

- *(core)* NoteVault::new accepts VaultConfig
- *(core)* introduce VaultConfig builder
- *(core)* add validate_filename for workspace-name checks

### Fixed

- better chunk separator and other refactors

### Other

- *(core)* update README for VaultConfig API
- cargo fmt + clippy fix in app.rs vault construction
- *(core)* VaultDB::new takes an explicit db_path
- *(core)* extract nfs filename rules to shared module
- db version bump
- format

## [0.2.6](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.5...kimun_core-v0.2.6) - 2026-04-11

### Other

- cleanup release flow

## [0.2.5](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.4...kimun_core-v0.2.5) - 2026-04-11

### Added

- *(core)* add quick_note method to NoteVault

### Fixed

- efficiency

### Other

- cleanup and hide pub functions
- cleanup and hide pub functions

## [0.2.4](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.3...kimun_core-v0.2.4) - 2026-04-09

### Added

- *(core)* add app_log_dir() returning platform-specific log directory
- *(core)* add app_log_dir() returning platform-specific log directory
- *(core)* reject control chars, Windows reserved names, trailing dots/spaces in vault paths
- *(core)* reject vault on case-insensitive path conflicts

### Fixed

- *(core)* skip case-duplicate assertions on case-insensitive filesystems
- *(core)* append app dir name to Windows fallback path in app_log_dir
- address code review findings
- *(core,tui)* detect case conflicts in recreate_index and all settings reindex paths

### Other

- refactor dialogs
- small cleanup removing hardcoded .md reference in the tui

## [0.2.3](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.2...kimun_core-v0.2.3) - 2026-04-04

### Fixed

- save note doesn't mess with path cases, plus tests
- no sidebar refresh on note load
- resolve case insensitive paths

### Other

- core readme
- comment on render
- *(core)* get_markdown_and_links takes &VaultPath instead of &NoteDetails

## [0.2.2](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.1...kimun_core-v0.2.2) - 2026-04-01

### Other

- Merge pull request #49 from nico2sh/warns

## [0.2.1](https://github.com/nico2sh/kimun/compare/kimun_core-v0.2.0...kimun_core-v0.2.1) - 2026-04-01

### Other

- homebrew
