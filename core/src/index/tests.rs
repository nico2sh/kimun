// Gated with the inner attribute, not only by `#[cfg(test)] mod tests;` in
// mod.rs: `.github/scripts/check-host-fs.py` exempts a file that carries
// `#![cfg(test)]`, and this file's TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use super::*;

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

/// Runs `sql` on the index's writer, in one transaction. For the schema
/// tests, which change the stored schema behind the interface.
async fn exec(db: &NoteIndex, sql: &'static str) {
    db.pool()
        .write(move |tx| tx.execute_batch(sql).map_err(DBError::sqlite))
        .await
        .unwrap();
}

/// The rows `sql` selects with `params` bound in order, each mapped by
/// `map`. For the schema tests, which read what the interface does not show.
async fn select<T: Send + 'static>(
    db: &NoteIndex,
    sql: impl Into<String>,
    params: Vec<String>,
    map: fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    let sql = sql.into();
    db.pool()
        .read(move |conn| query_rows_uncached(conn, &sql, rusqlite::params_from_iter(params), map))
        .await
        .unwrap()
}

/// The first column of the one row `sql` selects with `params` bound.
async fn select_one<T: rusqlite::types::FromSql + Send + 'static>(
    db: &NoteIndex,
    sql: impl Into<String>,
    params: Vec<String>,
) -> T {
    let mut rows = select(db, sql, params, |row| row.get(0)).await;
    assert_eq!(rows.len(), 1, "expected one row");
    rows.remove(0)
}

/// `VaultPath`s as sorted strings — same reason as [`paths`].
fn sorted_paths(paths: Vec<VaultPath>) -> Vec<String> {
    let mut v: Vec<String> = paths.into_iter().map(|p| p.to_string()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn open_creates_parent_dir_for_db_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    let nested = tmp.path().join("nested/dir/cache.kimuncache");
    // Parent dir does not exist yet.
    assert!(!nested.parent().unwrap().exists());

    let db = super::NoteIndex::open(&file::IndexFile::at(crate::system::sys(&nested)))
        .await
        .unwrap();
    assert!(nested.parent().unwrap().exists());
    assert!(nested.exists());
    // A fresh file has no schema — open must have healed it.
    assert!(!db.ready());
    db.close().await;
}

/// A db path is a path, not a URL. Splicing one into `sqlite:{}?mode=rwc`
/// means the first `?` *in the path* starts the query string, so SQLite is
/// handed a truncated filename and a garbage parameter. `?` is legal in a
/// directory name on Unix, so this reproduces it directly; the Windows
/// manifestation of the same bug is
/// [`open_accepts_a_canonicalized_db_path`].
#[cfg(unix)]
#[tokio::test]
async fn open_accepts_a_db_path_containing_a_question_mark() {
    let tmp = tempfile::TempDir::new().unwrap();
    let awkward = tmp.path().join("why not?").join("cache.kimuncache");

    let db = super::NoteIndex::open(&file::IndexFile::at(crate::system::sys(&awkward)))
        .await
        .unwrap();

    assert!(awkward.exists(), "db must be created at {awkward:?}");
    assert!(
        !db.ready(),
        "a fresh file has no schema — open must heal it"
    );
    db.close().await;
}

/// Every db path Kimun computes comes from a canonicalized directory
/// (`AppSettings::expand_path`, `ensure_dir_exists`). On Windows that means
/// the verbatim prefix `\\?\`, whose `?` broke the old URL-formatted
/// connection string on *every* open — the platform-specific face of
/// [`open_accepts_a_db_path_containing_a_question_mark`]. A no-op on Unix,
/// where canonicalize only resolves symlinks.
#[tokio::test]
async fn open_accepts_a_canonicalized_db_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    let canonical = tmp.path().canonicalize().unwrap().join("cache.kimuncache");

    let db = super::NoteIndex::open(&file::IndexFile::at(crate::system::sys(&canonical)))
        .await
        .unwrap();

    assert!(canonical.exists(), "db must be created at {canonical:?}");
    db.close().await;
}

#[test]
fn a_directory_filter_ignores_case() {
    // The index stores `basePath` in lowercase, and `=` compares case.
    assert_eq!(
        build_search_sql_query("/Work/"),
        build_search_sql_query("/work/")
    );
    assert_eq!(
        build_search_sql_query("-/Work/Sub/"),
        build_search_sql_query("-/work/sub/")
    );
}

#[test]
fn test_search_terms_query_empty() {
    let (sql, params) = build_search_sql_query("");
    assert_eq!(sql, "");
    assert_eq!(params.len(), 0);
}

#[test]
fn test_search_terms_query_simple_terms() {
    let (sql, params) = build_search_sql_query("foo bar");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(params[0], "({path breadcrumb text keywords} : \"foo\" OR stemmed : \"foo\") AND ({path breadcrumb text keywords} : \"bar\" OR stemmed : \"bar\")");
}

#[test]
fn test_search_terms_query_single_term() {
    let (sql, params) = build_search_sql_query("keyword");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_breadcrumb_only() {
    let (sql, params) = build_search_sql_query("@heading");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(params[0], "breadcrumb : (\"heading\")");
}

#[test]
fn test_search_terms_query_breadcrumb_with_in() {
    let (sql, params) = build_search_sql_query("in:section");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(params[0], "breadcrumb : (\"section\")");
}

#[test]
fn test_search_terms_query_multiple_breadcrumbs() {
    let (sql, params) = build_search_sql_query("@heading1 in:heading2");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(params[0], "breadcrumb : (\"heading1\" \"heading2\")");
}

#[test]
fn test_search_terms_query_path_only() {
    let (sql, params) = build_search_sql_query("=filename");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notes.noteName LIKE ?1 ESCAPE '\\'"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(params[0], "%filename%");
}

#[test]
fn test_search_terms_query_path_with_at() {
    let (sql, params) = build_search_sql_query("name:directory");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notes.noteName LIKE ?1 ESCAPE '\\'"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(params[0], "%directory%");
}

#[test]
fn test_search_terms_query_multiple_paths() {
    let (sql, params) = build_search_sql_query("=file1 name:file2");
    // Same-type operators AND together (consistent with #, <, >, and the
    // documented "all terms are ANDed" precedence).
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notes.noteName LIKE ?1 ESCAPE '\\' AND notes.noteName LIKE ?2 ESCAPE '\\'"
        );
    assert_eq!(params.len(), 2);
    assert_eq!(params[0], "%file1%");
    assert_eq!(params[1], "%file2%");
}

#[test]
fn test_search_terms_query_terms_and_breadcrumb() {
    let (sql, params) = build_search_sql_query("keyword @section");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?2"
        );
    assert_eq!(params.len(), 2);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
    assert_eq!(params[1], "breadcrumb : (\"section\")");
}

#[test]
fn test_search_terms_query_terms_and_path() {
    let (sql, params) = build_search_sql_query("keyword =file");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notes.noteName LIKE ?2 ESCAPE '\\'"
        );
    assert_eq!(params.len(), 2);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
    assert_eq!(params[1], "%file%");
}

#[test]
fn test_search_terms_query_breadcrumb_and_path() {
    let (sql, params) = build_search_sql_query("@heading =file");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notes.noteName LIKE ?2 ESCAPE '\\'"
        );
    assert_eq!(params.len(), 2);
    assert_eq!(params[0], "breadcrumb : (\"heading\")");
    assert_eq!(params[1], "%file%");
}

#[test]
fn test_search_terms_query_all_combined() {
    let (sql, params) = build_search_sql_query("keyword @heading =file");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?2 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notes.noteName LIKE ?3 ESCAPE '\\'"
        );
    assert_eq!(params.len(), 3);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
    assert_eq!(params[1], "breadcrumb : (\"heading\")");
    assert_eq!(params[2], "%file%");
}

