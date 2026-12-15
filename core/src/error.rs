use thiserror::Error;

use crate::nfs::VaultPath;
use crate::system::SystemError;

/// Top-level error returned at the public API edge of a vault.
///
/// Wraps the lower-level [`FSError`] (filesystem boundary) and [`DBError`]
/// (index boundary) and adds the higher-level conditions that only make sense
/// in terms of vault operations, such as note/directory collisions and
/// in-note text replacement failures.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum VaultError {
    /// The requested vault path does not exist (e.g. opening a vault rooted at
    /// a missing location).
    #[error("Path {path} doesn't exist")]
    VaultPathNotFound {
        /// The path that was expected to exist.
        path: String,
    },
    /// A path that was required to be a directory points to something else.
    #[error("Path {path} is not a directory")]
    PathIsNotDirectory {
        /// The path that is not a directory.
        path: VaultPath,
    },
    /// An index/database operation failed; see the wrapped [`DBError`].
    #[error("DB Error: {0}")]
    DBError(#[from] DBError),
    /// A filesystem operation failed; see the wrapped [`FSError`].
    #[error("File System Error: {0}")]
    FSError(#[from] FSError),
    /// Creating a note failed because one already exists at the target path.
    #[error("Note already exists at: {path}")]
    NoteExists {
        /// The path where the note already exists.
        path: VaultPath,
    },
    /// Creating a directory failed because one already exists at the target
    /// path.
    #[error("Directory already exists at: {path}")]
    DirectoryExists {
        /// The path where the directory already exists.
        path: VaultPath,
    },
    /// A text replacement found no occurrence of the search text in the note.
    #[error("Text to replace not found in note: {path}")]
    ReplaceTextNotFound {
        /// The note in which the text was not found.
        path: VaultPath,
    },
    /// A whole-page rewrite was refused: the body was edited by hand after
    /// the last automated action.
    #[error("{path} was edited by hand. Revise it in small steps instead of rewriting it.")]
    HandEditedPage {
        /// The page that was edited by hand.
        path: VaultPath,
    },
    /// A text replacement matched more than once but was asked to replace a
    /// single occurrence.
    #[error("Text to replace is not unique in note: {path}; replace every occurrence to proceed")]
    ReplaceTextNotUnique {
        /// The note in which the text matched multiple times.
        path: VaultPath,
    },
    /// An overwrite or a delete carried the hash of the text the caller
    /// read, and the note no longer has that text: it changed since. Nothing
    /// was written.
    #[error("{path} changed after it was read. Read it again before you change it.")]
    NoteChanged {
        /// The note that changed.
        path: VaultPath,
    },
    /// A checked save found no note at the path: it was deleted or moved after
    /// the caller read it. Nothing was written.
    #[error("{path} was deleted or moved after it was read.")]
    NoteGone {
        /// The note that is gone.
        path: VaultPath,
    },
    /// A task toggle found no task on the line the caller saw: the note
    /// changed since the caller read it. Nothing was written.
    #[error("The task has changed in note: {path}")]
    TaskChanged {
        /// The note whose task was not found.
        path: VaultPath,
    },
    /// A user-supplied regular expression failed to compile.
    #[error("Invalid regular expression '{pattern}': {message}")]
    InvalidRegex {
        /// The pattern that failed to compile.
        pattern: String,
        /// The compiler's explanation of the failure.
        message: String,
    },
    /// A property write was given an unusable key (empty, multi-line) or value
    /// (a non-finite number).
    #[error("Invalid property '{key}': {message}")]
    InvalidProperty {
        /// The key as supplied.
        key: String,
        /// Why it was rejected.
        message: String,
    },
    /// A dated search was given a range or a date source it cannot use.
    #[error("{message}")]
    InvalidDateFilter {
        /// What is wrong and, for an unknown source, which sources exist.
        message: String,
    },
    /// A call was given input it cannot use, such as too many queries.
    #[error("{0}")]
    InvalidInput(String),
    /// `.kimun/wiki.toml` does not parse or breaks a declaration rule.
    #[error("{message}")]
    InvalidWikiDeclaration {
        /// What is wrong. Names `.kimun/wiki.toml`.
        message: String,
    },
    /// A wiki command ran in a vault that has no `.kimun/wiki.toml`.
    #[error("This vault has no wiki declaration. Run kimun wiki init.")]
    WikiNotDeclared,
    /// An automated edit tried to change an existing entry in the sources
    /// folder that the wiki declaration protects. Nothing was changed.
    #[error(
        "{path} is in the sources folder that .kimun/wiki.toml protects. Automated edits cannot change it."
    )]
    SourceProtected {
        /// The refused entry, or the note whose links a rename would rewrite.
        path: VaultPath,
    },
    /// A note rename would rewrite a link inside a protected source. Nothing
    /// was changed.
    #[error(
        "Renaming {page} would rewrite a link in {linking_note}. That note is in the sources folder that .kimun/wiki.toml protects. Automated edits cannot change it."
    )]
    SourceProtectedByLink {
        /// The note the rename was asked for.
        page: VaultPath,
        /// The protected source that links to it.
        linking_note: VaultPath,
    },
    /// An automated edit tried to change a folder that holds the protected
    /// sources folder. Nothing was changed.
    #[error(
        "{folder} holds the sources folder that .kimun/wiki.toml protects. Automated edits cannot change it."
    )]
    SourceProtectedFolder {
        /// The refused folder.
        folder: VaultPath,
    },
    /// A vault scan found paths that collide once compared case-insensitively.
    #[error("Case-sensitivity conflicts detected in vault:\n{}", conflicts.join("\n"))]
    CaseConflict {
        /// Human-readable descriptions of each detected conflict.
        conflicts: Vec<String>,
    },
    /// A spawned background task panicked or was cancelled before completing.
    #[error("Background task failed: {0}")]
    TaskJoin(String),
}

