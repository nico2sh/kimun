mod cards;
pub(crate) mod file;
mod filters;
mod implicit;
mod match_expr;
mod pool;
pub(crate) mod query_lexer;
pub(crate) mod search_filter;
pub(crate) mod search_terms;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub(crate) use cards::IndexedCard;
use cards::{bulk_delete_content, card_slot, replace_cards, CardSlot, RowKind};
pub use filters::PropertySortValue;
use filters::{
    add_forward_links_query, add_links_query, add_properties_query, cmp_property_sort_keys,
    instant_seconds, link_form, link_points_at_sql, property_sort_keys, LINK_FORM_PATH,
};
use implicit::rederive_implicit;
pub(crate) use implicit::ImplicitProps;
use log::{debug, error};
use match_expr::{add_fts_query, scoring_match_expression};
use pool::IndexPool;
use rusqlite::types::ToSql;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row, Transaction};
use search_filter::{Filter, FilterKind, MatchMode};
use search_terms::{LabelFilter, OrderBy, SearchTerms};

use crate::nfs::synonyms::Synonyms;
use crate::note::properties::{
    date_in_text, format_datetime, format_number, search_form, PropertySet,
};
use crate::note::stemming::stem_text;
use crate::note::{
    ContentChunk, LinkType, NoteContentData, NoteDetails, PropertyKind, PropertyValue,
};

fn row_to_note_entry(row: &Row<'_>) -> rusqlite::Result<(NoteEntryData, NoteContentData)> {
    let path: String = row.get("path")?;
    let title: String = row.get("title")?;
    let size: i64 = row.get("size")?;
    let modified: i64 = row.get("modified")?;
    let hash: String = row.get("hash")?;

    let hash_val: u64 = hash.parse().unwrap_or_else(|e| {
        // A non-numeric hash means a corrupt row (or schema drift). Falling
        // back to 0 lets indexing continue but flags the issue loudly so the
        // operator can rebuild the index.
        log::warn!(
            "Non-numeric hash in DB for {}: {} ({}). Treating as 0.",
            path,
            hash,
            e
        );
        0
    });

    let note_path = VaultPath::new(&path);
    let entry = NoteEntryData {
        path: note_path,
        size: size as u64,
        modified_secs: modified as u64,
    };
    let content = NoteContentData::new(title, hash_val);
    Ok((entry, content))
}

use super::error::DBError;

/// Runs `sql` through the connection's statement cache and maps every row
/// with `map`. For SQL whose text does not change between calls; a query
/// built per call goes through [`query_rows_uncached`].
fn query_rows<T, P, F>(conn: &Connection, sql: &str, params: P, map: F) -> Result<Vec<T>, DBError>
where
    P: rusqlite::Params,
    F: FnMut(&Row<'_>) -> rusqlite::Result<T>,
{
    let mut stmt = conn.prepare_cached(sql).map_err(DBError::sqlite)?;
    let rows = stmt.query_map(params, map).map_err(DBError::sqlite)?;
    rows.collect::<Result<_, _>>().map_err(DBError::sqlite)
}

/// [`query_rows`] for SQL built per call (a search, a chunk of `IN (?, …)`),
/// which would only push the reused statements out of the cache.
fn query_rows_uncached<T, P, F>(
    conn: &Connection,
    sql: &str,
    params: P,
    map: F,
) -> Result<Vec<T>, DBError>
where
    P: rusqlite::Params,
    F: FnMut(&Row<'_>) -> rusqlite::Result<T>,
{
    let mut stmt = conn.prepare(sql).map_err(DBError::sqlite)?;
    let rows = stmt.query_map(params, map).map_err(DBError::sqlite)?;
    rows.collect::<Result<_, _>>().map_err(DBError::sqlite)
}

/// The note rows of a search query. The query builder numbers every value it
/// pushes (`?N`), but a filter can push one that its SQL does not use (the
/// end of a partial date under `<` or `>=`). So, as before the Index pool,
/// value `N` binds to `?N` and values past the last placeholder are ignored,
/// where a plain rusqlite bind would refuse the count.
fn query_search_rows(
    conn: &Connection,
    sql: &str,
    params: &[String],
) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
    let mut stmt = conn.prepare(sql).map_err(DBError::sqlite)?;
    let placeholders = stmt.parameter_count();
    for (i, value) in params.iter().take(placeholders).enumerate() {
        stmt.raw_bind_parameter(i + 1, value)
            .map_err(DBError::sqlite)?;
    }
    let mut rows = stmt.raw_query();
    let mut notes = Vec::new();
    while let Some(row) = rows.next().map_err(DBError::sqlite)? {
        notes.push(row_to_note_entry(row).map_err(DBError::sqlite)?);
    }
    Ok(notes)
}

/// Runs one statement through the statement cache.
fn execute_cached<P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> Result<(), DBError> {
    conn.prepare_cached(sql)
        .and_then(|mut stmt| stmt.execute(params))
        .map_err(DBError::sqlite)?;
    Ok(())
}

/// The note rows `sql` selects, mapped through [`row_to_note_entry`].
fn query_notes<P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
    query_rows(conn, sql, params, row_to_note_entry)
}

/// All columns after `path` for `SELECT … FROM notes` queries. Used to build
/// qualified column lists without `.split_once` + `.unwrap()`.
const NOTE_COLUMNS_REST: &str = "title, size, modified, hash, noteName";

/// Column list shared by every `SELECT … FROM notes` query that maps rows
/// through `row_to_note_entry`. Order must match the `try_get` calls there.
const NOTE_COLUMNS: &str = "path, title, size, modified, hash, noteName";

/// Prefixes each comma-separated column name in `cols` with `prefix.`, useful
/// for join queries that disambiguate which table a column comes from.
fn qualify_columns(prefix: &str, cols: &str) -> String {
    cols.split(", ")
        .map(|c| format!("{}.{}", prefix, c))
        .collect::<Vec<_>>()
        .join(", ")
}

use super::{
    nfs::{with_note_extension, NoteEntryData, PATH_SEPARATOR},
    VaultPath,
};

// 0.10: Added `links(source)` and `notes(noteName)` indexes so the forward-link
//       filter `>`/`fwd:` and bare-name source resolution are index-served
//       instead of full scans. Bump forces a clean reindex.
// 0.8: Tightened hashtag word-boundary rule — `##tag`, `#tag#more`, and
//      similar adjacent-`#` patterns are no longer treated as labels. Bump
//      forces a clean reindex so the `labels` table drops the stale rows
//      that the old extractor produced.
// 0.7: Dropped the redundant `labels_by_name` index (the PK autoindex
//      sqlite_autoindex_labels_1 already covers WHERE name = ? lookups).
//      Bump forces a clean reindex so existing 0.6 installs drop the dead
//      index on next launch.
// 0.6: Added `labels` table populated from hashtags in note bodies. Bump
//      forces a clean reindex so the table is filled for existing vaults.
// 0.5: BREADCRUMB_SEP changed from `>` to `\x1f`. Bump forces a clean
//      reindex so stale rows with the old separator are rewritten.
// 0.9: Added `dest_name` column + index to `links` (bare lowercased filename
//      of each link destination) so the `>`/`lk:` link filter matches notes
//      by name with an indexed lookup instead of a leading-`%` scan. Bump
//      forces a clean reindex so the column is populated for existing vaults.
// 0.11: Note paths are now stored in one canonical (vault-absolute) form.
// Existing vaults may hold rows written in relative form (or
//       relative+absolute duplicates) that canonical reads no longer match.
//       Bump forces a clean reindex so every row is rewritten canonical and
//       stale duplicates are dropped.
// 0.12: Added the `properties` table (typed frontmatter key/values) and the
//       frontmatter `tags:` → `labels` unification. Bump forces a clean
//       reindex so existing vaults get both populated.
// 0.13: Added `property_keys` (which keys each note has, valued or not, for
//       the `%key` has-property filter). Bump forces a clean reindex so it is
//       filled — and drops 0.12 builds' value-less empty-list rows.
// 0.14: `property_keys.value_type` (each key's kind, `list` for an empty
//       list) so a key's vault-wide type counts every note that has it; and a
//       heading directly above a fenced code block is no longer dropped from
//       its chunk's breadcrumb. Bump forces a clean reindex so both reach
//       existing vaults.
// 0.15: property keys and values are indexed accent-stripped as well as
//       lowercased (`search_form`), so `e` finds `é`. Bump forces a clean
//       reindex so existing rows are rewritten folded.
// 0.16: text that is exactly a date or date-time (a TOML string, Hugo's
//       quoted dates) is indexed as one, as YAML's bare dates already were.
//       Bump forces a clean reindex so those rows compare as dates.
// 0.17: date and date-time rows carry their instant (seconds since 1970,
//       UTC) in `value_num`, so they compare and sort as instants; inline
//       HTML no longer cuts headings or lines, and every line of a list item
//       is indexed. Bump forces a clean reindex so both reach existing vaults.
// 0.18: chunks, links and tags come from one walk over the note as written
//       (a plain CommonMark parse; wikilinks recognised with the editor's
//       pattern — pulldown-cmark's wikilink extension is deliberately unused —
//       and hashtags handled inside it):
//       wikilinks in code are no longer links, reference links and autolinks
//       are recorded, a `#`-prefixed setext heading is kept, and a title
//       renders like its heading or line. Bump forces a clean reindex.
// 0.19: links carry their form (`links.form`: `name` for a wikilink by name,
//       `path` for an exact path); markdown link destinations are canonical
//       (vault-absolute) paths, a bare `[x](dup.md)` resolved against the
//       linking note's folder; wikilinks to non-note files (`![[pic.png]]`,
//       `[[doc.pdf]]`) are no longer note links. Bump forces a clean reindex.
// 0.20: `notesContent` is an FTS5 table with the columns path, breadcrumb,
//       text, stemmed (English and Spanish stems) and keywords, plus an
//       unindexed `kind` column (`card` for a note's card row). The notes
//       table gains `card_hash` (the indexed card file's hash) and
//       `card_terms` (the card words every section row also carries), and
//       `appData` keeps an `implicit_fingerprint` of the implicit property
//       settings. Markdown link destinations are percent-decoded
//       (`my%20page.md` is stored as `/…/my page.md`). Bump forces a clean
//       reindex.
// 0.21: Tag names take `-`, `/` and Unicode letters, digits and marks
//       (adr/0081). Bump forces a clean reindex so `#foo-bar` is stored as
//       the label `foo-bar`, not `foo`.
const VERSION: &str = "0.21";

/// `bm25()` column weights, in table order: path, breadcrumb, text, stemmed,
/// keywords, kind. The kind is unindexed. The path is indexed so a plain
/// term finds a note by a word of its path, but its weight is 0, so a
/// path-only match does not raise the rank.
/// The stemmed column only adds recall; its low weight keeps exact matches
/// ahead of stem matches.
const BM25_WEIGHTS: &str = "0, 1.5, 1.0, 0.5, 2.0, 0";