#[test]
fn test_search_terms_query_quoted_terms() {
    let (sql, params) = build_search_sql_query("\"exact phrase\" keyword");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"exact phrase\" OR stemmed : \"exact phrase\" OR stemmed : \"exact phras\") AND ({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_order_by_title_asc() {
    let (sql, params) = build_search_sql_query("keyword or:title");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_order_by_title_desc() {
    let (sql, params) = build_search_sql_query("keyword -or:title");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_order_by_filename_asc() {
    let (sql, params) = build_search_sql_query("keyword or:filename");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_order_by_file_shorthand() {
    let (sql, params) = build_search_sql_query("keyword or:f");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_order_by_title_shorthand() {
    let (sql, params) = build_search_sql_query("keyword or:t");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_multiple_order_by() {
    let (sql, params) = build_search_sql_query("keyword ^title -^filename");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_complex_with_order() {
    let (sql, params) = build_search_sql_query("keyword @section =file ^title");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?2 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notes.noteName LIKE ?3 ESCAPE '\\'"
        );
    assert_eq!(params.len(), 3);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
    assert_eq!(params[1], "breadcrumb : (\"section\")");
    assert_eq!(params[2], "%file%");
}

#[test]
fn test_search_terms_query_only_order_by() {
    let (sql, params) = build_search_sql_query("^title");
    assert_eq!(sql, "");
    assert_eq!(params.len(), 0);
}

#[test]
fn test_search_terms_query_invalid_order_by_field() {
    let (sql, params) = build_search_sql_query("keyword ^invalid");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1"
        );
    assert_eq!(params.len(), 1);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
}

#[test]
fn test_search_terms_query_whitespace_handling() {
    let (sql, params) = build_search_sql_query("  keyword   @section  ");
    assert_eq!(
            sql,
            "SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?1 INTERSECT SELECT DISTINCT notes.path as path, title, size, modified, hash, noteName FROM notesContent JOIN notes ON notesContent.path = notes.path WHERE notesContent MATCH ?2"
        );
    assert_eq!(params.len(), 2);
    assert_eq!(
        params[0],
        "({path breadcrumb text keywords} : \"keyword\" OR stemmed : \"keyword\")"
    );
    assert_eq!(params[1], "breadcrumb : (\"section\")");
}

#[test]
fn test_fts4_mixed_exclusion_sql_generation() {
    let (sql, params) = build_search_sql_query("meeting -cancelled");

    // Should use NOT IN subquery approach instead of FTS4 native exclusion
    assert!(sql.contains("notesContent MATCH"));
    assert!(sql.contains("NOT IN"));
    assert!(sql
        .contains("SELECT DISTINCT notesContent.path FROM notesContent WHERE notesContent MATCH"));
    // params: first is the excluded term (NOT IN subquery), second is the positive term
    assert_eq!(params.len(), 2);
    assert!(params.contains(&"{path breadcrumb text} : (\"cancelled\")".to_string()));
    assert!(params.contains(&"({path breadcrumb text keywords} : \"meeting\" OR stemmed : \"meet\" OR stemmed : \"meeting\")".to_string()));

    assert!(sql.contains("SELECT DISTINCT"));
}

#[test]
fn test_exclusion_only_sql_generation() {
    // Critical test: exclusion-only queries MUST use NOT IN, not pure FTS4 MATCH
    let (sql, params) = build_search_sql_query("-cancelled");

    // Should NOT contain pure FTS4 exclusion (which is invalid)
    assert!(!sql.contains("MATCH \"-cancelled\""));
    // Should use NOT IN subquery approach
    assert!(sql.contains("NOT IN"));
    assert!(sql
        .contains("SELECT DISTINCT notesContent.path FROM notesContent WHERE notesContent MATCH"));
    assert_eq!(params.len(), 1);
    assert_eq!(params[0], "{path breadcrumb text} : (\"cancelled\")");
}

#[test]
fn test_breadcrumb_exclusion_sql_generation() {
    let (sql, params) = build_search_sql_query("@project -@draft");

    // Positive breadcrumb is a column-scoped MATCH; the exclusion is a
    // robust NOT IN subquery (not the old, broken inline `breadcrumb: -term`).
    assert!(sql.contains("notesContent MATCH ?1"));
    assert!(sql.contains(
            "notes.path NOT IN (SELECT DISTINCT notesContent.path FROM notesContent WHERE notesContent MATCH ?2 AND notesContent.kind = '')"
        ));
    assert_eq!(
        params,
        vec![
            "breadcrumb : (\"project\")".to_string(),
            "breadcrumb : (\"draft\")".to_string()
        ]
    );
}

#[test]
fn test_like_exclusion_sql_generation() {
    let (sql, params) = build_search_sql_query("=2024 -=draft");

    // Should generate filename query with positive and negative conditions
    assert!(sql.contains("notes.noteName LIKE"));
    assert!(sql.contains("notes.noteName NOT LIKE"));
    assert!(params.contains(&"%2024%".to_string()));
    assert!(params.contains(&"%draft%".to_string()));
}

#[test]
fn test_exclusion_only_like_query() {
    let (sql, params) = build_search_sql_query("-=draft -=temp");

    // Exclusion-only should still generate valid WHERE clause
    assert!(sql.contains("notes.noteName NOT LIKE"));
    // The new format embeds % in the param, not in the SQL template
    assert!(!sql.contains("NOT LIKE ('%'"));
    assert_eq!(params.len(), 2);
}

#[test]
fn test_path_exclusion_sql_generation() {
    let (sql, params) = build_search_sql_query("/projects -/archive");

    assert!(sql.contains("notes.basePath LIKE"));
    assert!(sql.contains("notes.basePath NOT LIKE"));
    assert!(params.contains(&"projects".to_string()));
    assert!(params.contains(&"archive".to_string()));
}

#[test]
fn test_exclusion_only_path_query() {
    let (sql, params) = build_search_sql_query("-/draft -/temp");

    assert!(sql.contains("notes.basePath NOT LIKE"));
    assert!(!sql.contains("notes.basePath LIKE ('/'"));
    assert_eq!(params.len(), 2);
}

#[tokio::test]
async fn labels_table_exists_after_create_tables() {
    let (_tmp, db) = open_temp().await;

    let row: i64 = select_one(
        &db,
        "SELECT count(*) FROM sqlite_master \
             WHERE type='table' AND name='labels'",
        vec![],
    )
    .await;
    assert_eq!(row, 1, "labels table should exist");

    // labels_by_name was removed in 0.7; the PK autoindex covers it.
    let idx_name: i64 = select_one(
        &db,
        "SELECT count(*) FROM sqlite_master \
             WHERE type='index' AND name='labels_by_name'",
        vec![],
    )
    .await;
    assert_eq!(
        idx_name, 0,
        "labels_by_name index must not exist (dropped in 0.7)"
    );

    let idx_path: i64 = select_one(
        &db,
        "SELECT count(*) FROM sqlite_master \
             WHERE type='index' AND name='labels_by_path'",
        vec![],
    )
    .await;
    assert_eq!(idx_path, 1, "labels_by_path index should exist");

    db.close().await;
}

#[tokio::test]
async fn labels_are_persisted_on_note_insert() {
    let (_tmp, db) = open_temp().await;

    let path = VaultPath::note_path_from("/n.md");
    db.apply(added(vec![note(
        "/n.md",
        "Title\n\nbody with #foo and #Foo and #bar",
    )]))
    .await
    .unwrap();

    assert_eq!(
        db.label_counts().await.unwrap(),
        vec![("bar".to_string(), 1), ("foo".to_string(), 1)],
        "labels stored deduped + lowercased"
    );
    assert_eq!(
        sorted_paths(db.notes_with_label("foo").await.unwrap()),
        vec![path.to_string()]
    );
    assert_eq!(
        sorted_paths(db.notes_with_label("bar").await.unwrap()),
        vec![path.to_string()]
    );

    db.close().await;
}

#[tokio::test]
async fn reindexing_a_note_drops_removed_labels() {
    let (_tmp, db) = open_temp().await;

    db.apply(added(vec![note("/n.md", "before #draft #keep")]))
        .await
        .unwrap();
    db.apply(modified(vec![note("/n.md", "after #keep only")]))
        .await
        .unwrap();

    let mut labels = db.list_labels().await.unwrap();
    labels.sort();
    assert_eq!(
        labels,
        vec!["keep"],
        "reindex must drop labels no longer present"
    );
    assert!(db.notes_with_label("draft").await.unwrap().is_empty());

    db.close().await;
}

#[tokio::test]
async fn labels_are_removed_on_note_delete() {
    let (_tmp, db) = open_temp().await;

    let path = VaultPath::note_path_from("/n.md");
    db.apply(added(vec![note("/n.md", "x #drop")]))
        .await
        .unwrap();
    db.delete_notes(std::slice::from_ref(&path)).await.unwrap();

    assert!(db.label_counts().await.unwrap().is_empty());

    db.close().await;
}

#[test]
fn test_search_terms_query_label_only() {
    let (sql, params) = build_search_sql_query("#important");
    assert_eq!(params, vec!["important".to_string()]);
    assert!(
        sql.contains("FROM notes") && sql.contains("labels"),
        "query should join notes with labels: {}",
        sql
    );
}

#[test]
fn test_search_terms_query_two_labels_intersect() {
    let (sql, params) = build_search_sql_query("#a #b");
    assert_eq!(params.len(), 2);
    assert!(
        sql.contains("INTERSECT"),
        "two labels should INTERSECT: {}",
        sql
    );
}

#[test]
fn test_search_terms_query_links_only() {
    let (sql, params) = build_search_sql_query("<projects");
    assert_eq!(params, vec!["projects.md".to_string()]);
    assert!(
        sql.contains("FROM notes")
            && sql.contains("SELECT source FROM links")
            && sql.contains("notes.path IN"),
        "backlinks query should select sources from links: {}",
        sql
    );
    // Bare name (no wildcard) matches the indexed dest_name column with
    // plain equality — no leading-`%` scan.
    assert!(
        sql.contains("dest_name = ?1"),
        "expected indexed dest_name equality: {}",
        sql
    );
}

#[test]
fn test_search_terms_query_links_long_form() {
    let (_sql, params) = build_search_sql_query("lk:projects");
    assert_eq!(params, vec!["projects.md".to_string()]);
}

#[test]
fn test_search_terms_query_links_path_qualified() {
    let (sql, params) = build_search_sql_query("<work/projects");
    // A suffix: pre-filtered on the indexed name, then compared slice-wise.
    assert_eq!(
        params,
        vec!["projects.md".to_string(), "work/projects.md".to_string()]
    );
    assert!(sql.contains("dest_name = ?1 AND"), "{sql}");
    assert!(
        sql.contains("substr(destination, -length(?2) - 1)"),
        "{sql}"
    );
}

#[test]
fn test_search_terms_query_links_absolute() {
    let (sql, params) = build_search_sql_query("</work/projects");
    assert_eq!(
        params,
        vec!["projects.md".to_string(), "/work/projects.md".to_string()]
    );
    assert!(sql.contains("dest_name = ?1 AND"), "{sql}");
    assert!(sql.contains("links.destination = ?2"), "{sql}");
}

#[test]
fn test_search_terms_query_links_wildcard() {
    let (sql, params) = build_search_sql_query("<proj*");
    assert_eq!(params, vec!["proj%.md".to_string()]);
    // Wildcard bare name uses a prefix LIKE on the indexed dest_name column.
    assert!(
        sql.contains("dest_name LIKE ?1 ESCAPE '\\'"),
        "expected dest_name LIKE for wildcard: {}",
        sql
    );
}

#[test]
fn test_search_terms_query_links_extension_optional() {
    let (_sql, params) = build_search_sql_query("<projects.md");
    assert_eq!(params, vec!["projects.md".to_string()]);
}

#[test]
fn test_search_terms_query_excluded_links() {
    let (sql, params) = build_search_sql_query("-<draft");
    assert_eq!(params, vec!["draft.md".to_string()]);
    assert!(
        sql.contains("notes.path NOT IN (SELECT source FROM links"),
        "excluded backlinks should use NOT IN: {}",
        sql
    );
}

#[test]
fn test_search_terms_query_two_links_intersect() {
    let (sql, params) = build_search_sql_query("<a <b");
    assert_eq!(params.len(), 2);
    assert!(
        sql.contains("INTERSECT"),
        "two backlinks should INTERSECT: {}",
        sql
    );
}

#[test]
fn test_search_terms_query_links_combined_with_operators() {
    // Free-text term + backlink + label all compose via INTERSECT.
    let (sql, params) = build_search_sql_query("meeting <spec #urgent");
    assert_eq!(sql.matches("INTERSECT").count(), 2);
    assert!(sql.contains("notesContent MATCH"));
    assert!(sql.contains("SELECT source FROM links"));
    assert!(sql.contains("FROM labels WHERE name"));
    // Params follow the fan-out order: content term, label, then backlink.
    assert_eq!(
        params,
        vec![
            "({path breadcrumb text keywords} : \"meeting\" OR stemmed : \"meet\" OR stemmed : \"meeting\")".to_string(),
            "urgent".to_string(),
            "spec.md".to_string()
        ]
    );
}

#[tokio::test]
async fn search_combining_links_with_other_operators() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/work/a.md", "# Tasks\n[[spec]] meeting #urgent"),
        note("/b.md", "[[spec]] casual"),
        note("/c.md", "#urgent only, no link"),
    ]))
    .await
    .unwrap();

    // backlink + free-text term.
    let r = db
        .search("<spec meeting", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/work/a.md".to_string()]);

    // backlink + label.
    let r = db
        .search("<spec #urgent", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/work/a.md".to_string()]);

    // backlink + excluded label.
    let r = db
        .search("<spec -#urgent", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/b.md".to_string()]);

    // backlink + path filter.
    let r = db
        .search("<spec /work", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/work/a.md".to_string()]);

    // backlink + section (breadcrumb) filter.
    let r = db
        .search("<spec @tasks", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/work/a.md".to_string()]);

    // backlink + filename filter.
    let r = db.search("<spec =b", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/b.md".to_string()]);

    // label without link still matches the non-linking note.
    let r = db
        .search("#urgent -spec", &Synonyms::default())
        .await
        .unwrap();
    assert!(paths(&r).contains(&"/c.md".to_string()));

    db.close().await;
}

#[tokio::test]
async fn multiple_filename_terms_are_anded() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/report-2024.md", "x"),
        note("/report-2023.md", "y"),
    ]))
    .await
    .unwrap();

    // =report =2024 must match ONLY the file containing both, not either.
    let r = db
        .search("=report =2024", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/report-2024.md".to_string()]);

    db.close().await;
}

#[tokio::test]
async fn link_search_follows_rename() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/target.md", "t"),
        note("/a.md", "see [[target]]"),
    ]))
    .await
    .unwrap();
    // Rename the linked-to note: the rename rewrites the backlink victim's
    // text and hands it over, so its name row follows from the new text.
    db.rename_note(
        &VaultPath::note_path_from("/target.md"),
        &VaultPath::note_path_from("/renamed.md"),
        &[note("/a.md", "see [[renamed]]")],
    )
    .await
    .unwrap();

    let r = db.search("<renamed", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string()]);

    // The old name no longer matches.
    let r = db.search("<target", &Synonyms::default()).await.unwrap();
    assert!(r.is_empty());

    db.close().await;
}

#[tokio::test]
async fn search_by_link_returns_linking_notes() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/index.md", "links [[projects]] and [[work/spec]]"),
        note("/b.md", "see [[projects]]"),
        note("/c.md", "no links here"),
    ]))
    .await
    .unwrap();

    // Notes that link to "projects" (backlinks).
    let r = db.search("<projects", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/b.md".to_string(), "/index.md".to_string()]
    );

    // Extension optional.
    let r = db
        .search("<projects.md", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(
        paths(&r),
        vec!["/b.md".to_string(), "/index.md".to_string()]
    );

    // Bare name matches a note in a subfolder (name-anywhere).
    let r = db.search("<spec", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/index.md".to_string()]);

    // Path-qualified match.
    let r = db.search("<work/spec", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/index.md".to_string()]);

    // Wildcard.
    let r = db.search("<proj*", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/b.md".to_string(), "/index.md".to_string()]
    );

    // Exclusion: all notes that do NOT link to projects (index and b both link it).
    let r = db.search("-<projects", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/c.md".to_string()]);

    // Unknown target → no results.
    let r = db
        .search("<nonexistent", &Synonyms::default())
        .await
        .unwrap();
    assert!(r.is_empty());

    db.close().await;
}

#[tokio::test]
async fn search_by_forward_link_returns_targets() {
    let (_tmp, db) = open_temp().await;
    // A links to B and C; B and C link nowhere; D links to A.
    db.apply(added(vec![
        note("/a.md", "see [[b]] and [[c]]"),
        note("/b.md", "b body"),
        note("/c.md", "c body"),
        note("/d.md", "points to [[a]]"),
    ]))
    .await
    .unwrap();

    // Forward links of A: the notes A links *to* (B and C).
    let r = db.search(">a", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/b.md".to_string(), "/c.md".to_string()]);

    // Long form.
    let r = db.search("fwd:a", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/b.md".to_string(), "/c.md".to_string()]);

    // Backlinks of B: the notes that link *to* B (A).
    let r = db.search("<b", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string()]);

    // Forward links of D: A.
    let r = db.search(">d", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string()]);

    // Exclusion: notes that are NOT forward links of A (everything but B and C).
    let r = db.search("->a", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string(), "/d.md".to_string()]);

    // A note with no outgoing links has no forward links.
    let r = db.search(">b", &Synonyms::default()).await.unwrap();
    assert!(r.is_empty());

    db.close().await;
}

#[tokio::test]
async fn fts_content_and_breadcrumb_combinations() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        // "meeting" under a "Work" heading, also says "done".
        note("/a.md", "# Work\nmeeting notes, all done"),
        // "meeting" but under "Personal", not "Work".
        note("/b.md", "# Personal\nmeeting with a friend"),
        // "Work" heading but no "meeting".
        note("/c.md", "# Work\nbudget review"),
    ]))
    .await
    .unwrap();

    // content AND breadcrumb (both must hold).
    let r = db
        .search("meeting @work", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string()]);

    // two content terms AND (only /a.md has both "meeting" and "notes").
    let r = db
        .search("meeting notes", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string()]);

    // content positive + content exclusion.
    let r = db
        .search("meeting -done", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/b.md".to_string()]);

    // breadcrumb positive + content exclusion.
    let r = db
        .search("@work -budget", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string()]);

    // breadcrumb positive + breadcrumb exclusion.
    let r = db
        .search("@work -@personal", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&r), vec!["/a.md".to_string(), "/c.md".to_string()]);

    // pure content exclusion (no positives anywhere).
    let r = db.search("-meeting", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/c.md".to_string()]);

    // pure breadcrumb exclusion.
    let r = db.search("-@work", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/b.md".to_string()]);

    db.close().await;
}

#[tokio::test]
async fn search_by_label_returns_matching_notes() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "a #important #todo"),
        note("/b.md", "b #todo"),
        note("/c.md", "c plain"),
    ]))
    .await
    .unwrap();

    let results = db.search("#important", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&results), vec!["/a.md".to_string()]);

    let results = db
        .search("#important #todo", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(paths(&results), vec!["/a.md".to_string()]);

    let results = db.search("#nope", &Synonyms::default()).await.unwrap();
    assert!(results.is_empty());

    db.close().await;
}

