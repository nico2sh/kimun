//! The vault context the in-app agent gets: the wiki facts of
//! [`vault_context::build`] plus the folder tree. The app already holds the
//! built wiki facts of the thread and adds the tree with
//! [`with_folder_tree`]; the eval example builds both with [`agent_context`].
//! Both end in [`with_folder_tree`], so the two send the same input.

use kimun_core::NoteVault;

use super::vault_context::{self, folder_tree};
use crate::agent::context::VaultContext;
use std::time::Duration;

/// How deep the folder tree the agent gets goes.
pub const FOLDER_TREE_DEPTH: u8 = 2;

/// The agent's context for `vault`: the wiki facts, when there are any, and
/// the folder tree. A plain vault gets a context with only the tree. `None`
/// when the vault has neither.
pub async fn agent_context(vault: &NoteVault, check_limit: Duration) -> Option<VaultContext> {
    with_folder_tree(vault_context::build(vault, check_limit).await, vault).await
}

/// `context` with the folder tree of `vault` set. For a caller that already
/// holds the built context. An empty tree leaves the context as it is.
pub async fn with_folder_tree(
    context: Option<VaultContext>,
    vault: &NoteVault,
) -> Option<VaultContext> {
    let tree = folder_tree(vault, FOLDER_TREE_DEPTH).await;
    let tree = (!tree.is_empty()).then_some(tree);
    match (context, tree) {
        (None, None) => None,
        (context, folder_tree) => Some(VaultContext {
            folder_tree,
            ..context.unwrap_or_default()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::vault_context::CHECK_LIMIT;
    use crate::test_support::temp_vault;
    use kimun_core::WikiInitOptions;
    use kimun_core::nfs::VaultPath;

    async fn note(vault: &NoteVault, path: &str) {
        vault
            .create_note(&VaultPath::note_path_from(path), "text")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn agent_context_carries_the_folder_tree() {
        let vault = temp_vault("agent_input").await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        note(&vault, "/journal/a").await;
        note(&vault, "/projects/b").await;
        let context = agent_context(&vault, CHECK_LIMIT).await.unwrap();
        let text = context.render();
        assert!(text.contains("/journal (1)"), "{text}");
        assert!(text.contains("/projects (1)"), "{text}");
        assert!(context.has_wiki());
        assert!(context.catalogue.is_some(), "{text}");
    }

    #[tokio::test]
    async fn agent_context_for_a_plain_vault_has_only_the_tree() {
        let vault = temp_vault("agent_input").await;
        note(&vault, "/journal/a").await;
        let context = agent_context(&vault, CHECK_LIMIT).await.unwrap();
        assert!(!context.has_wiki());
        assert!(context.catalogue.is_none());
        assert!(context.schema.is_none() && context.check.is_none());
        assert!(
            context
                .folder_tree
                .as_deref()
                .unwrap()
                .contains("/journal (1)")
        );
    }

    #[tokio::test]
    async fn an_empty_plain_vault_has_no_context() {
        let vault = temp_vault("agent_input").await;
        assert!(agent_context(&vault, CHECK_LIMIT).await.is_none());
    }
}
