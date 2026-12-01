# FIND rows without a file read per hit — context from the index (core + TUI logic + TUI FIND panel)

Spec of record: this plan + the ADR it asks for (design/adr/0052, §9). Read first: tui/src/logic/query/find.rs
(`BacklinkEntry` ~35-44, `load_query` ~95-115, `load_query_page` ~136-176, `split_paragraphs` ~247-266,
`extract_context_multi` ~270-282), tui/src/logic/query/emphasis.rs (`emphasis_needles` ~8-27),
tui/src/components/query_panel.rs (preview reads `full_text` ~786-790 and ~879-883),
tui/src/components/note_browser/mod.rs (selected-note preview loader `schedule_preview`/`poll_preview` ~280-310),
core/src/note/walk.rs (`into_chunks` ~1277, `TextLine` ~1465-1500, `TextLines::push` ~1553-1642,
`parse_tag`/`parse_tag_end` ~1674-1778, `chunks_from_text_lines` ~1782-1823), core/src/index/mod.rs (`VERSION`
~156, `NOTE_PATH_TABLES` ~161, `search` ~499, `get_notes_sections` ~672-712, `notesContent` ~1033-1041,
`SEARCH_BASE_SQL` ~1161, `add_fts_field_query` ~1229-1270, `save_note` ~2063, `SQLITE_PARAM_BUDGET` ~2091,
`upsert_notes_batched` ~2200, `NoteBatch` ~2221-2338, `ChunkRow` ~2440, `fts4_quote` ~2554), core/src/lib.rs
(`get_note_text` ~522, `get_note_chunks` ~538, `search_notes` ~548), CONTEXT.md "Query panel" / "Preview pane"
(~231-236), design/plans/2026-11-04-gui-m7b-g5-find-tags.md (G5, in flight).

Goal: building a FIND row (title, filename, context paragraph) costs DB work only — zero file reads per hit. The
preview (TUI and GUI) reads only the SELECTED note. Rules: core owns FS/DB and path handling (CLAUDE.md), `VaultPath`
in the public API (never `PathBuf`), no `.md` / `/` literals, `tui/src/logic` stays toolkit-free
(check-logic-layer.sh). TUI rows stay byte-identical unless a decision in §10 says otherwise.

**Headline finding: the chunks cannot reproduce today's context paragraph.** Chunk text is a *rendered,
accent-folded, blank-line-free* view of a heading section; paragraph boundaries are gone, and the `#` of every
hashtag (the most common FIND query, `#tag`) is gone. So "derive the paragraph from the chunks" means visibly
different rows (option A). The recommended path (option B) stores each note's raw text, as indexed, in one plain
table next to the chunks and runs the unchanged `extract_context_multi` on it: identical rows, one batched SELECT,
no file reads. The user decides (Q1).

## 1. What a chunk is (evidence)

Producer: `NoteWalk::into_chunks` (walk.rs ~1277) = `chunks_from_text_lines(lines)` + one frontmatter chunk.
Storage: `notesContent` FTS4 (index ~1034, columns `path, breadcrumb, text`, no `tokenize=` → the `simple`
tokenizer: ASCII-only case folding, non-ASCII bytes are token characters), one row per chunk, inserted by
`ChunkRow` (~2440) inside `NoteBatch::flush` (~2326) in the note's write transaction.

