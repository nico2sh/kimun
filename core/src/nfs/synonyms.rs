//! Search synonyms: words a vault treats as equal, persisted in
//! `.kimun/synonyms.toml` so they travel with the notes.
//!
//! The file is a TOML table. Each key is a word and each value is a synonym
//! or a list of synonyms:
//!
//! ```toml
//! backpressure = ["throttling", "flow control", "contrapresión"]
//! ```
//!
//! A synonym works in both directions: a search for `throttling` also finds
//! `backpressure` and `flow control`. All filesystem access lives here per the
//! project rule that fs ops belong in `nfs`.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::blocking_work::run_io;
use crate::error::FSError;
use crate::note::diacritics::remove_diacritics;
use crate::system::SystemPath;

/// Name of the file, relative to the workspace root. Used in error messages.
const SYNONYMS_FILE: &str = ".kimun/synonyms.toml";

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

/// Groups of words that mean the same thing for search.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Synonyms {
    /// Each group is a head word followed by its synonyms, as written.
    groups: Vec<Vec<String>>,
}

/// Lowercase and accent-folded form, the way terms are compared.
fn fold(word: &str) -> String {
    remove_diacritics(word.trim()).to_lowercase()
}

impl Synonyms {
    /// Parses the body of a synonyms file.
    pub fn from_toml(body: &str) -> Result<Self, FSError> {
        let table: BTreeMap<String, OneOrMany> =
            toml::from_str(body).map_err(|e| FSError::InvalidSearchFile {
                file: SYNONYMS_FILE,
                message: e.to_string(),
            })?;
        let groups = table
            .into_iter()
            .map(|(head, value)| {
                let values = match value {
                    OneOrMany::One(s) => vec![s],
                    OneOrMany::Many(v) => v,
                };
                std::iter::once(head)
                    .chain(values)
                    .map(|w| w.trim().to_string())
                    .filter(|w| !w.is_empty())
                    .collect::<Vec<_>>()
            })
            .collect();
        Ok(Self { groups })
    }

    /// The term first, then every word that shares a group with it (the head
    /// word, then the siblings), each once. Matching ignores case and
    /// accents. A term in no group expands to itself.
    pub fn expand(&self, term: &str) -> Vec<String> {
        let key = fold(term);
        let mut seen = vec![key.clone()];
        let mut out = vec![term.to_string()];
        for group in self
            .groups
            .iter()
            .filter(|g| g.iter().any(|w| fold(w) == key))
        {
            for word in group {
                let folded = fold(word);
                if !seen.contains(&folded) {
                    seen.push(folded);
                    out.push(word.clone());
                }
            }
        }
        out
    }
}

fn synonyms_path(workspace_path: &SystemPath) -> std::path::PathBuf {
    workspace_path
        .as_path()
        .join(".kimun")
        .join("synonyms.toml")
}

/// Reads the vault's synonyms. A missing file gives empty synonyms. A file
/// that does not parse gives [`FSError::InvalidSearchFile`] naming the file.
pub async fn read_synonyms(workspace_path: &SystemPath) -> Result<Synonyms, FSError> {
    let path = synonyms_path(workspace_path);
    run_io("synonyms read", move || {
        match std::fs::read_to_string(path) {
            Ok(body) => Synonyms::from_toml(&body),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Synonyms::default()),
            Err(e) => Err(FSError::ReadFileError(e)),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synonym_expands_both_ways() {
        let s = Synonyms::from_toml(r#"backpressure = ["throttling", "flow control"]"#).unwrap();
        assert_eq!(
            s.expand("throttling"),
            vec!["throttling", "backpressure", "flow control"]
        );
        assert_eq!(
            s.expand("backpressure"),
            vec!["backpressure", "throttling", "flow control"]
        );
    }

    #[test]
    fn matching_ignores_case_and_accents() {
        let s = Synonyms::from_toml(r#"backpressure = "contrapresión""#).unwrap();
        assert_eq!(
            s.expand("Contrapresion"),
            vec!["Contrapresion", "backpressure"]
        );
    }

    #[test]
    fn unknown_term_expands_to_itself() {
        let s = Synonyms::from_toml(r#"a = ["b"]"#).unwrap();
        assert_eq!(s.expand("zzz"), vec!["zzz"]);
        assert_eq!(Synonyms::default().expand("zzz"), vec!["zzz"]);
    }

    #[test]
    fn parse_error_names_the_file() {
        let err = Synonyms::from_toml("a = [1, 2]").unwrap_err();
        assert!(err.to_string().contains(".kimun/synonyms.toml"), "{err}");
        let message = crate::error::VaultError::FSError(err)
            .user_message()
            .expect("a message the user can act on");
        assert!(message.contains(".kimun/synonyms.toml"), "{message}");
        assert!(!message.contains('\n'), "one line: {message}");
    }
}
