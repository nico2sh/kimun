# NoteIndex: one query door, tests through the interface — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Collapse the NoteIndex's three-tier query catalogue (free `fn(pool, …)` → `NoteIndex` forward → `NoteVault` forward) into one door — the `NoteIndex` methods — and move the index's behaviour tests onto that interface, leaving the test-only pool accessor for the four tests of the schema itself.

**Architecture:** `core/src/index/mod.rs` today has 12 free `async fn name(pool: &SqlitePool, …)` (the SQL), 12 one-line `NoteIndex` methods forwarding to them, and a `#[cfg(test)] fn pool()` that 26 tests use to bypass the interface — hand-opening transactions to insert rows and reading tables back with raw SQL. The free functions fold into the methods (the middle tier disappears; `.canonical()` normalisation happens once at the method). The 22 behaviour tests are rewritten to `apply` an `IndexDiff` and then call the public queries (`search`, `list_labels`, `label_counts`, `notes_with_label`, `get_notes`, `get_all_notes`, `rename_note`, `rename_directory`, `delete_notes`, `delete_directories`). The 4 schema tests keep `pool()`, now documented as the *schema seam*. The 2,000-line test module moves to `index/tests.rs` (precedent: `core/src/system/tests.rs`). No public interface change (`NoteIndex` is `pub(crate)`), no behaviour change.

**Tech Stack:** Rust 2021 (core crate), sqlx 0.8 (SQLite), tokio tests, tempfile.

**Spec:** the design lives in this document (§ Design) and in `CONTEXT.md` § Indexing (**NoteIndex**, **IndexDiff** — the NoteIndex entry now says "its own tests speak the same interface"). ADR-0008 was amended 2026-09-08 to match. The architecture-review card that motivated it is candidate 1 of `/tmp/architecture-review-20260908-0849.html` (not in the repo).

## Global Constraints