| Question | Answer | Evidence |
|---|---|---|
| Split rule | One chunk per heading section: a `Header` line closes the running chunk and starts a new one; text before the first heading is a chunk with an empty breadcrumb | walk.rs ~1789-1803, ~1812-1820 |
| Breadcrumb | The heading stack joined with `BREADCRUMB_SEP`, deeper-or-equal levels popped (`retain(lvl < level)`) | ~1801-1802, `join_breadcrumb` ~1825 |
| Heading text in `text`? | No — a heading lives only in the breadcrumb | `Header` never reaches `current_content` (~1789) |
| Size limit | None — a section of any length is one chunk | ~1782-1823 (no cap) |
| Empty sections | Dropped (`content.trim().is_empty()`), so a heading with no body has no row | ~1793, ~1814 |
| Blank lines / paragraphs | `TextLine::Empty` is skipped; a SoftBreak is an `Empty` line (~1624), a HardBreak two (~1627), a paragraph start/end one (~1725, ~1765), a rule one (~1631). Lines are joined by a single `\n`, so **paragraph separators and in-paragraph line breaks are indistinguishable** | ~1805, ~1791 |
| Accents | `remove_diacritics` on the whole chunk text (`ñandú` → `nandu`, `Café` → `Cafe`) | ~1792, ~1813; diacritics.rs |
| Markup | Rendered: emphasis markers dropped; link/image → their text only (destination dropped); wikilink → display text (`[[a\|alias]]` → `alias`); hashtag loses `#` (`#ok` → `ok`, test ~2007, ~3400); inline HTML kept except in headings (~1594-1606); block quotes lose `>`; list items re-rendered as `"    "*level + "* " + text` with wrapped lines joined by spaces (`to_text` ~1488-1500); task markers as `true`/`false` (~1634) | walk.rs as cited |
| Code blocks | Included, re-fenced as `` ```lang `` … `` ``` ``, body trimmed; indented code becomes fenced; an unclosed fence drops its first line (test ~1876) | ~1695-1703, ~1742-1747 |
| Frontmatter | One extra chunk, breadcrumb `"FrontMatter"`, raw (NOT accent-folded) block text, pushed LAST although it is first in the file | `into_chunks` ~1279-1284 |
| Whole note covered? | Every body line contributes, but transformed (above); heading texts only as breadcrumbs; blank lines, link targets, `#`s, `>`/list markers as written are not recoverable | — |
| Order on read | FTS4 rowid = insertion order; `get_notes_sections` has no `ORDER BY` (relies on it) | index ~682-694 |
| Read cost | FTS4 indexes only `docid` and `MATCH`: `WHERE path = ?` / `path IN (…)` is a full scan of every chunk of the vault, per statement | index ~682 (same for `get_note_chunks`, lib ~538) |

## 2. Can chunk text give `extract_context_multi`'s paragraph? No — divergences

`extract_context_multi` (find.rs ~270): split the raw file on blank lines (`split_paragraphs`, lines via
`str::lines`, joined with `\n`), return the first paragraph whose Unicode-lowercase contains any non-empty needle,
else the first non-blank raw line. Needles (`emphasis_needles`, emphasis.rs ~8-27): lowercase free-text `terms`
(a quoted phrase is one needle with its spaces), every label as `#label`, every `<`/`lk:` link target and every
`>`/`fwd:` target, dropping anything with `{`; NOT needles: `-negated` terms, `prop:`/`%key`, path/filename
filters, breadcrumb terms, dates.

Divergences of a chunk-derived context (each one would be visible in the row):

1. **Paragraph unit lost** — no blank lines in chunk text (§1). Best possible unit: the matching *line* plus
   neighbours, or the whole section (unbounded). Never the paragraph as written.
2. **Hashtags** — needle `#todo` can never match chunk text (`#` stripped) → every `#tag` query falls back. Would
   need the needle rewritten to `todo`, which then also matches the plain word.
3. **Links** — `<dup` needle `dup`: `[[dup|Alias]]` renders `Alias`, `[t](dup.md)` renders `t` → no match where the
   raw paragraph matches today. `{note}`-resolved backlinks (the default FIND query) are the worst case.
