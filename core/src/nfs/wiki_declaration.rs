//! The wiki declaration: `.kimun/wiki.toml`, the strict file that turns a
//! vault into a wiki. All filesystem access lives here per the project rule
//! that fs ops belong in `nfs`.

use serde::{Deserialize, Serialize};

use crate::blocking_work::run_io;
use crate::error::FSError;
use crate::nfs::VaultPath;
use crate::system::{self, SystemPath};

/// The declaration file as users read it in messages: its path from the
/// vault root. Messages that name the file use this text.
pub const WIKI_DECLARATION_LABEL: &str = ".kimun/wiki.toml";

/// The wiki declaration. Paths are strings, as written in the file. Use the
/// `*_path` methods to get `VaultPath` values. They resolve `.` and `..`, and
/// a relative path counts from the vault root. Unknown keys are an error, so
/// a typo never silently turns a rule off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WikiDeclaration {
    /// Folder of raw source notes.
    pub sources: String,
    /// Folder of wiki notes.
    pub wiki: String,
    /// The log note.
    pub log: String,
    /// The schema note.
    pub schema: String,
    /// Properties every wiki note must carry.
    pub required_properties: Vec<String>,
}

/// A path that `.kimun/wiki.toml` declares. The variants sort in the order
/// the declaration lists them: sources, wiki, log, schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WikiDeclarationKey {
    /// The sources folder.
    Sources,
    /// The wiki folder.
    Wiki,
    /// The log note.
    Log,
    /// The schema note.
    Schema,
}

impl WikiDeclarationKey {
    /// The key as `.kimun/wiki.toml` spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sources => "sources",
            Self::Wiki => "wiki",
            Self::Log => "log",
            Self::Schema => "schema",
        }
    }
}

