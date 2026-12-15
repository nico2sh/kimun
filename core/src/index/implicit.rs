//! The implicit properties a note gets from where it sits in the vault:
//! `date` for a journal entry and `kind` (`journal`, `wiki` or `free`).

use rusqlite::{params, OptionalExtension, Transaction};

use super::{execute_cached, query_rows, NoteIndex, PropertyRow};
use crate::error::DBError;
use crate::nfs::VaultPath;
use crate::note::properties::PropertySet;
use crate::note::PropertyValue;
use crate::WikiDeclaration;

/// The vault layout that gives a note its implicit properties: `date` for a
/// journal entry, and `kind` (`journal`, `wiki` or `free`). The index stores
/// a fingerprint of it, so a changed layout rebuilds the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImplicitProps {
    pub(crate) journal: VaultPath,
    /// The valid wiki declaration, if the vault has one. It decides which
    /// notes are wiki pages.
    pub(crate) wiki: Option<WikiDeclaration>,
}

impl ImplicitProps {
    /// Whether the note is a wiki page, by the one rule of
    /// [`WikiDeclaration::is_page`]. A wiki page carries its card in its frontmatter,
    /// so the index ignores a card file for it. A note under the sources
    /// folder, the declared log and schema notes, and a generated `index` or
    /// `log` note are not wiki pages.
    pub(crate) fn is_wiki_page(&self, note_path: &VaultPath) -> bool {
        self.wiki.as_ref().is_some_and(|d| d.is_page(note_path))
    }

    /// Whether the note is an `index` or `log` note under the declared wiki
    /// folder, outside its sources folder. Such a note is not a wiki page
    /// and takes no card.
    pub(crate) fn is_wiki_reserved_note(&self, note_path: &VaultPath) -> bool {
        self.wiki
            .as_ref()
            .is_some_and(|d| d.is_reserved_wiki_note(note_path))
    }

    /// The day of a journal entry: a `YYYY-MM-DD` note directly under the
    /// journal folder.
    pub(crate) fn journal_date(&self, note_path: &VaultPath) -> Option<chrono::NaiveDate> {
        crate::dates::journal_date_in(&self.journal, note_path)
    }

    /// `wiki` for a wiki page, else `journal` for a journal entry, else
    /// `free`.
    fn kind(&self, note_path: &VaultPath) -> &'static str {
        if self.is_wiki_page(note_path) {
            "wiki"
        } else if self.journal_date(note_path).is_some() {
            "journal"
        } else {
            "free"
        }
    }

    /// The layout as one string. `\x1f` cannot appear in a vault path. A
    /// vault without a wiki gives the text it gave before the log and schema
    /// notes counted, so its index is not rebuilt for them.
    pub(super) fn fingerprint(&self) -> String {
        let Some(d) = &self.wiki else {
            return format!("{}\x1f\x1f", self.journal);
        };
        format!(
            "{}\x1f{}\x1f{}\x1f{}\x1f{}",
            self.journal,
            d.wiki_path(),
            d.sources_path(),
            d.log_path(),
            d.schema_path()
        )
    }

    /// The value the layout gives `key` to a note at `note_path`, if any.
    fn value_of(&self, note_path: &VaultPath, key: ImplicitKey) -> Option<PropertyValue> {
        match key {
            ImplicitKey::Date => self.journal_date(note_path).map(PropertyValue::Date),
            ImplicitKey::Kind => Some(PropertyValue::Text(self.kind(note_path).to_string())),
        }
    }

    /// Adds `date` and `kind` to `properties`, unless the note's frontmatter
    /// has the key already. They are typed as frontmatter values are.
    pub(super) fn add_to(&self, note_path: &VaultPath, properties: &mut PropertySet) {
        for key in ImplicitKey::ALL {
            if let Some(value) = self.value_of(note_path, key) {
                properties.add_implicit(key.as_str(), value);
            }
        }
    }
}

/// A property the vault layout gives a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImplicitKey {
    /// The day of a journal entry.
    Date,
    /// `journal`, `wiki` or `free`.
    Kind,
}

impl ImplicitKey {
    /// Every implicit key, in the order they are added.
    const ALL: [ImplicitKey; 2] = [ImplicitKey::Date, ImplicitKey::Kind];