#[tokio::test]
async fn label_wildcards_select_a_group_and_exact_stays_exact() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "a #sub"),
        note("/b.md", "b #sub/tag"),
        note("/c.md", "c #subway"),
        note("/d.md", "d #sub/x-y"),
        note("/e.md", "plain"),
        note("/f.md", "---\ntags: [\"a_b\", \"50%\"]\n---\nf"),
        note("/g.md", "g #axb"),
        note("/h.md", "---\ntags: [\"a*b\"]\n---\nh #axyb"),
    ]))
    .await
    .unwrap();

    let all_but = |out: &[&str]| -> Vec<String> {
        [
            "/a.md", "/b.md", "/c.md", "/d.md", "/e.md", "/f.md", "/g.md", "/h.md",
        ]
        .into_iter()
        .filter(|p| !out.contains(p))
        .map(str::to_string)
        .collect()
    };
    let cases: Vec<(&str, Vec<String>)> = vec![
        ("#sub", vec!["/a.md".into()]),
        ("#sub/*", vec!["/b.md".into(), "/d.md".into()]),
        (
            "#sub*",
            vec![
                "/a.md".into(),
                "/b.md".into(),
                "/c.md".into(),
                "/d.md".into(),
            ],
        ),
        ("#*", all_but(&["/e.md"])),
        ("-#*", vec!["/e.md".into()]),
        ("-#sub/*", all_but(&["/b.md", "/d.md"])),
        // `_` is literal: `axb` is not found.
        ("#a_b", vec!["/f.md".into()]),
        ("#\"50%\"", vec!["/f.md".into()]),
        ("lb:sub/*", vec!["/b.md".into(), "/d.md".into()]),
        // A quoted `*` is literal.
        ("#\"sub/*\"", vec![]),
        // In a wildcard, `_` stays literal: `a_*` does not find `axb`.
        ("#a_*", vec!["/f.md".into()]),
        // A quoted `*` finds the label `a*b` only, not `axyb`.
        ("#\"a*b\"", vec!["/h.md".into()]),
        // Unquoted, it is a wildcard and finds all three.
        ("#a*b", vec!["/f.md".into(), "/g.md".into(), "/h.md".into()]),
    ];
    for (query, expected) in cases {
        let results = db.search(query, &Synonyms::default()).await.unwrap();
        assert_eq!(paths(&results), expected, "{query}");
    }

    db.close().await;
}

/// The `or:`/`-or:` directive is applied in Rust after the SQL — the one
/// piece of query logic behind the door that no SQL-shape test exercises.
/// Paths and titles are chosen so title order ≠ path order, and `apple`
/// is lowercase so a case-sensitive compare (which would put `Mango`
/// first) fails the test.
#[tokio::test]
async fn search_orders_results_by_the_order_directive() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "# Zebra\nmeeting"),
        note("/b.md", "# apple\nmeeting"),
        note("/c.md", "# Mango\nmeeting"),
    ]))
    .await
    .unwrap();

    // Result order is the assertion here, so no sorting helper.
    let in_order = |rows: &[(NoteEntryData, NoteContentData)]| -> Vec<String> {
        rows.iter().map(|(e, _)| e.path.to_string()).collect()
    };

    let r = db
        .search("meeting or:title", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(
        in_order(&r),
        vec!["/b.md", "/c.md", "/a.md"],
        "title ascending, case-insensitive"
    );

    let r = db
        .search("meeting -or:title", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(
        in_order(&r),
        vec!["/a.md", "/c.md", "/b.md"],
        "title descending"
    );

    let r = db
        .search("meeting or:file", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(
        in_order(&r),
        vec!["/a.md", "/b.md", "/c.md"],
        "file name ascending"
    );

    db.close().await;
}

#[tokio::test]
async fn label_search_uses_index() {
    // Confirms the PK autoindex (sqlite_autoindex_labels_1) is used for
    // label lookups after the explicit labels_by_name index was dropped in
    // 0.7. A hashtag filter must not degrade to a full table scan.
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/a.md", "x #important")]))
        .await
        .unwrap();

    let (sql, _) = super::build_search_sql_query("#important");
    let plan_sql = format!("EXPLAIN QUERY PLAN {}", sql);
    let rows: Vec<(i64, i64, i64, String)> =
        select(&db, plan_sql, vec!["important".into()], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .await;
    let plan_text = rows
        .iter()
        .map(|(_, _, _, detail)| detail.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    // The PK autoindex covers WHERE name = ? lookups on (name, path).
    // No explicit labels_by_name index any more (removed in 0.7).
    // Accept any sqlite_autoindex_labels_ suffix to tolerate DROP+CREATE migration changes.
    assert!(
        plan_text.contains("sqlite_autoindex_labels_"),
        "expected PK autoindex on labels in plan: {}",
        plan_text
    );

    db.close().await;
}

#[tokio::test]
async fn rename_note_updates_labels() {
    let (_tmp, db) = open_temp().await;

    let from = VaultPath::note_path_from("/old.md");
    let to = VaultPath::note_path_from("/new.md");
    db.apply(added(vec![note("/old.md", "x #foo")]))
        .await
        .unwrap();
    db.rename_note(&from, &to, &[]).await.unwrap();

    assert_eq!(
        sorted_paths(db.notes_with_label("foo").await.unwrap()),
        vec![to.to_string()],
        "label follows the rename and leaves nothing at the old path"
    );

    db.close().await;
}

#[tokio::test]
async fn rename_directory_renames_direct_children_note_rows() {
    let (_tmp, db) = open_temp().await;

    // One note directly in the renamed directory, one nested deeper.
    db.apply(added(vec![
        note("/old_dir/note.md", "content"),
        note("/old_dir/sub/deep.md", "content"),
    ]))
    .await
    .unwrap();
    db.rename_directory(&VaultPath::new("/old_dir"), &VaultPath::new("/new_dir"))
        .await
        .unwrap();

    assert_eq!(
        paths(&db.get_all_notes().await.unwrap()),
        vec!["/new_dir/note.md", "/new_dir/sub/deep.md"]
    );
    assert_eq!(
        paths(
            &db.get_notes(&VaultPath::new("/new_dir"), false)
                .await
                .unwrap()
        ),
        vec!["/new_dir/note.md"],
        "direct child re-based"
    );
    assert_eq!(
        paths(
            &db.get_notes(&VaultPath::new("/new_dir/sub"), false)
                .await
                .unwrap()
        ),
        vec!["/new_dir/sub/deep.md"],
        "nested child re-based"
    );

    db.close().await;
}

#[tokio::test]
async fn rename_directory_updates_labels() {
    let (_tmp, db) = open_temp().await;

    db.apply(added(vec![note("/old_dir/note.md", "x #moved")]))
        .await
        .unwrap();
    db.rename_directory(&VaultPath::new("/old_dir"), &VaultPath::new("/new_dir"))
        .await
        .unwrap();

    assert_eq!(
        sorted_paths(db.notes_with_label("moved").await.unwrap()),
        vec!["/new_dir/note.md"]
    );
    assert_eq!(
        db.label_counts().await.unwrap(),
        vec![("moved".to_string(), 1)]
    );

    db.close().await;
}

#[tokio::test]
async fn delete_directory_removes_labels() {
    let (_tmp, db) = open_temp().await;

    db.apply(added(vec![note("/sub/note.md", "x #gone")]))
        .await
        .unwrap();
    db.delete_directories(&[VaultPath::new("/sub")])
        .await
        .unwrap();

    assert!(db.label_counts().await.unwrap().is_empty());

    db.close().await;
}

#[tokio::test]
async fn delete_directory_with_underscore_does_not_touch_siblings() {
    let (_tmp, db) = open_temp().await;

    let sibling = VaultPath::note_path_from("/myXdir/b.md");
    db.apply(added(vec![
        note("/my_dir/a.md", "x #t"),
        note("/myXdir/b.md", "y #s"),
    ]))
    .await
    .unwrap();
    db.delete_directories(&[VaultPath::new("/my_dir")])
        .await
        .unwrap();

    assert_eq!(
        paths(&db.get_all_notes().await.unwrap()),
        vec![sibling.to_string()],
        "sibling /myXdir/b.md must be untouched"
    );
    assert_eq!(
        sorted_paths(db.notes_with_label("s").await.unwrap()),
        vec![sibling.to_string()],
        "sibling label preserved"
    );
    assert!(
        db.notes_with_label("t").await.unwrap().is_empty(),
        "the deleted directory's label is gone"
    );

    db.close().await;
}

#[test]
fn escape_like_pattern_escapes_metacharacters() {
    assert_eq!(super::escape_like_pattern("/my_dir/"), "/my\\_dir/");
    assert_eq!(super::escape_like_pattern("/a%b/"), "/a\\%b/");
    assert_eq!(super::escape_like_pattern("/a\\b/"), "/a\\\\b/");
    assert_eq!(super::escape_like_pattern("/normal/"), "/normal/");
}

/// Verify that `escape_like_pattern` leaves `*` and `.` untouched — a
/// prerequisite for the escape-then-replace order in the wildcard branch.
#[test]
fn escape_like_pattern_leaves_star_and_dot_untouched() {
    assert_eq!(super::escape_like_pattern("task*"), "task*");
    assert_eq!(super::escape_like_pattern("task*.md"), "task*.md");
    assert_eq!(super::escape_like_pattern("*report.md"), "*report.md");
}

/// SQL-shape unit test: confirm the bound parameter produced for `=task*`
/// is `task%.md` and for plain `=task` is `%task%`.
#[test]
fn filename_wildcard_produces_correct_pattern_param() {
    // Wildcard term: =task*  → param should be "task%.md"
    let (_, params) = build_search_sql_query("=task*");
    assert_eq!(
        params,
        vec!["task%.md".to_string()],
        "=task* must produce bound param 'task%.md'"
    );

    // Non-wildcard term: =task  → param should be "%task%"
    let (_, params) = build_search_sql_query("=task");
    assert_eq!(
        params,
        vec!["%task%".to_string()],
        "=task must produce bound param '%task%'"
    );

    // Suffix wildcard: =*report → param should be "%report.md"
    let (_, params) = build_search_sql_query("=*report");
    assert_eq!(
        params,
        vec!["%report.md".to_string()],
        "=*report must produce bound param '%report.md'"
    );

    // Mid wildcard: =ta*sk → param should be "ta%sk.md"
    let (_, params) = build_search_sql_query("=ta*sk");
    assert_eq!(
        params,
        vec!["ta%sk.md".to_string()],
        "=ta*sk must produce bound param 'ta%sk.md'"
    );
}

#[tokio::test]
async fn search_by_filename_wildcard() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/task.md", "x"),
        note("/tasks.md", "y"),
        note("/weekly-report.md", "z"),
        note("/other.md", "w"),
    ]))
    .await
    .unwrap();

    // Substring (non-wildcard): =task → task.md and tasks.md
    let r = db.search("=task", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/task.md".to_string(), "/tasks.md".to_string()],
        "=task must match task.md and tasks.md as substrings"
    );

    // Prefix wildcard: =task* → task.md and tasks.md, NOT weekly-report.md
    let r = db.search("=task*", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/task.md".to_string(), "/tasks.md".to_string()],
        "=task* must match task.md and tasks.md, not weekly-report.md"
    );

    // Suffix wildcard: =*report → weekly-report.md only
    let r = db.search("=*report", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/weekly-report.md".to_string()],
        "=*report must match only weekly-report.md"
    );

    // Exclusion with wildcard: -=task* → other.md and weekly-report.md
    let r = db.search("-=task*", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/other.md".to_string(), "/weekly-report.md".to_string()],
        "-=task* must exclude task.md and tasks.md"
    );

    db.close().await;
}

#[tokio::test]
async fn search_by_path_wildcard() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/work/a.md", "a"),
        note("/work/sub/b.md", "b"),
        note("/personal/c.md", "c"),
        note("/d.md", "d"),
    ]))
    .await
    .unwrap();

    // Prefix (non-wildcard) is unchanged: /work matches the folder + subfolders.
    let r = db.search("/work", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/work/a.md".to_string(), "/work/sub/b.md".to_string()],
    );

    // Wildcard prefix: /wo* behaves like the prefix form.
    let r = db.search("/wo*", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/work/a.md".to_string(), "/work/sub/b.md".to_string()],
    );

    // Suffix wildcard on the folder path: /*sub → only notes whose folder ends in "sub".
    let r = db.search("/*sub", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/work/sub/b.md".to_string()]);

    // Subfolder wildcard: /work/* → only notes strictly under /work/.
    let r = db.search("/work/*", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&r), vec!["/work/sub/b.md".to_string()]);

    // Excluded wildcard: -/wo* drops everything under /work.
    let r = db.search("-/wo*", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&r),
        vec!["/d.md".to_string(), "/personal/c.md".to_string()],
    );

    db.close().await;
}

#[tokio::test]
async fn delete_directory_no_trailing_slash_does_not_match_sibling_prefix() {
    let (_tmp, db) = open_temp().await;

    let sibling = VaultPath::note_path_from("/notes_archive/b.md");
    db.apply(added(vec![
        note("/notes/a.md", "x"),
        note("/notes_archive/b.md", "y"),
    ]))
    .await
    .unwrap();
    db.delete_directories(&[VaultPath::new("/notes")])
        .await
        .unwrap();

    assert_eq!(
        paths(&db.get_all_notes().await.unwrap()),
        vec![sibling.to_string()],
        "sibling /notes_archive/ must not be deleted"
    );
    db.close().await;
}

#[tokio::test]
async fn recursive_listing_does_not_match_sibling_directory_prefixes() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/foo/a.md", "# A\nbody"),
        note("/foobar/b.md", "# B\nbody"),
    ]))
    .await
    .unwrap();

    let under_foo = db.get_notes(&VaultPath::new("/foo"), true).await.unwrap();
    assert_eq!(
        paths(&under_foo),
        vec!["/foo/a.md"],
        "/foobar is a sibling, not a child"
    );

    let mut keys: Vec<String> = db
        .get_notes_sections(&VaultPath::new("/foo"), true)
        .await
        .unwrap()
        .into_keys()
        .map(|p| p.to_string())
        .collect();
    keys.sort();
    assert_eq!(keys, vec!["/foo/a.md"]);

    let everything = db.get_notes(&VaultPath::root(), true).await.unwrap();
    assert_eq!(
        paths(&everything),
        vec!["/foo/a.md", "/foobar/b.md"],
        "the root still lists all"
    );

    db.close().await;
}

#[tokio::test]
async fn path_search_with_underscore_does_not_treat_as_wildcard() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/my_notes/a.md", "x"),
        note("/myXnotes/b.md", "y"),
    ]))
    .await
    .unwrap();

    // pt:my_notes search must only match /my_notes/, not /myXnotes/.
    let results = db
        .search("pt:my_notes", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(
        paths(&results),
        vec!["/my_notes/a.md".to_string()],
        "underscore must be literal in path search"
    );
    db.close().await;
}

#[tokio::test]
async fn filename_search_with_underscore_does_not_treat_as_wildcard() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/my_note.md", "x"),
        note("/myXnote.md", "y"),
    ]))
    .await
    .unwrap();

    let results = db.search("=my_note", &Synonyms::default()).await.unwrap();
    assert_eq!(
        paths(&results),
        vec!["/my_note.md".to_string()],
        "underscore must be literal in filename search"
    );
    db.close().await;
}

