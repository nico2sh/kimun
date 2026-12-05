//! The **Zone** rule: which part of the vault a path belongs to, so Ask can
//! label a card and hint the model where a change goes (`design/adr/0073`).

use std::fmt;

use crate::error::VaultError;
use crate::nfs::VaultPath;
use crate::NoteVault;

/// Where a path sits in the vault. `Sources` wins over `Wiki`, because the
/// sources folder is inside the wiki folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Zone {
    /// Under the wiki's sources folder: raw material the AI reads.
    Sources,
    /// A wiki page, the index notes or the log note: the AI keeps these.
    Wiki,
    /// Everything else, and every path in a vault with no wiki.
    General,
}

impl Zone {
    /// Plain words for a card label.
    pub fn label(self) -> &'static str {
        match self {
            Zone::Sources => "sources",
            Zone::Wiki => "wiki",
            Zone::General => "your notes",
        }
    }
}

impl fmt::Display for Zone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl NoteVault {
    /// The zone of `path`, read from the wiki declaration. A vault with no
    /// wiki declaration gives [`Zone::General`] for every path. The schema
    /// note is a normal note, so it is `General`. The rule is about notes,
    /// and about any path below the sources folder: a file, a folder, or a
    /// path that does not exist yet is `Sources` there. A broken wiki
    /// declaration returns an error: callers must surface it and never fall
    /// back to `General`.
    pub async fn zone_of(&self, path: &VaultPath) -> Result<Zone, VaultError> {
        let Some(declaration) = self.wiki_declaration().await? else {
            return Ok(Zone::General);
        };
        let flat = path.flatten().absolute();
        if declaration.sources_path().is_ancestor_of(&flat) {
            Ok(Zone::Sources)
        } else if declaration.is_page(&flat)
            || declaration.is_reserved_wiki_note(&flat)
            || flat.is_like(&declaration.log_path())
        {
            Ok(Zone::Wiki)
        } else {
            Ok(Zone::General)
        }
    }
}
