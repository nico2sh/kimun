//! The note actions the Ask model may propose, and the one place that runs
//! them. Every action runs as an automated edit: backed up, and refused inside
//! the wiki sources folder, whatever the vault's own configuration says.

use crate::error::VaultError;
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::{rendered_span, FrontmatterFormat, PropertyInput, RenderedMatch};
use crate::{NoteVault, RegroupPlan};

/// One change to the vault that the user confirmed.
#[derive(Debug, Clone, PartialEq)]
pub enum VaultAction {
    /// Create a new note. Fails when the note exists.
    CreateNote { path: VaultPath, text: String },
    /// Append text to a note, creating it when absent.
    AppendNote { path: VaultPath, text: String },
    /// Rename or move a note, rewriting the links to it.
    RenameNote { from: VaultPath, to: VaultPath },
    /// Set one frontmatter property from typed text.
    SetProperty {
        path: VaultPath,
        key: String,
        value: String,
    },
    /// Remove one frontmatter property.
    RemoveProperty { path: VaultPath, key: String },
    /// Replace one exact span of text in a page. Fails when the span is
    /// missing or appears more than once. A span that is not in the page is
    /// also looked for as the indexed text shows it (link and emphasis
    /// markup dropped, accents folded, list items written with `* `), in one
    /// line of the body, and must render in exactly
    /// one place there.
    ReviseNote {
        path: VaultPath,
        old: String,
        new: String,
    },
    /// Add one item to a list property. A missing key becomes a one-item
    /// list, a text value becomes a list of the old value and the item, and
    /// an item already in the list (ignoring case and edge spaces) leaves the
    /// note unwritten and counts as done. Fails for a number, boolean or date.
    AddToList {
        path: VaultPath,
        key: String,
        item: String,
    },
    /// Stamp every source that has no content hash yet.
    StampSources,
    /// Move wiki pages into subfolders and write a group page for each; see
    /// [`NoteVault::regroup`].
    Regroup(RegroupPlan),
}

/// Refuses `text` with [`VaultError::InvalidProperty`] when its YAML
/// frontmatter does not parse. `lead` names what is broken.
fn require_parsing_frontmatter(text: &str, lead: &str) -> Result<(), VaultError> {
    match NoteProperties::yaml_parse_problem(text, lead) {
        Some(message) => Err(VaultError::InvalidProperty {
            key: "frontmatter".to_string(),
            message,
        }),
        None => Ok(()),
    }
}

impl NoteVault {
    /// A handle on the same vault with backups and source protection forced
    /// on. Cloning shares the index pool, the write locks and the id cache, so
    /// it is cheap and sees the same state.
    pub fn automated(&self) -> NoteVault {
        let mut vault = self.clone();
        vault.backup = true;
        vault.protect_sources = true;
        vault
    }

    /// Runs `action` as an automated edit; see [`Self::automated`].
    pub async fn apply_action(&self, action: &VaultAction) -> Result<(), VaultError> {
        let vault = self.automated();
        match action {
            VaultAction::CreateNote { path, text } => {
                vault.ensure_not_protected(path).await?;
                // A model writes the text. An unquoted value with a colon
                // breaks the whole YAML block, and the page would then read
                // as having no property at all. Refuse it before any write.
                require_parsing_frontmatter(
                    text,
                    "The frontmatter of the new note does not parse as YAML.",
                )?;
                vault.create_note(path, text).await?;
            }
            VaultAction::AppendNote { path, text } => {
                // Stricter than append's own guard: a missing path in the
                // sources folder would become a new source.
                vault.ensure_not_protected(path).await?;
                // Appended to a missing or empty note, the text becomes the
                // whole note, so it gets the same check as a create.
                let current = if vault.exists(path).await {
                    vault.get_note_text(path).await?
                } else {
                    String::new()
                };
                if current.trim().is_empty() {
                    require_parsing_frontmatter(
                        text,
                        "The frontmatter of the new note does not parse as YAML.",
                    )?;
                }
                vault.append_to_note(path, text, None).await?;
            }
            VaultAction::RenameNote { from, to } => {
                // `rename_note` guards only `from`; a move into the sources
                // folder would create a new source.
                vault.ensure_not_protected(to).await?;
                vault.rename_note(from, to).await?;
            }
            VaultAction::SetProperty { path, key, value } => {
                let input = PropertyInput::new(vec![value.clone()]);
                vault
                    .set_property_from_input(path, key, &input, FrontmatterFormat::Toml)
                    .await?;
            }
            VaultAction::AddToList { path, key, item } => {
                vault
                    .add_to_list_property(path, key, item, FrontmatterFormat::Toml)
                    .await?;
            }
            VaultAction::RemoveProperty { path, key } => {
                if !vault.remove_property(path, key).await? {
                    return Err(VaultError::InvalidProperty {
                        key: key.clone(),
                        message: format!("{path} has no property '{key}'"),
                    });
                }
            }
            VaultAction::ReviseNote { path, old, new } => {
                vault.ensure_not_protected(path).await?;
                let before = vault.get_note_text(path).await?;
                // The model reads the indexed text, which drops link and
                // emphasis markup, folds accents and writes list items with
                // `* `. Old text that is not in the page is
                // looked for as that text renders, in one body line, and
                // the raw text of the one place it renders in is replaced.
                let old = if old.is_empty() || before.contains(old.as_str()) {
                    old.clone()
                } else {
                    match rendered_span(&before, old) {
                        Ok(span) => before[span].to_string(),
                        Err(RenderedMatch::None) => {
                            return Err(VaultError::ReplaceTextNotFound {
                                path: path.flatten(),
                            })
                        }
                        Err(RenderedMatch::Many) => {
                            return Err(VaultError::ReplaceTextNotUnique {
                                path: path.flatten(),
                            })
                        }
                    }
                };
                let old = old.as_str();
                // Same guard as a create: a model writes the new text. The
                // check compares before and after, so a page that is already
                // broken can still be fixed by a revise.
                let preview = vault.preview_replace(path, old, new, false, false).await?;
                if NoteProperties::new(&before, FrontmatterFormat::Yaml).parses() {
                    require_parsing_frontmatter(
                        &preview.content,
                        "The frontmatter of the page does not parse as YAML.",
                    )?;
                }
                vault.replace_in_note(path, old, new, false, false).await?;
            }
            VaultAction::StampSources => {
                vault.wiki_stamp().await?;
            }
            VaultAction::Regroup(plan) => {
                vault.regroup(plan).await?;
            }
        }
        Ok(())
    }
}
