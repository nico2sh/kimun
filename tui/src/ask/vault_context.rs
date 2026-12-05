//! The vault context of an Ask question.
//!
//! When the vault is a wiki, the app sends the wiki facts with the question.
//! The facts are the declaration, the schema note, the findings of
//! `wiki check` and the catalogue. They are built as the agent's
//! `VaultContext`. The in-app agent also gets the folder tree: the app holds
//! the built wiki facts of the thread and adds the tree with
//! [`with_folder_tree`]; the eval example builds both with [`agent_context`].
//! Both end in [`with_folder_tree`], so the two send the same input. This
//! module has no GUI or terminal code. Core reads every file.

use std::time::Duration;

use kimun_core::nfs::VaultPath;
use kimun_core::{CatalogueView, NoteVault, WikiFinding, WikiReport};

use super::wiki_check::{check_within, rule_counts};
use crate::agent::catalogue::Catalogue;
use crate::agent::context::{CheckSummary, MAX_CATALOGUE_ENTRIES, VaultContext};

/// How long the wiki check may run before the summary is left out.
pub const CHECK_LIMIT: Duration = Duration::from_secs(2);

/// How deep the folder tree the agent gets goes.
pub const FOLDER_TREE_DEPTH: u8 = 2;

/// Every finding of the check, in report order. `capped()` on the context
/// orders them and keeps the first ones.
fn summarize(report: &WikiReport) -> CheckSummary {
    // The summary carries no message text, because a message can quote a note.
    let findings = report
        .findings
        .iter()
        .map(|f| WikiFinding {
            message: String::new(),
            ..f.clone()
        })
        .collect();
    CheckSummary {
        counts: rule_counts(report),
        findings,
    }
}

/// The wiki catalogue. A wiki of up to [`kimun_core::CATALOGUE_CAP`] pages
/// gives every page. A larger wiki in one group (the top of the wiki counts
/// as one) gives its first `MAX_CATALOGUE_ENTRIES` pages. A larger wiki in
/// two or more groups gives its groups, and the pages of each group until
/// `MAX_CATALOGUE_ENTRIES` entries are in all. The `wiki_catalogue` tool
/// shows the overview only when the groups are there. `total` is always the
/// number of pages. An error leaves the catalogue out.
async fn catalogue(vault: &NoteVault) -> Option<Catalogue> {
    let mut view = vault
        .wiki_catalogue(None, kimun_core::CATALOGUE_CAP)
        .await
        .ok()?;
    // One group over the cap: core cut it to the cap, but the context
    // carries up to `MAX_CATALOGUE_ENTRIES` entries.
    if let CatalogueView::Pages(c) = &view
        && c.total > c.entries.len()
        && let Ok(more) = vault.wiki_catalogue(None, MAX_CATALOGUE_ENTRIES).await
    {
        view = more;
    }
    match view {
        CatalogueView::Pages(c) => Some(Catalogue {
            entries: c.entries,
            groups: Vec::new(),
            total: c.total,
        }),
        CatalogueView::Overview { groups, total } => {
            let mut entries: Vec<kimun_core::CatalogueEntry> = Vec::new();
            for group in &groups {
                let room = MAX_CATALOGUE_ENTRIES - entries.len();
                if room == 0 {
                    break;
                }
                let Ok(CatalogueView::Pages(c)) =
                    vault.wiki_catalogue(Some(&group.folder), room).await
                else {
                    continue;
                };
                entries.extend(c.entries.into_iter().take(room));
            }
            Some(Catalogue {
                entries,
                groups,
                total,
            })
        }
    }
}

/// The folders of the vault down to `depth` levels, one per line as
/// `/folder (n)`, where `n` counts the notes under the folder at any depth.
/// Each folder is followed by its own subfolders; folders at one level sort
/// by path. A folder with no note is left out, and so are notes at the top
/// of the vault. The in-app agent gets it with the question, for its folder
/// filters; an index error leaves the folder out.
pub async fn folder_tree(vault: &NoteVault, depth: u8) -> String {
    async fn children(vault: &NoteVault, parent: &VaultPath) -> Vec<(VaultPath, usize)> {
        let mut found: Vec<(VaultPath, usize)> = vault
            .child_note_counts(parent)
            .await
            .map(|counts| counts.into_iter().collect())
            .unwrap_or_default();
        // Reversed, so the stack below pops them in path order.
        found.sort_by_key(|(path, _)| std::cmp::Reverse(path.to_string()));
        found
    }
    let mut lines = Vec::new();
    if depth == 0 {
        return String::new();
    }
    let mut stack: Vec<(VaultPath, usize, u8)> = children(vault, &VaultPath::root())
        .await
        .into_iter()
        .map(|(path, n)| (path, n, 1))
        .collect();
    while let Some((path, n, level)) = stack.pop() {
        lines.push(format!("{path} ({n})"));
        if level < depth {
            stack.extend(
                children(vault, &path)
                    .await
                    .into_iter()
                    .map(|(child, n)| (child, n, level + 1)),
            );
        }
    }
    lines.join("\n")
}