impl std::fmt::Display for WikiDeclarationKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One declared path that a rename changed in `.kimun/wiki.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclarationChange {
    /// The key that changed.
    pub key: WikiDeclarationKey,
    /// Its new path. Its text is what the file now holds.
    pub path: VaultPath,
}

/// The names of the properties a wiki page can carry with its own text.
/// Every other file refers to these, so a name is spelled once.
pub(crate) const PROP_TYPE: &str = "type";
pub(crate) const PROP_TITLE: &str = "title";
pub(crate) const PROP_DESCRIPTION: &str = "description";
pub(crate) const PROP_GENERATED: &str = "generated";
pub(crate) const PROP_SOURCES: &str = "sources";

/// The frontmatter key of the root index note that names the OKF version.
pub(crate) const PROP_OKF_VERSION: &str = "okf_version";

/// File name of an index note, without extension.
pub(crate) const INDEX_NOTE: &str = "index";
/// File name of a log note, without extension.
pub(crate) const LOG_NOTE: &str = "log";

/// True when the note is an `index` or a `log` note. They are not pages.
pub(crate) fn is_reserved_note(path: &VaultPath) -> bool {
    if !path.is_note() {
        return false;
    }
    let name = path.get_clean_name().to_lowercase();
    name == INDEX_NOTE || name == LOG_NOTE
}

/// The properties a new wiki requires on every page, in order.
pub(crate) const DEFAULT_REQUIRED_PROPERTIES: [&str; 4] =
    [PROP_TYPE, PROP_DESCRIPTION, PROP_SOURCES, PROP_GENERATED];

impl WikiDeclaration {
    /// Whether `path` is a page of the wiki this declares: a note under the
    /// wiki folder that is not the declared log or schema note, not under the
    /// sources folder, and not an `index` or `log` note. It reads the
    /// declaration, not the index, so it also holds for a wiki declared after
    /// the vault was opened.
    pub(crate) fn is_page(&self, path: &VaultPath) -> bool {
        let path = path.flatten().absolute();
        path.is_note()
            && self.wiki_path().is_ancestor_of(&path)
            && !path.is_like(&self.log_path())
            && !path.is_like(&self.schema_path())
            && !self.sources_path().is_ancestor_of(&path)
            && !is_reserved_note(&path)
    }

    /// Whether `path` is a note with a reserved name (`index` or `log`, see
    /// [`is_reserved_note`]) under the wiki folder and outside the sources
    /// folder. OKF decision 31 reserves these names for the wiki's own
    /// notes, whoever wrote the file. The index writer never writes into the
    /// sources folder, so a source note with such a name is not reserved.
    pub(crate) fn is_reserved_wiki_note(&self, path: &VaultPath) -> bool {
        let path = path.flatten().absolute();
        path.is_note()
            && self.wiki_path().is_ancestor_of(&path)
            && !self.sources_path().is_ancestor_of(&path)
            && is_reserved_note(&path)
    }

    /// The default layout: `/wiki`, `/wiki/sources`, `/wiki/log.md`, `/wiki/schema.md`.
    pub fn defaults() -> Self {
        Self::with_folders(&VaultPath::new("/wiki/sources"), &VaultPath::new("/wiki"))
    }

    /// The default declaration with other folders. The log and schema notes
    /// live inside the wiki folder. Each path is stored flat and absolute, so
    /// `./raw` is written as `/raw`.
    pub fn with_folders(sources: &VaultPath, wiki: &VaultPath) -> Self {
        let wiki = wiki.flatten().absolute();
        Self {
            sources: sources.flatten().absolute().to_string(),
            log: wiki.append(&VaultPath::note_path_from("log")).to_string(),
            schema: wiki
                .append(&VaultPath::note_path_from("schema"))
                .to_string(),
            wiki: wiki.to_string(),
            required_properties: DEFAULT_REQUIRED_PROPERTIES
                .into_iter()
                .map(String::from)
                .collect(),
        }
    }

    /// The sources folder.
    pub fn sources_path(&self) -> VaultPath {
        normalized(&self.sources)
    }

    /// The wiki folder.
    pub fn wiki_path(&self) -> VaultPath {
        normalized(&self.wiki)
    }

    /// The log note.
    pub fn log_path(&self) -> VaultPath {
        normalized(&self.log)
    }

    /// The schema note.
    pub fn schema_path(&self) -> VaultPath {
        normalized(&self.schema)
    }

    /// Check the declaration rules. The error text says what to change.
    pub fn validate(&self) -> Result<(), String> {
        let fields = [
            ("sources", &self.sources),
            ("wiki", &self.wiki),
            ("log", &self.log),
            ("schema", &self.schema),
        ];
        for (name, raw) in fields {
            if !VaultPath::is_valid(raw) {
                return Err(format!(
                    "{name} has a character or name that is not allowed in a path, got '{raw}'"
                ));
            }
        }
        let sources = self.sources_path();
        let wiki = self.wiki_path();
        if sources.is_root_or_empty() || wiki.is_root_or_empty() {
            return Err("sources and wiki must be folders, not the vault root".to_string());
        }
        if sources.is_note() {
            return Err(format!("sources must be a folder, got '{}'", self.sources));
        }
        if wiki.is_note() {
            return Err(format!("wiki must be a folder, got '{}'", self.wiki));
        }
        if sources.is_like(&wiki) {
            return Err("sources and wiki must be different folders".to_string());
        }
        // The sources folder may sit inside the wiki folder. The wiki folder
        // inside the sources folder is not allowed.
        if sources.is_ancestor_of(&wiki) {
            return Err("the wiki folder must not be inside the sources folder".to_string());
        }
        let log = self.log_path();
        let schema = self.schema_path();
        if !log.is_note() {
            return Err(format!("log must be a note path, got '{}'", self.log));
        }
        if !schema.is_note() {
            return Err(format!("schema must be a note path, got '{}'", self.schema));
        }
        // Kimün writes the index notes, so a schema note there would be lost.
        if is_reserved_note(&schema) {
            return Err(format!(
                "schema must not be named index or log, as OKF reserves index.md and log.md, got '{}'",
                self.schema
            ));
        }
        // The index writer would overwrite such a log without a backup.
        // Other names stay valid here. `wiki check` reports them as
        // `log_name`.
        if log.get_clean_name().eq_ignore_ascii_case(INDEX_NOTE) {
            return Err(format!(
                "log must not be named index, as OKF reserves index.md, got '{}'",
                self.log
            ));
        }
        if log.is_like(&schema) {
            return Err("log and schema must be different notes".to_string());
        }
        if sources.is_ancestor_of(&log) || sources.is_ancestor_of(&schema) {
            return Err("log and schema must not be inside the sources folder".to_string());
        }
        Ok(())
    }

    /// This declaration after a move of `from` to `to`, a folder or a
    /// note, with the keys the move changed and their new paths, in the
    /// order sources, wiki, log, schema. A declared path that is `from` or
    /// lies below it moves with it, and its new text is the flat absolute
    /// form `wiki init` writes. The other paths keep their text. `None` when
    /// the move changes no declared path.
    pub(crate) fn after_move(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Option<(WikiDeclaration, Vec<DeclarationChange>)> {
        let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
        let mut moved = self.clone();
        let mut changes = Vec::new();
        let fields = [
            (
                WikiDeclarationKey::Sources,
                self.sources_path(),
                &mut moved.sources,
            ),
            (WikiDeclarationKey::Wiki, self.wiki_path(), &mut moved.wiki),
            (WikiDeclarationKey::Log, self.log_path(), &mut moved.log),
            (
                WikiDeclarationKey::Schema,
                self.schema_path(),
                &mut moved.schema,
            ),
        ];
        for (key, path, text) in fields {
            let new = path.relocated(&from, &to).filter(|new| !new.is_like(&path));
            if let Some(new) = new {
                *text = new.to_string();
                changes.push(DeclarationChange { key, path: new });
            }
        }
        (!changes.is_empty()).then_some((moved, changes))
    }
}

/// A path text made flat and absolute, as the declaration stores it. A text
/// with a character that a path cannot hold stays as written, so `validate`
/// can name it.
pub fn normalize_path_text(text: &str) -> String {
    let text = text.trim();
    if VaultPath::is_valid(text) {
        normalized(text).to_string()
    } else {
        text.to_string()
    }
}

/// A declared path as a flat, absolute `VaultPath`: `.` and `..` are
/// resolved and a relative path counts from the vault root.
fn normalized(raw: &str) -> VaultPath {
    VaultPath::new(raw).flatten().absolute()
}

fn wiki_declaration_path(workspace_path: &SystemPath) -> std::path::PathBuf {
    workspace_path.as_path().join(".kimun").join("wiki.toml")
}

/// Read the declaration. A missing file gives `None`.
pub(crate) async fn read_wiki_declaration(
    workspace_path: &SystemPath,
) -> Result<Option<WikiDeclaration>, FSError> {
    let path = wiki_declaration_path(workspace_path);
    run_io(
        "wiki declaration read",
        move || match std::fs::read_to_string(&path) {
            Ok(body) => toml::from_str(&body)
                .map(Some)
                .map_err(|e| FSError::SerializationError(e.to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(FSError::ReadFileError(e)),
        },
    )
    .await
}

/// Write the declaration, creating `.kimun/` if needed. The write is an
/// atomic replace (`system::replace_atomically`), so a crash never leaves a
/// half-written file that turns every wiki command into an error.
pub async fn write_wiki_declaration(
    workspace_path: &SystemPath,
    declaration: &WikiDeclaration,
) -> Result<(), FSError> {
    let path = wiki_declaration_path(workspace_path);
    let body = toml::to_string_pretty(declaration)
        .map_err(|e| FSError::SerializationError(e.to_string()))?;
    run_io("wiki declaration write", move || {
        system::replace_atomically(&path, body.as_bytes())?;
        Ok(())
    })
    .await
}

#[cfg(test)]
mod page_tests {
    use super::*;

    #[test]
    fn a_wiki_page_matches_the_declaration_in_any_case() {
        let declaration = WikiDeclaration::with_folders(
            &VaultPath::new("/Wiki/Sources"),
            &VaultPath::new("/Wiki"),
        );
        let page = VaultPath::note_path_from("/wiki/Queues");
        assert!(declaration.is_page(&page));
        let source = VaultPath::note_path_from("/wiki/sources/raw");
        assert!(!declaration.is_page(&source));
    }
}