/// The `notesContent` FTS5 table. [`BM25_WEIGHTS`] follows its column order.
const NOTES_CONTENT_SCHEMA: &str = "CREATE VIRTUAL TABLE notesContent USING fts5(
    path,
    breadcrumb,
    text,
    stemmed,
    keywords,
    kind UNINDEXED,
    tokenize = 'unicode61 remove_diacritics 2'
)";

/// A search hit with its relevance. `score` is `Some` when the query had
/// free-text or `@` terms; higher is better.
#[derive(Debug, Clone)]
pub struct ScoredNote {
    pub entry: NoteEntryData,
    pub content: NoteContentData,
    pub score: Option<f64>,
}

/// Whether `stored` is a newer schema version than `current`. Versions are
/// dot-separated numbers compared part by part, so `0.100` is newer than
/// `0.19`. A string that is not a version is never newer: it heals.
fn is_newer_version(stored: &str, current: &str) -> bool {
    fn parts(v: &str) -> Option<Vec<u32>> {
        v.split('.').map(|p| p.parse().ok()).collect()
    }
    match (parts(stored), parts(current)) {
        (Some(s), Some(c)) => s > c,
        _ => false,
    }
}

/// The per-note tables a note write replaces whole: every row comes from the
/// note's text. `notesContent` is not one of them, because it also holds the
/// card row, which a note write keeps (see `NoteBatch::flush`).
const NOTE_DATA_TABLES: [&str; 3] = ["labels", "properties", "property_keys"];

/// Tables whose rows belong to one note through a `path` column. Every save,
/// rename and delete keeps all of them in step with the note, so a new
/// per-note table only has to be listed here (and in [`NOTE_DATA_TABLES`]
/// when a note write rebuilds it from the text).
const NOTE_PATH_TABLES: [&str; NOTE_DATA_TABLES.len() + 1] = note_path_tables();

/// `notesContent` followed by every entry of [`NOTE_DATA_TABLES`].
const fn note_path_tables() -> [&'static str; NOTE_DATA_TABLES.len() + 1] {
    let mut tables = ["notesContent"; NOTE_DATA_TABLES.len() + 1];
    let mut i = 0;
    while i < NOTE_DATA_TABLES.len() {
        tables[i + 1] = NOTE_DATA_TABLES[i];
        i += 1;
    }
    tables
}
#[cfg(test)]
pub(crate) const DB_FILE: &str = "kimun.sqlite";

/// The diff a vault sync walk produces and `NoteIndex::apply` consumes in
/// one atomic operation — the currency crossing the index's interface.
/// The order of `to_add` and `to_modify` is non-deterministic: they are
/// populated by parallel walker threads and entries land in the order each
/// thread completes its file read.
#[derive(Default)]
pub struct IndexDiff {
    /// Notes present in the vault but absent from the index, each paired with
    /// its full text content for FTS insertion.
    pub to_add: Vec<(NoteEntryData, String)>,
    /// Notes present in both the vault and the index whose content has
    /// changed, each paired with its current text content.
    pub to_modify: Vec<(NoteEntryData, String)>,
    /// Notes present in the index but no longer on disk, to be removed.
    pub to_delete: Vec<VaultPath>,
    /// Notes whose card file appeared, changed or went away, with the card
    /// now on disk. Applied after the notes, so a new note gets its card.
    pub(crate) cards: Vec<(VaultPath, Option<IndexedCard>)>,
}

/// The searchable index of the vault — search, suggestions, backlinks, and
/// the index's own lifecycle. The interface speaks in notes, queries, and
/// note links; SQLite, rusqlite, the Index pool, transactions, and schema versioning are
/// implementation and never cross it. Atomicity is carried by composite
/// operations ([`apply`](Self::apply), [`rename_note`](Self::rename_note))
/// rather than by exposing transactions.
#[derive(Debug, Clone)]
pub(crate) struct NoteIndex {
    pool: IndexPool,
    /// `true` while the index is valid but possibly *empty*: set when
    /// [`open`](Self::open) recreated a missing/outdated/invalid schema
    /// (self-heal) or when [`recreate`](Self::recreate) dropped the
    /// tables, cleared by [`mark_synced`](Self::mark_synced) once a vault
    /// sync pass has filled the index. Shared across clones (like the pool)
    /// so every handle agrees on readiness.
    healed: Arc<AtomicBool>,
    /// What decides a note's implicit `date` and `kind` properties.
    implicit: ImplicitProps,
}

impl NoteIndex {
    /// Opens the index at `db_path`, self-healing the schema: when the stored
    /// index is missing, outdated, or invalid, the tables are silently
    /// recreated, leaving a valid but empty index that the next sync pass
    /// fills. [`ready`](Self::ready) reports whether a heal
    /// happened.
    ///
    /// An index stamped by a **newer** schema version is the exception: the
    /// open fails with [`DBError::IndexNewer`] and the file is left as it is
    /// (see that variant for why a reindex does not override it).
    #[cfg(test)]
    pub(crate) async fn open(index_file: &file::IndexFile) -> Result<Self, DBError> {
        Self::open_with(
            index_file,
            ImplicitProps {
                journal: VaultPath::new(crate::DEFAULT_JOURNAL_PATH),
                wiki: None,
            },
        )
        .await
    }

    /// [`open`](Self::open) with the vault layout that decides the implicit
    /// properties. A stored index made with another layout is rebuilt.
    pub(crate) async fn open_with(
        index_file: &file::IndexFile,
        implicit: ImplicitProps,
    ) -> Result<Self, DBError> {
        let db_path = index_file.path().as_path().to_owned();
        if let Some(parent) = index_file.path().parent() {
            crate::system::ensure_dir(&parent).map_err(|e| DBError::Other(e.to_string()))?;
        }
        // The path is handed to SQLite as a path, never spliced into a
        // `sqlite:{}?mode=rwc` URL. A formatted URL has to survive URL parsing,
        // so the first `?` in it starts the query string — and on Windows every
        // canonicalized path opens with the verbatim prefix `\\?\`, which made
        // the rest of the path parse as a bogus query parameter and failed
        // every open. `?` and `#` in a vault's own directory name would do the
        // same on any platform. The pool's writer creates a missing file.
        let pool = pool::run_blocking(move || IndexPool::open(&db_path)).await?;

        // Only a *readable* schema that is missing or stale heals (the
        // "no such table" case is mapped to `Ok(false)` inside the probe).
        // A probe that errors — SQLITE_BUSY from a concurrent process,
        // transient I/O — propagates and fails the open: silently dropping
        // the tables of a healthy index on a transient error would destroy
        // a valid cache.
        let healed = if Self::schema_is_current(&pool, &implicit).await? {
            false
        } else {
            debug!("Index schema missing/outdated/invalid — recreating");
            init_db(&pool, &implicit).await?;
            true
        };

        Ok(Self {
            pool,
            healed: Arc::new(AtomicBool::new(healed)),
            implicit,
        })
    }

    /// `false` when the schema was healed ([`open`](Self::open)) or dropped
    /// ([`recreate`](Self::recreate)) and no sync pass has filled the index
    /// since. Fast paths use this to refuse to operate against an empty
    /// index without paying for a sync.
    pub(crate) fn ready(&self) -> bool {
        // Relaxed: the flag is advisory — it gates whether callers bother
        // with a sync, it does not publish index contents (the SQLite pool
        // provides the real synchronization). No happens-before is implied.
        !self.healed.load(Ordering::Relaxed)
    }

    /// The schema version stored in the index file.
    #[cfg(test)]
    pub(crate) async fn stored_version(&self) -> Result<String, DBError> {
        self.pool
            .read(|conn| {
                conn.query_row(
                    "SELECT value FROM appData WHERE name = 'version'",
                    [],
                    |row| row.get(0),
                )
                .map_err(DBError::sqlite)
            })
            .await
    }

    /// Records that a vault sync pass completed: the index now mirrors the
    /// vault on disk, so [`ready`](Self::ready) reports `true` from here on.
    pub(crate) fn mark_synced(&self) {
        self.healed.store(false, Ordering::Relaxed);
    }

    /// `true` when the stored schema version matches [`VERSION`]. A stored
    /// version that is newer than [`VERSION`] is an error, not a mismatch to
    /// heal: the index belongs to a newer app and must be left alone.
    async fn schema_is_current(
        pool: &IndexPool,
        implicit: &ImplicitProps,
    ) -> Result<bool, DBError> {
        let fingerprint = implicit.fingerprint();
        pool.read(move |conn| Self::schema_is_current_on(conn, &fingerprint))
            .await
    }