/// Build the context of a vault. It gives `None` when the vault is no wiki
/// or the declaration cannot be read. A missing schema note leaves the schema
/// out. A check that takes longer than `check_limit` leaves the summary out.
/// Nothing is cut here: `capped()` on the context applies the limits. The
/// folder tree is not filled in.
pub async fn build(vault: &NoteVault, check_limit: Duration) -> Option<VaultContext> {
    let declaration = vault.wiki_declaration().await.ok()??;
    let schema = vault.get_note_text(&declaration.schema_path()).await.ok();
    let check = check_within(vault, check_limit)
        .await
        .ok()
        .map(|report| summarize(&report));
    let catalogue = catalogue(vault).await;
    Some(VaultContext {
        declaration,
        schema,
        check,
        catalogue,
        folder_tree: None,
    })
}

/// The agent's context for `vault`: the wiki facts, when there are any, and
/// the folder tree. A plain vault gets a context with only the tree. `None`
/// when the vault has neither.
pub async fn agent_context(vault: &NoteVault, check_limit: Duration) -> Option<VaultContext> {
    with_folder_tree(build(vault, check_limit).await, vault).await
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
    use crate::agent::context::MAX_FINDINGS;
    use crate::test_support::temp_vault;
    use kimun_core::nfs::VaultPath;
    use kimun_core::{Severity, WikiDeclarationKey, WikiInitOptions, WikiRule};

    async fn wiki_vault() -> std::sync::Arc<NoteVault> {
        let vault = temp_vault("vault_context").await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        vault
    }

    fn write_declaration(vault: &NoteVault, text: &str) {
        let file = vault
            .workspace_path()
            .clone()
            .into_path_buf()
            .join(".kimun/wiki.toml");
        std::fs::write(file, text).unwrap();
    }

    async fn write_schema(vault: &NoteVault, text: &str) {
        vault
            .save_note(&VaultPath::new("/wiki/schema.md"), text)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn no_declaration_gives_none() {
        let vault = temp_vault("vault_context").await;
        assert!(build(&vault, CHECK_LIMIT).await.is_none());
    }

    #[tokio::test]
    async fn a_broken_declaration_gives_none() {
        let vault = wiki_vault().await;
        write_declaration(&vault, "this is = not [valid");
        assert!(build(&vault, CHECK_LIMIT).await.is_none());
    }

    #[tokio::test]
    async fn a_wiki_gives_the_declaration_the_schema_and_the_summary() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Pages are short.").await;
        vault
            .create_note(&VaultPath::note_path_from("/wiki/bees"), "no properties")
            .await
            .unwrap();
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap();
        assert_eq!(ctx.declared(WikiDeclarationKey::Wiki), "/wiki");
        assert_eq!(ctx.declared(WikiDeclarationKey::Sources), "/wiki/sources");
        assert_eq!(ctx.declared(WikiDeclarationKey::Schema), "/wiki/schema.md");
        assert_eq!(ctx.schema.as_deref(), Some("Pages are short."));
        let check = ctx.check.unwrap();
        assert!(
            check
                .findings
                .iter()
                .any(|f| f.rule == WikiRule::MissingProperty && f.severity == Severity::Problem)
        );
        assert!(
            check
                .counts
                .iter()
                .any(|c| c.rule == WikiRule::MissingProperty)
        );
    }

    #[tokio::test]
    async fn a_hand_edited_declaration_is_sent_normalized() {
        let vault = wiki_vault().await;
        write_declaration(
            &vault,
            "sources = \"Src\"\nwiki = \"KB\"\nlog = \"KB/log.md\"\nschema = \"KB/schema.md\"\nrequired_properties = []\n",
        );
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap();
        assert_eq!(ctx.declared(WikiDeclarationKey::Wiki), "/kb");
        assert_eq!(ctx.declared(WikiDeclarationKey::Sources), "/src");
        assert_eq!(ctx.declared(WikiDeclarationKey::Log), "/kb/log.md");
        assert_eq!(ctx.declared(WikiDeclarationKey::Schema), "/kb/schema.md");
    }

    #[tokio::test]
    async fn a_missing_schema_note_leaves_the_schema_out() {
        let vault = wiki_vault().await;
        vault
            .delete_note(&VaultPath::new("/wiki/schema.md"))
            .await
            .unwrap();
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap();
        assert!(ctx.schema.is_none());
        assert_eq!(ctx.declared(WikiDeclarationKey::Wiki), "/wiki");
        assert!(ctx.check.is_some());
    }

    #[tokio::test]
    async fn a_long_schema_is_built_whole() {
        let vault = wiki_vault().await;
        let text = "é".repeat(20_000);
        write_schema(&vault, &text).await;
        let schema = build(&vault, CHECK_LIMIT).await.unwrap().schema.unwrap();
        assert_eq!(schema, text, "capped() cuts the schema, not the builder");
    }

    #[tokio::test]
    async fn findings_are_capped_at_twenty_problems_first() {
        let vault = wiki_vault().await;
        for i in 0..15 {
            vault
                .create_note(
                    &VaultPath::note_path_from(format!("/wiki/sources/s{i}")),
                    "x",
                )
                .await
                .unwrap();
        }
        for i in 0..15 {
            vault
                .create_note(&VaultPath::note_path_from(format!("/wiki/p{i}")), "x")
                .await
                .unwrap();
        }
        let built = build(&vault, CHECK_LIMIT).await.unwrap();
        assert!(
            built.check.as_ref().unwrap().findings.len() > MAX_FINDINGS,
            "the builder keeps every finding"
        );
        let check = built.capped().check.unwrap();
        assert_eq!(check.findings.len(), MAX_FINDINGS);
        let problems = check
            .findings
            .iter()
            .take_while(|f| f.severity == Severity::Problem)
            .count();
        assert!(problems >= 15);
        assert!(
            check.findings[problems..]
                .iter()
                .all(|f| f.severity == Severity::Info)
        );
        let total: usize = check.counts.iter().map(|c| c.count).sum();
        assert!(total > MAX_FINDINGS, "counts cover all findings: {total}");
        let unstamped = check
            .counts
            .iter()
            .find(|c| c.rule == WikiRule::Unstamped)
            .unwrap();
        assert_eq!(unstamped.count, 15);
    }

    #[test]
    fn a_stale_page_survives_the_cap_among_many_orphans() {
        use kimun_core::WikiFinding;
        let finding = |rule: WikiRule, name: &str| WikiFinding {
            rule,
            severity: Severity::Problem,
            path: VaultPath::new(format!("/wiki/{name}.md")),
            message: String::new(),
        };
        let mut findings: Vec<WikiFinding> = (0..25)
            .map(|i| finding(WikiRule::Orphan, &format!("o{i}")))
            .collect();
        findings.push(finding(WikiRule::StalePage, "old"));
        let report = WikiReport {
            declared: true,
            notes_checked: 26,
            findings,
        };
        let summary = VaultContext {
            check: Some(summarize(&report)),
            ..Default::default()
        }
        .capped()
        .check
        .unwrap();
        assert_eq!(summary.findings.len(), MAX_FINDINGS);
        assert_eq!(summary.findings[0].rule, WikiRule::StalePage);
        assert_eq!(summary.findings[0].path, VaultPath::new("/wiki/old.md"));
        assert_eq!(summary.findings[1].rule, WikiRule::Orphan);
    }

    #[tokio::test]
    async fn a_slow_check_leaves_the_summary_out() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Pages are short.").await;
        let ctx = build(&vault, Duration::ZERO).await.unwrap();
        assert!(ctx.check.is_none());
        assert_eq!(ctx.schema.as_deref(), Some("Pages are short."));
        assert_eq!(ctx.declared(WikiDeclarationKey::Wiki), "/wiki");
    }

    #[tokio::test]
    async fn the_context_carries_the_catalogue_of_a_wiki() {
        let vault = wiki_vault().await;
        vault
            .create_note(
                &VaultPath::note_path_from("/wiki/bees"),
                "---\ndescription: All about bees\n---\n# Bees\n",
            )
            .await
            .unwrap();
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap();
        let catalogue = ctx.catalogue.as_ref().expect("a wiki sends its catalogue");
        assert!(catalogue.total >= 1);
        let bees = catalogue
            .entries
            .iter()
            .find(|e| e.path == VaultPath::new("/wiki/bees.md"))
            .expect("the page is listed");
        assert_eq!(bees.description.as_deref(), Some("All about bees"));
        assert_eq!(bees.group, VaultPath::new("/wiki"));
        assert!(catalogue.groups.is_empty());
    }

    #[tokio::test]
    async fn a_flat_wiki_over_the_cap_sends_up_to_the_entry_limit() {
        let vault = wiki_vault().await;
        let pages = kimun_core::CATALOGUE_CAP + 50;
        for n in 0..pages {
            vault
                .create_note(
                    &VaultPath::note_path_from(format!("/wiki/p{n}")),
                    "# Page\n",
                )
                .await
                .unwrap();
        }
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap();
        let catalogue = ctx.catalogue.expect("a wiki sends its catalogue");
        // One group: no overview, so the pages go up to the entry limit.
        assert!(catalogue.groups.is_empty());
        assert!(catalogue.total >= pages, "{}", catalogue.total);
        assert_eq!(catalogue.entries.len(), catalogue.total);
    }

    #[tokio::test]
    async fn a_wiki_over_the_cap_sends_the_groups_and_the_pages_of_each() {
        let vault = wiki_vault().await;
        let per_group = kimun_core::CATALOGUE_CAP / 2 + 1;
        for group in ["bees", "wasps"] {
            for n in 0..per_group {
                vault
                    .create_note(
                        &VaultPath::note_path_from(format!("/wiki/{group}/p{n}")),
                        "# Page\n",
                    )
                    .await
                    .unwrap();
            }
        }
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap();
        let catalogue = ctx.catalogue.expect("a wiki sends its catalogue");
        assert!(catalogue.total > kimun_core::CATALOGUE_CAP);
        let folders: Vec<String> = catalogue
            .groups
            .iter()
            .map(|g| g.folder.to_string())
            .collect();
        assert!(folders.contains(&"/wiki/bees".to_string()), "{folders:?}");
        assert!(folders.contains(&"/wiki/wasps".to_string()), "{folders:?}");
        for group in ["/wiki/bees", "/wiki/wasps"] {
            let count = catalogue
                .entries
                .iter()
                .filter(|e| e.group == VaultPath::new(group))
                .count();
            assert_eq!(count, per_group, "{group}");
        }
    }

    #[tokio::test]
    async fn a_plain_vault_sends_no_catalogue() {
        let vault = temp_vault("vault_context").await;
        assert!(build(&vault, CHECK_LIMIT).await.is_none());
    }

    #[tokio::test]
    async fn folder_tree_counts_notes_per_folder() {
        let vault = temp_vault("vault_context").await;
        for (path, text) in [
            ("/top", "at the top"),
            ("/projects/kimun", "a"),
            ("/projects/garden", "b"),
            ("/journal/2026/jan", "c"),
            ("/journal/2026/feb", "d"),
            ("/journal/2025/dec", "e"),
            ("/journal/2025/deep/er/note", "f"),
            ("/journal/loose", "g"),
        ] {
            vault
                .create_note(&VaultPath::note_path_from(path), text)
                .await
                .unwrap();
        }
        let tree = folder_tree(&vault, 2).await;
        assert_eq!(
            tree,
            "/journal (5)\n/journal/2025 (2)\n/journal/2026 (2)\n/projects (2)"
        );
        // The same vault gives the same text.
        assert_eq!(folder_tree(&vault, 2).await, tree);
        assert_eq!(folder_tree(&vault, 1).await, "/journal (5)\n/projects (2)");
    }

    async fn plain_note(vault: &NoteVault, path: &str) {
        vault
            .create_note(&VaultPath::note_path_from(path), "text")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn agent_context_carries_the_folder_tree() {
        let vault = wiki_vault().await;
        plain_note(&vault, "/journal/a").await;
        plain_note(&vault, "/projects/b").await;
        let context = agent_context(&vault, CHECK_LIMIT).await.unwrap();
        let text = context.render();
        assert!(text.contains("/journal (1)"), "{text}");
        assert!(text.contains("/projects (1)"), "{text}");
        assert!(context.has_wiki());
        assert!(context.catalogue.is_some(), "{text}");
    }

    #[tokio::test]
    async fn agent_context_for_a_plain_vault_has_only_the_tree() {
        let vault = temp_vault("vault_context").await;
        plain_note(&vault, "/journal/a").await;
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
        let vault = temp_vault("vault_context").await;
        assert!(agent_context(&vault, CHECK_LIMIT).await.is_none());
    }
}