4. **Accents** — row text shown accent-stripped (`nandu`); a needle `ñandú` never matches folded text; conversely a
   needle `nandu` matches the chunk but not the raw `Ñandú` (today's row falls back). Both directions differ.
5. **Rendered text shown** — `**bold**` → `bold`, list markers normalised to `*`, link URLs gone, `true`/`false`
   task markers, code re-fenced.
6. **Headings** — today a heading line is part of a paragraph when no blank line separates it (`para\n# H\nmore`
   is ONE paragraph) and the fallback "first non-blank line" is often `# Title`; in chunks headings exist only as
   breadcrumbs, and a heading with an empty body has no chunk at all.
7. **Frontmatter** — today the fallback first line of a note with frontmatter is `---` and a needle in the YAML
   returns the YAML block as the paragraph; the frontmatter chunk is raw but sits last (order must be re-sorted).
8. **Chunk boundaries vs paragraphs** — a raw paragraph that spans a heading (no blank line) is split across two
   chunks.
9. **Old indexes** — anything indexed under an older `VERSION` is rebuilt (the bump is a clean reindex,
   index ~336-353), so "indexed before a chunking change" cannot persist past a version bump; a chunker change
   WITHOUT a bump would silently change rows.
10. **Staleness** — any index-sourced context shows the text as last indexed, not as on disk (§4). Common to A and B.
11. **Path-only matches** — FTS `MATCH` is whole-row, the `path` column included (`add_fts_field_query` ~1245 on
    table `notesContent`), so a term can match only the path; both today and with any option the row then falls
    back. Unchanged.
12. **Substring vs token** — FTS matches tokens, the needle is a substring (`wid` hits no note through FTS but a
    `widget` paragraph would be chosen by the needle). Unchanged by either option.

Making a chunk-derived context identical is not possible without storing more than chunks hold (blank lines, raw
markup, accents, `#`). Hence the options:

- **A. Chunk-derived, deliberately different.** No schema change. Context = within the first chunk (frontmatter
  re-ordered first) whose text contains a folded needle (`#x` → `x`, both sides `remove_diacritics` +
  lowercase), the matching line and up to N neighbouring lines, else the first chunk's first line; heading shown as
  breadcrumb. Visible differences 1-8. Who decides: the user (Q1), recorded in the ADR and CONTEXT.md.
- **B. Index the raw text (RECOMMENDED).** A plain table `noteText(path TEXT PRIMARY KEY, text TEXT NOT NULL)`
  written in the same `NoteBatch` as the chunks; context = the unchanged `extract_context_multi(indexed_text,
  needles)`. Identical rows whenever the index is current; DB grows by roughly the vault's text size (example
  `work`: 1.68 MB of notes, 2.1 MB cache today → ~3.8 MB).
- C. FTS4 `snippet()`/`offsets()` — rejected: only valid in a `MATCH` statement, only over rendered chunk text, only
  for free-text terms (not labels, links, props), and the search SQL is an `INTERSECT` of branches that cannot
  carry it.
- D. A `text` column on `notes` — rejected: every search branch scans/joins `notes` (`NOTES_BASE_SQL` ~1324); fat
  rows slow label/link/property filters. A separate table is read only for the page's paths.
- E. An `notindexed` raw column per chunk (FTS4 option) holding the section's source slice — rejected: needs
  source byte ranges per section (only headings carry one, `TextLine::Header(_, _, start)`), still splits
  paragraphs at heading boundaries (divergence 8), more code than B for no gain.

## 3. Core API (option B)

Index (core/src/index/mod.rs):
- Schema: `CREATE TABLE noteText (path TEXT PRIMARY KEY NOT NULL, text TEXT NOT NULL)` (rowid table; NOT `WITHOUT
  ROWID` — SQLite advises against it for rows larger than ~1/20 of a page). `VERSION` → `0.20` with a changelog
  line (or fold into 0.19 if 0.19 has not shipped — Q6). Add `"noteText"` to `NOTE_PATH_TABLES` (~161): delete
  (~2057), flush (~2329), rename/move/dir-rename (~2664, ~2728, ~2773) then keep it in step for free — verify each
  site in the step's tests.
- `NoteBatch` gets `texts: Vec<TextRow>`; `push` takes the text it already has (`upsert_notes_batched` ~2213 has
  `text`; `save_note` ~2069 has `note_details.raw_text`). `TextRow` implements `BulkInsertRow` (COLS 2, so ≤450
  rows per statement under `SQLITE_PARAM_BUDGET` ~2092). Store exactly the text the hash is computed from (the
  on-disk form — see lib.rs `crlf_index_tests` ~4419: save restores CRLF; re-check which string `save_note` hashes
  and store that one). Same transaction as the chunks → a search hit always has its text row.
- `pub(crate) async fn note_texts(&self, paths: &[VaultPath]) -> Result<HashMap<VaultPath, String>, DBError>`:
  `SELECT path, text FROM noteText WHERE path IN (?, …)`, paths `canonical()`ed like `get_notes_sections` (~677),
  chunked by `SQLITE_PARAM_BUDGET`; PK lookups, no FTS scan. Absent paths are absent from the map.

