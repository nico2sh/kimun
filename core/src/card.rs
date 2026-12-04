//! Cards: a short description of one note, written by a language model.
//!
//! A card holds a summary, keywords, questions the note answers, the
//! entities it names, a note type, dates and a language. Its keywords and
//! questions add words that the note itself does not use, so a ranked search
//! finds the note by meaning. Each card is one JSON file,
//! `.kimun/cards/<note path>.json`, so it syncs with the vault. A wiki page
//! carries its card in its frontmatter instead.
//!
//! This module holds the types and the checks a card must pass. The files
//! are read and written in [`crate::nfs::cards`]; the vault operations are in
//! `vault_cards`.

use std::ops::RangeInclusive;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::FSError;
use crate::nfs::VaultPath;
use crate::note::PropertyValue;

/// The version of the prompt that writes cards. Stamped into every card file,
/// so cards from an older prompt can be found and written again.
pub const CARD_PROMPT_VERSION: u32 = 1;

/// A summary has at most this many words.
const SUMMARY_MAX_WORDS: usize = 60;
/// How many keywords a card has.
const KEYWORDS: RangeInclusive<usize> = 8..=20;
/// How many questions a card has.
const QUESTIONS: RangeInclusive<usize> = 3..=6;
/// A note with fewer words than this may have fewer keywords and questions:
/// at least one of each.
const SHORT_NOTE_WORDS: usize = 50;

/// What kind of note a card describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteType {
    Meeting,
    Decision,
    Idea,
    Reference,
    Howto,
    Reflection,
    Log,
    Plan,
    Todo,
    Research,
    Other,
}

/// What kind of thing an entity is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntityKind {
    Person,
    Project,
    Organization,
    Technology,
    Place,
    Other,
}

/// A named thing that a note mentions. The JSON key of `kind` is `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entity {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: EntityKind,
}

/// The description of one note, as the model writes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub summary: String,
    pub keywords: Vec<String>,
    pub questions: Vec<String>,
    pub entities: Vec<Entity>,
    pub note_type: NoteType,
    pub dates: Vec<NaiveDate>,
    pub language: String,
}

/// Who wrote a card. The app adds the other stamp fields itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardStamp {
    pub model: String,
    pub generated_by: String,
}

/// One card file: the card and the stamp that says what it describes and who
/// wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardFile {
    /// The note the card describes.
    pub source_path: VaultPath,
    /// The note's content hash when the card was written, as 16 lowercase
    /// hex digits (see [`NoteVault::note_source_hash`](crate::NoteVault::note_source_hash)).
    pub source_hash: String,
    pub prompt_version: u32,
    pub model: String,
    pub generated_at: DateTime<Utc>,
    pub generated_by: String,
    pub card: Card,
}

/// Whether a note has a usable card, as [`NoteVault::card_status`](crate::NoteVault::card_status) reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardStatus {
    /// No card file, or the note it describes does not exist.
    None,
    /// The card was written for the note's current text.
    Current(CardFile),
    /// The note changed after the card was written.
    Stale(CardFile),
}

/// Why [`NoteVault::write_card`](crate::NoteVault::write_card) refused a card.
#[derive(Debug, Error)]
pub enum CardError {
    /// The note changed after the caller read it. Nothing was written.
    #[error(
        "The note changed after it was read. Read it again and write the card from the new text."
    )]
    Stale,
    /// The card does not fit the schema, or the note cannot have a card file.
    #[error("{0}")]
    Invalid(String),
    /// No note exists at the path.
    #[error("There is no note at this path.")]
    NoSuchNote,
    /// Card writing is switched off in `.kimun/retrieval.toml`.
    #[error("Card writing is off: .kimun/retrieval.toml sets write_cards = false.")]
    Disabled,
    /// A file could not be read or written.
    #[error(transparent)]
    Io(#[from] FSError),
}

/// The content hash of a note text as [`CardFile::source_hash`] spells it:
/// [`NoteContentData::hash`](crate::note::NoteContentData) as 16 lowercase
/// hex digits. It depends on the text only.
pub(crate) fn source_hash_of(text: &str) -> String {
    format_source_hash(crate::nfs::hash_text(text))
}

/// A content hash as 16 lowercase hex digits.
pub(crate) fn format_source_hash(hash: u64) -> String {
    format!("{hash:016x}")
}

fn word_count(text: &str) -> usize {
    text.split_whitespace().count()
}

fn check_count(what: &str, count: usize, range: &RangeInclusive<usize>) -> Result<(), String> {
    if range.contains(&count) {
        Ok(())
    } else {
        Err(format!(
            "A card has {} to {} {what}; this one has {count}.",
            range.start(),
            range.end()
        ))
    }
}

impl Card {
    /// Checks the card against the schema and returns it with its keywords
    /// lowercased, trimmed and deduplicated. `note_words` is the word count
    /// of the note: a note under 50 words may have fewer keywords and
    /// questions. The error says what is wrong.
    pub(crate) fn validated(mut self, note_words: usize) -> Result<Self, String> {
        let summary_words = word_count(&self.summary);
        if summary_words == 0 {
            return Err("The summary is empty.".to_string());
        }
        if summary_words > SUMMARY_MAX_WORDS {
            return Err(format!(
                "The summary has {summary_words} words; the limit is {SUMMARY_MAX_WORDS}."
            ));
        }
        let mut keywords: Vec<String> = Vec::with_capacity(self.keywords.len());
        for keyword in &self.keywords {
            let keyword = keyword.trim().to_lowercase();
            if !keyword.is_empty() && !keywords.contains(&keyword) {
                keywords.push(keyword);
            }
        }
        self.keywords = keywords;
        self.questions.retain(|q| !q.trim().is_empty());
        let (keyword_range, question_range) = if note_words < SHORT_NOTE_WORDS {
            (1..=*KEYWORDS.end(), 1..=*QUESTIONS.end())
        } else {
            (KEYWORDS, QUESTIONS)
        };
        check_count("keywords", self.keywords.len(), &keyword_range)?;
        check_count("questions", self.questions.len(), &question_range)?;
        Ok(self)
    }