#[tokio::test]
async fn fts_term_with_metachar_does_not_error() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/a.md", "some meeting note")]))
        .await
        .unwrap();

    // Each of these would have produced an FTS4 syntax error before the fix.
    for q in &[
        "(meeting",
        "*",
        "meet*ing",
        "title:value",
        "a^b",
        "<",
        ">",
        "=",
        "@",
        "-",
        "-<",
        "->",
        "in:",
        "name:",
    ] {
        let res = db.search(q, &Synonyms::default()).await;
        assert!(
            res.is_ok(),
            "query {:?} must not error; got {:?}",
            q,
            res.err()
        );
    }

    db.close().await;
}

#[tokio::test]
async fn breadcrumb_term_with_metachar_does_not_error() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/a.md", "# Heading\n\ntext")]))
        .await
        .unwrap();

    for q in &["@(heading", "@*", "in:title:", ">(heading", ">*"] {
        let res = db.search(q, &Synonyms::default()).await;
        assert!(
            res.is_ok(),
            "breadcrumb query {:?} must not error; got {:?}",
            q,
            res.err()
        );
    }

    db.close().await;
}

#[cfg(test)]
mod note_columns_consistency {
    #[test]
    fn note_columns_is_path_plus_rest() {
        assert_eq!(
            super::super::NOTE_COLUMNS,
            format!("path, {}", super::super::NOTE_COLUMNS_REST),
            "NOTE_COLUMNS must equal 'path, ' + NOTE_COLUMNS_REST"
        );
    }
}

/// On a stored DB version older than the current `VERSION`, reopening the
/// vault must self-heal the schema: the index comes back valid
/// but empty, `index_ready` reports `false`, and the next sync pass
/// (`validate_and_init`) refills it. After the heal, stale `>`-separated
/// breadcrumb rows are gone and the new `\x1f` separator is in place.
#[tokio::test(flavor = "multi_thread")]
async fn reopen_self_heals_outdated_schema() {
    use crate::{NoteVault, VaultConfig};

    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("note.md"), "# Note\n## Sub\nbody text").unwrap();

    // Bring the index up at the current version with one indexed note.
    {
        let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
            .await
            .unwrap();
        vault.validate_and_init().await.unwrap();
        // A brand-new index is healed-on-open, hence not ready; reopening
        // it below (current version) must report ready.

        // Force the schema backwards: stamp version `0.4` and rewrite
        // stored breadcrumbs in the legacy `>`-joined form to simulate a
        // vault upgraded across the separator change.
        exec(
            &vault.index,
            "UPDATE appData SET value = '0.4' WHERE name = 'version'",
        )
        .await;
        exec(
            &vault.index,
            "UPDATE notesContent SET breadcrumb = REPLACE(breadcrumb, x'1f', '>')",
        )
        .await;

        // Sanity: the stale row really does contain `>`.
        let stale: Vec<String> = select(
            &vault.index,
            "SELECT breadcrumb FROM notesContent WHERE breadcrumb != ''",
            vec![],
            |row| row.get("breadcrumb"),
        )
        .await;
        assert!(
            stale.iter().any(|b| b.contains('>')),
            "expected legacy `>` separator in: {:?}",
            stale
        );
        vault.index.close().await;
    }

    // Reopen: the outdated schema is healed silently; the probe reports
    // not-ready until a sync pass fills the empty index.
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    assert!(!vault.index_ready(), "healed index must not report ready");
    vault.validate_and_init().await.unwrap();
    // The sync pass marks the index synced: the SAME instance now
    // reports ready (regression: the old write-once flag kept lying).
    assert!(
        vault.index_ready(),
        "synced index must report ready on the same instance"
    );

    // Post-heal: no row carries the legacy separator; non-empty
    // breadcrumbs use `\x1f`.
    let after: Vec<String> = select(
        &vault.index,
        "SELECT breadcrumb FROM notesContent WHERE breadcrumb != ''",
        vec![],
        |row| row.get("breadcrumb"),
    )
    .await;
    assert!(
        !after.is_empty(),
        "expected reindexed breadcrumb rows after heal"
    );
    assert!(
        after.iter().all(|b| !b.contains('>')),
        "stale `>` separator survived the heal: {:?}",
        after
    );

    // End-to-end: the public chunk accessor exposes sane breadcrumb
    // leaves after the heal (storage-level separator checks alone would
    // miss an accessor-level splitting bug).
    let chunks = vault
        .get_note_chunks(&crate::nfs::VaultPath::new("/note.md"))
        .await
        .unwrap();
    let leaves: Vec<&str> = chunks
        .values()
        .flatten()
        .filter_map(|c| c.breadcrumb_last())
        .collect();
    assert!(
        leaves.iter().any(|l| *l == "Note" || *l == "Sub"),
        "expected Note/Sub breadcrumb leaves, got: {:?}",
        leaves
    );

    // A second reopen with a current schema must report ready.
    vault.index.close().await;
    drop(vault);
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    assert!(vault.index_ready(), "current schema must report ready");

    // recreate_index drops the tables and runs a full sync; the probe
    // must still report ready on the same instance afterwards.
    vault.recreate_index().await.unwrap();
    assert!(
        vault.index_ready(),
        "recreated-and-synced index must report ready"
    );
}

/// `open` on a current-version schema must not heal: `ready` is `true`
/// and existing rows survive.
#[tokio::test]
async fn open_preserves_current_schema() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("kimun.sqlite");

    // First open heals the fresh file into a current schema.
    let first = super::NoteIndex::open(&file::IndexFile::at(crate::system::sys(&db_path)))
        .await
        .unwrap();
    assert!(!first.ready());
    exec(
        &first,
        "INSERT INTO appData (name, value) VALUES ('marker', 'kept')",
    )
    .await;
    first.close().await;

    // Second open sees a current schema: no heal, data intact.
    let second = super::NoteIndex::open(&file::IndexFile::at(crate::system::sys(&db_path)))
        .await
        .unwrap();
    assert!(second.ready());
    let marker: Vec<String> = select(
        &second,
        "SELECT value FROM appData WHERE name = 'marker'",
        vec![],
        |row| row.get(0),
    )
    .await;
    assert_eq!(marker, ["kept"]);
    second.close().await;
}

/// Concurrent writes from one process all land: a sync and saves of other
/// notes that run at the same time give no error and lose no rows. This does
/// not prove the writer lock of the Index pool (design/adr/0092, rule 5):
/// SQLite's busy timeout would also put these writes in order.
#[tokio::test(flavor = "multi_thread")]
async fn a_sync_and_a_save_at_once_both_land() {
    let (_tmp, db) = open_temp().await;
    let synced: Vec<(NoteEntryData, String)> = (0..200)
        .map(|i| note(&format!("sync/n{i}.md"), &format!("# Synced {i}\nbody {i}")))
        .collect();
    let saved: Vec<NoteDetails> = (0..20)
        .map(|i| {
            NoteDetails::new(
                &VaultPath::note_path_from(format!("saved/s{i}.md")),
                format!("# Saved {i}\nbody {i}"),
            )
        })
        .collect();

    let saves = futures_util::future::join_all(saved.iter().map(|details| {
        let entry = NoteEntryData {
            path: details.path.clone(),
            size: details.raw_text.len() as u64,
            modified_secs: 0,
        };
        let db = db.clone();
        async move { db.save_note(&entry, details).await }
    }));
    let (sync, saves) = tokio::join!(db.apply(added(synced)), saves);

    sync.unwrap();
    for save in saves {
        save.unwrap();
    }
    assert_eq!(db.get_all_notes().await.unwrap().len(), 220);
    db.close().await;
}

/// A reopened index does not heal (rebuild), keeps its notes, and stays in
/// rollback journal mode: the file is not switched to WAL. The stored version
/// row matches the `VERSION` constant. A file written by the sqlx build is
/// checked by hand, not by this test, which writes its file with the pool.
#[tokio::test]
async fn a_reopened_index_keeps_rollback_journal_and_does_not_heal() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("kimun.sqlite");
    let index_file = file::IndexFile::at(crate::system::sys(&db_path));

    let first = NoteIndex::open(&index_file).await.unwrap();
    first
        .apply(added(vec![
            note("a.md", "# A\nalpha"),
            note("dir/b.md", "# B\nbeta"),
        ]))
        .await
        .unwrap();
    let before = paths(&first.get_all_notes().await.unwrap());
    first.close().await;

    let second = NoteIndex::open(&index_file).await.unwrap();
    assert!(second.ready(), "a current index must not heal on open");
    assert_eq!(paths(&second.get_all_notes().await.unwrap()), before);
    second.close().await;

    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    let version: String = conn
        .query_row(
            "SELECT value FROM appData WHERE name = 'version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, VERSION);
}

/// A recursive browse from the root is a whole-vault sync and must mark
/// the index synced — the readiness probe reports true afterwards even
/// though the schema was healed at open (regression for the
/// browse-only path that previously left the probe stuck on false).
/// Builds a vault holding two notes (one nested), one subdirectory and one
/// attachment, for the browse tests below.
async fn browse_fixture() -> (tempfile::TempDir, crate::NoteVault) {
    use crate::{NoteVault, VaultConfig};

    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("a.md"), "# A\nbody").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub").join("b.md"), "# B\nbody").unwrap();
    std::fs::write(dir.path().join("img.png"), [0u8, 1, 2]).unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(crate::system::sys(dir.path())))
        .await
        .unwrap();
    (dir, vault)
}

#[tokio::test(flavor = "multi_thread")]
async fn whole_vault_browse_marks_index_ready() {
    use crate::VaultBrowseOptionsBuilder;

    let (_dir, vault) = browse_fixture().await;
    assert!(!vault.index_ready(), "fresh index is healed, not ready");

    let options = VaultBrowseOptionsBuilder::new(&crate::nfs::VaultPath::root())
        .recursive(true)
        .build();
    vault.browse_vault(options).await.unwrap();

    assert!(
        vault.index_ready(),
        "recursive root browse is a whole-vault sync — probe must report ready"
    );
}

/// `browse_vault` hands back every entry of the walked subtree — notes,
/// directories, attachments — as one `Vec`; there is no channel for the
/// caller to drain.
#[tokio::test(flavor = "multi_thread")]
async fn browse_vault_returns_every_entry() {
    use crate::nfs::VaultPath;
    use crate::{ResultType, VaultBrowseOptionsBuilder};

    let (_dir, vault) = browse_fixture().await;
    let options = VaultBrowseOptionsBuilder::new(&VaultPath::root())
        .recursive(true)
        .build();

    let entries = vault.browse_vault(options).await.unwrap();

    let notes = entries
        .iter()
        .filter(|e| matches!(e.rtype, ResultType::Note(_)))
        .count();
    assert_eq!(notes, 2, "both notes are returned: {entries:?}");
    assert!(
        entries
            .iter()
            .any(|e| matches!(e.rtype, ResultType::Directory)
                && e.path.is_like(&VaultPath::new("sub"))),
        "subdirectory is returned: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|e| matches!(e.rtype, ResultType::Attachment)
                && e.path.is_like(&VaultPath::new("img.png"))),
        "attachment is returned: {entries:?}"
    );
}

/// Building the stream is free of side effects and runtime requirements: it
/// can be constructed outside a runtime, and one that is dropped unpolled
/// never walks the vault (so never marks it synced).
#[test]
fn browse_vault_stream_is_lazy_until_polled() {
    use crate::nfs::VaultPath;
    use crate::VaultBrowseOptionsBuilder;

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (_dir, vault) = rt.block_on(browse_fixture());
    let options = VaultBrowseOptionsBuilder::new(&VaultPath::root())
        .recursive(true)
        .build();

    // Outside any runtime context: must not panic.
    let stream = vault.browse_vault_stream(options);
    drop(stream);

    assert!(
        !vault.index_ready(),
        "an unpolled stream must not have walked the vault"
    );
    rt.block_on(async move { drop(vault) });
}

/// `browse_vault_stream` yields the same entries one `Ok` item at a time,
/// and a whole-vault browse has marked the index synced by the time the
/// stream ends.
#[tokio::test(flavor = "multi_thread")]
async fn browse_vault_stream_yields_entries_then_marks_synced() {
    use crate::nfs::VaultPath;
    use crate::{ResultType, VaultBrowseOptionsBuilder};
    use futures_util::StreamExt;

    let (_dir, vault) = browse_fixture().await;
    assert!(!vault.index_ready(), "fresh index is healed, not ready");
    let options = VaultBrowseOptionsBuilder::new(&VaultPath::root())
        .recursive(true)
        .build();

    let mut stream = std::pin::pin!(vault.browse_vault_stream(options));
    let mut notes = 0;
    while let Some(item) = stream.next().await {
        let entry = item.expect("browse stream item");
        if matches!(entry.rtype, ResultType::Note(_)) {
            notes += 1;
        }
    }

    assert_eq!(notes, 2, "both notes are streamed");
    assert!(
        vault.index_ready(),
        "stream drained — the whole-vault browse has marked the index synced"
    );
}

type PropRow = (String, i64, String, String, Option<f64>);

/// Every `properties` row of `path`, ordered by key then list position.
async fn prop_rows(db: &NoteIndex, path: &str) -> Vec<PropRow> {
    select(
        db,
        "SELECT key, list_index, value_type, value_text, value_num FROM properties \
         WHERE path = ? AND key NOT IN ('kind', 'date') ORDER BY key, list_index",
        vec![path.to_string()],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        },
    )
    .await
}

/// Every `property_keys` key of `path`, sorted. The implicit `date` and `kind`
/// are left out: these tests are about what frontmatter indexes.
async fn key_rows(db: &NoteIndex, path: &str) -> Vec<String> {
    select(
        db,
        "SELECT key FROM property_keys WHERE path = ? AND key NOT IN ('kind', 'date') \
             ORDER BY key",
        vec![path.to_string()],
        |row| row.get(0),
    )
    .await
}