Vault (core/src/lib.rs, next to `get_note_text` ~522):
- `pub async fn get_indexed_note_texts(&self, paths: &[VaultPath]) -> Result<HashMap<VaultPath, String>,
  VaultError>` — doc: "the text each note had when last indexed; may differ from disk until the next sync; notes
  without an index row are missing from the map". `VaultPath` in and out; no `PathBuf`.
- Not added: a combined `search_notes_with_texts`. Fetching texts inside the search SQL (`LEFT JOIN noteText`) would
  load every hit's text (5k hits × note size) before the logic layer orders and caps the list; two round-trips
  (search, then texts for the ≤cap paths) keep memory bounded and keep ordering in one place.
- Needle matching stays in Rust (tui/src/logic): needles are Unicode-lowercased substrings and the paragraph
  split is line-based; SQLite `lower()`/`LIKE` fold ASCII only and cannot split paragraphs. Core stays
  presentation-free (needles are a TUI-logic concept, emphasis.rs).

If Q1 = A instead: `pub async fn get_notes_chunks(&self, paths: &[VaultPath]) -> Result<HashMap<VaultPath,
Vec<ContentChunk>>, VaultError>` — ONE `SELECT path, breadcrumb, text FROM notesContent WHERE path IN (…) ORDER BY
docid` per ≤900 paths (each statement is a full FTS scan — never per path), frontmatter chunk moved first in Rust.

## 4. Staleness and consistency

- Today: hits come from the index, the row context and the preview from disk. When disk is newer the row may
  show a paragraph without the needle (fallback first line) — the row does not explain why it matched.
- With B: the row shows the indexed text, i.e. exactly what the search matched (consistent by construction);
  the PREVIEW reads disk (selected note only), as the browser's preview already does (note_browser ~290). The two
  can differ only between an external edit and the next sync (no file watcher in core/TUI/GUI — grep `notify::`:
  none; Kimün's own saves reindex synchronously via `save_note`). Recommended: accept (Q3).
- Not yet indexed: a note not in `notes` is not a hit at all. A hit without a `noteText` row can only come from a
  broken/foreign index (the version bump rebuilds; rows are written in one transaction). Recommended fallback
  (Q2): read that one file with `get_note_text` and `debug!` it — costs nothing when consistent, keeps rows correct
  if a future write path forgets the table. A test asserts the fallback is not taken after a normal sync.
- During the clean reindex after the upgrade, FIND sees a partial index; every partial hit has its text row.

## 5. Logic layer, TUI, G5 consumers

tui/src/logic/query/find.rs:
- `context_for(text, needles, max: Option<usize>) -> String` = `extract_context_multi` (+ `cut_context` when
  `max`), the single place both loaders cut context.
- `load_query_page` (bounded, G5/GUI): `search_notes` → same no-directive sort (~147-152) → `total` → truncate to
  `cap` → ONE `get_indexed_note_texts(&paths)` → per row `context_for(..., Some(context_chars))`; missing → Q2
  fallback. `PAGE_READS_AT_ONCE` and the `buffered` stream go. Signature, `QueryPage`, `QueryHit`,
  `QueryPageSource` unchanged → G5 needs no change.
- `load_query` (unbounded, TUI `BacklinkSource`): `search_notes` → texts in batches of 512 paths (bounded peak
  memory: one batch of texts alive at a time) → contexts → texts dropped. Row order untouched (`BacklinkSource`
  still sorts, ~83-88).
- `BacklinkEntry.full_text`: REMOVE (Q4, recommended) — the row type then holds only what a row shows. The TUI
  query panel loads the selected note's text itself: mirror note_browser's `schedule_preview`/`poll_preview`
  (~280-310: abort previous task, `get_note_text`, channel) keyed by the selected path, refreshed on selection
  change and on reload; until it arrives the panel shows `entry.context` — the fallback it already has (~787-790,
  ~880-883). If both panels then hold the same ~40 lines, extract a small toolkit-free loader into
  `tui/src/logic/preview` and use it from both; otherwise mirror and note the duplication.
- TUI visible behaviour: rows byte-identical (when the index is current); preview identical once loaded; new: one
  or two frames showing the context paragraph while the selected note loads (Q4). Rows no longer carry full text:
  the panel's memory drops from Σ(all hits' text) to one note.