    /// [`schema_is_current`](Self::schema_is_current) on one connection.
    fn schema_is_current_on(conn: &Connection, fingerprint: &str) -> Result<bool, DBError> {
        let version: Option<String> = conn
            .query_row(
                "SELECT value FROM appData WHERE name = 'version'",
                [],
                |row| row.get(0),
            )
            .optional()
            .or_else(|e| {
                // No appData table at all — fresh or foreign file.
                if e.to_string().contains("no such table") {
                    return Ok(None);
                }
                Err(e)
            })
            .map_err(DBError::sqlite)?;
        match version {
            Some(v) => {
                debug!("DB Version: {}, current DB Version: {}", v, VERSION);
                if v != VERSION && is_newer_version(&v, VERSION) {
                    return Err(DBError::IndexNewer {
                        found: v,
                        supported: VERSION.to_string(),
                    });
                }
                if v != VERSION {
                    return Ok(false);
                }
                let stored: Option<String> = conn
                    .query_row(
                        "SELECT value FROM appData WHERE name = 'implicit_fingerprint'",
                        [],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(DBError::sqlite)?;
                Ok(stored.as_deref() == Some(fingerprint))
            }
            None => Ok(false),
        }
    }

    /// Drops every table and recreates the schema, leaving the index valid
    /// but empty — [`ready`](Self::ready) reports `false` until the full
    /// sync pass that callers are expected to run afterwards
    /// [`mark_synced`](Self::mark_synced)s.
    pub(crate) async fn recreate(&self) -> Result<(), DBError> {
        init_db(&self.pool, &self.implicit).await?;
        self.healed.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Applies a sync diff — adds, modifications, deletions — in one atomic
    /// operation.
    pub(crate) async fn apply(&self, diff: IndexDiff) -> Result<(), DBError> {
        let implicit = self.implicit.clone();
        self.pool
            .write(move |tx| {
                delete_notes(tx, &diff.to_delete)?;
                insert_notes(tx, &diff.to_add, &implicit)?;
                update_notes(tx, &diff.to_modify, &implicit)?;
                let cards: Vec<(&VaultPath, Option<&IndexedCard>)> = diff
                    .cards
                    .iter()
                    .filter(|(path, _)| !implicit.is_wiki_page(path))
                    .map(|(path, card)| (path, card.as_ref()))
                    .collect();
                replace_cards(tx, &cards)
            })
            .await
    }

    /// Renames a note's index rows and updates the rewritten backlink
    /// victims' chunks/links, atomically.
    pub(crate) async fn rename_note(
        &self,
        from: &VaultPath,
        to: &VaultPath,
        rewritten: &[(NoteEntryData, String)],
    ) -> Result<(), DBError> {
        let from = from.canonical();
        let to = to.canonical();
        let rewritten = rewritten.to_vec();
        let implicit = self.implicit.clone();
        self.pool
            .write(move |tx| {
                rename_note(tx, &from, &to)?;
                rederive_implicit(tx, &implicit, &from, &to)?;
                update_notes(tx, &rewritten, &implicit)
            })
            .await
    }

    pub(crate) async fn rename_directory(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<(), DBError> {
        let from = from.canonical();
        let to = to.canonical();
        let implicit = self.implicit.clone();
        self.pool
            .write(move |tx| {
                rename_directory(tx, &from, &to)?;
                for (path, _) in notes_under(tx, &to)? {
                    if let Some(old) = path.relocated(&to, &from) {
                        rederive_implicit(tx, &implicit, &old, &path)?;
                    }
                }
                Ok(())
            })
            .await
    }

    pub(crate) async fn delete_notes(&self, paths: &[VaultPath]) -> Result<(), DBError> {
        let canonical: Vec<VaultPath> = paths.iter().map(|p| p.canonical()).collect();
        self.pool
            .write(move |tx| delete_notes(tx, &canonical))
            .await
    }

    pub(crate) async fn delete_directories(
        &self,
        directories: &[VaultPath],
    ) -> Result<(), DBError> {
        let canonical: Vec<VaultPath> = directories.iter().map(|p| p.canonical()).collect();
        self.pool
            .write(move |tx| delete_directories(tx, &canonical))
            .await
    }

    /// Indexes one saved note and returns its computed content data (title
    /// + hash), so callers never parse the note a second time.
    pub(crate) async fn save_note(
        &self,
        entry_data: &NoteEntryData,
        note_details: &NoteDetails,
    ) -> Result<NoteContentData, DBError> {
        save_note(&self.pool, entry_data, note_details, &self.implicit).await
    }

    /// Runs a search and returns the matching notes in display order, without
    /// their relevance scores. See [`search_scored`](Self::search_scored).
    pub(crate) async fn search<S: AsRef<str>>(
        &self,
        search_query: S,
        synonyms: &Synonyms,
    ) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
        Ok(self
            .search_scored(search_query, synonyms)
            .await?
            .into_iter()
            .map(|s| (s.entry, s.content))
            .collect())
    }

    /// Runs a search. Order: the explicit `^` sort, then relevance (best
    /// BM25 section of the note, higher first), then lowercase title, then
    /// path. A query with no free-text or `@` terms has no score and falls
    /// back to title order. `synonyms` widens each plain term.
    pub(crate) async fn search_scored<S: AsRef<str>>(
        &self,
        search_query: S,
        synonyms: &Synonyms,
    ) -> Result<Vec<ScoredNote>, DBError> {
        let search_query = search_query.as_ref();
        let search_terms = SearchTerms::from_query_string(search_query);
        let (query, params) = build_search_sql_query_inner(&search_terms, synonyms);
        let order_by = search_terms.order_by().to_vec();

        if query.is_empty() {
            debug!("No query provided");
            return Ok(vec![]);
        }

        debug!("QUERY: {}", query);

        let scoring = scoring_match_expression(&search_terms, synonyms);
        let sort_keys: Vec<String> = order_by
            .iter()
            .filter_map(|ob| match ob {
                OrderBy::Property { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect();
        let found = self
            .pool
            .read(move |conn| {
                let rows = query_search_rows(conn, &query, &params)?;
                if rows.is_empty() {
                    return Ok(None);
                }
                let scores = scoring.map(|expr| note_scores(conn, &expr)).transpose()?;
                let mut prop_sort: HashMap<String, HashMap<String, PropertySortValue>> =
                    HashMap::new();
                for key in sort_keys {
                    if let std::collections::hash_map::Entry::Vacant(slot) = prop_sort.entry(key) {
                        let values = property_sort_keys(conn, slot.key())?;
                        slot.insert(values);
                    }
                }
                Ok(Some((rows, scores, prop_sort)))
            })
            .await?;
        let Some((rows, scores, prop_sort)) = found else {
            return Ok(vec![]);
        };

        let has_scores = scores.is_some();
        let scores = scores.unwrap_or_default();
        let mut result: Vec<ScoredNote> = rows
            .into_iter()
            .map(|(entry, content)| {
                let score = if has_scores {
                    scores.get(&entry.path.to_string()).copied()
                } else {
                    None
                };
                ScoredNote {
                    entry,
                    content,
                    score,
                }
            })
            .collect();

        result.sort_by(|a, b| {
            let (a_entry, a_content) = (&a.entry, &a.content);
            let (b_entry, b_content) = (&b.entry, &b.content);
            for ob in &order_by {
                let ord = match ob {
                    OrderBy::Title { asc } => {
                        let cmp = a_content
                            .title
                            .to_lowercase()
                            .cmp(&b_content.title.to_lowercase());
                        if *asc {
                            cmp
                        } else {
                            cmp.reverse()
                        }
                    }
                    OrderBy::FileName { asc } => {
                        let cmp = a_entry.path.to_string().cmp(&b_entry.path.to_string());
                        if *asc {
                            cmp
                        } else {
                            cmp.reverse()
                        }
                    }
                    OrderBy::Property { key, asc } => {
                        let values = &prop_sort[key];
                        cmp_property_sort_keys(
                            values.get(&a_entry.path.to_string()),
                            values.get(&b_entry.path.to_string()),
                            *asc,
                        )
                    }
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            // Relevance (higher first), then title, then path.
            let by_score = b
                .score
                .unwrap_or(f64::NEG_INFINITY)
                .total_cmp(&a.score.unwrap_or(f64::NEG_INFINITY));
            by_score
                .then_with(|| {
                    a_content
                        .title
                        .to_lowercase()
                        .cmp(&b_content.title.to_lowercase())
                })
                .then_with(|| a_entry.path.to_string().cmp(&b_entry.path.to_string()))
        });

        Ok(result)
    }

    pub(crate) async fn search_note_by_name<S: AsRef<str>>(
        &self,
        name: S,
    ) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
        let name = name.as_ref().to_lowercase();
        let sql = format!("SELECT {} FROM notes where noteName = ?", NOTE_COLUMNS);
        self.pool
            .read(move |conn| query_notes(conn, &sql, [name]))
            .await
    }

    pub(crate) async fn search_note_by_path(
        &self,
        path: &VaultPath,
    ) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
        let path = path.canonical();
        let sql = format!("SELECT {} FROM notes where path = ?", NOTE_COLUMNS);
        let path_string = path.to_string();
        // Should always return one or zero
        self.pool
            .read(move |conn| query_notes(conn, &sql, [path_string]))
            .await
    }

    pub(crate) async fn get_notes(
        &self,
        path: &VaultPath,
        recursive: bool,
    ) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
        let path = path.canonical();
        let (where_clause, bind_value) = if recursive {
            // The note's own `path`, not `basePath`: `basePath` is stored
            // without a trailing separator, so a `<dir>/`-prefixed LIKE would
            // miss the directory's direct children. Matching the full path
            // against the same `dir_prefix` the rename/delete wrappers use
            // keeps `/foo` from also matching a sibling `/foobar/`.
            (
                "path LIKE (? || '%') ESCAPE '\\'".to_string(),
                escape_like_pattern(&dir_prefix(&path)),
            )
        } else {
            ("basePath = ?".to_string(), path.to_string())
        };
        let sql = format!("SELECT {} FROM notes where {}", NOTE_COLUMNS, where_clause);
        self.pool
            .read(move |conn| query_notes(conn, &sql, [bind_value]))
            .await
    }

    /// Note counts grouped by containing directory (`basePath`), for every
    /// note inside `parent` at any depth, in one query. The rows include
    /// `parent`'s own base path (notes sitting directly in `parent`);
    /// callers fold the rows into per-child totals.
    pub(crate) async fn note_counts_by_base(
        &self,
        parent: &VaultPath,
    ) -> Result<Vec<(String, i64)>, DBError> {
        let parent = parent.canonical();
        let pattern = escape_like_pattern(&dir_prefix(&parent));
        self.pool
            .read(move |conn| {
                query_rows(
                    conn,
                    "SELECT basePath, COUNT(*) FROM notes \
                     WHERE path LIKE (? || '%') ESCAPE '\\' GROUP BY basePath",
                    [pattern],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .await
    }

    pub(crate) async fn get_all_notes(
        &self,
    ) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
        let query = format!("SELECT DISTINCT {} FROM notes", NOTE_COLUMNS);
        self.pool
            .read(move |conn| query_notes(conn, &query, []))
            .await
    }

    /// Backlinks of a *specific* note: notes with a link that points at it
    /// ([`link_points_at_sql`], the SQL twin of [`NoteTarget::matches`](crate::note::NoteTarget::matches)) — a
    /// path link to exactly this path, or a name link whose suffix this
    /// path ends with (`[[dup]]`, `[[work/dup]]` for `/a/work/dup.md`). An
    /// ambiguous name link is a backlink of every note it can point at.
    /// Index-served: the name pre-filter reads `links_by_dest_name`. This is
    /// narrower than the `<`/`lk:` search filter (see `link_subquery` in
    /// `filters.rs`), which matches written targets, not one note.
    pub(crate) async fn get_backlinks(
        &self,
        path: &VaultPath,
    ) -> Result<Vec<(NoteEntryData, NoteContentData)>, DBError> {
        let path = path.canonical();
        let sql = format!(
            "SELECT DISTINCT {cols} \
             FROM notes n \
             JOIN links l ON n.path = l.source \
             WHERE l.dest_name = ?1 AND {points_at}",
            cols = qualify_columns("n", NOTE_COLUMNS),
            points_at = link_points_at_sql("l", "?2"),
        );
        let bound = [path.get_name(), path.to_string()];
        self.pool
            .read(move |conn| query_notes(conn, &sql, bound))
            .await
    }

    /// The card row of a note: its text and keywords.
    #[cfg(test)]
    pub(crate) async fn card_row(
        &self,
        path: &VaultPath,
    ) -> Result<Option<(String, String)>, DBError> {
        let path = path.canonical().to_string();
        self.pool
            .read(move |conn| {
                conn.query_row(
                    "SELECT text, keywords FROM notesContent WHERE path = ? AND kind = ?",
                    params![path, RowKind::Card.as_str()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(DBError::sqlite)
            })
            .await
    }

    /// Whether the note at `path` is a wiki page, whose card is its
    /// frontmatter.
    pub(crate) fn is_wiki_page(&self, path: &VaultPath) -> bool {
        self.implicit.is_wiki_page(&path.canonical())
    }

    /// Whether the note at `path` is a wiki `index` or `log` note, which
    /// takes no card.
    pub(crate) fn is_wiki_reserved_note(&self, path: &VaultPath) -> bool {
        self.implicit.is_wiki_reserved_note(&path.canonical())
    }

    /// Replaces the card row of one note, or removes it. A path with no note
    /// row is left out.
    pub(crate) async fn set_card(
        &self,
        path: &VaultPath,
        card: Option<&IndexedCard>,
    ) -> Result<(), DBError> {
        let path = path.clone();
        let card = card.cloned();
        self.pool
            .write(move |tx| replace_cards(tx, &[(&path, card.as_ref())]))
            .await
    }

    /// The card file hash stored for each note under `path` that has a card
    /// file indexed, with the same scope as [`get_notes`](Self::get_notes).
    pub(crate) async fn card_hashes(
        &self,
        path: &VaultPath,
        recursive: bool,
    ) -> Result<HashMap<VaultPath, u64>, DBError> {
        let path = path.canonical();
        let (where_clause, bind_value) = if recursive {
            (
                "path LIKE (? || '%') ESCAPE '\\'",
                escape_like_pattern(&dir_prefix(&path)),
            )
        } else {
            ("basePath = ?", path.to_string())
        };
        let sql = format!(
            "SELECT path, card_hash FROM notes WHERE card_hash IS NOT NULL AND {where_clause}"
        );
        let rows: Vec<(String, String)> = self
            .pool
            .read(move |conn| {
                query_rows(conn, &sql, [bind_value], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
            })
            .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(p, h)| Some((VaultPath::new(p), h.parse().ok()?)))
            .collect())
    }

    pub(crate) async fn get_notes_sections(
        &self,
        path: &VaultPath,
        recursive: bool,
    ) -> Result<HashMap<VaultPath, Vec<ContentChunk>>, DBError> {
        let path = path.canonical();
        let mut result = HashMap::new();
        let section = RowKind::Section.as_str();
        let (sql, bind_value) = if path.is_note() {
            // Exact note path
            (
                format!(
                    "SELECT path, breadcrumb, text FROM notesContent \
                     WHERE path = ? AND kind = '{section}'"
                ),
                path.to_string(),
            )
        } else if recursive {
            // All notes under this directory tree
            (
                format!(
                    "SELECT path, breadcrumb, text FROM notesContent \
                     WHERE path LIKE (? || '%') ESCAPE '\\' AND kind = '{section}'"
                ),
                escape_like_pattern(&dir_prefix(&path)),
            )
        } else {
            // Only notes directly in this directory (basePath join)
            (
                format!(
                    "SELECT nc.path, nc.breadcrumb, nc.text FROM notesContent nc \
                     JOIN notes n ON nc.path = n.path \
                     WHERE n.basePath = ? AND nc.kind = '{section}'"
                ),
                path.to_string(),
            )
        };

        let rows: Vec<(String, String, String)> = self
            .pool
            .read(move |conn| {
                query_rows(conn, &sql, [bind_value], |row| {
                    Ok((row.get("path")?, row.get("breadcrumb")?, row.get("text")?))
                })
            })
            .await?;

        for (path, breadcrumb, text) in rows {
            let path = VaultPath::new(path);
            let chunk = ContentChunk { breadcrumb, text };
            result.entry(path).or_insert_with(Vec::new).push(chunk);
        }

        Ok(result)
    }

    pub(crate) async fn list_labels(&self) -> Result<Vec<String>, DBError> {
        self.pool
            .read(|conn| {
                query_rows(conn, "SELECT DISTINCT name FROM labels", [], |row| {
                    row.get(0)
                })
            })
            .await
    }

    pub(crate) async fn label_counts(&self) -> Result<Vec<(String, i64)>, DBError> {
        self.pool
            .read(|conn| {
                query_rows(
                    conn,
                    "SELECT name, COUNT(*) as cnt FROM labels GROUP BY name ORDER BY name",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .await
    }

    pub(crate) async fn notes_with_label(&self, name: &str) -> Result<Vec<VaultPath>, DBError> {
        let normalized = name.to_lowercase();
        let rows: Vec<String> = self
            .pool
            .read(move |conn| {
                query_rows(
                    conn,
                    "SELECT path FROM labels WHERE name = ?",
                    [normalized],
                    |row| row.get(0),
                )
            })
            .await?;
        Ok(rows.into_iter().map(VaultPath::new).collect())
    }

    /// The labels of one note — inline `#hashtags` and frontmatter `tags:`
    /// together — sorted and distinct.
    pub(crate) async fn labels_of(&self, path: &VaultPath) -> Result<Vec<String>, DBError> {
        let path = path.canonical().to_string();
        self.pool
            .read(move |conn| {
                query_rows(
                    conn,
                    "SELECT DISTINCT name FROM labels WHERE path = ? ORDER BY name",
                    [path],
                    |row| row.get(0),
                )
            })
            .await
    }

    /// The link rows of one note, `(destination, dest_name, form)`, sorted.
    #[cfg(test)]
    pub(crate) async fn links_of(&self, path: &VaultPath) -> Vec<(String, String, String)> {
        let path = path.canonical().to_string();
        self.pool
            .read(move |conn| {
                query_rows(
                    conn,
                    "SELECT destination, dest_name, form FROM links WHERE source = ? \
                     ORDER BY destination, dest_name, form",
                    [path],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
            })
            .await
            .unwrap()
    }

    /// Every distinct property key in the vault, in search form, sorted.
    pub(crate) async fn property_keys(&self) -> Result<Vec<String>, DBError> {
        self.pool
            .read(|conn| {
                query_rows(
                    conn,
                    "SELECT DISTINCT key FROM property_keys ORDER BY key",
                    [],
                    |row| row.get(0),
                )
            })
            .await
    }

    /// Each note's sort value for `key` (already in search form), by path.
    /// Notes without the key are absent.
    pub(crate) async fn property_sort_values(
        &self,
        key: &str,
    ) -> Result<HashMap<VaultPath, PropertySortValue>, DBError> {
        let key = key.to_string();
        Ok(self
            .pool
            .read(move |conn| property_sort_keys(conn, &key))
            .await?
            .into_iter()
            .map(|(path, value)| (VaultPath::new(&path), value))
            .collect())
    }

    /// The kind most notes give `key`, not counting `except` (the note about
    /// to be written). `None` when no other note has a value for it, or when
    /// two kinds tie — then there is no vault-wide type to follow.
    pub(crate) async fn dominant_property_kind(
        &self,
        key: &str,
        except: &VaultPath,
    ) -> Result<Option<PropertyKind>, DBError> {
        // One `property_keys` row per note and key: a count of rows is a count
        // of notes, empty lists included.
        let bound = [key.to_string(), except.canonical().to_string()];
        let rows: Vec<(String, i64)> = self
            .pool
            .read(move |conn| {
                query_rows(
                    conn,
                    "SELECT value_type, COUNT(*) AS notes FROM property_keys \
                     WHERE key = ? AND path <> ? AND value_type IS NOT NULL \
                     GROUP BY value_type ORDER BY notes DESC LIMIT 2",
                    bound,
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
            })
            .await?;
        Ok(match rows.as_slice() {
            [(kind, _)] => kind.parse().ok(),
            [(kind, top), (_, second)] if top > second => kind.parse().ok(),
            _ => None,
        })
    }

    /// Returns notes whose `noteName` starts with `prefix` (case-insensitive),
    /// capped at `limit`. Empty prefix returns the top `limit` notes by name.
    ///
    /// Results are ordered alphabetically by name. Notes that share a name are
    /// both returned as separate rows; callers (the autocomplete UI) are
    /// responsible for disambiguating them via `path`.
    ///
    /// The returned `name` is the note's filename with the extension stripped
    /// (via `VaultPath::get_clean_name`) — i.e. the exact text a wikilink
    /// targets. Filenames in the index are already lowercased on insert
    /// (see `VaultPathSlice::new`), so callers get lowercase names back.
    pub(crate) async fn suggest_notes_by_prefix(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<NoteSuggestion>, DBError> {
        let pattern = format!("{}%", escape_like_pattern(&prefix.to_lowercase()));
        // `noteName` is lowercased on insert, so `LIKE` against a lowercased
        // pattern is naturally case-insensitive; the explicit `LOWER()` is a
        // defensive belt-and-braces against any future code path that might
        // insert mixed case.
        let sql = "SELECT path \
                   FROM notes \
                   WHERE LOWER(noteName) LIKE ?1 ESCAPE '\\' \
                   ORDER BY noteName ASC, path ASC \
                   LIMIT ?2";
        let rows: Vec<String> = self
            .pool
            .read(move |conn| {
                query_rows(conn, sql, params![pattern, limit as i64], |row| row.get(0))
            })
            .await?;
        Ok(rows
            .into_iter()
            .map(|path| {
                let vault_path = VaultPath::new(path);
                let name = vault_path.get_clean_name();
                NoteSuggestion {
                    name,
                    path: vault_path,
                }
            })
            .collect())
    }

    /// Returns tag labels whose name starts with `prefix` (case-insensitive),
    /// each paired with how many notes carry the tag, capped at `limit`. Empty
    /// prefix returns the top `limit` tags by usage.
    ///
    /// The `labels` table is stored lowercased, so prefix matching is naturally
    /// case-insensitive once we lowercase the input. Ranking is `usage_count
    /// DESC, label ASC` so the most-used tags surface first.
    pub(crate) async fn suggest_tags_by_prefix(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<TagSuggestion>, DBError> {
        let pattern = format!("{}%", escape_like_pattern(&prefix.to_lowercase()));
        let sql = "SELECT name, COUNT(*) AS cnt \
                   FROM labels \
                   WHERE name LIKE ?1 ESCAPE '\\' \
                   GROUP BY name \
                   ORDER BY cnt DESC, name ASC \
                   LIMIT ?2";
        let rows: Vec<(String, i64)> = self
            .pool
            .read(move |conn| {
                query_rows(conn, sql, params![pattern, limit as i64], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
            })
            .await?;
        Ok(rows
            .into_iter()
            .map(|(label, cnt)| TagSuggestion {
                label,
                usage_count: cnt.max(0) as u32,
            })
            .collect())
    }
}

/// Best BM25 score per note for `expr`, the scoring match expression of a
/// query's free-text and `@` terms. Higher is better. The match expression
/// comes from the same builder as the result set. The two groups are joined
/// with `OR` there, because the result set intersects them per note (they may
/// match in different sections); a row-level `AND` would leave such notes
/// without a score.
fn note_scores(conn: &Connection, expr: &str) -> Result<HashMap<String, f64>, DBError> {
    let sql = format!(
        "SELECT path, bm25(notesContent, {BM25_WEIGHTS}) FROM notesContent \
         WHERE notesContent MATCH ?1"
    );
    let rows: Vec<(String, f64)> =
        query_rows(conn, &sql, [expr], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut scores = HashMap::with_capacity(rows.len());
    for (path, raw) in rows {
        // bm25() is negative and lower-is-better, and the note keeps its
        // best section. SQLite cannot take the aggregate in the same
        // query as `bm25()`, so the best-of is done here.
        let score = -raw;
        scores
            .entry(path)
            .and_modify(|best: &mut f64| *best = best.max(score))
            .or_insert(score);
    }
    Ok(scores)
}

impl NoteIndex {
    /// Closes the pool, releasing the index file's handles now rather than
    /// whenever the last clone happens to drop.
    ///
    /// [`IndexPool::close`] waits for every borrowed connection and closes all
    /// of them before it returns, so the file is free afterwards. On Windows
    /// that is the difference between being able to rename or delete the index
    /// file and getting "The process cannot access the file because it is
    /// being used by another process".
    pub(crate) async fn close(&self) {
        self.pool.close().await;
    }
}

#[cfg(test)]
impl NoteIndex {
    /// The schema seam: for tests of the schema itself — the version stamp,
    /// self-heal on open, query plans — which assert facts the interface
    /// cannot observe. Behaviour tests never use it: they apply an
    /// [`IndexDiff`] and query (CONTEXT.md, NoteIndex; ADR-0008 as amended).
    fn pool(&self) -> &IndexPool {
        &self.pool
    }
}

/// Deletes all tables and recreates them
async fn init_db(pool: &IndexPool, implicit: &ImplicitProps) -> Result<(), DBError> {
    debug!("Deleting DB");
    pool.write(drop_tables).await?;
    // `VACUUM` cannot run inside a transaction, so it gets the writer on its
    // own, between the drop and the create, as before the Index pool.
    pool.vacuum().await?;
    debug!("Creating Tables");
    let fingerprint = implicit.fingerprint();
    pool.write(move |tx| create_tables(tx, &fingerprint)).await
}

fn drop_tables(tx: &Transaction<'_>) -> Result<(), DBError> {
    let tables: Vec<String> = query_rows(
        tx,
        "SELECT name FROM sqlite_schema WHERE type = 'table'",
        [],
        |row| row.get("name"),
    )?;

    for table in tables {
        // Can't use params for tables or columns, so we use format!
        let drop_query = format!("DROP TABLE '{}'", table);
        match tx.execute(&drop_query, []) {
            Ok(_) => {}
            Err(e) => {
                if table.contains("_") {
                    // Some virtual tables are automatically deleted
                    debug!("Error for table {}: {}", table, e);
                } else {
                    return Err(DBError::sqlite(e));
                }
            }
        }
    }
    Ok(())
}

fn create_tables(tx: &Transaction<'_>, fingerprint: &str) -> Result<(), DBError> {
    let run = |sql: &str| tx.execute(sql, []).map_err(DBError::sqlite);

    run("CREATE TABLE appData (
            name TEXT PRIMARY KEY,
            value TEXT
        )")?;

    tx.execute(
        "INSERT INTO appData (name, value) VALUES (?, ?)",
        params!["version", VERSION],
    )
    .map_err(DBError::sqlite)?;
    tx.execute(
        "INSERT INTO appData (name, value) VALUES (?, ?)",
        params!["implicit_fingerprint", fingerprint],
    )
    .map_err(DBError::sqlite)?;

    // Storing hash as a string, as SQLite doesn't like
    // unsigned 64bit integers, alternatively we could
    // have used signed numbers by subtracting the half
    // of the max value
    run("CREATE TABLE notes (
            path TEXT PRIMARY KEY,
            title TEXT,
            hash TEXT,
            size INTEGER,
            modified INTEGER,
            basePath TEXT,
            noteName TEXT,
            card_hash TEXT,
            card_terms TEXT
        )")?;

    run("CREATE TABLE links (
            source TEXT,
            destination TEXT,
            dest_name TEXT,
            form TEXT NOT NULL
        )")?;

    run("CREATE INDEX backlinks
            ON links(destination)")?;

    // Backs the `<`/`lk:` backlink filter's name-anywhere match (folder-independent
    // bare filename), so it never has to scan with a leading-`%` LIKE.
    run("CREATE INDEX links_by_dest_name
            ON links(dest_name)")?;

    // Backs the `>`/`fwd:` forward-link filter, which filters/joins on
    // `links.source`, so it never has to full-scan the links table.
    run("CREATE INDEX links_by_source
            ON links(source)")?;

    // Backs bare-name source resolution (the `>`/`fwd:` filter joins links
    // back to `notes.noteName`), so the join is index-served instead of a
    // full scan.
    run("CREATE INDEX notes_by_name
            ON notes(noteName)")?;

    run(NOTES_CONTENT_SCHEMA)?;

    run("CREATE TABLE labels (
            name TEXT NOT NULL,
            path TEXT NOT NULL,
            PRIMARY KEY (name, path)
        )")?;

    run("CREATE INDEX labels_by_path
            ON labels(path)")?;

    // Typed frontmatter properties: one row per scalar (list_index 0) or per
    // list item (0..N). `value_text` is the canonical text in `search_form` used for
    // equality and text comparison; `value_num` holds a number's value and a
    // date's or date-time's instant (seconds since 1970, UTC). The PK serves per-note lookups.
    run("CREATE TABLE properties (
            path TEXT NOT NULL,
            key TEXT NOT NULL,
            list_index INTEGER NOT NULL DEFAULT 0,
            value_type TEXT NOT NULL,
            value_text TEXT NOT NULL,
            value_num REAL,
            PRIMARY KEY (path, key, list_index)
        )")?;

    // Back `prop:key<op>value` scans across notes.
    run("CREATE INDEX properties_by_key_text ON properties(key, value_text)")?;
    run("CREATE INDEX properties_by_key_num ON properties(key, value_num)")?;

    // Every frontmatter key a note has, whether or not its value is usable
    // (YAML `key:`, an empty list, a non-finite number): backs `%key`, and
    // through `value_type` (NULL when there is no value; `list` for an empty
    // list) the vault-wide type of a key.
    run("CREATE TABLE property_keys (
            path TEXT NOT NULL,
            key TEXT NOT NULL,
            value_type TEXT,
            PRIMARY KEY (path, key)
        )")?;
    run("CREATE INDEX property_keys_by_key ON property_keys(key)")?;

    Ok(())
}

/// Joins the positive and negative conditions of one operator class. Positives
/// AND together (each same-type term must match, matching the documented
/// "all terms are ANDed" precedence and the `#`/`>`/`<` operators); negatives
/// already AND.
fn combine_conditions(positive: Vec<String>, negative: Vec<String>) -> Option<String> {
    match (positive.is_empty(), negative.is_empty()) {
        (true, true) => None,
        (false, true) => Some(positive.join(" AND ")),
        (true, false) => Some(negative.join(" AND ")),
        (false, false) => Some(format!(
            "{} AND {}",
            positive.join(" AND "),
            negative.join(" AND ")
        )),
    }
}

fn build_like_conditions(
    positive_terms: &[&Filter],
    negative_terms: &[&Filter],
    pos_condition_fn: impl Fn(usize) -> String,
    neg_condition_fn: impl Fn(usize) -> String,
    var_num: &mut usize,
    params: &mut Vec<String>,
    push_term_fn: impl Fn(&Filter) -> String,
) -> Option<String> {
    let mut positive_conditions = vec![];
    let mut negative_conditions = vec![];

    // A filter is never empty (`Filter::parse` gives none for an empty
    // value).
    for term in positive_terms {
        positive_conditions.push(pos_condition_fn(*var_num));
        params.push(push_term_fn(term));
        *var_num += 1;
    }

    for term in negative_terms {
        negative_conditions.push(neg_condition_fn(*var_num));
        params.push(push_term_fn(term));
        *var_num += 1;
    }

    combine_conditions(positive_conditions, negative_conditions)
}

/// Base query for the search fan-out. Aliases `notes.path` to `path` so the
/// shared `row_to_note_entry` mapper finds all `NOTE_COLUMNS` keys. First
/// column is qualified to disambiguate the `notesContent`/`notes` join; the
/// rest are unique to `notes` and need no prefix.
static SEARCH_BASE_SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "SELECT DISTINCT notes.path as path, {} FROM notesContent JOIN notes ON notesContent.path = notes.path",
        NOTE_COLUMNS_REST
    )
});

fn search_base_sql() -> &'static str {
    &SEARCH_BASE_SQL
}

fn build_search_sql_query_inner(
    search_terms: &SearchTerms,
    synonyms: &Synonyms,
) -> (String, Vec<String>) {
    let mut var_num = 1;
    let mut params: Vec<String> = vec![];
    let mut queries: Vec<String> = vec![];

    add_fts_query(
        search_terms,
        synonyms,
        &mut var_num,
        &mut params,
        &mut queries,
    );
    add_filename_query(search_terms, &mut var_num, &mut params, &mut queries);
    add_path_query(search_terms, &mut var_num, &mut params, &mut queries);
    add_labels_query(search_terms, &mut var_num, &mut params, &mut queries);
    add_links_query(search_terms, &mut var_num, &mut params, &mut queries);
    add_forward_links_query(search_terms, &mut var_num, &mut params, &mut queries);
    add_properties_query(search_terms, &mut var_num, &mut params, &mut queries);

    if queries.is_empty() {
        debug!("No query provided");
        return (String::new(), vec![]);
    }
    (queries.join(" INTERSECT "), params)
}

fn add_filename_query(
    s: &SearchTerms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    let positives: Vec<&Filter> = s.of_kind(FilterKind::Name, false).collect();
    let negatives: Vec<&Filter> = s.of_kind(FilterKind::Name, true).collect();
    if positives.is_empty() && negatives.is_empty() {
        return;
    }
    if let Some(final_where) = build_like_conditions(
        &positives,
        &negatives,
        |n| format!("notes.noteName LIKE ?{} ESCAPE '\\'", n),
        |n| format!("notes.noteName NOT LIKE ?{} ESCAPE '\\'", n),
        var_num,
        params,
        |f: &Filter| {
            let t = f.text().unwrap_or_default();
            if f.mode() == Some(MatchMode::Wildcard) {
                // Explicit wildcard: extension-aware whole-name match, * → %.
                // Escape first (so literal % / _ stay escaped), then * → %.
                like_pattern(&with_note_extension(t))
            } else {
                // Substring match (unchanged behaviour).
                format!("%{}%", escape_like_pattern(t))
            }
        },
    ) {
        queries.push(format!("{} WHERE {}", search_base_sql(), final_where));
    }
}

fn add_path_query(
    s: &SearchTerms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    let positives: Vec<&Filter> = s.of_kind(FilterKind::Path, false).collect();
    let negatives: Vec<&Filter> = s.of_kind(FilterKind::Path, true).collect();
    if positives.is_empty() && negatives.is_empty() {
        return;
    }
    let positive_conditions = path_term_conditions(&positives, var_num, params, true);
    let negative_conditions = path_term_conditions(&negatives, var_num, params, false);
    if let Some(final_where) = combine_conditions(positive_conditions, negative_conditions) {
        queries.push(format!("{} WHERE {}", search_base_sql(), final_where));
    }
}

/// Notes-only base SELECT (no `notesContent` join) so membership-style filters
/// (labels, links) don't pay an FTS scan. No `DISTINCT`: `notes.path` is the
/// primary key, so every notes-only branch already yields unique paths (and
/// `INTERSECT` dedups across branches regardless). Same columns as
/// `SEARCH_BASE_SQL` so INTERSECT branches line up.
static NOTES_BASE_SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "SELECT notes.path as path, {} FROM notes",
        NOTE_COLUMNS_REST
    )
});

fn notes_base_sql() -> &'static str {
    &NOTES_BASE_SQL
}

/// Fan-out shared by membership-style operators (labels, links, properties): each positive
/// term becomes its own INTERSECT branch (`notes.path IN (subquery)`); excluded
/// terms are bundled into one notes-only SELECT chaining `NOT IN (subquery)` so
/// the INTERSECT machinery still composes. `mk_subquery(term, var_num, params)`
/// returns the inner `SELECT <col> FROM …` for one term (pushing its bind
/// params and advancing `var_num`), or `None` to skip a degenerate term.
fn add_membership_query<T, F>(
    positives: &[T],
    excludeds: &[T],
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
    mk_subquery: F,
) where
    F: Fn(&T, &mut usize, &mut Vec<String>) -> Option<String>,
{
    for term in positives {
        if let Some(sub) = mk_subquery(term, var_num, params) {
            queries.push(format!(
                "{} WHERE notes.path IN ({})",
                notes_base_sql(),
                sub
            ));
        }
    }

    if excludeds.is_empty() {
        return;
    }
    let mut clauses = Vec::with_capacity(excludeds.len());
    for term in excludeds {
        if let Some(sub) = mk_subquery(term, var_num, params) {
            clauses.push(format!("notes.path NOT IN ({})", sub));
        }
    }
    if !clauses.is_empty() {
        queries.push(format!(
            "{} WHERE {}",
            notes_base_sql(),
            clauses.join(" AND ")
        ));
    }
}

fn add_labels_query(
    s: &SearchTerms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    // An exact label is matched via the labels PK autoindex; a wildcard
    // one with `LIKE`, its own `%`, `_` and `\` literal.
    let labels = |negated| -> Vec<&LabelFilter> {
        s.of_kind(FilterKind::Label, negated)
            .filter_map(Filter::as_label)
            .collect()
    };
    add_membership_query(
        &labels(false),
        &labels(true),
        var_num,
        params,
        queries,
        |label, var_num, params| {
            let sub = if label.wildcard {
                params.push(like_pattern(&label.name));
                format!("SELECT path FROM labels WHERE name LIKE ?{var_num} ESCAPE '\\'")
            } else {
                params.push(label.name.clone());
                format!("SELECT path FROM labels WHERE name = ?{var_num}")
            };
            *var_num += 1;
            Some(sub)
        },
    );
}

/// Builds basePath conditions for path-style search terms. A trailing
/// `PATH_SEPARATOR` means an exact directory match; otherwise the term is a
/// prefix. `positive` selects the operator family (`=` / `LIKE` vs.
/// `!=` / `NOT LIKE`).
fn path_term_conditions(
    terms: &[&Filter],
    var_num: &mut usize,
    params: &mut Vec<String>,
    positive: bool,
) -> Vec<String> {
    let mut out = vec![];
    for filter in terms {
        let term = filter.text().unwrap_or_default();
        let mode = filter.mode();
        let (cond, value) = if mode == Some(MatchMode::Wildcard) {
            // Explicit wildcard: anchor at the leading separator, translate the
            // user's `*` into the SQL `%` wildcard (escape first so any literal
            // `%`/`_` stays literal). No auto-appended `%` — the `*` placement
            // fully controls matching (e.g. `/work*` = prefix, `/wo*k` = infix).
            let op = if positive { "LIKE" } else { "NOT LIKE" };
            (
                format!("notes.basePath {} ('/' || ?{}) ESCAPE '\\'", op, var_num),
                like_pattern(term),
            )
        } else {
            match term
                .strip_suffix(PATH_SEPARATOR)
                .filter(|_| mode == Some(MatchMode::Directory))
            {
                Some(absolute) => {
                    let op = if positive { "=" } else { "!=" };
                    // `basePath` is stored in lowercase (each `VaultPath`
                    // slice is lowercased), and `=` compares case. So
                    // `/Work/` matches `work` (ADR 0084, decision 7).
                    (
                        format!("notes.basePath {} ('/' || ?{})", op, var_num),
                        absolute.to_lowercase(),
                    )
                }
                None => {
                    let op = if positive { "LIKE" } else { "NOT LIKE" };
                    (
                        format!(
                            "notes.basePath {} ('/' || ?{} || '%') ESCAPE '\\'",
                            op, var_num
                        ),
                        escape_like_pattern(term),
                    )
                }
            }
        };
        out.push(cond);
        params.push(value);
        *var_num += 1;
    }
    out
}

#[cfg(test)]
fn build_search_sql_query<S: AsRef<str>>(query: S) -> (String, Vec<String>) {
    let search_terms = SearchTerms::from_query_string(query);
    build_search_sql_query_inner(&search_terms, &Synonyms::default())
}

/// A note suggestion for the autocomplete popup.
///
/// `name` is the note's filename without extension — the string a wikilink
/// actually targets, since wikilinks are stored by name, not by full vault
/// path (see `get_backlinks` and the surrounding `noteName` column).
/// `path` is carried so the UI can disambiguate when multiple notes share a
/// name, but the wikilink target inserted on accept is `name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSuggestion {
    /// The note's filename without extension — the exact text a wikilink
    /// targets, since wikilinks are stored by name rather than by full path.
    pub name: String,
    /// The note's full vault path, so the UI can disambiguate when several
    /// notes share a `name`. The link inserted on accept is still `name`.
    pub path: VaultPath,
}

/// A tag suggestion for the autocomplete popup. `usage_count` is computed
/// per-query via `COUNT(*) GROUP BY name` over the `labels` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagSuggestion {
    /// The label text (lowercased, as stored in the `labels` table).
    pub label: String,
    /// How many notes carry this label, computed per-query via
    /// `COUNT(*) GROUP BY name`, so the UI can rank common tags first.
    pub usage_count: u32,
}

fn insert_notes(
    tx: &Transaction<'_>,
    notes: &[(NoteEntryData, String)],
    implicit: &ImplicitProps,
) -> Result<(), DBError> {
    if notes.is_empty() {
        return Ok(());
    }
    debug!("Inserting {} notes", notes.len());
    upsert_notes_batched(tx, notes, implicit)
}

fn update_notes(
    tx: &Transaction<'_>,
    notes: &[(NoteEntryData, String)],
    implicit: &ImplicitProps,
) -> Result<(), DBError> {
    if notes.is_empty() {
        return Ok(());
    }
    debug!("Updating {} notes", notes.len());
    upsert_notes_batched(tx, notes, implicit)
}

fn delete_notes(tx: &Transaction<'_>, paths: &[VaultPath]) -> Result<(), DBError> {
    if paths.is_empty() {
        return Ok(());
    }
    let path_strings: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    bulk_delete_in(tx, "notes", &["path"], &path_strings)?;
    bulk_delete_in(tx, "links", &["source", "destination"], &path_strings)?;
    for table in NOTE_PATH_TABLES {
        bulk_delete_in(tx, table, &["path"], &path_strings)?;
    }
    Ok(())
}

async fn save_note(
    pool: &IndexPool,
    entry_data: &NoteEntryData,
    note_details: &NoteDetails,
    implicit: &ImplicitProps,
) -> Result<NoteContentData, DBError> {
    // Parse once and hand the computed content data back to the caller, so
    // the full-text hash + title extraction is never done twice per save.
    let (data, chunks, links) =
        NoteDetails::index_data_of(&note_details.path, &note_details.raw_text);
    let label_count = links
        .iter()
        .filter(|l| matches!(l.ltype, LinkType::Hashtag))
        .count();
    let mut batch = NoteBatch::with_capacity(1, chunks.len(), links.len(), label_count);
    let mut properties = NoteDetails::property_set_of(&note_details.raw_text);
    let card = card_slot(implicit, &entry_data.path, &properties);
    implicit.add_to(&entry_data.path, &mut properties);
    batch.push(entry_data, data.clone(), chunks, links, properties, card);

    pool.write(move |tx| batch.flush(tx)).await?;
    Ok(data)
}

// SQLite default parameter limit is 999. Stay under for safety.
const SQLITE_PARAM_BUDGET: usize = 900;

struct NoteRow {
    path_idx: usize,
    title: String,
    size: i64,
    modified: i64,
    hash: String,
    base_path: String,
    name: String,
}

struct ChunkRow {
    path_idx: usize,
    breadcrumb: String,
    text: String,
    stemmed: String,
    keywords: String,
    /// A section of the note or the note's card.
    kind: RowKind,
}

struct LinkRow {
    path_idx: usize,
    /// A [`NoteTarget::Name`](crate::note::NoteTarget::Name)'s relative suffix (`work/dup.md`) or a
    /// [`NoteTarget::Path`](crate::note::NoteTarget::Path)'s canonical path (`/work/dup.md`).
    destination: String,
    /// Bare lowercased filename of `destination` (folder-independent), indexed
    /// to back the link filter's name-anywhere match. See `link_subquery` in
    /// `filters.rs`.
    dest_name: String,
    /// `LINK_FORM_NAME` (private to `filters.rs`) or [`LINK_FORM_PATH`]: how
    /// `destination` matches.
    form: &'static str,
}

struct LabelRow {
    path_idx: usize,
    name: String,
}

struct PropertyRow {
    path_idx: usize,
    key: String,
    list_index: i64,
    value_type: &'static str,
    /// Canonical text in `search_form` (case-folded, accents stripped).
    value_text: String,
    value_num: Option<f64>,
}

impl PropertyRow {
    /// The value rows one property occupies: one for a scalar, one per item
    /// for a list (an empty list has no values; its key alone is recorded in
    /// `property_keys`).
    fn rows(path_idx: usize, key: String, value: PropertyValue) -> Vec<Self> {
        // `value_type` is the kind's name, so the index and `PropertyKind`
        // share one vocabulary (see `dominant_property_kind`).
        // Text that is exactly a date or date-time (a TOML string, Hugo's
        // quoted dates) compares as one, as YAML's bare dates already do.
        let value = match value {
            PropertyValue::Text(s) => date_in_text(&s).unwrap_or(PropertyValue::Text(s)),
            other => other,
        };
        let value_type = value.kind().as_str();
        let row = |list_index, value_text: String, value_num| Self {
            path_idx,
            key: key.clone(),
            list_index,
            value_type,
            value_text: search_form(&value_text),
            value_num,
        };
        match value {
            PropertyValue::Number(n) => vec![row(0, format_number(n), Some(n))],
            // Dates and date-times compare by the instant they name (a date at
            // its midnight, a local time read as UTC), kept in `value_num`.
            PropertyValue::Date(d) => {
                let midnight = d.and_time(chrono::NaiveTime::MIN).and_utc();
                vec![row(
                    0,
                    crate::dates::format_iso_date(d),
                    Some(instant_seconds(midnight)),
                )]
            }
            PropertyValue::DateTime(dt) => {
                let utc = dt.to_utc();
                vec![row(0, format_datetime(&utc), Some(instant_seconds(utc)))]
            }
            PropertyValue::List(items) => items
                .into_iter()
                .enumerate()
                .map(|(i, item)| row(i as i64, item, None))
                .collect(),
            // Text and bool: their canonical text.
            scalar => vec![row(0, scalar.to_string(), None)],
        }
    }

    /// A value row as `properties` stores it: `(list_index, value_type,
    /// value_text, value_num)`, for comparison with [`rows`](Self::rows).
    /// `None` when the stored type is not a property kind.
    fn stored(
        (list_index, value_type, value_text, value_num): (i64, String, String, Option<f64>),
    ) -> Option<Self> {
        let kind: PropertyKind = value_type.parse().ok()?;
        Some(Self {
            path_idx: 0,
            key: String::new(),
            list_index,
            value_type: kind.as_str(),
            value_text,
            value_num,
        })
    }

    /// Whether `other` holds the same value at the same list position. The
    /// note and the key are not compared.
    fn matches(&self, other: &PropertyRow) -> bool {
        self.list_index == other.list_index
            && self.value_type == other.value_type
            && self.value_text == other.value_text
            && self.value_num == other.value_num
    }
}

/// One key a note's frontmatter has, valued or not (`property_keys`).
struct PropertyKeyRow {
    path_idx: usize,
    key: String,
    /// The value's kind name; `None` when the key has no usable value.
    value_type: Option<&'static str>,
}

/// Bulk-upserts a slice of notes plus their chunks and links inside the given
/// transaction. Each note's raw text is parsed once; chunks/links are bound by
/// `path_idx` into a shared `paths` table to avoid per-row clones. Inserts
/// chunk via `bulk_insert` so binds-per-statement stay under
/// `SQLITE_PARAM_BUDGET`.
fn upsert_notes_batched(
    tx: &Transaction<'_>,
    notes: &[(NoteEntryData, String)],
    implicit: &ImplicitProps,
) -> Result<(), DBError> {
    if notes.is_empty() {
        return Ok(());
    }
    let mut batch = NoteBatch::with_capacity(notes.len(), 0, 0, notes.len() * 4);
    for (entry_data, text) in notes {
        // Avoid `NoteDetails::new` — it would clone the raw text purely to be
        // re-borrowed below. The borrowed-text associated functions take the
        // text by `AsRef<str>` and keep it borrowed; one walk gives it all.
        let (data, chunks, links) = NoteDetails::index_data_of(&entry_data.path, text);
        let mut properties = NoteDetails::property_set_of(text);
        let card = card_slot(implicit, &entry_data.path, &properties);
        implicit.add_to(&entry_data.path, &mut properties);
        batch.push(entry_data, data, chunks, links, properties, card);
    }
    batch.flush(tx)
}

/// Accumulates the per-note row sets for a multi-note write. `paths` holds
/// each note's path once; chunk and link rows reference paths by index, so
/// no path string is cloned per row.
struct NoteBatch {
    paths: Vec<String>,
    notes: Vec<NoteRow>,
    chunks: Vec<ChunkRow>,
    links: Vec<LinkRow>,
    labels: Vec<LabelRow>,
    properties: Vec<PropertyRow>,
    property_keys: Vec<PropertyKeyRow>,
    /// Paths whose card row is replaced (see [`CardSlot::Replace`]).
    replaced_cards: Vec<String>,
    /// Indexes of the notes whose card row stays (see [`CardSlot::Keep`]):
    /// their section rows take the card words stored on the note row.
    kept_cards: Vec<usize>,
}

impl NoteBatch {
    fn with_capacity(notes: usize, chunks: usize, links: usize, labels: usize) -> Self {
        Self {
            paths: Vec::with_capacity(notes),
            notes: Vec::with_capacity(notes),
            chunks: Vec::with_capacity(chunks),
            links: Vec::with_capacity(links),
            labels: Vec::with_capacity(labels),
            properties: Vec::new(),
            property_keys: Vec::new(),
            replaced_cards: Vec::new(),
            kept_cards: Vec::new(),
        }
    }

    fn push(
        &mut self,
        entry_data: &NoteEntryData,
        data: NoteContentData,
        chunks: Vec<ContentChunk>,
        links: Vec<crate::note::NoteLink>,
        properties: PropertySet,
        card: CardSlot,
    ) {
        let idx = self.paths.len();
        // Store every note under its canonical vault-relative key so the index
        // never holds mixed relative/absolute forms of the same note,
        // regardless of the path form the caller (or the walker) supplied.
        let canonical_path = entry_data.path.canonical();
        let (parent_path, name) = canonical_path.get_parent_path();
        self.paths.push(canonical_path.to_string());
        self.notes.push(NoteRow {
            path_idx: idx,
            title: data.title,
            size: entry_data.size as i64,
            modified: entry_data.modified_secs as i64,
            hash: data.hash.to_string(),
            base_path: parent_path.to_string(),
            name,
        });
        let card_terms = card.section_keywords();
        for c in chunks {
            self.chunks.push(ChunkRow {
                path_idx: idx,
                stemmed: stem_text(&format!("{}\n{}", c.breadcrumb, c.text)),
                breadcrumb: c.breadcrumb,
                text: c.text,
                keywords: card_terms.clone(),
                kind: RowKind::Section,
            });
        }
        self.push_card(idx, card);
        for l in &links {
            match &l.ltype {
                LinkType::Note(target) => {
                    self.links.push(LinkRow {
                        path_idx: idx,
                        destination: target.path().to_string(),
                        // Already lowercased by VaultPathSlice; folder-independent.
                        dest_name: target.name(),
                        form: link_form(target),
                    });
                }
                LinkType::Hashtag => {
                    let normalized = l.text.to_lowercase();
                    if !normalized.is_empty() {
                        self.labels.push(LabelRow {
                            path_idx: idx,
                            name: normalized,
                        });
                    }
                }
                _ => {}
            }
        }
        // Frontmatter `tags:` joins the inline hashtags in `labels`; the PK's
        // ON CONFLICT DO NOTHING dedupes a tag present in both forms.
        for name in properties.tags() {
            self.labels.push(LabelRow {
                path_idx: idx,
                name,
            });
        }
        // Keys are indexed in search form; of a note's keys that fold to the
        // same one (`résumé`, `resume`) only the first is indexed, so two
        // properties never interleave their rows.
        let mut seen = std::collections::HashSet::new();
        for (key, value) in properties.into_entries() {
            let key = search_form(&key);
            if !seen.insert(key.clone()) {
                continue;
            }
            self.property_keys.push(PropertyKeyRow {
                path_idx: idx,
                key: key.clone(),
                value_type: value.as_ref().map(|v| v.kind().as_str()),
            });
            if let Some(value) = value {
                self.properties.extend(PropertyRow::rows(idx, key, value));
            }
        }
    }

    fn flush(mut self, tx: &Transaction<'_>) -> Result<(), DBError> {
        bulk_upsert_note_rows(tx, &self.notes, &self.paths)?;
        self.fill_kept_card_terms(tx)?;
        bulk_delete_in(tx, "links", &["source"], &self.paths)?;
        // A note's card row is not part of its text: only the section rows
        // go, and the card row only when this write replaces it.
        bulk_delete_content(tx, RowKind::Section, &self.paths)?;
        bulk_delete_content(tx, RowKind::Card, &self.replaced_cards)?;
        for table in NOTE_DATA_TABLES {
            bulk_delete_in(tx, table, &["path"], &self.paths)?;
        }
        bulk_insert(tx, &self.chunks, &self.paths)?;
        bulk_insert(tx, &self.links, &self.paths)?;
        bulk_insert(tx, &self.labels, &self.paths)?;
        bulk_insert(tx, &self.properties, &self.paths)?;
        bulk_insert(tx, &self.property_keys, &self.paths)?;
        Ok(())
    }
}

fn bulk_upsert_note_rows(
    tx: &Transaction<'_>,
    rows: &[NoteRow],
    paths: &[String],
) -> Result<(), DBError> {
    bulk_insert(tx, rows, paths).inspect_err(|e| {
        if let DBError::Sqlite(inner) = e {
            error!("Error upserting {} notes: {}", rows.len(), inner);
        }
    })
}

fn placeholders(rows: usize, cols: usize) -> String {
    let one = format!("({})", vec!["?"; cols].join(", "));
    std::iter::repeat_n(one.as_str(), rows)
        .collect::<Vec<_>>()
        .join(", ")
}

/// `DELETE FROM <table> WHERE <col1> IN (?, ?, …) [OR <col2> IN (...) …]`,
/// chunked by parameter budget. With multiple columns each value is bound
/// once per column; budget halves accordingly.
///
/// `table` and `columns` are interpolated into the SQL — never accept
/// untrusted input here. The `&'static str` bound prevents passing
/// caller-derived strings.
fn bulk_delete_in(
    tx: &Transaction<'_>,
    table: &'static str,
    columns: &[&'static str],
    values: &[String],
) -> Result<(), DBError> {
    if values.is_empty() || columns.is_empty() {
        return Ok(());
    }
    let max_per_chunk = SQLITE_PARAM_BUDGET / columns.len();
    for chunk in values.chunks(max_per_chunk) {
        let ph = vec!["?"; chunk.len()].join(", ");
        let where_clause = columns
            .iter()
            .map(|c| format!("{} IN ({})", c, ph))
            .collect::<Vec<_>>()
            .join(" OR ");
        let sql = format!("DELETE FROM {} WHERE {}", table, where_clause);
        let values = columns.iter().flat_map(|_| chunk);
        tx.execute(&sql, params_from_iter(values))
            .map_err(DBError::sqlite)?;
    }
    Ok(())
}

/// Trait for rows that can be batch-inserted via `bulk_insert`. Each impl
/// provides the SQL framing constants and a per-row `bind_to` method that
/// pushes its `COLS` values, in placeholder order.
trait BulkInsertRow {
    /// Statement prefix ending in `VALUES `.
    const HEADER: &'static str;
    /// Optional clause appended after the placeholders (e.g. `ON CONFLICT …`).
    const FOOTER: &'static str;
    /// Number of `?` placeholders per row.
    const COLS: usize;

    fn bind_to<'a>(&'a self, paths: &'a [String], values: &mut Vec<&'a dyn ToSql>);
}

impl BulkInsertRow for NoteRow {
    const HEADER: &'static str =
        "INSERT INTO notes (path, title, size, modified, hash, basePath, noteName) VALUES ";
    const FOOTER: &'static str = " ON CONFLICT(path) DO UPDATE SET \
                                   title = excluded.title, \
                                   size = excluded.size, \
                                   modified = excluded.modified, \
                                   hash = excluded.hash";
    const COLS: usize = 7;

    fn bind_to<'a>(&'a self, paths: &'a [String], values: &mut Vec<&'a dyn ToSql>) {
        values.extend([
            &paths[self.path_idx] as &dyn ToSql,
            &self.title,
            &self.size,
            &self.modified,
            &self.hash,
            &self.base_path,
            &self.name,
        ]);
    }
}

impl BulkInsertRow for ChunkRow {
    const HEADER: &'static str =
        "INSERT INTO notesContent (path, breadcrumb, text, stemmed, keywords, kind) VALUES ";
    const FOOTER: &'static str = "";
    const COLS: usize = 6;

    fn bind_to<'a>(&'a self, paths: &'a [String], values: &mut Vec<&'a dyn ToSql>) {
        values.extend([
            &paths[self.path_idx] as &dyn ToSql,
            &self.breadcrumb,
            &self.text,
            &self.stemmed,
            &self.keywords,
            &self.kind,
        ]);
    }
}

impl BulkInsertRow for LinkRow {
    const HEADER: &'static str = "INSERT INTO links (source, destination, dest_name, form) VALUES ";
    const FOOTER: &'static str = "";
    const COLS: usize = 4;

    fn bind_to<'a>(&'a self, paths: &'a [String], values: &mut Vec<&'a dyn ToSql>) {
        values.extend([
            &paths[self.path_idx] as &dyn ToSql,
            &self.destination,
            &self.dest_name,
            &self.form,
        ]);
    }
}

impl BulkInsertRow for LabelRow {
    const HEADER: &'static str = "INSERT INTO labels (name, path) VALUES ";
    const FOOTER: &'static str = " ON CONFLICT(name, path) DO NOTHING";
    const COLS: usize = 2;

    fn bind_to<'a>(&'a self, paths: &'a [String], values: &mut Vec<&'a dyn ToSql>) {
        values.extend([&self.name as &dyn ToSql, &paths[self.path_idx]]);
    }
}

impl BulkInsertRow for PropertyRow {
    const HEADER: &'static str = "INSERT INTO properties \
        (path, key, list_index, value_type, value_text, value_num) VALUES ";
    const FOOTER: &'static str = " ON CONFLICT(path, key, list_index) DO NOTHING";
    const COLS: usize = 6;

    fn bind_to<'a>(&'a self, paths: &'a [String], values: &mut Vec<&'a dyn ToSql>) {
        values.extend([
            &paths[self.path_idx] as &dyn ToSql,
            &self.key,
            &self.list_index,
            &self.value_type,
            &self.value_text,
            &self.value_num,
        ]);
    }
}

impl BulkInsertRow for PropertyKeyRow {
    const HEADER: &'static str = "INSERT INTO property_keys (path, key, value_type) VALUES ";
    const FOOTER: &'static str = " ON CONFLICT(path, key) DO NOTHING";
    const COLS: usize = 3;

    fn bind_to<'a>(&'a self, paths: &'a [String], values: &mut Vec<&'a dyn ToSql>) {
        values.extend([
            &paths[self.path_idx] as &dyn ToSql,
            &self.key,
            &self.value_type,
        ]);
    }
}

/// Generic chunked multi-row INSERT. Builds `<HEADER>(?, …), (?, …)<FOOTER>`,
/// chunking so binds-per-statement stays under `SQLITE_PARAM_BUDGET`.
fn bulk_insert<R: BulkInsertRow>(
    tx: &Transaction<'_>,
    rows: &[R],
    paths: &[String],
) -> Result<(), DBError> {
    if rows.is_empty() {
        return Ok(());
    }
    let max_rows = SQLITE_PARAM_BUDGET / R::COLS;
    for chunk in rows.chunks(max_rows) {
        let sql = format!(
            "{}{}{}",
            R::HEADER,
            placeholders(chunk.len(), R::COLS),
            R::FOOTER
        );
        let mut values: Vec<&dyn ToSql> = Vec::with_capacity(chunk.len() * R::COLS);
        for r in chunk {
            r.bind_to(paths, &mut values);
        }
        tx.execute(&sql, &*values).map_err(DBError::sqlite)?;
    }
    Ok(())
}

/// A directory path in the form the prefix `LIKE` predicates use: its
/// canonical string with a trailing separator, so `<prefix> || '%'` matches
/// exactly the rows under (not merely named like) the directory.
fn dir_prefix(path: &VaultPath) -> String {
    let s = path.to_string();
    if s.ends_with(PATH_SEPARATOR) {
        s
    } else {
        format!("{s}{PATH_SEPARATOR}")
    }
}

/// `(path, hash)` of every indexed note under `directory` (recursively),
/// read inside the caller's transaction.
fn notes_under(
    tx: &Transaction<'_>,
    directory: &VaultPath,
) -> Result<Vec<(VaultPath, u64)>, DBError> {
    let pattern = escape_like_pattern(&dir_prefix(directory));
    let rows: Vec<(String, String)> = query_rows(
        tx,
        "SELECT path, hash FROM notes WHERE path LIKE (? || '%') ESCAPE '\\'",
        [pattern],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(rows
        .into_iter()
        .map(|(path, hash)| (VaultPath::new(&path), hash.parse().unwrap_or(0)))
        .collect())
}

/// Escapes SQLite LIKE pattern metacharacters (`\`, `%`, `_`) in `s` so the
/// result can be used as a safe literal prefix before appending `%`.
/// Must be paired with `ESCAPE '\\'` in the SQL clause.
fn escape_like_pattern(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        match c {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(c);
            }
            other => out.push(other),
        }
    }
    out
}

/// A user term with `*` wildcards as a `LIKE` pattern (`ESCAPE '\\'`): its
/// own `%`, `_` and `\\` are literal, each `*` matches any run of characters.
fn like_pattern(s: &str) -> String {
    escape_like_pattern(s).replace('*', "%")
}

fn rename_note(tx: &Transaction<'_>, from: &VaultPath, to: &VaultPath) -> Result<(), DBError> {
    let (new_base_path, new_note_name) = to.get_parent_path();
    let (from, to) = (from.to_string(), to.to_string());

    execute_cached(
        tx,
        "UPDATE notes SET path = ?, basePath = ?, noteName = ? WHERE path = ?",
        params![to, new_base_path.to_string(), new_note_name, from],
    )?;

    execute_cached(
        tx,
        "UPDATE links SET source = ? WHERE source = ?",
        params![to, from],
    )?;

    // Path links to the note follow it. Name links are left alone: a
    // rewritten backlink victim is reindexed from its new text in the same
    // transaction, and any other name link still names what it named (it is
    // resolved at query time) — never a mass rewrite of every same-named row.
    execute_cached(
        tx,
        &format!(
            "UPDATE links SET destination = ?, dest_name = ? \
             WHERE form = '{LINK_FORM_PATH}' AND destination = ?"
        ),
        params![to, new_note_name, from],
    )?;

    for table in NOTE_PATH_TABLES {
        execute_cached(
            tx,
            &format!("UPDATE {table} SET path = ? WHERE path = ?"),
            params![to, from],
        )?;
    }

    Ok(())
}

fn rename_directory(tx: &Transaction<'_>, from: &VaultPath, to: &VaultPath) -> Result<(), DBError> {
    // Stored (no trailing separator) form for exact basePath matches, and the
    // prefix form for everything nested deeper.
    let from_base = from.to_string();
    let to_base = to.to_string();
    let from = dir_prefix(from);
    let to = dir_prefix(to);

    let from_escaped = escape_like_pattern(&from);

    // Direct children: their basePath equals `from` exactly (basePath is
    // stored without a trailing separator), so the prefix LIKE below cannot
    // match them.
    execute_cached(
        tx,
        "UPDATE notes SET path = ? || SUBSTR(path, LENGTH(?) + 1), basePath = ? WHERE basePath = ?",
        params![to, from, to_base, from_base],
    )?;

    let notes_sql = "UPDATE notes SET path = ? || SUBSTR(path, LENGTH(?) + 1), basePath = ? || SUBSTR(basePath, LENGTH(?) + 1) WHERE basePath LIKE (? || '%') ESCAPE '\\'";
    execute_cached(tx, notes_sql, params![to, from, to, from, from_escaped])?;

    execute_cached(
        tx,
        "UPDATE links SET source = ? || SUBSTR(source, LENGTH(?) + 1) WHERE source LIKE (? || '%') ESCAPE '\\'",
        params![to, from, from_escaped],
    )?;

    execute_cached(
        tx,
        &format!("UPDATE links SET destination = ? || SUBSTR(destination, LENGTH(?) + 1) WHERE form = '{LINK_FORM_PATH}' AND destination LIKE (? || '%') ESCAPE '\\'"),
        params![to, from, from_escaped],
    )?;

    for table in NOTE_PATH_TABLES {
        execute_cached(
            tx,
            &format!(
                "UPDATE {table} SET path = ? || SUBSTR(path, LENGTH(?) + 1) WHERE path LIKE (? || '%') ESCAPE '\\'"
            ),
            params![to, from, from_escaped],
        )?;
    }

    Ok(())
}

fn delete_directories(tx: &Transaction<'_>, directories: &[VaultPath]) -> Result<(), DBError> {
    for directory in directories {
        delete_directory(tx, directory)?;
    }
    Ok(())
}

fn delete_directory(tx: &Transaction<'_>, directory_path: &VaultPath) -> Result<(), DBError> {
    let pattern = escape_like_pattern(&dir_prefix(directory_path));

    execute_cached(
        tx,
        "DELETE FROM notes WHERE path LIKE (? || '%') ESCAPE '\\'",
        [&pattern],
    )?;

    // Clear both sides of the links table — outbound (source) and inbound
    // (destination) — so backlinks pointing to deleted notes don't linger.
    execute_cached(
        tx,
        "DELETE FROM links WHERE source LIKE (? || '%') ESCAPE '\\' OR destination LIKE (? || '%') ESCAPE '\\'",
        [&pattern, &pattern],
    )?;

    for table in NOTE_PATH_TABLES {
        execute_cached(
            tx,
            &format!("DELETE FROM {table} WHERE path LIKE (? || '%') ESCAPE '\\'"),
            [&pattern],
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests;
