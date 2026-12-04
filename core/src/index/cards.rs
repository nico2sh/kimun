//! Cards in the index: a note's card row in `notesContent`, the card file
//! hash and card words on the note row, and the card words every section row
//! of the note carries in its `keywords` column.

use std::collections::HashMap;

use sqlx::{Sqlite, Transaction};

use super::{bulk_insert, ChunkRow, ImplicitProps, NoteBatch, SQLITE_PARAM_BUDGET};
use crate::card::Card;
use crate::error::DBError;
use crate::nfs::VaultPath;
use crate::note::stemming::stem_text;

/// What a `notesContent` row holds, kept in its unindexed `kind` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// A section of the note.
    Section,
    /// The note's card.
    Card,
}

impl RowKind {
    /// The value stored in `notesContent.kind`.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            RowKind::Section => "",
            RowKind::Card => "card",
        }
    }
}

/// A card as the index stores it: the card and the hash of its file's text,
/// kept in `notes.card_hash` so a scan sees a card change without its note.
#[derive(Debug, Clone)]
pub(crate) struct IndexedCard {
    pub(crate) card: Card,
    pub(crate) file_hash: u64,
}

/// The text the index stores for a card: the summary, then one question per
/// line.
pub(crate) fn index_text(card: &Card) -> String {
    std::iter::once(card.summary.as_str())
        .chain(card.questions.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The keywords the index stores for a card, space-separated.
pub(crate) fn index_keywords(card: &Card) -> String {
    card.keywords.join(" ")
}

/// The card words the index also stores on every section of the note: the
/// keywords, then the questions. A query term found here and a term found in
/// the note's text then match the same row. The summary is left out to keep
/// the index small.
pub(crate) fn section_keywords(card: &Card) -> String {
    std::iter::once(index_keywords(card))
        .chain(card.questions.iter().cloned())
        .collect::<Vec<_>>()
        .join("\n")
}

impl ChunkRow {
    /// The row that holds a card, marked by [`RowKind::Card`]. Its breadcrumb is
    /// empty, so neither a plain term nor an `@` heading term matches a note
    /// only because it has a card. Its stems come from the card's text and
    /// keywords.
    pub(super) fn card(path_idx: usize, card: &Card) -> Self {
        let text = index_text(card);
        let keywords = index_keywords(card);
        Self {
            path_idx,
            breadcrumb: String::new(),
            stemmed: stem_text(&format!("{text}\n{keywords}")),
            text,
            keywords,
            kind: RowKind::Card,
        }
    }
}

/// What a note write does with the note's card row.
pub(super) enum CardSlot {
    /// Leave the card row and `notes.card_hash` as they are, and give the new
    /// section rows the card words kept in `notes.card_terms`. A card file is
    /// indexed by [`replace_cards`], apart from the note's text.
    Keep,
    /// Replace the card row with this card, or remove it: a wiki page, whose
    /// card is its frontmatter.
    Replace(Option<Card>),
}

/// The card a note write gives the note at `path`: a wiki page's frontmatter
/// card, else the card row stays as it is.
pub(super) fn card_slot(
    implicit: &ImplicitProps,
    path: &VaultPath,
    properties: &crate::note::properties::PropertySet,
) -> CardSlot {
    if implicit.is_wiki_page(path) {
        CardSlot::Replace(Card::from_frontmatter(properties.values()))
    } else {
        CardSlot::Keep
    }
}

/// Replaces the card rows of the notes in `cards` with their card, or
/// removes them, records each card file's hash in `notes.card_hash`, and
/// writes the card's words to the `keywords` column of every section row of
/// the note (see [`section_keywords`]). A path with no note row (an
/// orphan card) is left out. Every step is one statement per chunk of
/// paths, never one per card: a statement that filters `notesContent` by
/// path scans the whole table.
pub(super) async fn replace_cards(
    tx: &mut Transaction<'_, Sqlite>,
    cards: &[(&VaultPath, Option<&IndexedCard>)],
) -> Result<(), DBError> {
    if cards.is_empty() {
        return Ok(());
    }
    let wanted: Vec<String> = cards
        .iter()
        .map(|(path, _)| path.canonical().to_string())
        .collect();
    let mut existing = std::collections::HashSet::new();
    for chunk in wanted.chunks(SQLITE_PARAM_BUDGET) {
        let ph = vec!["?"; chunk.len()].join(", ");
        let sql = format!("SELECT path FROM notes WHERE path IN ({ph})");
        let mut q = sqlx::query_scalar::<_, String>(&sql);
        for path in chunk {
            q = q.bind(path);
        }
        existing.extend(q.fetch_all(&mut **tx).await?);
    }
    let mut paths = Vec::with_capacity(existing.len());
    let mut kept = Vec::with_capacity(existing.len());
    for (path, (_, card)) in wanted.into_iter().zip(cards) {
        if existing.contains(&path) {
            paths.push(path);
            kept.push(*card);
        }
    }
    if paths.is_empty() {
        return Ok(());
    }
    bulk_delete_content(tx, RowKind::Card, &paths).await?;
    let terms: Vec<String> = kept
        .iter()
        .map(|card| card.map(|c| section_keywords(&c.card)).unwrap_or_default())
        .collect();
    let mut rows = Vec::new();
    for (idx, card) in kept.iter().enumerate() {
        sqlx::query("UPDATE notes SET card_hash = ?, card_terms = ? WHERE path = ?")
            .bind(card.map(|c| c.file_hash.to_string()))
            .bind(card.map(|_| terms[idx].as_str()))
            .bind(&paths[idx])
            .execute(&mut **tx)
            .await?;
        if let Some(card) = card {
            rows.push(ChunkRow::card(idx, &card.card));
        }
    }
    bulk_insert(tx, &rows, &paths).await?;
    set_section_keywords(tx, &paths, &terms).await
}

/// Sets the `keywords` column of every section row of each note in `paths`
/// to the matching entry of `terms`, one `UPDATE … CASE` per chunk.
async fn set_section_keywords(
    tx: &mut Transaction<'_, Sqlite>,
    paths: &[String],
    terms: &[String],
) -> Result<(), DBError> {
    // Each path binds three values (WHEN, THEN, IN), plus one for the kind.
    let per_chunk = (SQLITE_PARAM_BUDGET - 1) / 3;
    for (paths, terms) in paths.chunks(per_chunk).zip(terms.chunks(per_chunk)) {
        let cases = vec!["WHEN ? THEN ?"; paths.len()].join(" ");
        let ph = vec!["?"; paths.len()].join(", ");
        let sql = format!(
            "UPDATE notesContent SET keywords = CASE path {cases} ELSE '' END \
             WHERE kind = ? AND path IN ({ph})"
        );
        let mut q = sqlx::query(&sql);
        for (path, term) in paths.iter().zip(terms) {
            q = q.bind(path).bind(term);
        }
        q = q.bind(RowKind::Section.as_str());
        for path in paths {
            q = q.bind(path);
        }
        q.execute(&mut **tx).await?;
    }
    Ok(())
}

/// `DELETE FROM notesContent WHERE kind = <kind> AND path IN (…)`, chunked
/// by parameter budget: the section rows or the card rows of the notes.
pub(super) async fn bulk_delete_content(
    tx: &mut Transaction<'_, Sqlite>,
    kind: RowKind,
    paths: &[String],
) -> Result<(), DBError> {
    for chunk in paths.chunks(SQLITE_PARAM_BUDGET - 1) {
        let ph = vec!["?"; chunk.len()].join(", ");
        let sql = format!("DELETE FROM notesContent WHERE kind = ? AND path IN ({ph})");
        let mut q = sqlx::query(&sql).bind(kind.as_str());
        for path in chunk {
            q = q.bind(path);
        }
        q.execute(&mut **tx).await?;
    }
    Ok(())
}

impl CardSlot {
    /// The card words the new section rows of a note carry: the replacing
    /// card's section keywords, or none for a kept card row, whose words
    /// come later from `notes.card_terms` (see
    /// [`NoteBatch::fill_kept_card_terms`]).
    pub(super) fn section_keywords(&self) -> String {
        match self {
            CardSlot::Keep => String::new(),
            CardSlot::Replace(card) => card.as_ref().map(section_keywords).unwrap_or_default(),
        }
    }
}

impl NoteBatch {
    /// Queues the card row of note `idx` when this write replaces it, or
    /// marks the note so its section rows get the kept card words at flush
    /// ([`fill_kept_card_terms`](Self::fill_kept_card_terms)).
    pub(super) fn push_card(&mut self, idx: usize, card: CardSlot) {
        match card {
            CardSlot::Keep => self.kept_cards.push(idx),
            CardSlot::Replace(card) => {
                self.replaced_cards.push(self.paths[idx].clone());
                if let Some(card) = card {
                    self.chunks.push(ChunkRow::card(idx, &card));
                }
            }
        }
    }

    /// Gives the section rows of every note whose card row stays the card
    /// words stored in `notes.card_terms`, so a save keeps the card's words
    /// on the note's sections.
    pub(super) async fn fill_kept_card_terms(
        &mut self,
        tx: &mut Transaction<'_, Sqlite>,
    ) -> Result<(), DBError> {
        let mut terms: HashMap<usize, String> = HashMap::new();
        let by_path: HashMap<&str, usize> = self
            .kept_cards
            .iter()
            .map(|&idx| (self.paths[idx].as_str(), idx))
            .collect();
        let kept: Vec<&str> = by_path.keys().copied().collect();
        for chunk in kept.chunks(SQLITE_PARAM_BUDGET) {
            let ph = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT path, card_terms FROM notes \
                 WHERE card_terms IS NOT NULL AND path IN ({ph})"
            );
            let mut q = sqlx::query_as::<_, (String, String)>(&sql);
            for path in chunk {
                q = q.bind(*path);
            }
            for (path, card_terms) in q.fetch_all(&mut **tx).await? {
                if let Some(&idx) = by_path.get(path.as_str()) {
                    terms.insert(idx, card_terms);
                }
            }
        }
        if terms.is_empty() {
            return Ok(());
        }
        for row in &mut self.chunks {
            if row.kind == RowKind::Section {
                if let Some(card_terms) = terms.get(&row.path_idx) {
                    row.keywords.clone_from(card_terms);
                }
            }
        }
        Ok(())
    }
}