- GUI (G5): already reads only the selected note for its preview per its plan; it consumes `QueryPageSource`
  unchanged.

## 6. Tests

All vaults are temp copies; `example/` and the bench fixtures are only READ (copy into a `TempDir`).
- Core: `noteText` follows save, walker sync, rename, move, directory rename, delete, recursive directory delete
  (one assertion per `NOTE_PATH_TABLES` site); CRLF note: indexed text is the text the hash covers; BOM note;
  `get_indexed_note_texts` with >900 paths (two statements), mixed-case and relative input forms (canonical),
  missing paths.
- Reference loader: keep today's per-file loader as `#[cfg(test)] load_query_reading_files` (find.rs) — the oracle.
- Golden, example vault: copy `example/work` + `example/personal` into a TempDir, index, and for each note derive
  needles (first word of every raw paragraph, every `#tag`, every wikilink / md-link target, one accented word,
  one word only in frontmatter, one absent word, one quoted two-word phrase); run real queries per needle kind
  (`word`, `"phrase"`, `#tag`, `<target`, `>target`, `-word other`, `prop:…`, the default `<{note}` per note)
  through new `load_query` and `load_query_page`; assert rows (path, title, filename, context) equal the oracle's.
- Golden, bench fixtures: core/benches/fixtures/{small_note,medium_note,code_heavy,hashtag_heavy}.md, same checks.
- Property (proptest, tui dev-dep): generated notes from parts (paragraphs with soft breaks, headings without blank
  line before/after, lists, fences incl. unclosed, frontmatter YAML/TOML, CRLF, BOM, accents, hashtags, aliased
  wikilinks) + needles drawn from the note and absent ones; write through the vault AND as an external file +
  sync; `context_for(indexed) == extract_context_multi(disk)`.
- No-read proof: after indexing, remove the hit files on disk (test-only `std::fs` in the TempDir; tests are exempt
  from check-host-fs.py); `load_query_page` still returns the same contexts. And the Q2 fallback test: delete a
  `noteText` row via a test hook → context comes from disk.
- TUI query panel: preview shows the full text after the load completes (poll), context while loading, a selection
  change aborts the previous load, Full mode reads the same text. Existing query_panel tests that relied on
  synchronous `full_text` move to polling.
- If Q1 = A: the golden/property tests become an `#[ignore]` divergence REPORT (counts per divergence class of §2)
  plus equality tests only on the subset A is specified to match.

## 7. Performance

Today: `load_query_page` = 1 search + `cap` file reads (8 at a time); `load_query` = 1 search + one read per hit,
sequential, all texts kept. A broad query on 5k notes = 5k reads (cold cache: seconds) + ~25 MB held.
Expected with B: page = 1 search + 1 PK SELECT (≤cap rows) + CPU of `extract_context_multi` over ≤cap texts —
target ≤ 50 ms above the search itself on 5k notes; unbounded = 1 search + ⌈hits/512⌉ SELECTs, zero reads, peak one
batch of texts; target ≥ 5× faster than today cold, and never slower warm.
Measure: `#[ignore]` test `find_context_timing_5k` (tui/src/logic/query/find.rs tests): 5k notes cycled from the
bench fixtures with a shared token + unique tokens, written to a TempDir and synced; times oracle vs new for a broad
term, a `#tag` on every note, and `<{note}`; prints numbers, asserts new ≤ oracle and the page under a loose budget
(CI machines vary — the hard check is the no-read proof). Report the numbers in the step report. Also note DB size
before/after on the 5k vault and on `example/` copies.

## 8. Steps and gates

Each step ends with the full CI gate set (fmt, clippy, tests, `cargo check --profile bench --workspace
--all-targets`, docs build, check-host-fs.py, check-logic-layer.sh) green.
0. (Optional, only if the user wants data for Q1) spike: `#[ignore]` test computing option-A context vs oracle
   over the example + fixture corpus, printing the divergence rate per class. No product code.
