//! The Query panel's (FIND view's) rows and how they load: the default
//! backlinks query in all its spellings, the row ([`BacklinkEntry`]), the row
//! source ([`BacklinkSource`], wrap it in a
//! [`ResolvingRowSource`](crate::logic::list::ResolvingRowSource)), and the
//! loader that cuts each hit's context paragraph ([`load_query`]).

use std::sync::Arc;

use async_trait::async_trait;
use kimun_core::NoteVault;
use kimun_core::error::VaultError;
use kimun_core::nfs::VaultPath;

use crate::logic::list::{Emit, ListRow, RowSource, YankTarget};
use crate::logic::query::{
    QueryContext, VAR_NOTE, emphasis_needles, error_reason, resolve_for_search,
};

/// The canonical backlinks query (`<` / `lk:`; `>` is forward links). The
/// panel no longer starts on it — the LINKS drawer owns backlinks — but any
/// spelling of it still titles the panel "Backlinks".
pub const DEFAULT_QUERY: &str = "<{note}";
/// The long-form spelling of [`DEFAULT_QUERY`] (`lk:` is the documented
/// synonym of `<`), recognized so it also reads as the default.
pub const DEFAULT_QUERY_LONG: &str = "lk:{note}";

/// True when `query` is the default backlinks query in any spelling: the
/// canonical `<{note}`, the bare `<` sugar, the long form `lk:` — with or
/// without an order directive. Drives the "Backlinks" title and the
/// breadcrumb's blank-query condition, so every synonym reads as the default.
pub fn is_default_query(query: &str) -> bool {
    let expanded = kimun_core::toolkit::expand_bare_note_prefixes(
        &kimun_core::strip_order_directive(query),
        VAR_NOTE,
    );
    expanded == DEFAULT_QUERY || expanded == DEFAULT_QUERY_LONG
}

/// A single backlink entry with preloaded context.
#[derive(Debug, Clone)]
pub struct BacklinkEntry {
    pub path: VaultPath,
    pub title: String,
    pub filename: String,
    /// The paragraph in this note that contains the link to the current note.
    pub context: String,
    /// The note's card summary on one line, from core's
    /// [`NoteVault::card_summary`](kimun_core::NoteVault::card_summary). It shows in place of [`context`](Self::context).
    pub card_summary: Option<String>,
    /// Full note text, loaded when backlinks are fetched.
    pub full_text: Option<String>,
}

/// The label a card summary carries wherever it replaces the matched context.
pub const CARD_LABEL: &str = "card";

impl BacklinkEntry {
    /// What the row says of the note: the card summary when there is one,
    /// else the matched context.
    pub fn summary_text(&self) -> &str {
        self.card_summary.as_deref().unwrap_or(&self.context)
    }

    /// The text the preview shows: the note's text (its context when the
    /// text was not kept), led by the card summary under its label when the
    /// note has a card. With no text kept, the card replaces the context.
    pub fn preview_text(&self) -> String {
        match (&self.card_summary, &self.full_text) {
            (Some(card), Some(text)) => format!("{CARD_LABEL}: {card}\n\n{text}"),
            (Some(card), None) => format!("{CARD_LABEL}: {card}"),
            (None, Some(text)) => text.clone(),
            (None, None) => self.context.clone(),
        }
    }
}

impl ListRow for BacklinkEntry {
    fn match_text(&self) -> Option<&str> {
        Some(&self.filename)
    }

    fn yank_target(&self) -> Option<YankTarget> {
        Some(YankTarget::path(self.path.to_string()))
    }
}

/// Row source for the Query panel. It receives an already-resolved query
/// string — [`ResolvingRowSource`](crate::logic::list::ResolvingRowSource)
/// substitutes `{note}` and short-circuits the purely-note-dependent-but-no-note
/// case to an empty list ([`Unresolvable::Empty`](crate::logic::list::Unresolvable::Empty))
/// before this source is asked to load. Result ordering comes from the query
/// string's order directive, applied by the vault DB. Without one, the DB
/// ranks free-text queries by relevance and lists the rest by title
/// (ADR 0070). The source keeps that order.
pub struct BacklinkSource {
    vault: Arc<NoteVault>,
}

impl BacklinkSource {
    pub fn new(vault: Arc<NoteVault>) -> Self {
        Self { vault }
    }
}