    /// The card read from a wiki page's frontmatter, when the page has a
    /// `description`, `keywords`, `questions` or `entities` property. A list or
    /// a text value works for each list field. Entities from frontmatter have
    /// no kind, so they are [`EntityKind::Other`].
    pub(crate) fn from_frontmatter<'a>(
        properties: impl Iterator<Item = (&'a str, &'a PropertyValue)>,
    ) -> Option<Self> {
        fn items(value: &PropertyValue) -> Vec<String> {
            match value {
                PropertyValue::List(items) => items.clone(),
                other => vec![other.to_string()],
            }
        }
        let mut card = Card {
            summary: String::new(),
            keywords: Vec::new(),
            questions: Vec::new(),
            entities: Vec::new(),
            note_type: NoteType::Other,
            dates: Vec::new(),
            language: String::new(),
        };
        let mut found = false;
        for (key, value) in properties {
            let key = key.to_lowercase();
            match key.as_str() {
                "description" => card.summary = value.to_string(),
                "keywords" => card.keywords = items(value),
                "questions" => card.questions = items(value),
                "entities" => {
                    card.entities = items(value)
                        .into_iter()
                        .map(|name| Entity {
                            name,
                            kind: EntityKind::Other,
                        })
                        .collect()
                }
                _ => continue,
            }
            found = true;
        }
        found.then_some(card)
    }

    /// The text the index stores for the card: the summary, then one
    /// question per line.
    pub(crate) fn index_text(&self) -> String {
        std::iter::once(self.summary.as_str())
            .chain(self.questions.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The keywords the index stores for the card, space-separated.
    pub(crate) fn index_keywords(&self) -> String {
        self.keywords.join(" ")
    }

    /// The card words the index also stores on every section of the note:
    /// the keywords, then the questions. A query term found here and a term
    /// found in the note's text then match the same row. The summary is left
    /// out to keep the index small.
    pub(crate) fn section_keywords(&self) -> String {
        std::iter::once(self.index_keywords())
            .chain(self.questions.iter().cloned())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(keywords: usize, questions: usize) -> Card {
        Card {
            summary: "A short summary.".to_string(),
            keywords: (0..keywords).map(|i| format!("k{i}")).collect(),
            questions: (0..questions).map(|i| format!("q{i}?")).collect(),
            entities: vec![],
            note_type: NoteType::Other,
            dates: vec![],
            language: "en".to_string(),
        }
    }

    #[test]
    fn keywords_are_lowercased_and_deduplicated_before_counting() {
        let mut c = card(8, 3);
        c.keywords.push(" K0 ".to_string());
        let c = c.validated(100).unwrap();
        assert_eq!(c.keywords.len(), 8);
        let mut c = card(7, 3);
        c.keywords.push("K0".to_string());
        assert!(c.validated(100).is_err());
    }

    #[test]
    fn counts_are_checked() {
        assert!(card(8, 3).validated(100).is_ok());
        assert!(card(20, 6).validated(100).is_ok());
        assert!(card(21, 3).validated(100).is_err());
        assert!(card(8, 7).validated(100).is_err());
        assert!(card(8, 2).validated(100).is_err());
    }

    #[test]
    fn a_short_note_allows_fewer_keywords_and_questions() {
        assert!(card(2, 1).validated(10).is_ok());
        assert!(card(0, 1).validated(10).is_err());
        assert!(card(21, 1).validated(10).is_err());
    }

    #[test]
    fn summary_must_have_one_to_sixty_words() {
        let mut c = card(8, 3);
        c.summary = "  ".to_string();
        assert!(c.validated(100).is_err());
        let mut c = card(8, 3);
        c.summary = vec!["word"; 60].join(" ");
        assert!(c.validated(100).is_ok());
    }

    #[test]
    fn json_uses_lowercase_enums_and_type_for_entity_kind() {
        let mut c = card(1, 1);
        c.note_type = NoteType::Meeting;
        c.entities = vec![Entity {
            name: "Ana".to_string(),
            kind: EntityKind::Person,
        }];
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(json["note_type"], "meeting");
        assert_eq!(json["entities"][0]["type"], "person");
        assert_eq!(serde_json::from_value::<Card>(json).unwrap(), c);
    }

    #[test]
    fn frontmatter_card_needs_one_card_key() {
        let summary = PropertyValue::Text("About queues.".to_string());
        let keywords = PropertyValue::List(vec!["backpressure".to_string()]);
        let title = PropertyValue::Text("x".to_string());
        let c = Card::from_frontmatter(
            [
                ("Description", &summary),
                ("keywords", &keywords),
                ("title", &title),
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(c.summary, "About queues.");
        assert_eq!(c.keywords, vec!["backpressure"]);
        assert!(Card::from_frontmatter([("title", &title)].into_iter()).is_none());
    }

    #[test]
    fn wiki_card_reads_description() {
        let description = PropertyValue::Text("About queues.".to_string());
        let old = PropertyValue::Text("Old.".to_string());
        let c = Card::from_frontmatter([("description", &description)].into_iter()).unwrap();
        assert_eq!(c.summary, "About queues.");
        assert!(Card::from_frontmatter([("summary", &old)].into_iter()).is_none());
    }

    #[test]
    fn source_hash_is_sixteen_lowercase_hex_digits() {
        let h = source_hash_of("text");
        assert_eq!(h.len(), 16);
        assert!(h
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_eq!(format_source_hash(1), "0000000000000001");
    }
}
