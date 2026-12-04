//! Cards on the vault: the hash a card is checked against, and writing and
//! reading a note's card file. See [`crate::card`] for what a card is.

use chrono::Utc;
use log::warn;

use crate::card::{
    source_hash_matches, source_hash_of, Card, CardError, CardFile, CardStamp, CardStatus,
    CARD_PROMPT_VERSION,
};
use crate::error::VaultError;
use crate::index::IndexedCard;
use crate::nfs::wiki_declaration::PROP_DESCRIPTION;
use crate::nfs::{self, retrieval_settings::read_retrieval_settings, VaultPath};
use crate::note::text_below_frontmatter;
use crate::{NoteVault, WikiDeclaration};

impl NoteVault {
    /// The content hash of the note at `path`, as 16 lowercase hex digits.
    /// It depends on the note's text only, not on its path or modification
    /// time. A caller reads it with the note and hands it back to
    /// [`write_card`](Self::write_card), which refuses the card when the note
    /// changed in between.
    pub async fn note_source_hash(&self, path: &VaultPath) -> Result<String, VaultError> {
        let text = nfs::load_note(self.workspace_path(), path).await?;
        Ok(source_hash_of(&text))
    }

    /// Writes the card of the note at `path` to
    /// `.kimun/cards/<note path>.json` and indexes it with the note.
    ///
    /// The checks, in order: card writing must be on in
    /// `.kimun/retrieval.toml` ([`CardError::Disabled`]); the path must not
    /// be a wiki page, because a wiki page carries its card in its
    /// frontmatter, and not a wiki `index` or `log` note
    /// ([`CardError::Invalid`]). Other notes in the wiki folder,
    /// such as sources, take a card file; the note must exist
    /// ([`CardError::NoSuchNote`]); `source_hash` must be the note's current
    /// [`note_source_hash`](Self::note_source_hash) ([`CardError::Stale`]);
    /// and the card must fit the schema ([`CardError::Invalid`]). Keywords
    /// are lowercased and deduplicated. The app stamps `source_path`,
    /// `source_hash`, `prompt_version` and `generated_at`; `stamp` gives the
    /// rest.
    ///
    /// When the file is written but the index update fails, the call still
    /// succeeds: the next scan sees the new card file and indexes it.
    pub async fn write_card(
        &self,
        path: &VaultPath,
        source_hash: &str,
        card: Card,
        stamp: CardStamp,
    ) -> Result<(), CardError> {
        let workspace = self.workspace_path();
        if !read_retrieval_settings(workspace).await?.write_cards {
            return Err(CardError::Disabled);
        }
        path.ensure_note()
            .map_err(|e| CardError::Invalid(e.to_string()))?;
        if self.index.is_wiki_page(path) {
            return Err(CardError::Invalid(format!(
                "{path} is a wiki page. A wiki page carries its card in its frontmatter."
            )));
        }
        if self.index.is_wiki_reserved_note(path) {
            return Err(CardError::Invalid(format!(
                "{path} has a name the wiki reserves for its index or log. OKF decision 31 keeps cards off these notes."
            )));
        }
        let _guard = self.lock_note(path).await;
        let text = match nfs::load_note(workspace, path).await {
            Ok(text) => text,
            Err(e) if e.is_not_found() => return Err(CardError::NoSuchNote),
            Err(e) => return Err(e.into()),
        };
        let current = source_hash_of(&text);
        if !source_hash_matches(source_hash, &current) {
            return Err(CardError::Stale);
        }
        let note_words = text_below_frontmatter(&text).split_whitespace().count();
        let card = card.validated(note_words).map_err(CardError::Invalid)?;
        let file = CardFile {
            source_path: path.canonical(),
            source_hash: current,
            prompt_version: CARD_PROMPT_VERSION,
            model: stamp.model,
            generated_at: Utc::now(),
            generated_by: stamp.generated_by,
            card,
        };
        let written = nfs::cards::write_card_file(workspace, &file).await?;
        let indexed = IndexedCard {
            card: file.card,
            file_hash: nfs::hash_text(&written),
        };
        if let Err(e) = self.index.set_card(path, Some(&indexed)).await {
            warn!("Card for {path} written, but not indexed until the next scan: {e}");
        }
        Ok(())
    }