#[async_trait]
impl RowSource<BacklinkEntry> for BacklinkSource {
    async fn load(&self, query: &str, emit: Emit<BacklinkEntry>) {
        // The index orders every result (ADR 0070): an `or:` directive
        // first, then relevance for free-text terms, then title. Sorting
        // here would hide the ranking.
        let entries = match load_query(&self.vault, query).await {
            Ok(entries) => entries,
            Err(e) => return emit.fail(search_failure(&e)),
        };
        emit.replace(entries);
    }
}

/// The one line a search surface shows when the search itself failed, in
/// place of its empty-list text: the error's user message (a broken
/// `.kimun/synonyms.toml` names the file), or a generic line.
pub fn search_failure(e: &VaultError) -> String {
    e.user_message()
        .unwrap_or_else(|| format!("Search failed: {e}"))
}

/// Run `query` (already a resolved plain query string) and build entries.
/// Sources from full-text / query search via `vault.search_notes`. Fails
/// when the search does, so a surface can say why it lists nothing.
pub async fn load_query(vault: &NoteVault, query: &str) -> Result<Vec<BacklinkEntry>, VaultError> {
    let needles = emphasis_needles(query);
    let results = vault.search_notes(query).await?;
    let mut entries = Vec::with_capacity(results.len());
    for (entry_data, content_data) in results {
        let text = vault
            .get_note_text(&entry_data.path)
            .await
            .unwrap_or_default();
        let context = extract_context_multi(&text, &needles);
        let card_summary = vault.card_summary(&entry_data.path).await;
        let (_p, filename) = entry_data.path.get_parent_path();
        entries.push(BacklinkEntry {
            path: entry_data.path,
            title: content_data.title,
            filename,
            context,
            card_summary,
            full_text: Some(text),
        });
    }
    Ok(entries)
}

/// One bounded page of a query's results ([`load_query_page`]).
#[derive(Debug, Clone, Default)]
pub struct QueryPage {
    /// The first results, in the order [`BacklinkSource`] lists them, each
    /// with a cut context paragraph and no full text.
    pub entries: Vec<BacklinkEntry>,
    /// How many notes the query matched in all.
    pub total: usize,
}

/// How many notes a page reads at once.
const PAGE_READS_AT_ONCE: usize = 8;

/// Run `query` (already resolved) like [`BacklinkSource`] does — the same
/// rows in the same order — but bounded for a large vault: only the first
/// `cap` results are read (the rest are counted in [`QueryPage::total`]),
/// each context paragraph is cut to `context_chars` characters, and no full
/// text is kept (a preview reads the note it shows). The notes are read a
/// few at a time.
pub async fn load_query_page(
    vault: &NoteVault,
    query: &str,
    cap: usize,
    context_chars: usize,
) -> Result<QueryPage, VaultError> {
    use futures::StreamExt as _;
    let needles = emphasis_needles(query);
    // The index's order, so the page is the head of the source's list and
    // the most relevant hits survive the cut.
    let mut results = vault.search_notes(query).await?;
    let total = results.len();
    results.truncate(cap);
    let needles = &needles;
    let entries = futures::stream::iter(results)
        .map(|(entry_data, content_data)| async move {
            let text = vault
                .get_note_text(&entry_data.path)
                .await
                .unwrap_or_default();
            let context = cut_context(extract_context_multi(&text, needles), context_chars);
            let card_summary = vault.card_summary(&entry_data.path).await;
            let (_p, filename) = entry_data.path.get_parent_path();
            BacklinkEntry {
                path: entry_data.path,
                title: content_data.title,
                filename,
                context,
                card_summary,
                full_text: None,
            }
        })
        .buffered(PAGE_READS_AT_ONCE)
        .collect()
        .await;
    Ok(QueryPage { entries, total })
}

/// What a query template matches, for a surface that only wants the number (the
/// query builder's live count).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryCount {
    /// Nothing typed: nothing to count.
    Blank,
    /// The query needs the open note (`<`, `<{note}`) and none is open, as
    /// [`resolve_for_search`] says: running it would find nothing.
    Unresolvable,
    /// The query has a parse problem ([`error_reason`]), shown instead of a
    /// count that would be for a different query than the one written.
    Problem(&'static str),
    /// The search itself failed (the index could not be read): not "no
    /// matches".
    Failed,
    /// How many notes match, all of them: the index returns every match
    /// whatever is asked of it, so there is no cheaper capped count, and
    /// nothing is read from disk to count them.
    Matches(usize),
}