- CLAUDE.md: core's public API speaks `VaultPath`; never hardcode `.md` or `/` in new code — tests build paths with `VaultPath::note_path_from` / `VaultPath::new` exactly as the existing tests do.
- CLAUDE.md / ADR-0044: `std::fs` in core only inside `nfs` and `system`; tests are exempt (`tempfile` fixtures are fine).
- ADR-0008 (as amended): no `NoteIndex` trait, no in-memory adapter; internal seams are for the implementation's own contracts. The four schema tests may use `pool()`; nothing else may.
- ADR-0007: index self-heal on open is untouched; `reopen_self_heals_outdated_schema` and `open_preserves_current_schema` keep asserting through the pool.
- Behaviour is preserved exactly: the folded method bodies are the free functions' bodies with `pool` → `&self.pool` and nothing else changed (same SQL, same `debug!` lines, same doc comments moved onto the methods).
- The query functions promise no row order (`list_labels`, `notes_with_label`, `get_notes`, `get_all_notes` have no `ORDER BY`; `label_counts` orders by name). Rewritten assertions sort before comparing — never add an `ORDER BY` to make a test pass.
- The user commits. Every task ends at "green"; do not run `git commit` or offer to. New files: `git add -N <file>` only.
- The `tui_modular` branch carries the still-uncommitted app-shell work; this plan's edits land on top of it. Review diffs are working-tree diffs against snapshot trees, so the two do not mix in review.
- Full local gate before calling the work done (mirrors CI's Linux leg):

```bash
cargo fmt --all -- --check
grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client \
  | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client)::'
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
```

---

## Design

Decisions taken in the architecture grilling (2026-09-08), all accepted:

- **D1 — seam placement.** The `NoteIndex` methods are the only query door. The 12 free query functions fold into their methods. The transaction-scoped mutation helpers (`insert_notes`, `update_notes`, `delete_notes`, `rename_note`, `rename_directory`, `delete_directories`, `delete_directory`, `save_note`, `note_hash`, `notes_under`, the bulk upsert machinery) stay as private free functions: they compose inside one transaction under `apply` / `rename_note` / `delete_directories` and are not pass-throughs.
- **D2 — the test seam.** Behaviour tests (B: 13 query tests; C: 9 label/rename/delete side-effect tests) go through the interface: `apply(IndexDiff { to_add | to_modify, .. })`, then queries. The 4 schema tests (A) keep `pool()`, documented as the schema seam. ADR-0008 amended (done).
- **D3 — file layout.** `mod tests` moves to `core/src/index/tests.rs`. The SQL builder stays in `mod.rs` (line count alone is not friction).
- **D4 — what survives.** Every test name survives; B and C change only their setup and assertion lines. `apply` gains direct tests as a side effect.
- **D5 — vocabulary.** `CONTEXT.md` NoteIndex entry sharpened (done). No new terms.

### Test inventory (as of `index/mod.rs` at 4228 lines)

| kind | tests | today | after |
|---|---|---|---|
| A — schema | `labels_table_exists_after_create_tables`, `label_search_uses_index`, `reopen_self_heals_outdated_schema`, `open_preserves_current_schema` | `pool()` + raw SQL | unchanged, except `label_search_uses_index`'s *setup* uses `apply` |
| B — queries | `search_combining_links_with_other_operators`, `multiple_filename_terms_are_anded`, `link_search_follows_rename`, `search_by_link_returns_linking_notes`, `search_by_forward_link_returns_targets`, `fts_content_and_breadcrumb_combinations`, `search_by_label_returns_matching_notes`, `search_by_filename_wildcard`, `search_by_path_wildcard`, `path_search_with_underscore_does_not_treat_as_wildcard`, `filename_search_with_underscore_does_not_treat_as_wildcard`, `fts_term_with_metachar_does_not_error`, `breadcrumb_term_with_metachar_does_not_error` | `db.pool().begin()` + `insert_notes(&mut tx, …)` + `super::search_terms(db.pool(), q)` | `db.apply(added(…))` + `db.search(q)` |
| C — side effects | `labels_are_persisted_on_note_insert`, `reindexing_a_note_drops_removed_labels`, `labels_are_removed_on_note_delete`, `rename_note_updates_labels`, `rename_directory_renames_direct_children_note_rows`, `rename_directory_updates_labels`, `delete_directory_removes_labels`, `delete_directory_with_underscore_does_not_touch_siblings`, `delete_directory_no_trailing_slash_does_not_match_sibling_prefix` | same insert + `SELECT … FROM labels/notes` | `apply` + mutation method + `label_counts` / `notes_with_label` / `get_notes` / `get_all_notes` |
| pure | `test_search_terms_query_*` (SQL builder), `escape_like_pattern_*`, `open_*` | no pool | unchanged |

### Target file layout

| path | role |
|---|---|
| `core/src/index/mod.rs` | `NoteIndex` (methods now hold the query SQL), `IndexDiff` (+`Default`), the SQL builder, the transaction helpers, `#[cfg(test)] mod tests;`, the schema-seam `pool()` |
| `core/src/index/tests.rs` | the test module, with four helpers at the top |

---

### Task 1: Move the test module to `core/src/index/tests.rs`

Pure relocation. The module body moves verbatim; `mod.rs` keeps a `#[cfg(test)] mod tests;` line. A child module sees its parent's private items, so `build_search_sql_query`, `pool()`, `insert_notes` etc. stay reachable as `super::…`.

**Files:**
- Create: `core/src/index/tests.rs`
- Modify: `core/src/index/mod.rs` (lines 2155-4228: the `#[cfg(test)] mod tests { … }` block)

**Interfaces:**
- Produces: `core/src/index/tests.rs` beginning with `use super::*;`, containing every test that was in `mod.rs`.

- [ ] **Step 1: Record the baseline test count**

Run: `cargo test -p kimun_core --lib index::tests 2>&1 | grep 'test result'`
Expected: one line `test result: ok. N passed; …`. Write N down; it must be the same after the move.

- [ ] **Step 2: Cut the module body into the new file**

Verify the boundaries first — they are exact as of this plan but shift if the file was edited:

Run: `grep -n '^#\[cfg(test)\]$' core/src/index/mod.rs | tail -1; grep -n '^mod tests {$' core/src/index/mod.rs; wc -l core/src/index/mod.rs`
Expected: `2155:#[cfg(test)]`, `2156:mod tests {`, `4228 core/src/index/mod.rs`. If they differ, use the numbers printed below.

Then (with `A` = the `mod tests {` line + 1, `Z` = the last line − 1):

```bash
cd the repository root
sed -n '2157,4227p' core/src/index/mod.rs > core/src/index/tests.rs
head -n 2154 core/src/index/mod.rs > /tmp/index_mod.rs && mv /tmp/index_mod.rs core/src/index/mod.rs
printf '#[cfg(test)]\nmod tests;\n' >> core/src/index/mod.rs
git add -N core/src/index/tests.rs
cargo fmt -p kimun_core
```

The first line of `tests.rs` must now be `    use super::*;` (rustfmt de-indents it). The last three lines of `mod.rs` must be a blank line, `#[cfg(test)]`, `mod tests;`.

- [ ] **Step 3: Verify the count is unchanged**

Run: `cargo test -p kimun_core --lib index::tests 2>&1 | grep 'test result'`
Expected: `N passed` — the same N as Step 1.

Run: `cargo clippy -p kimun_core --all-targets -- -D warnings 2>&1 | tail -2` — Expected: clean (`tests.rs` needs no `#![allow]`; if clippy flags an unused import that was masked before, delete the import).

- [ ] **Step 4: Report green; do not commit.**

---

### Task 2: `IndexDiff: Default`, the test helpers, and the 13 query tests through the interface

**Files:**
- Modify: `core/src/index/mod.rs` (`IndexDiff` derives)
- Modify: `core/src/index/tests.rs` (helpers at the top; the B tests; `label_search_uses_index`'s setup)

**Interfaces:**
- Produces (in `tests.rs`, used by Task 3):
  - `async fn open_temp() -> (tempfile::TempDir, NoteIndex)`
  - `fn note(path: &str, body: &str) -> (NoteEntryData, String)`
  - `fn added(entries: Vec<(NoteEntryData, String)>) -> IndexDiff`
  - `fn modified(entries: Vec<(NoteEntryData, String)>) -> IndexDiff`
  - `fn paths<T>(rows: &[(NoteEntryData, T)]) -> Vec<String>` — sorted
  - `fn sorted_paths(paths: Vec<VaultPath>) -> Vec<String>` — sorted
- Consumes: `NoteIndex::{open, apply, search, rename_note, close}`, `IndexDiff` (pub fields).

- [ ] **Step 1: Give `IndexDiff` a `Default`**

In `core/src/index/mod.rs`, the struct at ~line 126 has no derives. Add `#[derive(Default)]` directly above `pub struct IndexDiff {` (below its doc comment). All three fields are `Vec`s.

- [ ] **Step 2: Add the helpers at the top of `tests.rs`**

Immediately after `use super::*;`:

```rust
use crate::nfs::{NoteEntryData, VaultPath};

/// A fresh index in a per-test temp dir. The `TempDir` is returned so the
/// caller keeps it alive for the index's lifetime.
async fn open_temp() -> (tempfile::TempDir, NoteIndex) {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("kimun.sqlite");
    let db = NoteIndex::open(&file::IndexFile::at(crate::system::sys(&db_path)))
        .await
        .unwrap();
    (tmp, db)
}

/// One note as `apply` takes it: the entry (size from the body, mtime 0)
/// paired with its text.
fn note(path: &str, body: &str) -> (NoteEntryData, String) {
    (
        NoteEntryData {
            path: VaultPath::note_path_from(path),
            size: body.len() as u64,
            modified_secs: 0,
        },
        body.to_string(),
    )
}

/// An `IndexDiff` that only adds.
fn added(entries: Vec<(NoteEntryData, String)>) -> IndexDiff {
    IndexDiff {
        to_add: entries,
        ..Default::default()
    }
}

/// An `IndexDiff` that only modifies (re-indexes existing notes).
fn modified(entries: Vec<(NoteEntryData, String)>) -> IndexDiff {
    IndexDiff {
        to_modify: entries,
        ..Default::default()
    }
}

/// The paths of query rows, sorted — the interface promises no row order.
fn paths<T>(rows: &[(NoteEntryData, T)]) -> Vec<String> {
    let mut v: Vec<String> = rows.iter().map(|(e, _)| e.path.to_string()).collect();
    v.sort();
    v
}

/// `VaultPath`s as sorted strings — same reason as [`paths`].
fn sorted_paths(paths: Vec<VaultPath>) -> Vec<String> {
    let mut v: Vec<String> = paths.into_iter().map(|p| p.to_string()).collect();
    v.sort();
    v
}
```

If `tests.rs` already has a `use crate::nfs::…` at module level, merge rather than duplicate; per-test `use crate::nfs::{NoteEntryData, VaultPath};` lines inside the rewritten tests are deleted as each test is rewritten.

- [ ] **Step 3: Rewrite the 13 query tests — worked example, then the rule**

`search_by_label_returns_matching_notes` today (abridged):

```rust
let tmp = tempfile::TempDir::new().unwrap();
let db_path = tmp.path().join("kimun.sqlite");
let db = super::NoteIndex::open(&file::IndexFile::at(crate::system::sys(&db_path))).await.unwrap();
let entries = vec![(NoteEntryData { path: VaultPath::note_path_from("/a.md"), size: 10, modified_secs: 0 }, "a #important #todo".to_string()), /* b, c */];
let mut tx = db.pool().begin().await.unwrap();
super::insert_notes(&mut tx, &entries).await.unwrap();
tx.commit().await.unwrap();
let results = super::search_terms(db.pool(), "#important").await.unwrap();
let paths: Vec<String> = results.iter().map(|(e, _)| e.path.to_string()).collect();
assert_eq!(paths, vec!["/a.md".to_string()]);
```

becomes:

```rust
let (_tmp, db) = open_temp().await;
db.apply(added(vec![
    note("/a.md", "a #important #todo"),
    note("/b.md", "b #todo"),
    note("/c.md", "c plain"),
]))
.await
.unwrap();

let results = db.search("#important").await.unwrap();
assert_eq!(paths(&results), vec!["/a.md"]);

let results = db.search("#important #todo").await.unwrap();
assert_eq!(paths(&results), vec!["/a.md"]);

let results = db.search("#nope").await.unwrap();
assert!(results.is_empty());

db.close().await;
```

The rule, applied to every test in the B list of § Test inventory:
1. The `TempDir` + `NoteIndex::open` prologue → `let (_tmp, db) = open_temp().await;`.
2. Each `NoteEntryData { path: VaultPath::note_path_from(P), size: …, modified_secs: … }` paired with a body `B` → `note(P, B)`. (`size`/`modified_secs` do not affect any query; the helper's values are fine.)
3. `let mut tx = db.pool().begin()…; super::insert_notes(&mut tx, &entries)…; tx.commit()…` → `db.apply(added(entries)).await.unwrap();`.
4. `super::search_terms(db.pool(), Q)` → `db.search(Q)`.
5. In `link_search_follows_rename`, `super::rename_note(&mut tx, &from, &to)` (the transaction-level helper) → after the `apply`, `db.rename_note(&from, &to, &[]).await.unwrap();` (the method; no rewritten backlink victims in that test).
6. Every `let paths: Vec<String> = r.iter().map(|(e, _)| e.path.to_string()).collect();` → `paths(&r)`; where the expected side lists more than one path, sort it (write it in sorted order) — the interface promises no order.
7. Tests that only assert `results.is_empty()` / `.len()` / `.is_ok()` keep those assertions.
8. Delete the per-test `use crate::nfs::…` line if the module-level import now covers it.

Also `label_search_uses_index` (an A test): apply rule 1–3 to its *setup* (it inserts one note), keep its `EXPLAIN QUERY PLAN` through `db.pool()` untouched.

- [ ] **Step 4: Run the index tests**

Run: `cargo test -p kimun_core --lib index::tests 2>&1 | grep -E 'test result|FAILED|panicked'`
Expected: same N as Task 1, all `ok`. A test that fails only on order → fix the *expected* vector's order (rule 6), never the query.

Run: `grep -c 'super::search_terms(' core/src/index/tests.rs` — Expected: `0`.
Run: `grep -n 'insert_notes\|update_notes' core/src/index/tests.rs` — Expected: only the C tests (Task 3 removes those).

- [ ] **Step 5: Clippy on the crate; report green; do not commit.**

Run: `cargo clippy -p kimun_core --all-targets -- -D warnings 2>&1 | tail -2` — Expected: clean.

---

### Task 3: The 9 side-effect tests through the interface

Each test keeps its name and the fact it pins; only setup and assertions change. Setup follows Task 2's rules; assertions use the query methods per the table below. All multi-row comparisons go through `paths` / `sorted_paths` (sorted).

**Files:**
- Modify: `core/src/index/tests.rs`

**Interfaces:**
- Consumes: Task 2's helpers; `NoteIndex::{apply, delete_notes, rename_note, rename_directory, delete_directories, list_labels, label_counts, notes_with_label, get_notes, get_all_notes, close}`.

- [ ] **Step 1: Rewrite each test per this table**

| test | mutation (after `db.apply(added(..))`) | old assertion (raw SQL) | new assertion |
|---|---|---|---|
| `labels_are_persisted_on_note_insert` | — (body `"Title\n\nbody with #foo and #Foo and #bar"`) | `SELECT name, path FROM labels ORDER BY name` == [(bar,p),(foo,p)] | `assert_eq!(db.label_counts().await.unwrap(), vec![("bar".to_string(), 1), ("foo".to_string(), 1)], "labels stored deduped + lowercased");` and `assert_eq!(sorted_paths(db.notes_with_label("foo").await.unwrap()), vec![path.to_string()]);` |
| `reindexing_a_note_drops_removed_labels` | `db.apply(modified(vec![note("/n.md", "after #keep only")])).await.unwrap();` (v1 was `added(vec![note("/n.md", "before #draft #keep")])`) | `SELECT name FROM labels WHERE path=?` == [keep] | `let mut labels = db.list_labels().await.unwrap(); labels.sort(); assert_eq!(labels, vec!["keep"], "reindex must drop labels no longer present"); assert!(db.notes_with_label("draft").await.unwrap().is_empty());` |
| `labels_are_removed_on_note_delete` | `db.delete_notes(std::slice::from_ref(&path)).await.unwrap();` | `count(*) FROM labels WHERE path=?` == 0 | `assert!(db.label_counts().await.unwrap().is_empty());` |
| `rename_note_updates_labels` | `db.rename_note(&from, &to, &[]).await.unwrap();` | 0 rows at old path; [foo] at new | `assert_eq!(sorted_paths(db.notes_with_label("foo").await.unwrap()), vec![to.to_string()], "label follows the rename and leaves nothing at the old path");` |
| `rename_directory_renames_direct_children_note_rows` | `db.rename_directory(&VaultPath::new("/old_dir"), &VaultPath::new("/new_dir")).await.unwrap();` | `SELECT path, basePath FROM notes` == [(/new_dir/note.md,/new_dir),(/new_dir/sub/deep.md,/new_dir/sub)] | `assert_eq!(paths(&db.get_all_notes().await.unwrap()), vec!["/new_dir/note.md", "/new_dir/sub/deep.md"]);` then the basePath halves: `assert_eq!(paths(&db.get_notes(&VaultPath::new("/new_dir"), false).await.unwrap()), vec!["/new_dir/note.md"], "direct child re-based");` and `assert_eq!(paths(&db.get_notes(&VaultPath::new("/new_dir/sub"), false).await.unwrap()), vec!["/new_dir/sub/deep.md"], "nested child re-based");` |
| `rename_directory_updates_labels` | same `rename_directory` | `SELECT name, path FROM labels` == [(moved,/new_dir/note.md)] | `assert_eq!(sorted_paths(db.notes_with_label("moved").await.unwrap()), vec!["/new_dir/note.md"]); assert_eq!(db.label_counts().await.unwrap(), vec![("moved".to_string(), 1)]);` |
| `delete_directory_removes_labels` | `db.delete_directories(&[VaultPath::new("/sub")]).await.unwrap();` | `count(*) FROM labels` == 0 | `assert!(db.label_counts().await.unwrap().is_empty());` |
| `delete_directory_with_underscore_does_not_touch_siblings` | `db.delete_directories(&[VaultPath::new("/my_dir")]).await.unwrap();` | notes == [sibling]; sibling label count == 1 | `assert_eq!(paths(&db.get_all_notes().await.unwrap()), vec![sibling.to_string()], "sibling /myXdir/b.md must be untouched"); assert_eq!(sorted_paths(db.notes_with_label("s").await.unwrap()), vec![sibling.to_string()], "sibling label preserved");` |
| `delete_directory_no_trailing_slash_does_not_match_sibling_prefix` | `db.delete_directories(&[VaultPath::new("/notes")]).await.unwrap();` | notes == [sibling] | `assert_eq!(paths(&db.get_all_notes().await.unwrap()), vec![sibling.to_string()], "sibling /notes_archive/ must not be deleted");` |

Notes:
- `label_counts()` returns `Vec<(String, i64)>` ordered by name — compare directly.
- `list_labels()` and `notes_with_label()` promise no order — sort (helpers above).
- Where a test today inserts several notes in one transaction, put them in one `added(vec![...])`.
- The mutation methods take `&VaultPath`s exactly as the old transaction helpers did; `rename_note`'s third argument is the rewritten-backlinks slice, empty here.

- [ ] **Step 2: Run the index tests**

Run: `cargo test -p kimun_core --lib index::tests 2>&1 | grep -E 'test result|FAILED|panicked'`
Expected: same N, all `ok`.

- [ ] **Step 3: Confirm the pool seam is now the schema seam only**

Run: `grep -n 'pool()' core/src/index/tests.rs`
Expected: hits only inside `labels_table_exists_after_create_tables`, `label_search_uses_index`, `reopen_self_heals_outdated_schema` (there it is `vault.index.pool()`), `open_preserves_current_schema` — 8 lines in total.

Run: `grep -n 'begin()\|insert_notes\|update_notes\|super::delete_notes\|super::rename_\|super::delete_directories' core/src/index/tests.rs`
Expected: no output.

- [ ] **Step 4: Clippy; report green; do not commit.**

---

### Task 4: Fold the free query functions into the `NoteIndex` methods; document the schema seam

**Files:**
- Modify: `core/src/index/mod.rs` — the 12 methods (~lines 439-516) and the 12 free functions (`get_all_notes` ~1234, `list_labels` ~1242, `suggest_notes_by_prefix` ~1288, `suggest_tags_by_prefix` ~1328, `label_counts` ~1354, `notes_with_label` ~1362, `search_terms` ~1371, `search_note_by_name` ~1434, `search_note_by_path` ~1445, `get_notes` ~1457, `get_backlinks` ~1482, `get_notes_sections` ~1503); the `#[cfg(test)] impl NoteIndex { fn pool }` block (~531)

**Interfaces:**
- Produces: the same 12 `pub(crate)` method signatures, now holding the SQL. No free query functions remain.
- Consumes: nothing new.

- [ ] **Step 1: Fold — worked example, then the rule**

`list_labels` today:

```rust
    pub(crate) async fn list_labels(&self) -> Result<Vec<String>, DBError> {
        list_labels(&self.pool).await
    }
    // …
async fn list_labels(pool: &SqlitePool) -> Result<Vec<String>, DBError> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT DISTINCT name FROM labels")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(n,)| n).collect())
}
```

becomes one method, the free function deleted:

```rust
    pub(crate) async fn list_labels(&self) -> Result<Vec<String>, DBError> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT DISTINCT name FROM labels")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(|(n,)| n).collect())
    }
```

The rule, for each of the 12:
1. Move the free function's doc comment (if any — `get_backlinks` and `get_notes_sections` carry substantial ones) onto the method, above any doc the method already has.
2. Replace the method body with the free function's body; every `pool` → `&self.pool` (`fetch_all(pool)` → `fetch_all(&self.pool)`, `fetch_one(pool)`, `execute(pool)` likewise).
3. Where the method called the free function with `&path.canonical()` (`search_note_by_path`, `get_notes`, `get_backlinks`, `get_notes_sections`), open the body with `let path = path.canonical();` and let the body use `path` (as `&path` where the old body took `path: &VaultPath`). Where the method passed other arguments through (`search_query`, `name`, `prefix`, `limit`, `recursive`), the names already match.
4. `search`: the free function is named `search_terms` (it shadows the `search_terms` *module* only inside its own body, which is why the module was imported as `use search_terms::{OrderBy, SearchTerms};`). After the fold, the method body refers to `SearchTerms::from_query_string` and `build_search_sql_query_inner` exactly as before; nothing renames.
5. Delete the free function. Do not touch `insert_notes`, `update_notes`, `delete_notes`, `save_note`, `rename_note`, `rename_directory`, `delete_directories`, `delete_directory`, `note_hash`, `notes_under`, `upsert_notes_batched`, the bulk machinery, `schema_is_current`, `init_db`, `delete_db`, `create_tables` — those are the transaction-scoped implementation and stay.
6. If a folded body used a helper only it used (e.g. a local closure), it moves with it.

- [ ] **Step 2: Rewrite the pool accessor's doc**

Replace the `#[cfg(test)] impl NoteIndex { … fn pool … }` block with:

```rust
#[cfg(test)]
impl NoteIndex {
    /// The schema seam: for tests of the schema itself — the version stamp,
    /// self-heal on open, query plans — which assert facts the interface
    /// cannot observe. Behaviour tests never use it: they apply an
    /// [`IndexDiff`] and query (CONTEXT.md, NoteIndex; ADR-0008 as amended).
    fn pool(&self) -> &SqlitePool {
        &self.pool
    }
}
```

- [ ] **Step 3: Build, test, and confirm nothing free is left**

Run: `cargo build -p kimun_core 2>&1 | grep -E '^(warning|error)' | head` — Expected: nothing (an unused-import warning for `SqlitePool` in a `use` line means a signature still names it — that is fine as long as the type is still used by the transaction helpers; only delete an import the compiler reports unused).
Run: `cargo test -p kimun_core --lib index::tests 2>&1 | grep -E 'test result|FAILED|panicked'` — Expected: same N, all `ok`.
Run: `grep -nE '^async fn (search_terms|search_note_by_name|search_note_by_path|get_notes|get_all_notes|get_backlinks|get_notes_sections|list_labels|label_counts|notes_with_label|suggest_notes_by_prefix|suggest_tags_by_prefix)\(' core/src/index/mod.rs` — Expected: no output.
Run: `grep -c 'pool: &SqlitePool' core/src/index/mod.rs` — Expected: only the lifecycle/schema helpers (`schema_is_current`, `init_db`, `delete_db`, `create_tables`, `save_note`, `upsert_notes_batched`…) — roughly 6–8, none of them a query.

- [ ] **Step 4: The whole workspace, since `NoteVault` forwards to these methods**

Run: `cargo test --workspace 2>&1 | grep -E 'test result|FAILED|panicked'` — Expected: all `ok`.
Run: `cargo clippy --workspace --all-targets -- -D warnings 2>&1 | tail -2` — Expected: clean.

- [ ] **Step 5: Report green; do not commit.**

---

### Task 5: The full gate

No code. Run the seven gates from § Global Constraints and record each result. Expected: `fmt` silent; boundary grep prints nothing (its exit code 1 means "no matches"); `check-host-fs.py` prints its one OK line; clippy clean; bench-profile check clean; docs generated with no warnings (the moved doc comments must not carry intra-doc links to private items — `[`link_subquery`]` in `get_backlinks`'s doc is such a link: `cargo doc -D warnings` will say so; change it to plain backticks); tests all `ok`.

- [ ] **Step 1: Run the gate; fix only what the gate names inside files this plan touched; report the seven results and stop.** The user commits.

---

## Self-review

- **Spec coverage.** D1 → Task 4. D2 → Tasks 2 (B + `label_search_uses_index` setup), 3 (C), 4 Step 2 (schema-seam doc); ADR-0008 and CONTEXT.md already amended. D3 → Task 1. D4 → every task's "same N" check. D5 → done before the plan.
- **Placeholders.** None: Task 2 gives the worked example plus a mechanical rule; Task 3 gives every test's exact new assertion; Task 4 gives the worked example plus the per-function rule with the four `.canonical()` cases named.
- **Type consistency.** `paths<T>(&[(NoteEntryData, T)])` covers both `search`/`get_*` rows (`(NoteEntryData, NoteContentData)`); `sorted_paths(Vec<VaultPath>)` covers `notes_with_label`; `label_counts` compares `Vec<(String, i64)>` with `("x".to_string(), 1)` literals; `rename_note(&from, &to, &[])` matches `rename_note(&self, &VaultPath, &VaultPath, &[(NoteEntryData, String)])`; `delete_notes(std::slice::from_ref(&path))` matches `&[VaultPath]`.