    /// Re-indexes the card of each moved note, given as (path before, path
    /// after), whose move took it into or out of the wiki. A wiki page's card
    /// is its frontmatter and any other note's is its card file, but a move
    /// keeps the card row it had, and a scan never looks at a wiki page's
    /// card. Best-effort: the move has happened, so a failure is logged and
    /// the next save of the note corrects it.
    ///
    /// `before` is the declaration the move read and `after` the one it left,
    /// which differ when the move rewrote the declaration. The index keeps
    /// the layout of the vault's open, so it cannot answer for `after`.
    pub(crate) async fn reindex_moved_cards(
        &self,
        before: Option<&WikiDeclaration>,
        after: Option<&WikiDeclaration>,
        moved: &[(VaultPath, VaultPath)],
    ) {
        let page_of =
            |d: Option<&WikiDeclaration>, path: &VaultPath| d.is_some_and(|d| d.is_page(path));
        for (from, to) in moved {
            let in_wiki = page_of(after, to);
            if page_of(before, from) == in_wiki {
                continue;
            }
            if let Err(e) = self.reindex_card(to, in_wiki).await {
                warn!("Could not index the card of {to} after its move: {e}");
            }
        }
    }

    /// [`Self::reindex_moved_cards`] for one note at `path`.
    async fn reindex_card(&self, path: &VaultPath, in_wiki: bool) -> Result<(), VaultError> {
        let _guard = self.lock_note(path).await;
        // Clears the card row, its file hash and its words.
        self.index.set_card(path, None).await?;
        if in_wiki {
            // A save takes the card from the frontmatter.
            let text = nfs::load_note(self.workspace_path(), path).await?;
            if let Some((entry, _)) = self
                .index
                .search_note_by_path(path)
                .await?
                .into_iter()
                .next()
            {
                self.index
                    .save_note(&entry, &crate::note::NoteDetails::new(path, text))
                    .await?;
            }
        } else if let Some((file, text)) =
            nfs::cards::read_card_file(self.workspace_path(), path).await?
        {
            let indexed = IndexedCard {
                card: file.card,
                file_hash: nfs::hash_text(&text),
            };
            self.index.set_card(path, Some(&indexed)).await?;
        }
        Ok(())
    }

    /// The card file of the note at `path`, or `None` when it has none. A
    /// wiki page's card is its frontmatter, so this gives `None` for it
    /// unless a card file exists anyway. A file that does not parse gives
    /// a serialization error naming the file.
    pub async fn read_card(&self, path: &VaultPath) -> Result<Option<CardFile>, VaultError> {
        Ok(nfs::cards::read_card_file(self.workspace_path(), path)
            .await?
            .map(|(card, _)| card))
    }

    /// Whether the note at `path` has a usable card. A card is stale when its
    /// `source_hash` differs from the hash of the note's current text (case
    /// does not matter). A stale card counts as no card for display: the
    /// caller shows "no card" so the agent writes a new one. No card file,
    /// or no note at `path`, gives [`CardStatus::None`].
    pub async fn card_status(&self, path: &VaultPath) -> Result<CardStatus, VaultError> {
        let Some((card, _)) = nfs::cards::read_card_file(self.workspace_path(), path).await? else {
            return Ok(CardStatus::None);
        };
        let text = match nfs::load_note(self.workspace_path(), path).await {
            Ok(text) => text,
            Err(e) if e.is_not_found() => return Ok(CardStatus::None),
            Err(e) => return Err(e.into()),
        };
        Ok(
            if source_hash_matches(&card.source_hash, &source_hash_of(&text)) {
                CardStatus::Current(card)
            } else {
                CardStatus::Stale(card)
            },
        )
    }
}

impl NoteVault {
    /// Whether core accepts a card file for the note at `path`. A wiki page
    /// carries its card in its frontmatter, and a wiki `index` or `log`
    /// note takes no card, so [`NoteVault::write_card`] refuses both.
    pub fn takes_card_file(&self, path: &VaultPath) -> bool {
        !self.index.is_wiki_page(path) && !self.index.is_wiki_reserved_note(path)
    }

    /// The card summary a note shows, on one line (every run of whitespace
    /// as one space). It is the summary of the note's current card file. A
    /// stale card counts as no card, so the agent writes a new one. A wiki
    /// page has no card file: its card is its frontmatter, so it shows its
    /// `description` property. Any other note shows `None`, even with a
    /// `description`. A read that fails counts as no card, so a caller falls
    /// back to the note's own text.
    pub async fn card_summary(&self, path: &VaultPath) -> Option<String> {
        match self.card_status(path).await {
            Ok(CardStatus::Current(card)) => return Some(one_line(&card.card.summary)),
            Ok(_) => {}
            Err(e) => log::debug!("card of {path} unreadable: {e}"),
        }
        if !self.index.is_wiki_page(path) {
            return None;
        }
        let Ok(Some(Some(summary))) = self.get_property(path, PROP_DESCRIPTION).await else {
            return None;
        };
        let summary = one_line(&summary.to_string());
        (!summary.is_empty()).then_some(summary)
    }
}

/// `text` on one line, every run of whitespace as one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