impl VaultError {
    /// `true` when the failure means the requested note/path was not found.
    pub fn is_not_found(&self) -> bool {
        match self {
            VaultError::VaultPathNotFound { .. } => true,
            VaultError::FSError(e) => e.is_not_found(),
            _ => false,
        }
    }

    /// `true` when the failure is the caller's fault and actionable rather than
    /// an internal failure. Equivalent to `user_message().is_some()`.
    pub fn is_user_error(&self) -> bool {
        self.user_message().is_some()
    }

    /// The message to show a human or an LLM when this error is the caller's
    /// fault — a missing or already-existing note/directory, an absent or
    /// non-unique replacement target, an invalid regex or path — or `None` for
    /// an internal failure (DB, raw I/O, decoding, a panicked task).
    ///
    /// The single source of truth for user-facing error wording: the CLI prints
    /// it (clean message, distinct exit code) and the MCP server returns it as a
    /// tool error the model can react to, so both surfaces read identically.
    /// LLM skills consume these strings, so keep them clear and stable. The
    /// exhaustive match makes the classification compiler-enforced when a
    /// variant is added.
    pub fn user_message(&self) -> Option<String> {
        match self {
            VaultError::VaultPathNotFound { path } => Some(format!("Note not found: {path}")),
            VaultError::FSError(FSError::VaultPathNotFound { path }) => {
                Some(format!("Note not found: {path}"))
            }
            VaultError::FSError(FSError::NoFileOrDirectoryFound { path }) => {
                Some(format!("Note not found: {path}"))
            }
            VaultError::NoteExists { path } => Some(format!("Note already exists: {path}")),
            VaultError::DirectoryExists { path } => {
                Some(format!("Directory already exists: {path}"))
            }
            VaultError::FSError(FSError::AlreadyExists { path }) => {
                Some(format!("Already exists: {path}"))
            }
            VaultError::FSError(FSError::InvalidPath { path, message }) => {
                Some(format!("Invalid path '{path}': {message}"))
            }
            VaultError::FSError(FSError::InvalidFrontmatter { path, message }) => Some(format!(
                "Could not parse existing frontmatter in '{path}': {message}"
            )),
            VaultError::PathIsNotDirectory { path } => Some(format!("Not a directory: {path}")),
            // Every search fails until the file is fixed: say which file, and
            // the parser's first line (the rest is a code excerpt).
            VaultError::FSError(FSError::InvalidSearchFile { file, message }) => Some(format!(
                "Search is off: {file} has an error ({}). Fix the file or remove it.",
                message.lines().next().unwrap_or("").trim()
            )),
            // These error Displays are already clear, single-path messages.
            VaultError::ReplaceTextNotFound { .. }
            | VaultError::ReplaceTextNotUnique { .. }
            | VaultError::HandEditedPage { .. }
            | VaultError::NoteChanged { .. }
            | VaultError::NoteGone { .. }
            | VaultError::TaskChanged { .. }
            | VaultError::InvalidRegex { .. }
            | VaultError::InvalidDateFilter { .. }
            | VaultError::InvalidInput(_)
            | VaultError::InvalidWikiDeclaration { .. }
            | VaultError::WikiNotDeclared
            | VaultError::SourceProtected { .. }
            | VaultError::SourceProtectedByLink { .. }
            | VaultError::SourceProtectedFolder { .. }
            | VaultError::InvalidProperty { .. } => Some(self.to_string()),
            // The user can act on this one: update the app.
            VaultError::DBError(e @ DBError::IndexNewer { .. }) => Some(e.to_string()),
            // Internal failures — no actionable user message.
            VaultError::DBError(_)
            | VaultError::CaseConflict { .. }
            | VaultError::TaskJoin(_)
            | VaultError::FSError(FSError::ReadFileError(_))
            | VaultError::FSError(FSError::EncodingError(_))
            | VaultError::FSError(FSError::SerializationError(_))
            | VaultError::FSError(FSError::System(_)) => None,
        }
    }
}