#[tokio::test]
async fn properties_table_and_indexes_exist() {
    let (_tmp, db) = open_temp().await;
    for (kind, name) in [
        ("table", "properties"),
        ("index", "properties_by_key_text"),
        ("index", "properties_by_key_num"),
        ("table", "property_keys"),
        ("index", "property_keys_by_key"),
    ] {
        let count: i64 = select_one(
            &db,
            "SELECT COUNT(*) FROM sqlite_master WHERE type = ? AND name = ?",
            vec![kind.to_string(), name.to_string()],
        )
        .await;
        assert_eq!(count, 1, "{kind} {name} should exist");
    }
}

#[tokio::test]
async fn saving_a_note_indexes_its_properties() {
    let (_tmp, db) = open_temp().await;
    let body = "+++\nStatus = \"Done\"\npriority = 2\nflag = true\ndue = 2024-01-31\n\
                at = 2024-01-31T10:00:00Z\naliases = [\"A\", \"b\"]\n+++\n# T\n";
    db.apply(added(vec![note("/n.md", body)])).await.unwrap();
    assert_eq!(
        prop_rows(&db, "/n.md").await,
        vec![
            ("aliases".into(), 0, "list".into(), "a".into(), None),
            ("aliases".into(), 1, "list".into(), "b".into(), None),
            (
                "at".into(),
                0,
                "datetime".into(),
                "2024-01-31t10:00:00z".into(),
                Some(1_706_695_200.0)
            ),
            (
                "due".into(),
                0,
                "date".into(),
                "2024-01-31".into(),
                Some(1_706_659_200.0)
            ),
            ("flag".into(), 0, "bool".into(), "true".into(), None),
            ("priority".into(), 0, "number".into(), "2".into(), Some(2.0)),
            ("status".into(), 0, "text".into(), "done".into(), None),
        ]
    );
}

#[tokio::test]
async fn every_key_is_recorded_valued_or_not() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note(
        "/n.md",
        "---\nstatus:\ntags: []\nn: .nan\nok: 1\nmeta:\n  x: 1\n---\n",
    )]))
    .await
    .unwrap();
    assert_eq!(key_rows(&db, "/n.md").await, ["n", "ok", "status", "tags"]);
    let valued: Vec<String> = prop_rows(&db, "/n.md")
        .await
        .into_iter()
        .map(|r| r.0)
        .collect();
    assert_eq!(valued, ["ok"], "only usable values get value rows");
}

#[tokio::test]
async fn resaving_without_a_key_removes_its_rows() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/n.md", "+++\na = 1\nb = 2\n+++\n")]))
        .await
        .unwrap();
    db.apply(modified(vec![note("/n.md", "+++\nb = 2\n+++\n")]))
        .await
        .unwrap();
    let keys: Vec<String> = prop_rows(&db, "/n.md")
        .await
        .into_iter()
        .map(|r| r.0)
        .collect();
    assert_eq!(keys, vec!["b".to_string()]);
    assert_eq!(key_rows(&db, "/n.md").await, ["b"]);
}

#[tokio::test]
async fn malformed_frontmatter_still_indexes_the_note() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note(
        "/n.md",
        "---\nkey: [unclosed\n---\nbody #tag",
    )]))
    .await
    .unwrap();
    assert!(prop_rows(&db, "/n.md").await.is_empty());
    assert_eq!(
        sorted_paths(db.notes_with_label("tag").await.unwrap()),
        vec!["/n.md".to_string()]
    );
}

#[tokio::test]
async fn frontmatter_tags_unify_with_inline_labels() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note(
            "/a.md",
            "---\ntags: [Rust, shared]\n---\nbody #shared #inline",
        ),
        note("/b.md", "+++\ntags = \"Solo Tag\"\n+++\n"),
        note("/c.md", "nothing here"),
    ]))
    .await
    .unwrap();
    assert_eq!(
        db.labels_of(&VaultPath::note_path_from("/a.md"))
            .await
            .unwrap(),
        vec!["inline", "rust", "shared"]
    );
    assert_eq!(
        db.labels_of(&VaultPath::note_path_from("/b.md"))
            .await
            .unwrap(),
        vec!["solo tag"]
    );
    assert!(db
        .labels_of(&VaultPath::note_path_from("/c.md"))
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        paths(&db.search("#rust", &Synonyms::default()).await.unwrap()),
        vec!["/a.md".to_string()]
    );
    // `tags` is also an ordinary property row.
    assert_eq!(prop_rows(&db, "/a.md").await.len(), 2);
}

// Every row-lifecycle path (add, update, rename, delete) carries the properties table.
#[tokio::test]
async fn properties_follow_note_rename_and_delete() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/old.md", "+++\na = 1\n+++\n")]))
        .await
        .unwrap();
    db.rename_note(
        &VaultPath::note_path_from("/old.md"),
        &VaultPath::note_path_from("/new.md"),
        &[],
    )
    .await
    .unwrap();
    assert!(prop_rows(&db, "/old.md").await.is_empty());
    assert!(key_rows(&db, "/old.md").await.is_empty());
    assert_eq!(prop_rows(&db, "/new.md").await.len(), 1);
    assert_eq!(key_rows(&db, "/new.md").await, ["a"]);

    db.delete_notes(&[VaultPath::note_path_from("/new.md")])
        .await
        .unwrap();
    assert!(prop_rows(&db, "/new.md").await.is_empty());
    assert!(key_rows(&db, "/new.md").await.is_empty());
}

#[tokio::test]
async fn properties_follow_directory_rename_and_delete() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/old_dir/n.md", "+++\na = 1\n+++\n")]))
        .await
        .unwrap();
    db.rename_directory(&VaultPath::new("/old_dir"), &VaultPath::new("/new_dir"))
        .await
        .unwrap();
    assert!(prop_rows(&db, "/old_dir/n.md").await.is_empty());
    assert!(key_rows(&db, "/old_dir/n.md").await.is_empty());
    assert_eq!(prop_rows(&db, "/new_dir/n.md").await.len(), 1);
    assert_eq!(key_rows(&db, "/new_dir/n.md").await, ["a"]);

    db.delete_directories(&[VaultPath::new("/new_dir")])
        .await
        .unwrap();
    assert!(prop_rows(&db, "/new_dir/n.md").await.is_empty());
    assert!(key_rows(&db, "/new_dir/n.md").await.is_empty());
}

#[tokio::test]
async fn stale_schema_version_rebuilds_with_properties_table() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let db = NoteIndex::open(&file).await.unwrap();
    // A 0.12 index: properties but no property_keys.
    exec(
        &db,
        "UPDATE appData SET value = '0.12' WHERE name = 'version'",
    )
    .await;
    exec(&db, "DROP TABLE property_keys").await;
    db.close().await;

    let db = NoteIndex::open(&file).await.unwrap();
    assert!(
        !db.ready(),
        "version mismatch must self-heal and await a resync"
    );
    db.apply(added(vec![note("/n.md", "+++\na = 1\n+++\n")]))
        .await
        .unwrap();
    assert_eq!(prop_rows(&db, "/n.md").await.len(), 1);
    assert_eq!(key_rows(&db, "/n.md").await, ["a"]);
    db.close().await;
}

/// An index stamped by a newer Kimün than this one must not be wiped: the
/// open fails with `IndexNewer`, and the rows stay for the newer app. Two apps
/// of different versions on one vault would otherwise rebuild the index at
/// each other on every launch.
#[tokio::test]
async fn open_refuses_an_index_from_a_newer_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let db = NoteIndex::open(&file).await.unwrap();
    exec(
        &db,
        "INSERT INTO appData (name, value) VALUES ('marker', 'kept')",
    )
    .await;
    // 0.100 is newer than 0.19 numerically, but older as text.
    exec(
        &db,
        "UPDATE appData SET value = '0.100' WHERE name = 'version'",
    )
    .await;
    db.close().await;

    let err = NoteIndex::open(&file).await.expect_err("open must fail");
    assert!(
        matches!(&err, DBError::IndexNewer { found, .. } if found == "0.100"),
        "got {err:?}"
    );

    // Nothing was dropped: the marker row is still there.
    let conn = rusqlite::Connection::open(file.path().as_path()).unwrap();
    let marker: Option<String> = conn
        .query_row(
            "SELECT value FROM appData WHERE name = 'marker'",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(marker.as_deref(), Some("kept"));
}

/// A stored version that is not a version at all (a foreign or damaged file)
/// still heals, as before.
#[tokio::test]
async fn open_heals_an_unparsable_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let db = NoteIndex::open(&file).await.unwrap();
    exec(
        &db,
        "UPDATE appData SET value = 'banana' WHERE name = 'version'",
    )
    .await;
    db.close().await;

    let db = NoteIndex::open(&file).await.unwrap();
    assert!(!db.ready(), "an unreadable version must self-heal");
    db.close().await;
}

async fn prop_fixture() -> (tempfile::TempDir, NoteIndex) {
    let (tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "+++\nstatus = \"Done\"\npriority = 1\ndue = 2024-01-10\ndone = true\ntags = [\"x\", \"y\"]\nlabel = \"in progress\"\n+++\n"),
        note("/b.md", "---\nstatus: open\npriority: 3\ndue: 2024-03-01\ndone: false\ntags: [y]\n---\n"),
        note("/c.md", "+++\npriority = 2.5\nversion = \"10\"\n+++\n"),
        note("/d.md", "no properties"),
    ]))
    .await
    .unwrap();
    (tmp, db)
}