    /// The property key, as frontmatter writes it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ImplicitKey::Date => "date",
            ImplicitKey::Kind => "kind",
        }
    }
}

/// After a move, gives the note now at `to` the implicit values its new path
/// earns. A key is rewritten only when the layout gives it another value, and
/// only when the stored rows are what the layout gave the old path `from`:
/// anything else came from frontmatter and stays. (A frontmatter value that
/// equals the old implicit one cannot be told apart and is rewritten too.)
pub(super) fn rederive_implicit(
    tx: &Transaction<'_>,
    implicit: &ImplicitProps,
    from: &VaultPath,
    to: &VaultPath,
) -> Result<(), DBError> {
    let path = to.to_string();
    for key in ImplicitKey::ALL {
        let old = implicit.value_of(from, key);
        let new = implicit.value_of(to, key);
        if old == new {
            continue;
        }
        let key = key.as_str();
        let has_key: Option<String> = tx
            .prepare_cached("SELECT key FROM property_keys WHERE path = ? AND key = ?")
            .and_then(|mut stmt| {
                stmt.query_row(params![path, key], |row| row.get(0))
                    .optional()
            })
            .map_err(DBError::sqlite)?;
        let ours = match &old {
            None => has_key.is_none(),
            Some(value) => {
                let expected = PropertyRow::rows(0, key.to_string(), value.clone());
                let rows: Vec<(i64, String, String, Option<f64>)> = query_rows(
                    tx,
                    "SELECT list_index, value_type, value_text, value_num FROM properties \
                     WHERE path = ? AND key = ? ORDER BY list_index",
                    params![path, key],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?;
                rows.len() == expected.len()
                    && rows.into_iter().zip(&expected).all(|(row, e)| {
                        PropertyRow::stored(row).is_some_and(|stored| stored.matches(e))
                    })
            }
        };
        if !ours {
            continue;
        }
        execute_cached(
            tx,
            "DELETE FROM properties WHERE path = ? AND key = ?",
            params![path, key],
        )?;
        execute_cached(
            tx,
            "DELETE FROM property_keys WHERE path = ? AND key = ?",
            params![path, key],
        )?;
        if let Some(value) = new {
            execute_cached(
                tx,
                "INSERT INTO property_keys (path, key, value_type) VALUES (?, ?, ?)",
                params![path, key, value.kind().as_str()],
            )?;
            for row in PropertyRow::rows(0, key.to_string(), value) {
                execute_cached(
                    tx,
                    "INSERT INTO properties (path, key, list_index, value_type, value_text, \
                     value_num) VALUES (?, ?, ?, ?, ?, ?)",
                    params![
                        path,
                        row.key,
                        row.list_index,
                        row.value_type,
                        row.value_text,
                        row.value_num
                    ],
                )?;
            }
        }
    }
    Ok(())
}

impl NoteIndex {
    /// Whether any note has a `date` of its own: a stored `date` row that is
    /// not the journal date the layout gives that note's path. Rows are not
    /// marked as implicit, so a frontmatter `date` equal to the journal date
    /// of its own note cannot be told apart and counts as implicit.
    pub(crate) async fn has_explicit_date(&self) -> Result<bool, DBError> {
        let rows: Vec<(String, i64, String, String, Option<f64>)> = self
            .pool
            .read(|conn| {
                query_rows(
                    conn,
                    "SELECT path, list_index, value_type, value_text, value_num FROM properties \
                     WHERE key = ? ORDER BY path, list_index",
                    [ImplicitKey::Date.as_str()],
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
            })
            .await?;
        let date = ImplicitKey::Date;
        for (path, list_index, value_type, value_text, value_num) in rows {
            let expected = self
                .implicit
                .value_of(&VaultPath::new(&path), date)
                .map(|v| PropertyRow::rows(0, date.as_str().to_string(), v));
            let stored = PropertyRow::stored((list_index, value_type, value_text, value_num));
            let is_implicit = matches!((&expected, &stored), (Some(e), Some(s)) if e.len() == 1
                && s.matches(&e[0]));
            if !is_implicit {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