/// Count what `template` matches against `ctx`. It decides whether and how to
/// run exactly as the Query panel's rows do ([`resolve_for_search`]), and
/// checks the typed template for a parse problem as the panel's header does.
/// A `?name` is expanded into the field when accepted, so what reaches the
/// count is already the stored query, as for the panel.
pub async fn count_query(vault: &NoteVault, template: &str, ctx: &QueryContext) -> QueryCount {
    if template.trim().is_empty() {
        return QueryCount::Blank;
    }
    if let Some(reason) = error_reason(template) {
        return QueryCount::Problem(reason);
    }
    let Some(query) = resolve_for_search(template, ctx) else {
        return QueryCount::Unresolvable;
    };
    match vault.search_notes(&query).await {
        Ok(found) => QueryCount::Matches(found.len()),
        Err(_) => QueryCount::Failed,
    }
}

/// A row of a [`QueryPageSource`] listing: one result, and how many the
/// query matched in all (the same for every row of a load, so a UI reads it
/// off any row it shows, never from an older load).
#[derive(Debug, Clone)]
pub struct QueryHit {
    pub entry: BacklinkEntry,
    pub total: usize,
}

impl ListRow for QueryHit {
    fn match_text(&self) -> Option<&str> {
        self.entry.match_text()
    }

    fn yank_target(&self) -> Option<YankTarget> {
        self.entry.yank_target()
    }
}

/// [`BacklinkSource`] bounded for a large vault ([`load_query_page`]): the
/// first `cap` results with cut context paragraphs, each row carrying the
/// total. An empty (or blank) query lists nothing. Wrap it in a
/// [`ResolvingRowSource`](crate::logic::list::ResolvingRowSource) like the
/// unbounded one.
pub struct QueryPageSource {
    vault: Arc<NoteVault>,
    cap: usize,
    context_chars: usize,
}

impl QueryPageSource {
    pub fn new(vault: Arc<NoteVault>, cap: usize, context_chars: usize) -> Self {
        Self {
            vault,
            cap,
            context_chars,
        }
    }
}

#[async_trait]
impl RowSource<QueryHit> for QueryPageSource {
    async fn load(&self, query: &str, emit: Emit<QueryHit>) {
        if query.trim().is_empty() {
            emit.replace(Vec::new());
            return;
        }
        let page = match load_query_page(&self.vault, query, self.cap, self.context_chars).await {
            Ok(page) => page,
            Err(e) => return emit.fail(search_failure(&e)),
        };
        let total = page.total;
        emit.replace(
            page.entries
                .into_iter()
                .map(|entry| QueryHit { entry, total })
                .collect(),
        );
    }
}

/// `context` cut to at most `max` characters, an ellipsis marking the cut.
pub fn cut_context(mut context: String, max: usize) -> String {
    if let Some((at, _)) = context.char_indices().nth(max) {
        context.truncate(at);
        context.push('\u{2026}');
    }
    context
}

/// Split text into paragraphs. A paragraph is one or more consecutive
/// non-blank lines. Blank lines act as separators.
pub fn split_paragraphs(text: &str) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut current: Vec<&str> = Vec::new();

    for line in text.lines() {
        if line.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join("\n"));
                current.clear();
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join("\n"));
    }

    paragraphs
}

