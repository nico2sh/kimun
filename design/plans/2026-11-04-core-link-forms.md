# Core — link forms: wikilinks by NAME, markdown links by PATH (core + TUI/GUI consumers)

Spec of record: this plan + the ADR it asks for (design/adr/0051, outline in §9). Read first: core/src/note/walk.rs
(`WalkLinkKind` ~27, `retarget_links` ~972, `resolve_md_link` ~1099, `index_links` ~1265, `render_markdown`
~1313), core/src/index/mod.rs (`VERSION` ~151, `get_backlinks` ~643, `links` table ~981, `link_subquery` ~1443,
`forward_link_subquery` ~1520, `NoteBatch::push` link rows ~2196, SQL `rename_note` ~2551), core/src/lib.rs
(`get_backlinks` ~774, `open_or_search` ~1125, `rename_note` ~1497, `rename_directory` ~1510),
core/src/nfs/vault_path.rs (`note_path_from` ~188, `resolve_link_in_note` ~403, `resolve_against_note` ~424,
`is_note_file` ~537), design/adr/0001, design/adr/0005, design/adr/0021, design/adr/0047, CONTEXT.md "Note link" / "Link filter" (~157-165).

Goal: a note link carries its *form*. A wikilink names a note (any folder; a path part is a suffix that
disambiguates). A markdown link is a path (exact; relative to the linking note's folder, or vault-absolute).
Every reader — index rows, backlinks, the `<`/`lk:` and `>`/`fwd:` filters, rename/move rewrites, follow,
LINKS Outgoing, MCP outlinks, the status-bar link meta — answers "does link L point at note P" with ONE
core predicate. Rules: core owns paths (CLAUDE.md), `VaultPath` in the public API, no `.md` / `/` literals
outside core path helpers (the existing `'/' ||` SQL builds from `PATH_SEPARATOR`, keep that).

Note on naming: the task text says "`>`/`lk:`". The backlinks filter is `<X` / `lk:X`; `>X` / `fwd:X` is
forward links (CONTEXT.md ~162-163, design/adr/0005). Both change here.

## 1. What is true today (evidence)

Three different readings of one written link:

| Written (in `/journal/today.md`) | index row (`destination`) | `get_backlinks(P)` | `<X` filter | follow (TUI/GUI) | LINKS Outgoing / MCP outlinks |
|---|---|---|---|---|---|
| `[[dup]]` | `dup.md` (walk.rs ~1269 `note_path_from`, never resolved) | hit for EVERY `*/dup.md` (bare-name arm, index ~650) | `<dup` hit (`dest_name`) | `Ambiguous[/dup, /work/dup]` (follow.rs ~68 → `open_or_search` name arm) | same as follow (links.rs ~154) |
| `[[work/dup]]` | `work/dup.md` relative (not resolved) | **never** a hit: compared to `"/work/dup.md"` and `"dup.md"` (index ~655-659). BUG | `<work/dup` hit (`destination = ? OR '/'\|\|?`) | resolved against the note folder → `/journal/work/dup.md` → `Missing` (vault_path ~403) | `render_markdown` resolves against the folder (walk ~1328) → `/journal/work/dup.md` → missing row |
| `[x](work/dup.md)` | `resolve_against_note(ref_path)` (walk ~1110): `/journal/work/dup.md` when indexed by the walker (absolute paths, vault_path `from_path`), but RELATIVE `journal/work/dup.md` / `work/dup.md` when saved via `save_note` with a relative path (index ~1999 passes `note_details.path` as the caller gave it). Heterogeneous: design/adr/0021 canonicalised `notes.path` but never link destinations | hit only when the stored form is absolute | hit for either stored form | exact `/journal/work/dup.md` | exact |
| `[x](dup.md)` (bare) | `dup.md` — `is_note_file` keeps a bare name unresolved (vault_path ~537, ~431) | hit for EVERY `*/dup.md` | `<dup` hit | `Ambiguous` (name lookup) | name lookup |
| `[x](/work/dup.md)` | `/work/dup.md` | hit | hit | exact | exact |

So a root-level note's `[md](work/dup.md)` and `[[work/dup]]` are stored identically (`work/dup.md`) — the
probe result — and nothing downstream can tell them apart. `open_or_search` itself is exact for any path with
a folder (`search_note_by_path`); the name-only behaviour is for *bare* targets, and markdown bare targets
reach it because `is_note_file` treats `[x](dup.md)` as a wiki-style name. Other defects found:

- SQL `rename_note` (index ~2580) rewrites EVERY bare-name row `dup.md` → new name, and `retarget_links`
  (walk ~1013-1025) rewrites every wikilink whose last slice equals the old name: renaming `/work/dup.md`
  rewrites `[[dup]]` meant for `/dup.md` and `[[other/dup]]`, and replaces `[[work/dup]]` by the bare new
  name (folder part dropped).
- `index_links` stores `![[pic.png]]` / `[[doc.pdf]]` as note links `pic.png.md` / `doc.pdf.md`
  (`note_path_from` appends the extension; walk tests ~2380-2397 pin the render side only).
- `NoteLink::note` sets `raw_link` to the resolved path, not the text as written (note/mod.rs ~470-476),
  contrary to its own doc (~448-451).
- A moved note's own relative markdown links are never rewritten (note_rename.rs commit ~240 rewrites only
  self-links); today `[x](sibling.md)` survives a move only because a bare markdown name is a name lookup.