#[tokio::test]
async fn prop_has_property() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(
        paths(&db.search("%status", &Synonyms::default()).await.unwrap()),
        vec!["/a.md", "/b.md"]
    );
    assert_eq!(
        paths(&db.search("prop:TAGS", &Synonyms::default()).await.unwrap()),
        vec!["/a.md", "/b.md"]
    );
    assert_eq!(
        paths(&db.search("-%status", &Synonyms::default()).await.unwrap()),
        vec!["/c.md", "/d.md"]
    );
    assert_eq!(
        paths(
            &db.search("%priority -%tags", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/c.md"]
    );
    assert!(db
        .search("%missing", &Synonyms::default())
        .await
        .unwrap()
        .is_empty());
}

// A YAML key with no value (`status:`, Obsidian's unset property) is a
// property the note has, without a value to compare.
#[tokio::test]
async fn prop_valueless_yaml_key_counts_as_present() {
    let (_tmp, db) = prop_fixture().await;
    db.apply(added(vec![note("/f.md", "---\nstatus:\n---\n")]))
        .await
        .unwrap();
    assert_eq!(
        paths(&db.search("%status", &Synonyms::default()).await.unwrap()),
        vec!["/a.md", "/b.md", "/f.md"]
    );
    assert_eq!(
        paths(&db.search("-%status", &Synonyms::default()).await.unwrap()),
        vec!["/c.md", "/d.md"]
    );
    assert_eq!(
        paths(
            &db.search("%status!=done", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md", "/f.md"],
        "has status, and it isn't done"
    );
    assert_eq!(
        paths(
            &db.search("%status=done", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
}

// An empty list is still a property the note has, but holds no values.
#[tokio::test]
async fn prop_empty_list_counts_as_present() {
    let (_tmp, db) = prop_fixture().await;
    db.apply(added(vec![note("/e.md", "+++\ntags = []\n+++\n")]))
        .await
        .unwrap();
    assert_eq!(
        paths(&db.search("%tags", &Synonyms::default()).await.unwrap()),
        vec!["/a.md", "/b.md", "/e.md"]
    );
    assert_eq!(
        paths(&db.search("%tags=y", &Synonyms::default()).await.unwrap()),
        vec!["/a.md", "/b.md"]
    );
    assert_eq!(
        paths(&db.search("%tags!=x", &Synonyms::default()).await.unwrap()),
        vec!["/b.md", "/e.md"],
        "has tags, none equal x"
    );
    assert!(db
        .search("%tags>a", &Synonyms::default())
        .await
        .unwrap()
        .is_empty());
    // Sorting treats an empty list like a missing value: last.
    let order: Vec<String> = db
        .search("%tags or:%tags", &Synonyms::default())
        .await
        .unwrap()
        .into_iter()
        .map(|(e, _)| e.path.to_string())
        .collect();
    assert_eq!(order.last().map(String::as_str), Some("/e.md"));
}

#[tokio::test]
async fn prop_equality_per_type() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(
        paths(
            &db.search("prop:status=done", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
    assert_eq!(
        paths(
            &db.search("%status=DONE", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
    assert_eq!(
        paths(
            &db.search("%priority=3", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md"]
    );
    assert_eq!(
        paths(
            &db.search("%priority=2.5", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/c.md"]
    );
    assert_eq!(
        paths(
            &db.search("%due=2024-03-01", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md"]
    );
    assert_eq!(
        paths(&db.search("%done=true", &Synonyms::default()).await.unwrap()),
        vec!["/a.md"]
    );
    assert_eq!(
        paths(
            &db.search("%version=10", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/c.md"],
        "numeric-looking query still matches text"
    );
    assert!(db
        .search("%missing=x", &Synonyms::default())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn prop_ordering_numeric_and_date() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(
        paths(
            &db.search("%priority>1", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md", "/c.md"]
    );
    assert_eq!(
        paths(
            &db.search("%priority>=2.5", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md", "/c.md"]
    );
    assert_eq!(
        paths(
            &db.search("%priority<2", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
    assert_eq!(
        paths(
            &db.search("%priority<=1", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
    assert_eq!(
        paths(
            &db.search("%due<2024-02-01", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
    assert_eq!(
        paths(
            &db.search("%due>=2024-01-10", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md", "/b.md"]
    );
}

#[tokio::test]
async fn prop_datetime_values_are_normalized() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/o.md", "---\nm: 2024-01-15T14:30\n---\n"),
        note("/z.md", "---\nat: 2024-01-31T10:00:00Z\n---\n"),
    ]))
    .await
    .unwrap();
    // Obsidian's offset-less form compares as the canonical UTC date-time.
    assert_eq!(
        paths(
            &db.search("%m=2024-01-15T14:30", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/o.md"]
    );
    assert_eq!(
        paths(
            &db.search("%m<=2024-01-15T14:30", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/o.md"]
    );
    assert!(db
        .search("%m>2024-01-15T14:30", &Synonyms::default())
        .await
        .unwrap()
        .is_empty());
    // An offset value is converted to UTC before comparing:
    // 11:00+02:00 is 09:00Z, so 10:00Z is after it.
    assert_eq!(
        paths(
            &db.search("%at>2024-01-31T11:00:00+02:00", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/z.md"]
    );
    assert!(db
        .search("%at<2024-01-31T11:00:00+02:00", &Synonyms::default())
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        paths(
            &db.search("%at=2024-01-31T12:00:00+02:00", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/z.md"]
    );
}

#[tokio::test]
async fn prop_type_mismatch_is_no_match() {
    let (_tmp, db) = prop_fixture().await;
    assert!(
        db.search("%due>5", &Synonyms::default())
            .await
            .unwrap()
            .is_empty(),
        "number vs date"
    );
    assert!(
        db.search("%tags>a", &Synonyms::default())
            .await
            .unwrap()
            .is_empty(),
        "ordering on a list"
    );
    assert!(
        db.search("%done>a", &Synonyms::default())
            .await
            .unwrap()
            .is_empty(),
        "ordering on a bool"
    );
}

#[tokio::test]
async fn prop_list_contains_and_not_contains() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(
        paths(&db.search("%tags=x", &Synonyms::default()).await.unwrap()),
        vec!["/a.md"]
    );
    assert_eq!(
        paths(&db.search("%tags=y", &Synonyms::default()).await.unwrap()),
        vec!["/a.md", "/b.md"]
    );
    assert_eq!(
        paths(&db.search("%tags!=x", &Synonyms::default()).await.unwrap()),
        vec!["/b.md"],
        "has tags, none equal x"
    );
    assert_eq!(
        paths(
            &db.search("%status!=done", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md"]
    );
}

#[tokio::test]
async fn prop_exclusion() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(
        paths(
            &db.search("-prop:status=done", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md", "/c.md", "/d.md"]
    );
    assert_eq!(
        paths(&db.search("-%tags=y", &Synonyms::default()).await.unwrap()),
        vec!["/c.md", "/d.md"]
    );
    assert_eq!(
        paths(
            &db.search("%priority>0 -%status=open", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md", "/c.md"]
    );
}

// Values with spaces survive quoting — of the whole term or of the value
// alone — through the whole pipeline.
#[tokio::test]
async fn prop_quoted_value_with_spaces() {
    let (_tmp, db) = prop_fixture().await;
    for query in [
        "prop:\"label=in progress\"",
        "prop:label=\"in progress\"",
        "%label='in progress'",
    ] {
        assert_eq!(
            paths(&db.search(query, &Synonyms::default()).await.unwrap()),
            vec!["/a.md"],
            "{query}"
        );
    }
}

#[tokio::test]
async fn sort_by_property() {
    let (_tmp, db) = prop_fixture().await;
    let order = |rows: Vec<(NoteEntryData, NoteContentData)>| {
        rows.into_iter()
            .map(|(e, _)| e.path.to_string())
            .collect::<Vec<_>>()
    };
    // `-#zzz` matches every note (exclusion of an unused label).
    assert_eq!(
        order(
            db.search("-#zzz or:prop:priority", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md", "/c.md", "/b.md", "/d.md"]
    );
    assert_eq!(
        order(
            db.search("-#zzz -or:%priority", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md", "/c.md", "/a.md", "/d.md"],
        "missing values stay last when descending"
    );
    assert_eq!(
        order(
            db.search("-#zzz or:%due", &Synonyms::default())
                .await
                .unwrap()
        )[..2],
        ["/a.md".to_string(), "/b.md".to_string()]
    );
}

#[tokio::test]
async fn dominant_property_kind_counts_every_note_with_the_key() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "+++\ntags = []\nn = 1\nmix = 1\n+++\n"),
        note("/b.md", "+++\ntags = []\nn = 2\nmix = \"x\"\n+++\n"),
        note("/c.md", "---\nn:\n---\n"),
    ]))
    .await
    .unwrap();
    let kind = |key: &'static str, except: &'static str| {
        let db = &db;
        async move {
            db.dominant_property_kind(key, &VaultPath::note_path_from(except))
                .await
                .unwrap()
        }
    };
    assert_eq!(
        kind("tags", "/z.md").await,
        Some(PropertyKind::List),
        "empty lists count"
    );
    assert_eq!(
        kind("n", "/z.md").await,
        Some(PropertyKind::Number),
        "unvalued keys don't"
    );
    assert_eq!(kind("mix", "/z.md").await, None, "a tie has no type");
    assert_eq!(
        kind("mix", "/b.md").await,
        Some(PropertyKind::Number),
        "the written note is excluded"
    );
    assert_eq!(kind("missing", "/z.md").await, None);
}

// A comparison only meets values of its own kind: a number meets numbers, a
// date or date-time meets dates and date-times (as instants), anything else
// meets text. Equality also matches the text exactly as written.
#[tokio::test]
async fn prop_comparisons_stay_within_their_kind() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/far.md", "+++\ndue = 2099-12-31\n+++\n"),
        note("/jan.md", "+++\ndue = 2024-01-31\n+++\n"),
        note("/tbd.md", "+++\ndue = \"tbd\"\n+++\n"),
        note("/hugo.md", "+++\ndate = '2023-08-24T11:49:46-07:00'\n+++\n"),
        note("/list.md", "---\ndates: [2024-03-01T14:30]\n---\n"),
    ]))
    .await
    .unwrap();
    let hits = |q: &'static str| {
        let db = &db;
        async move { paths(&db.search(q, &Synonyms::default()).await.unwrap()) }
    };
    assert_eq!(
        hits("%due<today").await,
        vec!["/tbd.md"],
        "text meets only text (tbd < today), never the dates"
    );
    assert!(
        hits("%due<2024-1-5").await.is_empty(),
        "non-ISO text vs dates"
    );
    assert_eq!(
        hits("%due>2024-01-01").await,
        vec!["/far.md", "/jan.md"],
        "tbd is text"
    );
    assert_eq!(hits("%due>a").await, vec!["/tbd.md"], "text vs text");
    assert_eq!(
        hits("%date=2023-08-24T11:49:46-07:00").await,
        vec!["/hugo.md"],
        "date-time text matches as written"
    );
    assert!(hits("%date!=2023-08-24T11:49:46-07:00").await.is_empty());
    assert_eq!(hits("%dates=2024-03-01T14:30").await, vec!["/list.md"]);
}

#[tokio::test]
async fn prop_wildcards_match_by_pattern() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "+++\nstatus = \"Done\"\ntags = [\"garden\", \"q1\"]\ncode = \"a_b\"\n+++\n"),
        note("/b.md", "+++\nstatus = \"draft\"\ntags = [\"work\"]\ncode = \"axb\"\nat = 2024-01-31T10:00:00Z\n+++\n"),
        note("/c.md", "+++\nstatus = \"open\"\n+++\n"),
    ]))
    .await
    .unwrap();
    let hits = |q: &'static str| {
        let db = &db;
        async move { paths(&db.search(q, &Synonyms::default()).await.unwrap()) }
    };
    assert_eq!(hits("%status=d*").await, vec!["/a.md", "/b.md"]);
    assert_eq!(hits("%status=*o*").await, vec!["/a.md", "/c.md"]);
    assert_eq!(hits("%tags=gar*").await, vec!["/a.md"], "a list item");
    assert_eq!(hits("%status!=d*").await, vec!["/c.md"]);
    assert_eq!(hits("-%status=d*").await, vec!["/c.md"]);
    assert_eq!(
        hits("%code=a_*").await,
        vec!["/a.md"],
        "`_` is literal, not a LIKE wildcard"
    );
    assert_eq!(
        hits("%at=2024-01*").await,
        vec!["/b.md"],
        "dates by their text"
    );
    assert_eq!(hits("%status=*").await, vec!["/a.md", "/b.md", "/c.md"]);
}

// Text that is exactly a date or date-time (a TOML string, Hugo's quoted
// dates) compares as one, like YAML's bare dates; a partial date (`2024`,
// `2024-02`) compares as the start of that period.
#[tokio::test]
async fn prop_date_text_and_partial_dates_compare_as_dates() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/tdate.md", "+++\ndue = 2024-01-31\n+++\n"),
        note("/tstr.md", "+++\ndue = \"2024-01-31\"\n+++\n"),
        note("/later.md", "---\ndue: 2024-03-02\n---\n"),
        note("/hugo.md", "+++\ndate = '2023-08-24T11:49:46-07:00'\n+++\n"),
    ]))
    .await
    .unwrap();
    let hits = |q: &'static str| {
        let db = &db;
        async move { paths(&db.search(q, &Synonyms::default()).await.unwrap()) }
    };
    assert_eq!(hits("%due<2024-02-01").await, vec!["/tdate.md", "/tstr.md"]);
    assert_eq!(
        hits("%due>=2024-01-31").await,
        vec!["/later.md", "/tdate.md", "/tstr.md"]
    );
    assert_eq!(
        hits("%due<2024-02").await,
        vec!["/tdate.md", "/tstr.md"],
        "month prefix"
    );
    assert_eq!(hits("%due>=2024-02").await, vec!["/later.md"]);
    assert_eq!(
        hits("%due<2025").await,
        vec!["/later.md", "/tdate.md", "/tstr.md"],
        "year"
    );
    assert_eq!(hits("%date>2023-01-01").await, vec!["/hugo.md"]);
    assert_eq!(
        hits("%date=2023-08-24T11:49:46-07:00").await,
        vec!["/hugo.md"]
    );
    assert_eq!(hits("%due=2024-01-31").await, vec!["/tdate.md", "/tstr.md"]);
}

#[tokio::test]
async fn prop_a_quoted_value_is_literal() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/stars.md", "+++\nrating = \"***\"\n+++\n"),
        note("/one.md", "+++\nrating = \"*\"\n+++\n"),
        note("/word.md", "+++\nrating = \"good\"\n+++\n"),
    ]))
    .await
    .unwrap();
    let hits = |q: &'static str| {
        let db = &db;
        async move { paths(&db.search(q, &Synonyms::default()).await.unwrap()) }
    };
    assert_eq!(hits("%rating=\"***\"").await, vec!["/stars.md"]);
    assert_eq!(hits("%rating!=\"*\"").await, vec!["/stars.md", "/word.md"]);
    assert_eq!(
        hits("%rating=g*").await,
        vec!["/word.md"],
        "unquoted * is a wildcard"
    );
}

// Dates and date-times compare as instants: a date is its own midnight (UTC),
// and fractional seconds order correctly.
#[tokio::test]
async fn prop_dates_compare_and_sort_as_instants() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/day.md", "+++\nat = 2024-01-15\n+++\n"),
        note("/whole.md", "+++\nat = 2024-01-15T10:00:00Z\n+++\n"),
        note("/half.md", "+++\nat = 2024-01-15T10:00:00.5Z\n+++\n"),
    ]))
    .await
    .unwrap();
    let hits = |q: &'static str| {
        let db = &db;
        async move { paths(&db.search(q, &Synonyms::default()).await.unwrap()) }
    };
    assert_eq!(
        hits("%at<2024-01-15T00:00").await,
        Vec::<String>::new(),
        "a date is its midnight"
    );
    assert_eq!(hits("%at=2024-01-15T00:00").await, vec!["/day.md"]);
    assert_eq!(
        hits("%at>2024-01-15T10:00:00").await,
        vec!["/half.md"],
        "fractional seconds"
    );
    assert_eq!(hits("%at<=2024-01-15").await, vec!["/day.md"]);
    let order: Vec<String> = db
        .search("%at or:%at", &Synonyms::default())
        .await
        .unwrap()
        .into_iter()
        .map(|(e, _)| e.path.to_string())
        .collect();
    assert_eq!(order, ["/day.md", "/whole.md", "/half.md"]);
}

#[tokio::test]
async fn prop_partial_dates_compare_as_their_whole_period() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/dec.md", "+++\nat = 2023-12-31T23:00:00Z\n+++\n"),
        note("/jan1.md", "+++\nat = 2024-01-01\n+++\n"),
        note("/feb.md", "+++\nat = 2024-02-10T08:00:00Z\n+++\n"),
        note("/next.md", "+++\nat = 2025-01-01\n+++\n"),
    ]))
    .await
    .unwrap();
    let hits = |q: &'static str| {
        let db = &db;
        async move {
            let mut found = paths(&db.search(q, &Synonyms::default()).await.unwrap());
            found.sort();
            found
        }
    };
    assert_eq!(hits("%at=2024").await, ["/feb.md", "/jan1.md"]);
    assert_eq!(hits("%at!=2024").await, ["/dec.md", "/next.md"]);
    assert_eq!(hits("%at<2024").await, ["/dec.md"]);
    assert_eq!(hits("%at>=2024").await, ["/feb.md", "/jan1.md", "/next.md"]);
    assert_eq!(hits("%at>2024").await, ["/next.md"], "after the whole year");
    assert_eq!(hits("%at<=2024").await, ["/dec.md", "/feb.md", "/jan1.md"]);
    assert_eq!(hits("%at=2024-02").await, ["/feb.md"]);
    assert_eq!(hits("%at>2024-01").await, ["/feb.md", "/next.md"]);
    // An exact date stays one instant, its midnight.
    assert_eq!(hits("%at=2024-01-01").await, ["/jan1.md"]);
}

#[tokio::test]
async fn prop_sort_places_date_text_among_dates() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/late.md", "+++\nd = 2024-03-01\n+++\n"),
        note("/jekyll.md", "---\nd: 2024-01-15 10:00:00\n---\n"),
        note("/list.md", "+++\nd = [\"2024-02-01\", \"x\"]\n+++\n"),
        note("/early.md", "+++\nd = 2024-01-01\n+++\n"),
        note("/word.md", "+++\nd = \"soon\"\n+++\n"),
    ]))
    .await
    .unwrap();
    let order: Vec<String> = db
        .search("%d or:%d", &Synonyms::default())
        .await
        .unwrap()
        .into_iter()
        .map(|(e, _)| e.path.to_string())
        .collect();
    assert_eq!(
        order,
        [
            "/early.md",
            "/jekyll.md",
            "/list.md",
            "/late.md",
            "/word.md"
        ]
    );
}

// ---- Link forms (design/adr/0051): `links.form`, canonical path destinations, the
// one predicate shared by backlinks and the link filters.

/// The SQL predicate and `NoteTarget::matches` answer the same case table.
#[tokio::test]
async fn link_predicate_agrees_with_note_target() {
    use crate::note::link_target::tests::{case_target, MATCH_CASES};
    let (_tmp, db) = open_temp().await;
    let sql = format!(
        "SELECT COUNT(*) FROM (SELECT ?1 AS destination, ?2 AS form) l WHERE {}",
        link_points_at_sql("l", "?3")
    );
    for (spec, note_path, expected) in MATCH_CASES {
        let target = case_target(spec);
        let note_path = VaultPath::new(note_path);
        let hits: i64 = select_one(
            &db,
            sql.as_str(),
            vec![
                target.path().to_string(),
                link_form(&target).to_string(),
                note_path.canonical().to_string(),
            ],
        )
        .await;
        assert_eq!(hits == 1, *expected, "SQL: {spec} vs {note_path}");
        assert_eq!(
            target.matches(&note_path),
            *expected,
            "Rust: {spec} vs {note_path}"
        );
    }
    db.close().await;
}

#[tokio::test]
async fn link_rows_carry_their_form_and_canonical_paths() {
    let (_tmp, db) = open_temp().await;
    // A relative note path, as `save_note` callers pass it: path rows are
    // still canonical.
    db.apply(added(vec![note(
        "journal/today.md",
        "[[dup]] [[work/dup]] [[/work/dup]] [[../work/dup]] [x](dup.md) [y](../dup.md) \
         ![[pic.png]] [[doc.pdf]]",
    )]))
    .await
    .unwrap();
    let row = |d: &str, n: &str, f: &str| (d.to_string(), n.to_string(), f.to_string());
    assert_eq!(
        db.links_of(&VaultPath::new("/journal/today.md")).await,
        [
            row("/dup.md", "dup.md", "path"),
            row("/journal/dup.md", "dup.md", "path"),
            row("/work/dup.md", "dup.md", "path"),
            row("/work/dup.md", "dup.md", "path"),
            row("dup.md", "dup.md", "name"),
            row("work/dup.md", "dup.md", "name"),
        ]
    );
    db.close().await;
}

/// The plan's before/after table (§8): from `/journal/today.md`, with
/// `/dup.md`, `/work/dup.md` and `/a/work/dup.md` in the vault — one source
/// note per written link, so each row is asserted on its own.
#[tokio::test]
async fn backlinks_follow_the_link_forms() {
    let (_tmp, db) = open_temp().await;
    // (link, backlink of /dup.md?, of /work/dup.md?, of /a/work/dup.md?)
    let table: &[(&str, bool, bool, bool)] = &[
        ("[[dup]]", true, true, true),
        ("[[Dup#Goals]]", true, true, true),
        ("![[dup^b]]", true, true, true),
        ("[[work/dup]]", false, true, true),
        ("[[a/work/dup]]", false, false, true),
        ("[[/work/dup]]", false, true, false),
        ("[[../work/dup]]", false, true, false),
        ("[[WORK/DUP]]", false, true, true),
        ("[x](dup.md)", false, false, false),
        ("[x](../dup.md)", true, false, false),
        ("[x](../work/dup.md#s)", false, true, false),
        ("[x](work/dup.md)", false, false, false),
        ("[x](/work/dup.md)", false, true, false),
        ("![[pic.png]]", false, false, false),
        ("![a](pic.png)", false, false, false),
    ];
    let mut notes = vec![
        note("/dup.md", "root"),
        note("/work/dup.md", "work"),
        note("/a/work/dup.md", "deep"),
    ];
    let source = |i: usize| format!("/journal/l{i:02}.md");
    for (i, (link, ..)) in table.iter().enumerate() {
        notes.push(note(&source(i), link));
    }
    db.apply(added(notes)).await.unwrap();
    for (target, column) in [("/dup.md", 0), ("/work/dup.md", 1), ("/a/work/dup.md", 2)] {
        let got = paths(&db.get_backlinks(&VaultPath::new(target)).await.unwrap());
        for (i, (link, root, work, deep)) in table.iter().enumerate() {
            let expected = [*root, *work, *deep][column];
            assert_eq!(
                got.contains(&source(i)),
                expected,
                "{link} backlink of {target}? got {got:?}"
            );
        }
    }
    db.close().await;
}

/// A fixture for the `<`/`>` link filters: four `dup` notes and one source
/// note per link form.
async fn link_filter_fixture() -> (tempfile::TempDir, NoteIndex) {
    let (tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/dup.md", "root"),
        note("/work/dup.md", "work"),
        note("/a/work/dup.md", "deep"),
        note("/notwork/dup.md", "notwork"),
        note("/s/bare.md", "[[dup]]"),
        note("/s/suffix.md", "[[work/dup]]"),
        note("/s/deep.md", "[[a/work/dup]]"),
        note("/s/abs.md", "[[/work/dup]]"),
        note("/s/mdpath.md", "[x](../notwork/dup.md)"),
        note("/s/dangling.md", "[[ghost/zzz]]"),
        note("/s/none.md", "nothing"),
    ]))
    .await
    .unwrap();
    (tmp, db)
}

#[tokio::test]
async fn backlink_filter_reads_the_target_as_a_root_wikilink() {
    let (_tmp, db) = link_filter_fixture().await;
    let search = |q: &'static str| {
        let db = &db;
        async move { paths(&db.search(q, &Synonyms::default()).await.unwrap()) }
    };
    let s = |v: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = v.iter().map(|p| format!("/s/{p}.md")).collect();
        v.sort();
        v
    };
    // Bare: every row named `dup.md`.
    assert_eq!(
        search("<dup").await,
        s(&["abs", "bare", "deep", "mdpath", "suffix"])
    );
    // Suffix: rows that can point at the same note (either suffix ends the
    // other; a path ending with it).
    assert_eq!(
        search("<work/dup").await,
        s(&["abs", "bare", "deep", "suffix"])
    );
    assert_eq!(search("<a/work/dup").await, s(&["bare", "deep", "suffix"]));
    // Absolute: rows that point at exactly that note.
    assert_eq!(search("</work/dup").await, s(&["abs", "bare", "suffix"]));
    // Wildcards: bare on the name, a path as a suffix of the destination.
    assert_eq!(
        search("<du*").await,
        s(&["abs", "bare", "deep", "mdpath", "suffix"])
    );
    assert_eq!(search("<work/d*").await, s(&["abs", "deep", "suffix"]));
    // A dangling link still matches textually.
    assert_eq!(search("<ghost/zzz").await, s(&["dangling"]));
    assert_eq!(search("<zzz").await, s(&["dangling"]));
    // Exclusion.
    let excluded = search("-<work/dup").await;
    assert!(
        excluded.contains(&"/s/mdpath.md".to_string()),
        "{excluded:?}"
    );
    assert!(excluded.contains(&"/s/none.md".to_string()), "{excluded:?}");
    assert!(
        !excluded.contains(&"/s/suffix.md".to_string()),
        "{excluded:?}"
    );
    assert!(
        !excluded.contains(&"/s/bare.md".to_string()),
        "{excluded:?}"
    );
    db.close().await;
}

#[tokio::test]
async fn forward_link_filter_resolves_each_link_by_its_form() {
    let (_tmp, db) = link_filter_fixture().await;
    let search = |q: &'static str| {
        let db = &db;
        async move { paths(&db.search(q, &Synonyms::default()).await.unwrap()) }
    };
    let all = vec![
        "/a/work/dup.md".to_string(),
        "/dup.md".to_string(),
        "/notwork/dup.md".to_string(),
        "/work/dup.md".to_string(),
    ];
    // An ambiguous name link forwards to every candidate.
    assert_eq!(search(">bare").await, all);
    // The source by suffix; its suffix link to both `*/work/dup.md`.
    assert_eq!(
        search(">s/suffix").await,
        ["/a/work/dup.md".to_string(), "/work/dup.md".to_string()]
    );
    assert_eq!(search(">/s/abs").await, ["/work/dup.md".to_string()]);
    assert_eq!(search(">deep").await, ["/a/work/dup.md".to_string()]);
    assert_eq!(search(">mdpath").await, ["/notwork/dup.md".to_string()]);
    assert_eq!(search(">s/bar*").await, all);
    // A suffix that is not a whole-slice tail matches no source.
    assert!(search(">uffix").await.is_empty());
    assert!(search(">dangling").await.is_empty());
    db.close().await;
}

/// The rename SQL retargets path rows and leaves name rows alone: no
/// mass rewrite of every row that shares the old name.
#[tokio::test]
async fn rename_retargets_path_rows_and_leaves_name_rows() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/dup.md", "root"),
        note("/work/dup.md", "work"),
        note("/p.md", "[x](work/dup.md)"),
        note("/n.md", "[[dup]]"),
        note("/o.md", "[[other/dup]]"),
    ]))
    .await
    .unwrap();
    db.rename_note(
        &VaultPath::new("/work/dup.md"),
        &VaultPath::new("/work/dup2.md"),
        &[],
    )
    .await
    .unwrap();
    let row = |d: &str, n: &str, f: &str| vec![(d.to_string(), n.to_string(), f.to_string())];
    assert_eq!(
        db.links_of(&VaultPath::new("/p.md")).await,
        row("/work/dup2.md", "dup2.md", "path")
    );
    assert_eq!(
        db.links_of(&VaultPath::new("/n.md")).await,
        row("dup.md", "dup.md", "name")
    );
    assert_eq!(
        db.links_of(&VaultPath::new("/o.md")).await,
        row("other/dup.md", "dup.md", "name")
    );
    // `[[dup]]` still points at the remaining `/dup.md`.
    assert_eq!(
        paths(&db.get_backlinks(&VaultPath::new("/dup.md")).await.unwrap()),
        ["/n.md".to_string()]
    );
    db.close().await;
}