1. Core schema: `noteText`, `VERSION`, `NOTE_PATH_TABLES`, `NoteBatch`/`TextRow`, save + bulk paths. Core tests
   (§6 core). Gate + `kimun workspace reindex` on an `example/` COPY succeeds.
2. Core API `note_texts` + `NoteVault::get_indexed_note_texts` + tests.
3. Logic: `context_for`, `load_query_page` on the index path (+ Q2 fallback), oracle loader, golden tests for the
   page, no-read proof. G5 re-check (§11) before merging this step.
4. Logic + TUI: `load_query` on the index path, `full_text` removed, query panel lazy preview, TUI tests.
5. Property test + timing test + numbers.
6. Docs: design/adr/0052, CONTEXT.md (Query panel: "the paragraph that matched, as last indexed"; Preview pane: "reads
   the selected note from disk"), check docs/ for any FIND wording that promises on-disk context.

## 9. ADR / CONTEXT.md

design/adr/0052 "FIND row context comes from the index": the `noteText` table (why not chunks: §2 evidence; why not
`notes.text`, snippet()), staleness rule (rows = as indexed; preview = disk), missing-row fallback, the version
bump. CONTEXT.md as in step 6. Mention in design/adr/0049's neighbourhood that `BacklinkEntry` no longer carries text.

## 10. User decisions (recommended answer first)

- **Q1 Chunks or indexed raw text?** Recommend **B (index raw text)**: rows identical to today, one SELECT, no
  file reads; cost ≈ +vault text size on disk. A (chunks) avoids the schema change but changes every row visibly
  (no paragraphs, accent-stripped text, `#tag` and aliased/markdown link queries lose their match).
- **Q2 Missing text row → read the file?** Recommend **yes** (debug log, tested not to fire after a sync).
- **Q3 Show indexed text when the file changed on disk since the last index?** Recommend **yes** — it is what the
  search matched; the preview shows disk. No per-hit `stat` to detect staleness.
- **Q4 Remove `full_text` and lazy-load the TUI preview?** Recommend **yes** (memory bounded, one read per
  selection); accept one or two frames of the context paragraph while the note loads. Alternative: keep
  `full_text` for the TUI only (then the TUI still reads every hit — the goal is lost there).
- **Q5 Cap context in the unbounded TUI loader?** Recommend **no** (byte-identical; the paragraph is what the
  panel renders today). GUI keeps G5's `context_chars` cut.
- **Q6 Own version bump or fold into 0.19?** Recommend **fold into 0.19 if 0.19 (link forms) has not been
  released**, so users reindex once; otherwise 0.20.
- **Q7 Same treatment for the CLI JSON search (tui/src/cli/json_output.rs ~161-185) and MCP prompts, which also
  read every hit?** Recommend **not now** — they return full note content by contract; revisit separately.

## 11. Risks and what to re-check after G5 lands

Risks: DB growth (§2 B); a clean reindex on upgrade (time on large vaults — check Ask's embedding store is not
reset by it); stale rows after external edits (documented, Q3); a write path that bypasses `NoteBatch` would leave
`noteText` behind (mitigated by `NOTE_PATH_TABLES` + per-site tests + Q2 fallback); TUI preview flicker; test
oracle drift (the oracle must stay byte-for-byte today's loader).
Side finding (verify, separate fix): query terms are not accent-folded (`fts4_quote` ~2554 quotes as typed) while
chunk text is (`remove_diacritics` ~1792), so a typed `café` probably never matches; not in scope here.

Re-check after G5 (files in flux now: find.rs, gui/src/workspace/*):
- `load_query_page` / `QueryPage` / `QueryHit` / `QueryPageSource` signatures and semantics as G5 merged them
  (cap, `context_chars`, total, blank-query rule, any footer counting) — this plan keeps them; adjust if G5 changed
  them.
- Whether G5 reads `BacklinkEntry.full_text` anywhere (expected: no; it must not after step 4) and how its preview
  loads the selected note (reuse the same loader if one now exists in `tui/src/logic/preview`).
- G5's timing test and its 5k-vault builder: reuse it for §7 instead of writing a second one; update its expected
  numbers.
- Any new consumer of `extract_context_multi` / `cut_context` / `PAGE_READS_AT_ONCE` in gui/.