- `rename_directory` (lib.rs ~1510, index ~2599) rewrites no link text and only updates `links.source`.
- There is no unresolved/dangling-link detection anywhere in core/TUI/GUI (grep: none); "unresolved" today
  only means `FollowOutcome::Missing` and the LINKS Outgoing missing row (links.rs ~171).

## 2. Proposed semantics (evaluated)

Accepted, with refinements (R1-R5):

- **Markdown link** `[t](dest)`, reference links, `<…>` destinations: exact path. Relative → resolved
  against the linking note's folder; absolute → as is; result canonical (`VaultPath::canonical`). Never a
  name lookup — INCLUDING a bare `[t](dup.md)`, which becomes `<note folder>/dup.md` (CommonMark/GitHub
  meaning). Behaviour change, see Q1.
- **Wikilink** `[[t]]` / embed `![[t]]`: name-based.
  - `[[dup]]` → every note named `dup.md`; >1 = ambiguous (listed, as today).
  - `[[work/dup]]` → path-SUFFIX: the target's slices equal the tail of the note's slices (VaultPath slices,
    already lowercased → case-insensitive). `[[work/dup]]` matches `/work/dup.md` and `/a/work/dup.md`,
    not `/notwork/dup.md` (slice-wise, never string-suffix).
  - `[[/work/dup]]` → vault-absolute exact path.
  - `[[./dup]]`, `[[../x/dup]]` → exact path relative to the linking note's folder.
- R1 — Split "syntax" from "match kind". What matters to every reader is how the target matches, not the
  bracket style: `[[/work/dup]]` and `[[../x/dup]]` behave exactly like markdown paths. So the stored/public
  concept is a match kind with two values, `Name` (suffix) and `Path` (exact, canonical); the syntax is only
  needed while parsing (and by the rename rewriter, which re-walks the text anyway).
- R2 — `#section` / `^block` are cut before forming the target (`split_link_fragment`, unchanged) and
  never take part in matching; the rewriter keeps them.
- R3 — Embeds of non-notes (`![[pic.png]]`, `![[doc.pdf]]`, also `[[doc.pdf]]`) are not note links: skip
  when the target has a non-note extension (Q6). Markdown images stay out (unchanged).