/// Find the first paragraph containing any of `needles` (case-insensitive);
/// fall back to the first non-blank line.
pub fn extract_context_multi(text: &str, needles: &[String]) -> String {
    let lowered: Vec<String> = needles.iter().map(|n| n.to_lowercase()).collect();
    for para in &split_paragraphs(text) {
        let lower = para.to_lowercase();
        if lowered.iter().any(|n| !n.is_empty() && lower.contains(n)) {
            return para.clone();
        }
    }
    text.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_context_matches_any_needle() {
        let text = "# Title\n\nIntro line.\n\nA paragraph mentioning widget here.\n";
        let result = extract_context_multi(text, &["widget".to_string()]);
        assert!(result.contains("widget"));
    }

    #[test]
    fn default_query_recognized_in_all_spellings() {
        // Bare `<` and the long form are first-class synonyms of the default
        // backlinks query: the panel title must read "Backlinks" and the
        // breadcrumb clear condition must treat them as blank.
        assert!(is_default_query(DEFAULT_QUERY));
        assert!(is_default_query("<"));
        assert!(is_default_query("lk:"));
        assert!(is_default_query("< or:title"));
        assert!(is_default_query("<{note} -or:file"));
        assert!(!is_default_query("<projects"));
        assert!(!is_default_query(">"));
        assert!(!is_default_query(""));
    }

    #[tokio::test]
    async fn find_hit_carries_the_card_summary() {
        let vault = crate::test_support::temp_vault("qcard").await;
        vault.validate_and_init().await.unwrap();
        let a = VaultPath::note_path_from("/a.md");
        vault.create_note(&a, "alpha #todo").await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/b.md"), "beta #todo")
            .await
            .unwrap();
        let hash = vault.note_source_hash(&a).await.unwrap();
        let card = serde_json::from_value(serde_json::json!({
            "summary": "A  note\nabout alpha.",
            "keywords": ["alpha"], "questions": ["What is alpha?"], "entities": [],
            "note_type": "reference", "dates": [], "language": "en"
        }))
        .unwrap();
        let stamp = kimun_core::CardStamp {
            model: "m".into(),
            generated_by: "t".into(),
        };
        vault.write_card(&a, &hash, card, stamp).await.unwrap();

        let page = load_query_page(&vault, "#todo", 10, 300).await.unwrap();
        let by_name = |n: &str| {
            page.entries
                .iter()
                .find(|e| e.filename.starts_with(n))
                .unwrap()
        };
        assert_eq!(
            by_name("a").card_summary.as_deref(),
            Some("A note about alpha.")
        );
        assert_eq!(by_name("a").summary_text(), "A note about alpha.");
        assert_eq!(by_name("b").card_summary, None);
        assert_eq!(by_name("b").summary_text(), by_name("b").context);

        let all = load_query(&vault, "#todo").await.unwrap();
        let a_entry = all.iter().find(|e| e.filename.starts_with("a")).unwrap();
        assert_eq!(a_entry.card_summary.as_deref(), Some("A note about alpha."));
    }

    #[test]
    fn preview_text_leads_with_the_labeled_card() {
        let mut e = BacklinkEntry {
            path: VaultPath::note_path_from("/a.md"),
            title: String::new(),
            filename: "a".into(),
            context: "ctx".into(),
            card_summary: None,
            full_text: Some("full".into()),
        };
        assert_eq!(e.preview_text(), "full");
        e.card_summary = Some("gist".into());
        assert_eq!(e.preview_text(), "card: gist\n\nfull");
        e.full_text = None;
        assert_eq!(e.preview_text(), "card: gist");
        e.card_summary = None;
        assert_eq!(e.preview_text(), "ctx");
    }

    #[tokio::test]
    async fn a_wiki_page_description_property_is_its_card() {
        let first = crate::test_support::temp_vault("qwiki").await;
        first.validate_and_init().await.unwrap();
        first
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        // The index learns the wiki layout when the vault opens.
        let vault = kimun_core::NoteVault::new(crate::test_support::vault_config(
            first.workspace_path().clone(),
        ))
        .await
        .unwrap();
        vault
            .create_note(
                &VaultPath::note_path_from("/wiki/w.md"),
                "---\ndescription: The wiki gist.\n---\nbody #todo",
            )
            .await
            .unwrap();
        vault
            .create_note(
                &VaultPath::note_path_from("/plain.md"),
                "---\ndescription: Imported gist.\n---\nbody #todo",
            )
            .await
            .unwrap();
        let page = load_query_page(&vault, "#todo", 10, 300).await.unwrap();
        let by_name = |n: &str| {
            page.entries
                .iter()
                .find(|e| e.filename.starts_with(n))
                .unwrap()
        };
        assert_eq!(by_name("w").card_summary.as_deref(), Some("The wiki gist."));
        assert_eq!(by_name("plain").card_summary, None);
    }

    #[tokio::test]
    async fn query_panel_load_query_lists_matches() {
        let vault = crate::test_support::temp_vault("qp").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/a.md"), "alpha #todo")
            .await
            .unwrap();
        vault
            .create_note(&VaultPath::note_path_from("/b.md"), "beta")
            .await
            .unwrap();
        let entries = load_query(&vault, "#todo").await.unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].filename.contains("a"));
    }

    #[test]
    fn cut_context_keeps_short_text_and_cuts_on_a_character() {
        assert_eq!(cut_context("short".into(), 10), "short");
        assert_eq!(cut_context("exactly".into(), 7), "exactly");
        assert_eq!(cut_context("ñandú ñandú".into(), 4), "ñand\u{2026}");
    }

    /// A page is the head of the very list the source would load (same
    /// order), counts every match, cuts the context and keeps no full text.
    #[tokio::test]
    async fn a_page_is_the_head_of_the_source_list() {
        let vault = crate::test_support::temp_vault("qp-page").await;
        vault.validate_and_init().await.unwrap();
        for name in ["delta", "Alpha", "charlie", "bravo", "echo"] {
            let body = format!("# {name}\n\nfirst\n\nthe #shared paragraph of {name}, long enough");
            vault
                .create_note(&VaultPath::note_path_from(name), &body)
                .await
                .unwrap();
        }
        let full = load_query(&vault, "#shared").await.unwrap();
        let page = load_query_page(&vault, "#shared", 3, 12).await.unwrap();
        assert_eq!(page.total, 5);
        let names = |rows: &[BacklinkEntry]| -> Vec<String> {
            rows.iter().map(|e| e.filename.clone()).collect()
        };
        assert_eq!(names(&page.entries), names(&full[..3]));
        assert_eq!(page.entries[0].context, "the #shared \u{2026}");
        assert!(page.entries.iter().all(|e| e.full_text.is_none()));
        // With an order directive the index's order stands.
        let page = load_query_page(&vault, "#shared -or:title", 10, 400)
            .await
            .unwrap();
        assert_eq!(page.total, 5);
        assert!(page.entries[0].filename.to_lowercase().starts_with("echo"));
    }

    /// Notes whose file name order, title order and relevance order all
    /// differ, for the order tests.
    async fn order_vault(prefix: &str) -> Arc<NoteVault> {
        let vault = crate::test_support::temp_vault(prefix).await;
        vault.validate_and_init().await.unwrap();
        for (name, body) in [
            (
                "aaa",
                "# Mango\n\none widget in a long paragraph with many other words \
                 that lower the weight of the term in it #t",
            ),
            ("mmm", "# Apple\n\na line about something else #t"),
            ("zzz", "# Widget\n\nwidget widget widget #t"),
        ] {
            vault
                .create_note(&VaultPath::note_path_from(name), body)
                .await
                .unwrap();
        }
        vault
    }

    /// ADR 0070: a free-text query with no sort keeps the index's relevance
    /// order, in the source, the bounded page (before its cut) and the
    /// collection. A query of structural operators only lists by title.
    #[tokio::test]
    async fn find_keeps_relevance_for_free_text_and_titles_otherwise() {
        let vault = order_vault("qp-order-rank").await;
        let names = |rows: &[BacklinkEntry]| -> Vec<String> {
            rows.iter().map(|e| e.filename.to_lowercase()).collect()
        };
        let source = |query: &'static str| {
            let vault = vault.clone();
            async move {
                let (emit, rx) = crate::logic::list::Emit::capture();
                BacklinkSource::new(vault).load(query, emit).await;
                match rx.recv() {
                    Ok((_, crate::logic::list::Loaded::Replace(rows))) => rows,
                    _ => panic!("expected the rows"),
                }
            }
        };
        let full = source("widget").await;
        assert_eq!(names(&full), ["zzz.md", "aaa.md"]);
        let page = load_query_page(&vault, "widget", 1, 40).await.unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(
            names(&page.entries),
            ["zzz.md"],
            "the best hit survives the cap"
        );
        let collection = super::super::collection::load_collection(&vault, "widget")
            .await
            .unwrap();
        let collected: Vec<String> = collection
            .notes
            .iter()
            .map(|n| n.path.get_parent_path().1.to_lowercase())
            .collect();
        assert_eq!(collected, ["zzz.md", "aaa.md"]);

        let structural = source("#t").await;
        assert_eq!(names(&structural), ["mmm.md", "aaa.md", "zzz.md"]);
        let page = load_query_page(&vault, "#t", 10, 40).await.unwrap();
        assert_eq!(names(&page.entries), ["mmm.md", "aaa.md", "zzz.md"]);
    }

    /// A broken `.kimun/synonyms.toml` fails both FIND sources with a
    /// reason that names the file, instead of an empty list.
    #[tokio::test]
    async fn the_find_sources_say_why_a_broken_synonyms_file_lists_nothing() {
        use crate::logic::list::{Emit, Loaded};
        let vault = crate::test_support::temp_vault("qp-synonyms").await;
        vault.validate_and_init().await.unwrap();
        vault
            .create_note(&VaultPath::note_path_from("a"), "#t here")
            .await
            .unwrap();
        crate::test_support::break_synonyms(&vault);
        let (emit, rx) = Emit::capture();
        BacklinkSource::new(vault.clone()).load("#t", emit).await;
        match rx.recv() {
            Ok((_, Loaded::Failed(reason))) => {
                assert!(reason.contains(".kimun/synonyms.toml"), "{reason}")
            }
            _ => panic!("expected a Failed"),
        }
        let (emit, rx) = Emit::capture();
        QueryPageSource::new(vault, 2, 100).load("#t", emit).await;
        match rx.recv() {
            Ok((_, Loaded::Failed(reason))) => {
                assert!(reason.contains(".kimun/synonyms.toml"), "{reason}")
            }
            _ => panic!("expected a Failed"),
        }
    }

    /// The page source tags every row with the total, and lists nothing
    /// for a blank query.
    #[tokio::test]
    async fn the_page_source_carries_the_total_on_each_row() {
        use crate::logic::list::{Emit, Loaded};
        let vault = crate::test_support::temp_vault("qp-page-src").await;
        vault.validate_and_init().await.unwrap();
        for name in ["a", "b", "c"] {
            vault
                .create_note(&VaultPath::note_path_from(name), "#t here")
                .await
                .unwrap();
        }
        let source = QueryPageSource::new(vault, 2, 100);
        let rows = |rx: std::sync::mpsc::Receiver<(u64, Loaded<QueryHit>)>| match rx.recv() {
            Ok((_, Loaded::Replace(rows))) => rows,
            _ => panic!("one replace"),
        };
        let (emit, rx) = Emit::capture();
        source.load("#t", emit).await;
        let hits = rows(rx);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h.total == 3));
        let (emit, rx) = Emit::capture();
        source.load("  ", emit).await;
        assert!(rows(rx).is_empty());
    }

    /// The count is the panel's total for the same template, and says why
    /// when there is no count to give.
    #[tokio::test]
    async fn count_query_matches_the_panels_total_and_explains_its_absence() {
        let vault = crate::test_support::temp_vault("qp-count").await;
        vault.validate_and_init().await.unwrap();
        for (name, body) in [
            ("a", "alpha #t"),
            ("b", "beta #t [[a]]"),
            ("c", "gamma [[a]]"),
        ] {
            vault
                .create_note(&VaultPath::note_path_from(name), body)
                .await
                .unwrap();
        }
        let none = QueryContext::default();
        let open_a = QueryContext::with_note(Some(VaultPath::note_path_from("a")));
        let count = |q: &str, ctx: &QueryContext| {
            let vault = vault.clone();
            let (q, ctx) = (q.to_string(), ctx.clone());
            async move { count_query(&vault, &q, &ctx).await }
        };
        assert_eq!(count("#t", &none).await, QueryCount::Matches(2));
        assert_eq!(count("#t zzz", &none).await, QueryCount::Matches(0));
        // The very total the panel's rows carry for the same resolved query.
        let (emit, rx) = crate::logic::list::Emit::capture();
        QueryPageSource::new(vault.clone(), 1, 10)
            .load("#t", emit)
            .await;
        let total = match rx.recv() {
            Ok((_, crate::logic::list::Loaded::Replace(rows))) => rows[0].total,
            _ => panic!("one replace"),
        };
        assert_eq!(count("#t", &none).await, QueryCount::Matches(total));
        // `{note}` and the bare sugar resolve against the open note.
        assert_eq!(count("<{note}", &open_a).await, QueryCount::Matches(2));
        assert_eq!(count("<", &open_a).await, QueryCount::Matches(2));
        assert_eq!(count("<{note} #t", &open_a).await, QueryCount::Matches(1));
        // Nothing to resolve against, or nothing to count.
        assert_eq!(count("<{note}", &none).await, QueryCount::Unresolvable);
        assert_eq!(count("  ", &open_a).await, QueryCount::Blank);
        assert_eq!(
            count("#t \"open", &none).await,
            QueryCount::Problem("open quote")
        );
        // A sort directive doesn't change the count.
        assert_eq!(count("#t -or:title", &none).await, QueryCount::Matches(2));
    }
}