/// Error at the filesystem boundary, raised by the `nfs` module.
///
/// Covers raw I/O failures, path validation, and on-disk note/directory
/// existence conflicts. The vault layer translates these into the
/// higher-level [`VaultError`] before they reach the public API.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum FSError {
    /// An underlying `std::io` operation (read, write, create, rename) failed.
    #[error("IO Error: {0}")]
    ReadFileError(#[from] std::io::Error),
    /// File contents could not be decoded as UTF-8.
    #[error("Decoding Error: {0}")]
    EncodingError(#[from] std::string::FromUtf8Error),
    /// No file or directory exists at the expected location.
    #[error("No File or Directory found at {path}")]
    NoFileOrDirectoryFound {
        /// The path that could not be found.
        path: String,
    },
    /// A path failed validation for use as a vault note or directory path.
    #[error("Invalid path {path}, {message}")]
    InvalidPath {
        /// The offending path.
        path: String,
        /// Why the path was rejected.
        message: String,
    },
    /// A note's existing frontmatter block does not parse, so a property write
    /// refused to touch it rather than guess.
    #[error("Invalid frontmatter in {path}: {message}")]
    InvalidFrontmatter {
        /// The note whose frontmatter failed to parse.
        path: VaultPath,
        /// The parser's explanation.
        message: String,
    },
    /// A vault path was resolved but the corresponding entry is missing on
    /// disk.
    #[error("Path doesn't exists at: {path}")]
    VaultPathNotFound {
        /// The vault path that does not exist on disk.
        path: VaultPath,
    },
    /// An exclusive create failed because an entry already exists at the path.
    #[error("Path already exists at: {path}")]
    AlreadyExists {
        /// The path that already exists.
        path: VaultPath,
    },
    /// Reading or writing a serialized on-disk file (e.g. saved searches)
    /// failed to (de)serialize.
    #[error("Serialization error: {0}")]
    SerializationError(String),
    /// A vault settings file that every search reads (`.kimun/synonyms.toml`)
    /// does not parse. Search fails until the file is fixed or removed.
    #[error("{file} could not be read: {message}")]
    InvalidSearchFile {
        /// The file, relative to the vault root.
        file: &'static str,
        /// What the parser said.
        message: String,
    },
    /// A host-level file operation (`system`, e.g. an atomic replace) failed.
    #[error(transparent)]
    System(#[from] SystemError),
}

impl FSError {
    /// Returns `true` if this error means the target path was not found.
    pub fn is_not_found(&self) -> bool {
        matches!(
            self,
            FSError::VaultPathNotFound { .. } | FSError::NoFileOrDirectoryFound { .. }
        )
    }
}

/// Error at the index boundary, raised when interacting with the SQLite store.
///
/// Wraps SQLite failures and the index-specific conditions the vault layer
/// can encounter while caching and querying note metadata.
#[derive(Error, Debug)]
#[non_exhaustive]
pub enum DBError {
    /// An operation on the SQLite index failed. The SQLite error stays reachable as the
    /// source, boxed so that no SQLite library type appears in core's public API.
    #[error("Database Error: {0}")]
    Sqlite(#[source] Box<dyn std::error::Error + Send + Sync + 'static>),
    /// An operation was attempted after the database connection was closed.
    #[error("Error DB Connection Closed")]
    DBConnectionClosed,
    /// A query executed but its result could not be processed as expected.
    #[error("Error Querying Data: {0}")]
    QueryError(String),
    /// Reading the cached notes failed in a way that does not invalidate the
    /// index and can be tolerated by the caller.
    #[error("Error reading cached notes in the DB: {0}")]
    NonCritical(String),
    /// The index was written by a newer Kimün than this one. It is left
    /// untouched: wiping it would make the two apps rebuild it at each other.
    ///
    /// Every way into the vault opens the index first, so an explicit reindex
    /// (`kimun workspace reindex`, Preferences' reindex buttons) refuses too:
    /// the way out is to update the older app. This is deliberate. A reindex
    /// that replaced a newer index would bring the rebuild loop back. If a
    /// user is ever stuck with an app that cannot be updated, the escape is an
    /// opt-in "replace a newer index" flag on the reindex callers, not a
    /// change to this default.
    #[error(
        "This vault's index was made by a newer version of Kimün (index format {found}, this version reads {supported}). Update this app to open it."
    )]
    IndexNewer { found: String, supported: String },
    /// An index-related failure that does not fit the other variants (e.g.
    /// preparing the database directory).
    #[error("DB related error: {0}")]
    Other(String),
    /// Acquiring or managing a connection from the connection pool failed.
    #[error("Pool error: {0}")]
    PoolError(String),
}

impl DBError {
    /// Wraps a rusqlite error. Crate-private, so a rusqlite upgrade never breaks a caller of
    /// core (design/adr/0092, rule 10).
    pub(crate) fn sqlite(e: rusqlite::Error) -> Self {
        DBError::Sqlite(Box::new(e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nfs::VaultPath;

    #[test]
    fn a_sqlite_error_keeps_its_source_and_message() {
        let e = DBError::sqlite(rusqlite::Error::QueryReturnedNoRows);
        assert!(e.to_string().starts_with("Database Error: "), "got {e}");
        assert!(std::error::Error::source(&e).is_some());
    }

    #[test]
    fn a_newer_index_is_a_user_error_that_names_no_frontend_command() {
        let e = VaultError::DBError(DBError::IndexNewer {
            found: "0.20".into(),
            supported: "0.19".into(),
        });
        assert!(e.is_user_error());
        assert_eq!(
            e.user_message().as_deref(),
            Some(
                "This vault's index was made by a newer version of Kimün (index format 0.20, this version reads 0.19). Update this app to open it."
            )
        );
    }

    #[test]
    fn property_errors_have_user_messages() {
        assert_eq!(
            VaultError::FSError(FSError::InvalidFrontmatter {
                path: VaultPath::note_path_from("a"),
                message: "boom".into(),
            })
            .user_message()
            .as_deref(),
            Some("Could not parse existing frontmatter in 'a.md': boom")
        );
        assert_eq!(
            VaultError::InvalidProperty {
                key: "".into(),
                message: "key is empty".into()
            }
            .user_message()
            .as_deref(),
            Some("Invalid property '': key is empty")
        );
    }

    #[test]
    fn user_messages_are_clean_and_llm_facing() {
        // Friendly wording — no "File System Error:" wrapper — for the messages
        // CLI and MCP both surface to an LLM.
        assert_eq!(
            VaultError::FSError(FSError::VaultPathNotFound {
                path: VaultPath::note_path_from("a")
            })
            .user_message()
            .as_deref(),
            Some("Note not found: a.md")
        );
        assert_eq!(
            VaultError::NoteExists {
                path: VaultPath::note_path_from("a")
            }
            .user_message()
            .as_deref(),
            Some("Note already exists: a.md")
        );
        // Replace/regex Displays are already good single-path messages.
        assert!(VaultError::ReplaceTextNotUnique {
            path: VaultPath::note_path_from("a")
        }
        .user_message()
        .unwrap()
        .contains("not unique"));
    }

    #[test]
    fn internal_failures_have_no_user_message() {
        assert!(VaultError::DBError(DBError::DBConnectionClosed)
            .user_message()
            .is_none());
        assert!(VaultError::TaskJoin("boom".into()).user_message().is_none());
        assert!(VaultError::FSError(FSError::EncodingError(
            String::from_utf8(vec![0xff]).unwrap_err()
        ))
        .user_message()
        .is_none());
        // is_user_error is the bool view of user_message.
        assert!(VaultError::NoteExists {
            path: VaultPath::note_path_from("a")
        }
        .is_user_error());
        assert!(!VaultError::DBError(DBError::DBConnectionClosed).is_user_error());
    }

    #[test]
    fn not_found_recognized_through_the_fs_layer() {
        assert!(VaultError::FSError(FSError::VaultPathNotFound {
            path: VaultPath::note_path_from("a")
        })
        .is_not_found());
        assert!(
            VaultError::FSError(FSError::NoFileOrDirectoryFound { path: "a".into() })
                .is_not_found()
        );
        assert!(!VaultError::NoteExists {
            path: VaultPath::note_path_from("a")
        }
        .is_not_found());
    }
}