/// An 0.18 index (links without `form`) self-heals on open: the tables
/// are rebuilt at 0.19 and the next sync refills them with forms.
#[tokio::test]
async fn an_0_18_index_self_heals_with_link_forms() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let db = NoteIndex::open(&file).await.unwrap();
    // One connection: the schema change and the row it allows must be seen
    // by the same connection.
    exec(
        &db,
        "UPDATE appData SET value = '0.18' WHERE name = 'version';
         ALTER TABLE links DROP COLUMN form;
         INSERT INTO links (source, destination, dest_name) \
         VALUES ('/a.md', 'work/dup.md', 'dup.md');",
    )
    .await;
    db.close().await;

    let db = NoteIndex::open(&file).await.unwrap();
    assert!(
        !db.ready(),
        "version mismatch must self-heal and await a resync"
    );
    let version: String = select_one(
        &db,
        "SELECT value FROM appData WHERE name = 'version'",
        vec![],
    )
    .await;
    assert_eq!(version, VERSION);
    assert_eq!(VERSION, "0.21");
    let stale: i64 = select_one(&db, "SELECT COUNT(*) FROM links", vec![]).await;
    assert_eq!(stale, 0, "the old rows are dropped");
    db.apply(added(vec![note("/a.md", "[[work/dup]]")]))
        .await
        .unwrap();
    assert_eq!(
        db.links_of(&VaultPath::new("/a.md")).await,
        [(
            "work/dup.md".to_string(),
            "dup.md".to_string(),
            "name".to_string()
        )]
    );
    db.close().await;
}

#[tokio::test]
async fn accented_query_matches_unaccented_text() {
    let (_d, index) = open_temp().await;
    index
        .apply(added(vec![note("a.md", "Fui al cafe")]))
        .await
        .unwrap();
    let hits = index.search("café", &Synonyms::default()).await.unwrap();
    assert_eq!(paths(&hits), vec!["/a.md"]);
}

#[tokio::test]
async fn schema_version_is_0_21() {
    let (_d, index) = open_temp().await;
    assert_eq!(index.stored_version().await.unwrap(), "0.21");
}

#[tokio::test]
async fn fts5_prefix_and_whole_token() {
    let (_d, index) = open_temp().await;
    index
        .apply(added(vec![
            note("zebra.md", "caffeine and cafes"),
            note("b.md", "decaf"),
        ]))
        .await
        .unwrap();
    assert_eq!(
        paths(&index.search("caf*", &Synonyms::default()).await.unwrap()),
        vec!["/zebra.md"]
    );
    assert!(index
        .search("caff", &Synonyms::default())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn plain_term_matches_heading_word() {
    let (_d, index) = open_temp().await;
    index
        .apply(added(vec![note("a.md", "# Backpressure\nsome body")]))
        .await
        .unwrap();
    assert_eq!(
        paths(
            &index
                .search("backpressure", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
}

/// Paths in the order the rows came back (unlike [`paths`], which sorts).
fn in_order<T>(rows: &[(NoteEntryData, T)]) -> Vec<String> {
    rows.iter().map(|(e, _)| e.path.to_string()).collect()
}

#[tokio::test]
async fn free_text_results_are_ranked_by_relevance() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![
            note(
                "a.md",
                "# Alpha\n\nbackpressure is one idea among many words here",
            ),
            note("b.md", "# Beta\n\nbackpressure backpressure backpressure"),
        ]))
        .await
        .unwrap();
    let hits = index
        .search("backpressure", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(in_order(&hits), vec!["/b.md", "/a.md"]);
    let scored = index
        .search_scored("backpressure", &Synonyms::default())
        .await
        .unwrap();
    assert!(scored[0].score.unwrap() > scored[1].score.unwrap());
}

#[tokio::test]
async fn plain_term_matches_path_word() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![
            note(
                "projects/backpressure.md",
                "# Plan\n\nnothing relevant inside",
            ),
            note("other.md", "# Other\n\nunrelated words"),
        ]))
        .await
        .unwrap();
    let hits = index
        .search("backpressure", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(in_order(&hits), vec!["/projects/backpressure.md"]);
}

#[tokio::test]
async fn path_match_does_not_outrank_body_match() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![
            note("backpressure.md", "# Plan\n\nnothing relevant inside"),
            note("b.md", "# Beta\n\nbackpressure appears once in this body"),
        ]))
        .await
        .unwrap();
    let hits = index
        .search("backpressure", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(in_order(&hits), vec!["/b.md", "/backpressure.md"]);
}