- R4 — An ambiguous name link counts as a backlink of EVERY candidate (today's behaviour; Q2).
- R5 — Missing targets: a `Name` target creates at the vault root using the written slices
  (`[[work/new]]` → `/work/new.md`; `[[new]]` → `/new.md`, today's behaviour); a `Path` target creates at its
  exact path (Q3).

Rejected alternatives: (a) storing the resolved note path at index time for wikilinks — resolution depends
on which notes exist, so every create/delete/rename would have to re-resolve other notes' rows; resolving at
query time from the stored suffix is exact and free. (b) Obsidian's "closest/shortest path wins" for
ambiguous bare names — silently picks a note; Kimün already lists ambiguity explicitly.

## 3. Where the form lives (Q-answer 1)

Core type, new file `core/src/note/link_target.rs`, re-exported from `note` (and `note::scan` if the editor
needs it):

```rust
pub enum NoteTarget {
    /// Wikilink by name: relative VaultPath of ≥1 slices, note extension applied
    /// (`dup.md`, `work/dup.md`). Matches any note whose slices end with these.
    Name(VaultPath),
    /// Exact canonical note path (markdown links; `/`, `./`, `../` wikilinks).
    Path(VaultPath),
}
impl NoteTarget {
    pub fn from_wikilink(target: &str, from_note: &VaultPath) -> Option<Self>; // fragment already cut
    pub fn from_markdown(dest: &str, from_note: &VaultPath) -> Option<Self>;  // None: URL/invalid/attachment
    pub fn from_span(span: &LinkSpan, from_note: &VaultPath) -> Option<Self>; // editor follow (LinkSpanKind)
    pub fn matches(&self, note: &VaultPath) -> bool;   // the ONE predicate (slice-wise, canonical)
    pub fn name(&self) -> String;                       // last slice, for dest_name
    pub fn path(&self) -> &VaultPath;                   // suffix or canonical path
}
```

Plus `VaultPath::ends_with(&VaultPath) -> bool` (slice-wise suffix, flatten first) and
`VaultPath::is_dot_relative()` (first slice is `Current`/`Up`, vault_path.rs ~723) in `nfs/vault_path.rs` —
detects `./`/`../` without string-matching `/`.

On `NoteLink`: change the payload, `LinkType::Note(VaultPath)` → `LinkType::Note(NoteTarget)` (Q4,
recommended over adding a side field: the compiler then lists every consumer that must decide name vs path —
MCP `get_outlinks` mcp/mod.rs ~621, prompts.rs ~678, links.rs ~85, index `NoteBatch::push` ~2198, walk
~1279, tests). Fix `raw_link` to be the target as written (not the resolved path).

In the index `links` table: add `form TEXT NOT NULL` (`'name'` | `'path'`), keep `destination`
(`Name`: relative suffix `work/dup.md`; `Path`: canonical `/work/dup.md`) and `dest_name` (always the last
slice, indexed). Absoluteness alone would discriminate, but an explicit column keeps the SQL readable (Q5).

Schema/version: the index is versioned by one string `VERSION` (index/mod.rs ~151) in `appData`;
`schema_is_current` (~331) compares it on open and any mismatch drops and recreates all tables (self-heal,
`healed` flag, `ready()` false) and the next sync pass refills it (`reopen_self_heals_outdated_schema`,
index/tests.rs ~1473). There are no incremental migrations — every past change (0.5…0.18) was a bump with a
history comment. So: bump to `"0.19"` with a comment ("links carry their form; markdown destinations are
canonical; non-note embeds dropped"). Existing vaults reindex automatically on first open — a full rebuild,
seconds on typical vaults, longer on big ones; no data loss (index is derived). MCP note: a running MCP
server reopened on 0.19 heals itself the same way.

## 4. Reader changes (Q-answer 2)

Matching rule for a link row L against a note path P (canonical): `L.form = path` → `L.destination = P`;
`L.form = name` → `L.dest_name = name(P)` AND (`P = SEP || L.destination` OR
`substr(P, -length(L.destination) - 1) = SEP || L.destination`). One SQL fragment builder
`fn link_points_at_sql(l: &str, p: &str) -> String` in index/mod.rs, used by all three queries below; Rust
twin is `NoteTarget::matches`. A test runs the same case table through both (§7).

- `index_links` (walk ~1265): Wiki/WikiEmbed → `NoteTarget::from_wikilink(note, ref_path)`; markdown →
  `from_markdown`; `ref_path.canonical()` first so stored `Path` destinations are always canonical (fixes the
  relative/absolute heterogeneity; no more `'/' || ?` alternatives needed for links).
- `render_markdown` (walk ~1313): stop resolving `Name` wikilinks against the folder (~1328); list
  `NoteLink { ltype: Note(NoteTarget) }`; the rendered destination for a `Name` target is the suffix as
  normalized (nothing in tree follows rendered destinations: only `.links` is consumed — links.rs ~75,
  mcp/mod.rs ~612, prompts.rs ~674).
- `get_backlinks(P)` (index ~643): `WHERE l.dest_name = ?name AND <link_points_at_sql>`. Fixes the
  `[[work/dup]]` bug (relative `work/dup.md` vs `"/work/dup.md"`); a bare `[[dup]]` still hits every `dup`.
  Index-served via `links_by_dest_name`.
- `<X` / `lk:X` (`link_subquery` ~1443): X is read as a wikilink typed at the root (bare = name, path =
  suffix, leading separator = exact). A row matches when L and X can point at the same note: name-form L vs
  name X → one is a slice-suffix of the other (`work/dup` vs `dup` either way); path-form L → X suffix of
  L.destination; X absolute → name-form L suffix of X, path-form equal. Pre-filter `dest_name = name(X)`.
  Textual, so dangling links still match (as `dest_name` does today). Wildcards: `dest_name LIKE` for bare;
  path-qualified wildcard = suffix `LIKE '%' || SEP || pattern` (one direction only; doc it).
- `>X` / `fwd:X` (`forward_link_subquery` ~1520): source matched by X with the same suffix reading (today
  exact path); destinations joined to `notes n2` with `link_points_at_sql('l', 'n2.path')` instead of the
  three-way OR (~1558).
- Unresolved links: no feature exists; out of scope. The plan leaves the parts for it (`NoteTarget`,
  `resolve_note_target`, and SQL "name-form rows with no `n.noteName` hit / path-form rows with no
  `n.path`"). Optional step 9.
- Rename SQL (`rename_note` ~2551): keep `source` update; path-form rows `destination = from` → `to`; DELETE
  the bare-name UPDATE (~2580). Victims are reindexed from their rewritten text in the same transaction
  (`update_notes(rewritten)`), so name rows need no SQL patching; a non-victim's name row still names
  something and is resolved at query time.
- `retarget_links` / `replace_note_links` (walk ~972, content_extractor ~717): see §6.

## 5. Consumer API (Q-answer 3)

Core (lib.rs), replacing `open_or_search` (~1125):

```rust
pub enum LinkResolution {
    Note(VaultPath),                                   // exactly one
    Ambiguous(Vec<(NoteEntryData, NoteContentData)>),  // name with several hits, index order
    Missing(VaultPath),                                // canonical path a new note would get (R5)
}
impl NoteVault {
    pub async fn resolve_note_target(&self, t: &NoteTarget) -> Result<LinkResolution, VaultError>;
}
```

`Name` → `search_note_by_name(t.name())` then `retain(|n| t.matches(&n.path))`; `Path` →
`search_note_by_path`. `open_or_search` is removed (callers: follow.rs ~69, links.rs ~154 only — grep). It
is a breaking change of the published `kimun_core` (0.6.0, release-plz.toml ~17): release-plz bumps 0.7.0;
call it out in the changelog commit body.

- `tui/src/logic/follow.rs` `resolve(vault, from_note, target: &str)` → `resolve(vault, from_note, target:
  &str, kind: LinkSpanKind)`; URL and image arms unchanged; otherwise `NoteTarget::from_wikilink` /
  `from_markdown` → `resolve_note_target` → map to `FollowOutcome` (`Note`/`Missing`/`Ambiguous` 1:1). An
  attachment markdown target (`[x](doc.pdf)`) → `OpenFile` (today it hits `open_or_search`; decide in Q7).
- Editor follow target: `FollowTarget::Link(String)` (claim.rs ~13-44) → `Link { target: String, kind:
  LinkSpanKind }` filled from `link_char_spans` (it already has `span.kind`, content_extractor ~76).
  Flow-through: `AppMessage::FollowLink(String)` (message.rs ~165) → carries the kind; editor.rs ~294/~1579/
  ~1889; text_editor/mod.rs ~639/~1444; gui/src/workspace/follow.rs ~43-75 (`follow_link(target, kind)`) and
  `followed(&target, …)`; the status-bar `→ target · N backlinks` in doc_meta.rs ~160-185: resolve the
  target, count `get_backlinks` of the single hit (ambiguous/missing → no count), replacing the
  `resolve_link_in_note` guess. The double-click path (ADR-0043) uses the same `FollowTarget`.
- LINKS Outgoing (links.rs ~72-105, `outgoing_rows` ~148): de-dup `NoteTarget`s, `resolve_note_target`
  each; `Ambiguous` → one row per candidate (today), `Missing` → `LinkEntry::from_path(path)`. Comment at
  ~150-153 is rewritten (it states the old rule).
- MCP `get_outlinks` (mcp/mod.rs ~604-640): resolve each target (today it calls `get_note_text` on the raw
  `LinkType::Note` path, wrong for any non-root bare name); list ambiguous candidates; prompts.rs ~677
  excluded set: insert every resolved candidate. CLI `metadata.links` (json_output.rs ~69, `link_targets`)
  stays "targets as written" — unchanged. `server/` uses no link API (grep). `get_backlinks` callers
  (note_ops.rs ~394, journal.rs ~119, MCP ~554, prompts ~197/~500/~685, doc_meta ~93, links.rs ~60,
  note_rename ~119) keep the signature; results change only per §8.
- Writers of wikilinks (`[[{clean_name}]]`: leader_route.rs ~207 "copy wikilink", ask/citations.rs ~67,
  autocomplete) keep bare names here; a core `NoteVault::wikilink_target_for(&VaultPath) -> String`
  (shortest unique suffix) is built in step 6 for rename and offered to them as a follow-up (Q8).

## 6. Rename / move (Q-answer 5)

`retarget_links(note, at, from, to)` decides per link with `NoteTarget::matches(from)` instead of the
name/`is_note_file` tests (~992-999, ~1013-1015):

- Name target, bare (`[[dup]]`): rewrite only if the name changes AND it resolved uniquely to `from`
  before the rename (candidates == {from}); a pure move (same name) never rewrites. If it was ambiguous, it
  is left alone (it still resolves to the remaining notes; Q9). If the new name collides with another note,
  write the shortest unique suffix of `to` (`[[work/new]]`) so the link stays unique.
- Name target with folder part (`[[work/dup]]`): if it matched `from`, rewrite to a suffix of `to` with the
  same number of slices as written (keeps the user's style), lengthened while ambiguous, `/`-absolute as the
  last resort; name-only rename inside the same folder just swaps the last slice.
- Path target, markdown (existing rules ~1000-1008 stay: same-folder → name swap; absolute → canonical
  `to`; else relative from where the linker lives). The `is_note_file` branch goes: a bare `[x](dup.md)` is
  a same-folder path now and falls into the same-folder rule.
- Path target, wikilink (`[[/work/dup]]`, `[[../work/dup]]`): rewrite as absolute / relative respectively.
- Fragments, display text, padding, embeds `![[…]]`: kept (today's code already does this).
- NEW (Q10, recommended in scope): when the folder changes, the moved note's OWN relative Path links
  (markdown and `./`/`../` wikilinks) are rewritten so they keep their targets — otherwise `[x](sibling.md)`
  silently breaks on move now that it is no longer a name lookup. Done in `Prepared::commit` alongside the
  self-link pass (note_rename.rs ~240), same backup gate.
- Victims (scout, note_rename.rs ~113) come from the new `get_backlinks`, so `[[other/dup]]` notes are no
  longer scouted for a `/work/dup.md` rename, and ambiguous `[[dup]]` notes are scouted but untouched.
- Directory rename/move: unchanged here (no link rewriting, pre-existing). It breaks path links into the
  folder (pre-existing) and suffix wikilinks that name the folder (new exposure). Follow-up (Q11).

## 7. Tests

Core unit (no FS):
- `VaultPath::ends_with`: equal, tail, `work/dup` vs `notwork/dup` (slice-wise), case, root, relative vs
  absolute operands, `..` flattened; `is_dot_relative`.
- `NoteTarget::from_wikilink` table: `dup`, `Dup.md`, `work/dup`, `/work/dup`, `./dup`, `../x/dup`,
  `dup#Sec`, `dup^blk`, ` spaced `, `#tag` (None), `pic.png`/`doc.pdf` (None, R3), invalid chars (None).
- `NoteTarget::from_markdown`: relative, `../`, absolute, bare `dup.md` → `<folder>/dup.md`, `#frag`, URL
  (None), attachment (None), relative `from_note` canonicalised.
- `NoteTarget::matches` table (duplicates `/dup`, `/work/dup`, `/a/work/dup`, `/notwork/dup`, case).
- walk: `index_links` forms + canonical `Path` destinations for both relative and absolute `ref_path`;
  `render_markdown` no longer folder-resolves `Name`; update the content_extractor tests ~1213-1262 and
  walk `raw_links` tests (~2003, ~2397, ~2818) to the new payload; `retarget_links` cases of §6 (bare unique,
  bare ambiguous untouched, suffix same-folder, suffix moved, collision → longer suffix, `[[/abs]]`,
  `[[../rel]]`, bare markdown same folder, fragments/embeds kept, moved note's own relative links).
Index (temp DB, index/tests.rs):
- `links_of` returns `(destination, dest_name, form)`; schema is 0.19; an 0.18 DB self-heals (extend the
  ~1473 test pattern).
- `get_backlinks`: the §8 table as data — each row asserted; SQL predicate vs `NoteTarget::matches` agree
  on the same case table (one parameterised test).
- `<X`/`>X`: bare, suffix, absolute, wildcard bare, wildcard path, dangling name link still matched by
  `<X`, exclusions.
- rename SQL: path rows retargeted, name rows untouched, no bare-name mass rewrite.
Temp-vault (lib.rs tests / note_rename.rs `Fixture`):
- duplicates `/dup.md`, `/work/dup.md`: rename `/work/dup` → `/work/dup2`: `[[dup]]` untouched,
  `[[work/dup]]` → `[[work/dup2]]`, `[x](/work/dup.md)` → `/work/dup2.md`, `[[other/dup]]` untouched.
- move `/work/dup` → `/archive/dup`: `[[dup]]` untouched (needs no rewrite), `[[work/dup]]` →
  `[[archive/dup]]`, moved note's `[x](sibling.md)` → `[x](../work/sibling.md)`.
- `resolve_note_target`: Note / Ambiguous / Missing for each form.
TUI logic (follow.rs tests ~79+, views/links tests, doc_meta): existing follow tests pass with
`LinkSpanKind::WikiLink`; add `[[work/dup]]` from `/journal/today` → `Note(/work/dup)` (was `Missing`),
markdown `dup.md` from `/journal/today` → `Missing(/journal/dup.md)` (was `Ambiguous`), markdown
`../dup.md` → `Note(/dup)`. LINKS Outgoing for the same note. MCP `get_outlinks` test with a non-root
target. GUI: follow_tests.rs updated for the new `FollowTarget` shape.

## 8. Before / after (from `/journal/today.md`; vault holds `/dup.md`, `/work/dup.md`, `/a/work/dup.md`)

| Link | Before: follow | Before: backlink of `/work/dup.md`? | After: follow | After: backlink of `/work/dup.md`? |
|---|---|---|---|---|
| `[[dup]]` | Ambiguous (3) | yes (and of the others) | Ambiguous (3) | yes (and of the others) |
| `[[Dup#Goals]]`, `![[dup^b]]` | Ambiguous | yes | Ambiguous | yes |
| `[[work/dup]]` | Missing `/journal/work/dup.md` | NO (bug) | Ambiguous `/work/dup`, `/a/work/dup` | yes |
| `[[a/work/dup]]` | Missing | no | Note `/a/work/dup` | no |
| `[[/work/dup]]` | Note `/work/dup` | yes (stored `/work/dup.md`) | Note `/work/dup` | yes |
| `[[../work/dup]]` | Note `/work/dup` | no (stored `../work/dup.md` unresolved) | Note `/work/dup` | yes |
| `[[WORK/DUP]]` | as `[[work/dup]]` | no | as `[[work/dup]]` | yes |
| `[x](dup.md)` | Ambiguous (name) | yes | Missing `/journal/dup.md` | no |
| `[x](../dup.md)` | Note `/dup` | no | Note `/dup` | no |
| `[x](../work/dup.md#s)` | Note `/work/dup` | depends on stored form | Note `/work/dup` | yes |
| `[x](work/dup.md)` | Missing `/journal/work/dup.md` | depends on stored form | same | no |
| `[x](/work/dup.md)` | Note | yes | Note | yes |
| `![[pic.png]]` | — (image) | indexed as note `pic.png.md` | — (image) | not indexed |
| `![a](pic.png)` | OpenFile | not indexed | OpenFile | not indexed |
| `<dup` filter | sources of `[[dup]]`, `[x](dup.md)`, every `*/dup.md` path | | sources of `[[dup]]`, `[[*/dup]]`, path links to any `*/dup.md` | |
| `<work/dup` | exact `work/dup.md`/`/work/dup.md` rows | | rows compatible with suffix `work/dup` (incl. bare `[[dup]]`, `[[a/work/dup]]`, `/a/work/dup.md`) | |

## 9. ADR — design/adr/0051-wikilinks-name-markdown-links-path.md (adr/ is gitignored; write it locally)

Outline: Context (the §1 table; three readings; the `[[work/dup]]` backlink bug; bare markdown names as name
lookups; rename mass-rewrite) · Decision (match kind `Name`/`Path`; wikilink = name with slice-suffix
disambiguation, `/` and `./`/`../` = exact; markdown = exact, bare included; fragments ignored; non-note
embeds not links; ambiguous counts for every candidate; resolution at query time from stored suffix; one
predicate `NoteTarget::matches` + one SQL twin; index 0.19 reindex; `open_or_search` → `resolve_note_target`)
· Considered (store resolved path at index time; Obsidian closest-wins; keep bare markdown names as names;
side field vs payload change; absoluteness vs `form` column) · Consequences (behaviour changes users see:
bare markdown links, `<work/x` matches deeper suffixes; reindex on upgrade; core 0.7.0 API break; moves now
rewrite the moved note's relative links; directory rename still does not). Supersedes the matching paragraph
of design/adr/0001 ("Consequences" bullet 2) and amends design/adr/0021 (link destinations are canonical too). Update
CONTEXT.md "Note link" / "Link filter" and user docs: docs/content/using-kimun/search.md ~98-115 (`<`/`>`
matching rules), tui.md ~110-115 ("Markdown link: same as a wikilink" becomes false), cli.md / MCP doc
(`get_outlinks` wording) — the docs gate is one of the 7 CI gates.

## 10. Steps (each ends green: `cargo test -p kimun_core`, `-p kimun-notes --lib`, gui tests, clippy,
check-host-fs.py, check-logic-layer.sh, docs gate)

1. Core path helpers: `VaultPath::ends_with`, `is_dot_relative` + unit tests. No behaviour change.
2. `NoteTarget` (+ `from_wikilink`/`from_markdown`/`from_span`/`matches`) with its tables. Not wired yet.
3. Wire the walk: `LinkType::Note(NoteTarget)`, `index_links`, `render_markdown`, `resolve_md_link`,
   `raw_link` fix, R3 embed filter. Fix every compile error in core; TUI/MCP get minimal compile fixes
   (`.path()`), behaviour fixed in step 6. Core tests updated to the §8 table.
4. Index: `form` column, canonical `Path` destinations, `VERSION` 0.19 + comment, `link_points_at_sql`,
   `get_backlinks`, `link_subquery`, `forward_link_subquery`, rename SQL; SQL-vs-Rust agreement test;
   self-heal test.
5. `NoteVault::resolve_note_target` + `LinkResolution`; remove `open_or_search`; temp-vault tests.
6. Rename: `retarget_links` per §6, `wikilink_target_for` (shortest unique suffix — needs the index, so the
   ambiguity facts are computed in `Scouted::prepare` and passed into the pure rewriter), moved note's own
   relative links; note_rename `Fixture` tests of §7.
7. Consumers: `FollowTarget::Link { target, kind }`, `AppMessage::FollowLink`, follow.rs `resolve`,
   doc_meta link meta, links.rs Outgoing, MCP outlinks/prompts, GUI follow.rs. TUI + GUI tests.
8. Docs: ADR 0051, CONTEXT.md, docs/content (search.md, tui.md, MCP/CLI pages). Note the 0.7.0 break.
9. (Optional, Q12) dangling-link query on top of steps 4-5.

Risks: (a) bare markdown links across folders in real vaults turn Missing — mitigate with the changelog note
and, if wanted, a one-off "relative markdown links that now resolve nowhere" report (step 9). (b) The rename
rewriter needs index facts (ambiguity, uniqueness) but is pure today — keep it pure by passing a precomputed
`HashSet` of names/suffixes in. (c) `link_points_at_sql` and `NoteTarget::matches` drifting — the agreement
test is the guard. (d) Large vaults pay one full reindex. (e) The FollowTarget shape change touches the
nvim backend path too (untestable without nvim — check it compiles and hand-test). (f) Wikilink autocomplete
keeps inserting bare names, so new duplicates keep producing ambiguous links until Q8 lands.

## 11. User decisions (each with the recommended answer)

- Q1 Bare markdown `[x](dup.md)`: exact same-folder path (breaking) or keep it a name lookup?
  **Recommend exact** — it is what "markdown links point to a PATH" means and what every other markdown
  tool does; Kimün's own writers emit wikilinks, and the example vault has no such links.
- Q2 Ambiguous `[[dup]]`: backlink of every candidate (today) or of none? **Every candidate.**
- Q3 Missing `[[work/new]]`: create at `/work/new.md` (vault root + written slices) or under the linking
  note's folder? **Vault root + written slices** (consistent with name semantics and today's bare case).
- Q4 Change `LinkType::Note` payload to `NoteTarget` (compile-enforced, core 0.7.0) vs add a side field?
  **Change the payload.**
- Q5 Explicit `links.form` column vs encode in destination absoluteness? **Explicit column.**
- Q6 Drop `![[pic.png]]` / `[[doc.pdf]]` from the note-link index in this change? **Yes** (same reindex).
- Q7 Following a markdown link to an attachment (`[x](doc.pdf)`): open with the OS (as images) or keep
  today's note lookup (always Missing)? **Open with the OS** — tiny, same arm as images; or defer if the
  attachment-view work owns it.
- Q8 Make "copy wikilink", Ask citations and `[[` autocomplete write the shortest unique suffix? **Yes, as a
  follow-up** (helper built in step 6).
- Q9 Rename of one of several same-named notes: leave ambiguous bare `[[dup]]` links alone? **Yes**; only
  rewrite links that resolved uniquely (or by suffix/path) to the renamed note.
- Q10 Rewrite the moved note's own relative markdown links on move? **Yes, in scope** (otherwise Q1 makes
  every move break `[x](sibling.md)`).
- Q11 Directory rename/move rewriting links (path links into it, suffix wikilinks naming it)? **Follow-up**,
  not this change (pre-existing gap; needs its own victim query).
- Q12 Ship a dangling-links view/filter now? **No, follow-up**; the API makes it cheap.
- Q13 `<work/dup` matching a bare `[[dup]]` source (compatible-suffix rule, §4)? **Yes** — the bare link may
  point at `/work/dup.md`; consistent with Q2.
