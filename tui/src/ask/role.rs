//! The role of a note in a wiki vault (CONTEXT.md: **Note role**).
//!
//! The role comes from the path of the note and the wiki declaration. A note
//! under the wiki folder is a wiki page. A note under the sources folder is a
//! source. Any other note, a journal entry too, has no role. The Sources view
//! of each frontend shows the word of the role. This module has no GUI or
//! terminal code.

use kimun_core::WikiDeclaration;
use kimun_core::nfs::VaultPath;

/// The role of a note in a wiki vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteRole {
    /// A note under the wiki folder.
    WikiPage,
    /// A note under the sources folder.
    Source,
}

impl NoteRole {
    /// The word a Sources row shows for the role.
    pub fn label(self) -> &'static str {
        match self {
            NoteRole::WikiPage => "Wiki",
            NoteRole::Source => "Source",
        }
    }
}

/// The role of the note at `path` under `declaration`. A note outside the
/// wiki and the sources folders gives `None`. Vault paths are lowercase, so a
/// path in other case gets the same role.
pub fn note_role(declaration: &WikiDeclaration, path: &VaultPath) -> Option<NoteRole> {
    let path = path.flatten().absolute();
    // The sources folder is checked first. When it sits inside the wiki
    // folder, it is the closer match.
    if declaration.sources_path().is_ancestor_of(&path) {
        Some(NoteRole::Source)
    } else if declaration.wiki_path().is_ancestor_of(&path) {
        Some(NoteRole::WikiPage)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::DEFAULT_JOURNAL_PATH;

    fn note(folder: &str, name: &str) -> VaultPath {
        VaultPath::new(folder).append(&VaultPath::note_path_from(name))
    }

    #[test]
    fn a_note_under_the_wiki_folder_is_a_wiki_page() {
        let declaration = WikiDeclaration::defaults();
        assert_eq!(
            note_role(&declaration, &note("/wiki", "bees")),
            Some(NoteRole::WikiPage)
        );
        assert_eq!(
            note_role(&declaration, &note("/wiki/insects", "bees")),
            Some(NoteRole::WikiPage)
        );
        assert_eq!(NoteRole::WikiPage.label(), "Wiki");
    }

    #[test]
    fn a_note_under_the_sources_folder_is_a_source() {
        let declaration = WikiDeclaration::defaults();
        assert_eq!(
            note_role(&declaration, &note("/wiki/sources", "article")),
            Some(NoteRole::Source)
        );
        let moved = WikiDeclaration::with_folders(&VaultPath::new("raw"), &VaultPath::new("kb"));
        assert_eq!(
            note_role(&moved, &note("/raw", "article")),
            Some(NoteRole::Source)
        );
        assert_eq!(
            note_role(&moved, &note("/kb", "bees")),
            Some(NoteRole::WikiPage)
        );
        assert_eq!(NoteRole::Source.label(), "Source");
    }

    #[test]
    fn any_other_note_has_no_role() {
        let declaration = WikiDeclaration::defaults();
        assert_eq!(note_role(&declaration, &note("/", "bees")), None);
        assert_eq!(note_role(&declaration, &note("/inbox", "bees")), None);
        // A folder whose name starts with the wiki folder's name is another
        // folder.
        assert_eq!(note_role(&declaration, &note("/wikis", "bees")), None);
        // The folders themselves are no notes.
        assert_eq!(note_role(&declaration, &VaultPath::new("/wiki")), None);
    }

    #[test]
    fn a_journal_entry_has_no_role() {
        let declaration = WikiDeclaration::defaults();
        assert_eq!(
            note_role(&declaration, &note(DEFAULT_JOURNAL_PATH, "2026-11-28")),
            None
        );
    }

    #[test]
    fn roles_follow_the_case_rules_of_vault_paths() {
        let declaration = WikiDeclaration::defaults();
        assert_eq!(
            note_role(&declaration, &note("/Wiki", "Bees")),
            Some(NoteRole::WikiPage)
        );
        assert_eq!(
            note_role(&declaration, &note("/WIKI/SOURCES", "Article")),
            Some(NoteRole::Source)
        );
        let upper = WikiDeclaration::with_folders(&VaultPath::new("/Raw"), &VaultPath::new("/KB"));
        assert_eq!(
            note_role(&upper, &note("/raw", "article")),
            Some(NoteRole::Source)
        );
        assert_eq!(
            note_role(&upper, &note("/kb", "bees")),
            Some(NoteRole::WikiPage)
        );
    }
}