#[tokio::test]
async fn note_score_is_its_best_section() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![
            note(
                "weak.md",
                "# Aardvark\n\n## One\n\nmention of kafka among a long run of unrelated filler words \
                 that dilute the match quite a lot\n\n## Two\n\nanother kafka mention inside plenty \
                 of other unrelated filler words as well",
            ),
            note("strong.md", "# Strong\n\n## Only\n\nkafka kafka kafka kafka"),
        ]))
        .await
        .unwrap();
    let hits = index.search("kafka", &Synonyms::default()).await.unwrap();
    assert_eq!(in_order(&hits), vec!["/strong.md", "/weak.md"]);
}

#[tokio::test]
async fn operator_only_query_is_ordered_by_title() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![
            note("c.md", "# Gamma\n\n#rust"),
            note("a.md", "# Alpha\n\n#rust"),
            note("b.md", "# Beta\n\n#rust"),
        ]))
        .await
        .unwrap();
    let scored = index
        .search_scored("#rust", &Synonyms::default())
        .await
        .unwrap();
    assert!(scored.iter().all(|s| s.score.is_none()));
    let titles: Vec<&str> = scored.iter().map(|s| s.content.title.as_str()).collect();
    assert_eq!(titles, vec!["Alpha", "Beta", "Gamma"]);
}

#[tokio::test]
async fn exclusion_only_query_is_ordered_by_title() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![
            note("c.md", "# Gamma\n\nplain"),
            note("a.md", "# Alpha\n\nplain"),
            note("k.md", "# Kilo\n\nkafka"),
            note("b.md", "# Beta\n\nplain"),
        ]))
        .await
        .unwrap();
    let hits = index.search("-kafka", &Synonyms::default()).await.unwrap();
    assert_eq!(in_order(&hits), vec!["/a.md", "/b.md", "/c.md"]);
}

#[tokio::test]
async fn explicit_sort_wins_over_relevance() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![
            note("a.md", "# Alpha\n\nbackpressure once among filler words"),
            note("b.md", "# Beta\n\nbackpressure backpressure backpressure"),
        ]))
        .await
        .unwrap();
    let hits = index
        .search("backpressure ^title", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(in_order(&hits), vec!["/a.md", "/b.md"]);
}

#[tokio::test]
async fn heading_and_text_terms_in_different_sections_still_score() {
    let (_tmp, index) = open_temp().await;
    index
        .apply(added(vec![note(
            "a.md",
            "# Alpha\n\n## Meeting\n\nnothing here\n\n## Other\n\nbackpressure appears",
        )]))
        .await
        .unwrap();
    let scored = index
        .search_scored("backpressure @meeting", &Synonyms::default())
        .await
        .unwrap();
    assert_eq!(scored.len(), 1);
    assert!(scored[0].score.is_some());
}

#[tokio::test]
async fn inflected_query_matches_through_stems() {
    let (_d, index) = open_temp().await;
    index
        .apply(added(vec![
            note("a.md", "we throttled the consumer"),
            note("b.md", "nothing relevant here"),
        ]))
        .await
        .unwrap();
    assert_eq!(
        paths(
            &index
                .search("throttling", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
}

#[tokio::test]
async fn spanish_inflection_matches_through_stems() {
    let (_d, index) = open_temp().await;
    index
        .apply(added(vec![note(
            "a.md",
            "las canciones que cantamos en la escuela eran muy bonitas",
        )]))
        .await
        .unwrap();
    assert_eq!(
        paths(&index.search("canción", &Synonyms::default()).await.unwrap()),
        vec!["/a.md"]
    );
}

#[tokio::test]
async fn exact_match_outranks_stem_match() {
    let (_d, index) = open_temp().await;
    // The stem-only note sorts first by title, so only the score can lift
    // the exact one above it.
    index
        .apply(added(vec![
            note("a.md", "# Aaa\n\nwe throttled the consumer"),
            note("b.md", "# Bbb\n\nwe are throttling the consumer"),
        ]))
        .await
        .unwrap();
    assert_eq!(
        in_order(
            &index
                .search("throttling", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/b.md", "/a.md"]
    );
}

#[tokio::test]
async fn prefix_query_does_not_use_stems() {
    let (_d, index) = open_temp().await;
    index
        .apply(added(vec![
            note("a.md", "throttled requests"),
            note("b.md", "a thrott of things"),
        ]))
        .await
        .unwrap();
    // `thrott*` is a prefix of the written word; the stem `throttl` of the
    // query is not searched, and the prefix form still finds `throttled`.
    let (_sql, params) = build_search_sql_query("thrott*");
    assert_eq!(params[0], "({path breadcrumb text keywords} : \"thrott\"*)");
    assert_eq!(
        paths(&index.search("thrott*", &Synonyms::default()).await.unwrap()),
        vec!["/a.md", "/b.md"]
    );
}

#[tokio::test]
async fn exclusion_is_exact_and_not_stemmed() {
    let (_d, index) = open_temp().await;
    index
        .apply(added(vec![
            note("a.md", "# Aaa\n\nwe throttled the consumer"),
            note("b.md", "# Bbb\n\nthe consumer is throttling"),
        ]))
        .await
        .unwrap();
    assert_eq!(
        paths(
            &index
                .search("consumer -throttling", &Synonyms::default())
                .await
                .unwrap()
        ),
        vec!["/a.md"]
    );
}

/// A changed journal folder changes the fingerprint, so the index is rebuilt
/// (healed, empty) and the old entries stop being `kind=journal`.
#[tokio::test]
async fn changing_the_journal_folder_rebuilds_implicit_props() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let props = |journal: &str| super::ImplicitProps {
        journal: VaultPath::new(journal),
        wiki: None,
    };

    let first = NoteIndex::open_with(&file, props("/journal"))
        .await
        .unwrap();
    first.mark_synced();
    first.close().await;

    let same = NoteIndex::open_with(&file, props("/journal"))
        .await
        .unwrap();
    assert!(same.ready(), "same layout must not rebuild");
    same.close().await;

    let changed = NoteIndex::open_with(&file, props("/diary")).await.unwrap();
    assert!(!changed.ready(), "a new journal folder must rebuild");
    changed.close().await;

    let wiki = super::ImplicitProps {
        journal: VaultPath::new("/diary"),
        wiki: Some(crate::WikiDeclaration::defaults()),
    };
    let with_wiki = NoteIndex::open_with(&file, wiki).await.unwrap();
    assert!(!with_wiki.ready(), "a new wiki folder must rebuild");
    with_wiki.close().await;
}

/// The implicit rows themselves: a journal note has a typed `date` row and
/// `kind` = `journal`, and a note elsewhere has `kind` = `free`.
#[tokio::test]
async fn implicit_rows_are_typed_like_frontmatter_values() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/journal/2026-03-14.md", "# j\n"),
        note("/other.md", "# o\n"),
    ]))
    .await
    .unwrap();
    let rows: Vec<(String, String, String, Option<f64>)> = select(
        &db,
        "SELECT key, value_type, value_text, value_num FROM properties \
         WHERE path = '/journal/2026-03-14.md' ORDER BY key",
        vec![],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )
    .await;
    let midnight = chrono::NaiveDate::from_ymd_opt(2026, 3, 14)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp() as f64;
    assert_eq!(
        rows,
        vec![
            (
                "date".into(),
                "date".into(),
                "2026-03-14".into(),
                Some(midnight)
            ),
            ("kind".into(), "text".into(), "journal".into(), None),
        ]
    );
    let keys: Vec<String> = select(
        &db,
        "SELECT key FROM property_keys WHERE path = '/journal/2026-03-14.md' ORDER BY key",
        vec![],
        |row| row.get(0),
    )
    .await;
    assert_eq!(keys, ["date", "kind"]);
    let kind: String = select_one(
        &db,
        "SELECT value_text FROM properties WHERE path = '/other.md' AND key = 'kind'",
        vec![],
    )
    .await;
    assert_eq!(kind, "free");
}

/// `BM25_WEIGHTS` is positional: one weight per `notesContent` column, in
/// the order the `CREATE VIRTUAL TABLE` statement declares them.
#[test]
fn bm25_weights_follow_the_column_order() {
    let body = NOTES_CONTENT_SCHEMA
        .split_once("fts5(")
        .and_then(|(_, rest)| rest.rsplit_once(')'))
        .map(|(cols, _)| cols)
        .expect("an fts5 column list");
    let columns: Vec<&str> = body
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty() && !c.contains('='))
        .map(|c| c.split_whitespace().next().unwrap())
        .collect();
    assert_eq!(
        columns,
        ["path", "breadcrumb", "text", "stemmed", "keywords", "kind"]
    );
    let weights: Vec<f64> = BM25_WEIGHTS
        .split(',')
        .map(|w| w.trim().parse().unwrap())
        .collect();
    assert_eq!(weights.len(), columns.len());
    // The path and the unindexed kind never raise the rank.
    assert_eq!(weights[0], 0.0);
    assert_eq!(weights[columns.len() - 1], 0.0);
}

/// An index whose layout has the sources folder inside the wiki folder.
async fn open_wiki_layout() -> (tempfile::TempDir, NoteIndex) {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let layout = super::ImplicitProps {
        journal: VaultPath::new("/journal"),
        wiki: Some(crate::WikiDeclaration::defaults()),
    };
    let db = NoteIndex::open_with(&file, layout).await.unwrap();
    (tmp, db)
}

async fn kind_of(db: &NoteIndex, path: &str) -> String {
    select_one(
        db,
        "SELECT value_text FROM properties WHERE path = ? AND key = 'kind'",
        vec![path.to_string()],
    )
    .await
}

#[tokio::test]
async fn a_source_inside_the_wiki_is_not_a_wiki_page() {
    let (_tmp, db) = open_wiki_layout().await;
    db.apply(added(vec![
        note("/wiki/sources/raw.md", "# raw\n"),
        note("/wiki/page.md", "# page\n"),
    ]))
    .await
    .unwrap();
    assert!(db.is_wiki_page(&VaultPath::note_path_from("/wiki/page")));
    assert!(!db.is_wiki_page(&VaultPath::note_path_from("/wiki/sources/raw")));
    assert_eq!(kind_of(&db, "/wiki/sources/raw.md").await, "free");
    assert_eq!(kind_of(&db, "/wiki/page.md").await, "wiki");
}

#[tokio::test]
async fn index_and_log_are_not_wiki_pages() {
    let (_tmp, db) = open_wiki_layout().await;
    db.apply(added(vec![
        note("/wiki/index.md", "# i\n"),
        note("/wiki/bees/log.md", "# l\n"),
        note("/wiki/bees/Index.md", "# i\n"),
    ]))
    .await
    .unwrap();
    for p in ["/wiki/index", "/wiki/bees/log", "/wiki/bees/Index"] {
        assert!(!db.is_wiki_page(&VaultPath::note_path_from(p)), "{p}");
    }
    assert_eq!(kind_of(&db, "/wiki/index.md").await, "free");
}

/// The declared log and schema notes sit in the wiki folder but are not
/// wiki pages: they get `kind = free`, as the regroup refuses to move them.
#[tokio::test]
async fn the_declared_log_and_schema_notes_are_not_wiki_pages() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let mut declaration = crate::WikiDeclaration::defaults();
    declaration.log = "/wiki/journal.md".to_string();
    let layout = super::ImplicitProps {
        journal: VaultPath::new("/journal"),
        wiki: Some(declaration),
    };
    let db = NoteIndex::open_with(&file, layout).await.unwrap();
    db.apply(added(vec![
        note("/wiki/journal.md", "# log\n"),
        note("/wiki/schema.md", "# schema\n"),
        note("/wiki/page.md", "# page\n"),
    ]))
    .await
    .unwrap();
    for p in ["/wiki/journal", "/wiki/schema"] {
        assert!(!db.is_wiki_page(&VaultPath::note_path_from(p)), "{p}");
    }
    assert_eq!(kind_of(&db, "/wiki/journal.md").await, "free");
    assert_eq!(kind_of(&db, "/wiki/schema.md").await, "free");
    assert_eq!(kind_of(&db, "/wiki/page.md").await, "wiki");
}

/// A vault without a wiki keeps the fingerprint it had before the log and
/// schema notes counted, so its index is not rebuilt.
#[test]
fn a_vault_without_a_wiki_keeps_its_fingerprint() {
    let layout = super::ImplicitProps {
        journal: VaultPath::new("/journal"),
        wiki: None,
    };
    assert_eq!(layout.fingerprint(), "/journal\x1f\x1f");
}

/// A changed log note changes the fingerprint, so its old `kind` goes.
#[tokio::test]
async fn changing_the_log_note_rebuilds_implicit_props() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let layout = |log: &str| {
        let mut declaration = crate::WikiDeclaration::defaults();
        declaration.log = log.to_string();
        super::ImplicitProps {
            journal: VaultPath::new("/journal"),
            wiki: Some(declaration),
        }
    };
    let first = NoteIndex::open_with(&file, layout("/wiki/log.md"))
        .await
        .unwrap();
    first.mark_synced();
    first.close().await;
    let changed = NoteIndex::open_with(&file, layout("/wiki/journal.md"))
        .await
        .unwrap();
    assert!(!changed.ready(), "a new log note must rebuild");
    changed.close().await;
}

#[tokio::test]
async fn changing_the_sources_folder_rebuilds_implicit_props() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(tmp.path().join("kimun.sqlite")));
    let layout = |sources: &str| super::ImplicitProps {
        journal: VaultPath::new("/journal"),
        wiki: Some(crate::WikiDeclaration::with_folders(
            &VaultPath::new(sources),
            &VaultPath::new("/wiki"),
        )),
    };
    let first = NoteIndex::open_with(&file, layout("/sources"))
        .await
        .unwrap();
    first.mark_synced();
    first.close().await;
    let changed = NoteIndex::open_with(&file, layout("/wiki/sources"))
        .await
        .unwrap();
    assert!(!changed.ready(), "a new sources folder must rebuild");
    changed.close().await;
}
