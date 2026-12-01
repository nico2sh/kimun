// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::error::VaultError;
use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::PropertyValue;
use crate::{
    NoteVault, RegroupFolder, RegroupParent, RegroupPlan, VaultAction, VaultConfig, WikiDeclaration,
};
use tempfile::TempDir;

async fn vault() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/sources"), &VaultPath::new("/wiki"));
    write_wiki_declaration(&ws, &declaration).await.unwrap();
    let vault = NoteVault::new(VaultConfig::new(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

async fn add(vault: &NoteVault, path: &str, text: &str) {
    vault
        .create_note(&VaultPath::new(path), text)
        .await
        .unwrap();
}

async fn exists(vault: &NoteVault, path: &str) -> bool {
    vault.exists(&VaultPath::new(path)).await
}

async fn text(vault: &NoteVault, path: &str) -> String {
    vault.get_note_text(&VaultPath::new(path)).await.unwrap()
}

async fn property(vault: &NoteVault, path: &str, key: &str) -> Option<PropertyValue> {
    vault
        .get_property(&VaultPath::new(path), key)
        .await
        .unwrap()
        .flatten()
}

fn folder(path: &str, summary: &str, pages: &[&str]) -> RegroupFolder {
    RegroupFolder {
        folder: VaultPath::new(path),
        summary: summary.to_string(),
        pages: pages.iter().map(VaultPath::new).collect(),
    }
}

fn plan(folders: Vec<RegroupFolder>) -> RegroupPlan {
    RegroupPlan {
        folders,
        parent: None,
    }
}

fn today() -> PropertyValue {
    PropertyValue::Date(chrono::Local::now().date_naive())
}

/// The flat wiki of the first tests: two bee pages and one garden page.
async fn flat_wiki(vault: &NoteVault) {
    add(vault, "/wiki/hive.md", "---\nsummary: Hives\n---\n# Hive\n").await;
    add(
        vault,
        "/wiki/queen.md",
        "---\nsummary: Queens\n---\n# Queen\n",
    )
    .await;
    add(vault, "/wiki/compost.md", "# Compost\n").await;
}

fn bees_and_garden() -> RegroupPlan {
    plan(vec![
        folder(
            "/wiki/bees",
            "Bees and hives",
            &["/wiki/hive", "/wiki/queen"],
        ),
        folder("/wiki/garden", "The garden", &["/wiki/compost"]),
    ])
}

/// Asserts the plan is refused and nothing moved.
async fn assert_refused(vault: &NoteVault, plan: &RegroupPlan, unmoved: &[&str]) -> VaultError {
    let err = vault.regroup(plan).await.unwrap_err();
    for page in unmoved {
        assert!(exists(vault, page).await, "{page} moved: {err}");
    }
    err
}

#[tokio::test]
async fn a_flat_wiki_moves_pages_and_gets_group_pages() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault.regroup(&bees_and_garden()).await.unwrap();

    assert!(exists(&vault, "/wiki/bees/hive.md").await);
    assert!(exists(&vault, "/wiki/bees/queen.md").await);
    assert!(exists(&vault, "/wiki/garden/compost.md").await);
    assert!(!exists(&vault, "/wiki/hive.md").await);

    let group = "/wiki/bees/bees.md";
    assert_eq!(
        property(&vault, group, "summary").await,
        Some(PropertyValue::Text("Bees and hives".to_string()))
    );
    assert_eq!(property(&vault, group, "updated").await, Some(today()));
    let day = chrono::Local::now().date_naive().format("%Y-%m-%d");
    assert_eq!(
        text(&vault, group).await,
        format!("---\nsummary: Bees and hives\nupdated: {day}\n---\n# bees\n\n- [[hive]]\n- [[queen]]\n")
    );
    assert!(exists(&vault, "/wiki/garden/garden.md").await);
}

#[tokio::test]
async fn a_summary_that_needs_quotes_still_parses() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees: hives, queens",
        &["/wiki/hive"],
    )]);
    vault.regroup(&plan).await.unwrap();
    assert_eq!(
        property(&vault, "/wiki/bees/bees.md", "summary").await,
        Some(PropertyValue::Text("Bees: hives, queens".to_string()))
    );
}

#[tokio::test]
async fn a_folder_without_a_summary_is_refused_before_any_move() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![
        folder(
            "/wiki/bees",
            "Bees and hives",
            &["/wiki/hive", "/wiki/queen"],
        ),
        folder("/wiki/garden", "  ", &["/wiki/compost"]),
    ]);
    let err = assert_refused(
        &vault,
        &plan,
        &["/wiki/hive.md", "/wiki/queen.md", "/wiki/compost.md"],
    )
    .await;
    assert!(err.to_string().contains("summary"), "{err}");
    assert!(!exists(&vault, "/wiki/bees/bees.md").await);
}

#[tokio::test]
async fn a_nested_folder_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![folder("/wiki/bees/old", "Old bees", &["/wiki/hive"])]);
    let err = assert_refused(&vault, &plan, &["/wiki/hive.md"]).await;
    assert!(err.to_string().contains("/wiki/bees/old"), "{err}");
}

#[tokio::test]
async fn a_page_outside_the_wiki_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/notes/day.md", "# Day\n").await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees",
        &["/wiki/hive", "/notes/day"],
    )]);
    let err = assert_refused(&vault, &plan, &["/wiki/hive.md", "/notes/day.md"]).await;
    assert!(err.to_string().contains("/notes/day"), "{err}");
}

#[tokio::test]
async fn the_log_note_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/wiki/log.md", "# Log\n").await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees",
        &["/wiki/hive", "/wiki/log"],
    )]);
    assert_refused(&vault, &plan, &["/wiki/hive.md", "/wiki/log.md"]).await;
}

#[tokio::test]
async fn a_page_listed_twice_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![
        folder("/wiki/bees", "Bees", &["/wiki/hive"]),
        folder("/wiki/garden", "Garden", &["/wiki/compost", "/wiki/HIVE"]),
    ]);
    let err = assert_refused(&vault, &plan, &["/wiki/hive.md", "/wiki/compost.md"]).await;
    assert!(err.to_string().contains("twice"), "{err}");
}

#[tokio::test]
async fn a_folder_in_the_sources_folder_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    for target in ["/sources/bees", "/sources"] {
        let plan = plan(vec![folder(target, "Bees", &["/wiki/hive"])]);
        let err = assert_refused(&vault, &plan, &["/wiki/hive.md"]).await;
        assert!(err.to_string().contains(target), "{err}");
    }
}

#[tokio::test]
async fn a_page_whose_target_holds_another_note_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/wiki/bees/hive.md", "# Another hive\n").await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees",
        &["/wiki/queen", "/wiki/hive"],
    )]);
    assert_refused(&vault, &plan, &["/wiki/hive.md", "/wiki/queen.md"]).await;
}

#[tokio::test]
async fn links_to_a_moved_page_keep_working() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/notes/day.md", "See [[/wiki/hive]].\n").await;
    vault.regroup(&bees_and_garden()).await.unwrap();
    let day = text(&vault, "/notes/day.md").await;
    assert!(day.contains("[[/wiki/bees/hive]]"), "{day}");
}

#[tokio::test]
async fn the_preview_counts_the_notes_outside_the_wiki_that_change() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/notes/day.md", "See [[/wiki/hive]].\n").await;
    add(&vault, "/notes/other.md", "See [[queen]].\n").await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees and hives",
        &["/wiki/hive", "/wiki/queen"],
    )]);
    let preview = vault.regroup_preview(&plan).await.unwrap();
    assert_eq!(preview.outside_notes, 1);
    assert_eq!(preview.pages, 2);
    assert_eq!(preview.folders, 1);
    assert_eq!(
        preview.lines,
        vec![
            "/wiki/hive to /wiki/bees".to_string(),
            "/wiki/queen to /wiki/bees".to_string(),
            "New group page /wiki/bees/bees: \"Bees and hives\"".to_string(),
        ]
    );
    // The preview writes nothing.
    assert!(exists(&vault, "/wiki/hive.md").await);
    assert_eq!(text(&vault, "/notes/day.md").await, "See [[/wiki/hive]].\n");
}

#[tokio::test]
async fn the_preview_refuses_a_bad_plan() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![folder("/wiki/bees", "", &["/wiki/hive"])]);
    assert!(vault.regroup_preview(&plan).await.is_err());
}

/// A group `bees` of two pages, ready for a split.
async fn bees_group(vault: &NoteVault) -> String {
    let group = "---\nsummary: Bees\nupdated: 2026-01-01\n---\n# Bees\n\n- [[hive]]\n- [[honey]]\n";
    add(vault, "/wiki/bees/bees.md", group).await;
    add(vault, "/wiki/bees/hive.md", "# Hive\n").await;
    add(vault, "/wiki/bees/honey.md", "# Honey\n").await;
    group.to_string()
}

fn split() -> RegroupPlan {
    RegroupPlan {
        folders: vec![
            folder("/wiki/bees-biology", "Bee biology", &["/wiki/bees/hive"]),
            folder("/wiki/bees-keeping", "Beekeeping", &["/wiki/bees/honey"]),
        ],
        parent: Some(RegroupParent {
            group_page: VaultPath::new("/wiki/bees/bees"),
            summary: "Bees, in two groups".to_string(),
        }),
    }
}

#[tokio::test]
async fn a_split_moves_the_old_group_page_to_the_top() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    vault.regroup(&split()).await.unwrap();

    assert!(exists(&vault, "/wiki/bees.md").await);
    assert!(exists(&vault, "/wiki/bees-biology/hive.md").await);
    assert!(exists(&vault, "/wiki/bees-keeping/honey.md").await);
    assert_eq!(
        property(&vault, "/wiki/bees.md", "summary").await,
        Some(PropertyValue::Text("Bees, in two groups".to_string()))
    );
    assert_eq!(
        property(&vault, "/wiki/bees.md", "updated").await,
        Some(today())
    );
    let parent = text(&vault, "/wiki/bees.md").await;
    assert!(parent.contains("[[bees-biology]]"), "{parent}");
    assert!(parent.contains("[[bees-keeping]]"), "{parent}");
    // Nothing was deleted from the old text.
    assert!(parent.contains("# Bees"), "{parent}");
    assert!(parent.contains("- [[hive]]"), "{parent}");
    assert!(parent.contains("- [[honey]]"), "{parent}");
    assert!(!exists(&vault, "/wiki/bees").await);
}

#[tokio::test]
async fn a_split_keeps_a_folder_that_still_holds_a_file() {
    let (dir, vault) = vault().await;
    bees_group(&vault).await;
    std::fs::write(
        dir.path().join("wiki").join("bees").join("photo.png"),
        b"png",
    )
    .unwrap();
    vault.regroup(&split()).await.unwrap();
    assert!(exists(&vault, "/wiki/bees.md").await);
    assert!(dir
        .path()
        .join("wiki")
        .join("bees")
        .join("photo.png")
        .exists());
}

#[tokio::test]
async fn a_split_whose_parent_target_holds_another_note_is_refused() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    add(&vault, "/wiki/bees.md", "# Other bees\n").await;
    assert_refused(
        &vault,
        &split(),
        &[
            "/wiki/bees/bees.md",
            "/wiki/bees/hive.md",
            "/wiki/bees/honey.md",
        ],
    )
    .await;
}

#[tokio::test]
async fn a_parent_that_is_not_a_group_page_is_refused() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    let mut plan = split();
    plan.parent.as_mut().unwrap().group_page = VaultPath::new("/wiki/bees/hive");
    assert_refused(
        &vault,
        &plan,
        &["/wiki/bees/hive.md", "/wiki/bees/honey.md"],
    )
    .await;
}

#[tokio::test]
async fn a_split_whose_group_page_is_missing_leaves_a_hub_note_alone() {
    let (_d, vault) = vault().await;
    let hub = "---\nsummary: The hub\n---\n# Bees\n";
    add(&vault, "/wiki/bees.md", hub).await;
    add(&vault, "/wiki/bees/hive.md", "# Hive\n").await;
    add(&vault, "/wiki/bees/honey.md", "# Honey\n").await;
    let err = assert_refused(
        &vault,
        &split(),
        &["/wiki/bees/hive.md", "/wiki/bees/honey.md"],
    )
    .await;
    assert!(err.to_string().contains("does not exist"), "{err}");
    assert_eq!(text(&vault, "/wiki/bees.md").await, hub);
}

#[tokio::test]
async fn a_hidden_file_keeps_the_folder_that_pages_leave() {
    let (dir, vault) = vault().await;
    add(&vault, "/wiki/old/hive.md", "# Hive\n").await;
    std::fs::write(dir.path().join("wiki").join("old").join(".DS_Store"), b"x").unwrap();
    let plan = plan(vec![folder("/wiki/bees", "Bees", &["/wiki/old/hive"])]);
    vault.regroup(&plan).await.unwrap();
    assert!(exists(&vault, "/wiki/bees/hive.md").await);
    assert!(dir
        .path()
        .join("wiki")
        .join("old")
        .join(".DS_Store")
        .exists());
}

#[tokio::test]
async fn a_split_runs_twice() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    vault.regroup(&split()).await.unwrap();
    let parent = text(&vault, "/wiki/bees.md").await;
    vault.regroup(&split()).await.unwrap();
    assert_eq!(text(&vault, "/wiki/bees.md").await, parent);
}

#[tokio::test]
async fn pages_left_out_of_the_map_stay_where_they_are() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![folder("/wiki/bees", "Bees", &["/wiki/hive"])]);
    vault.regroup(&plan).await.unwrap();
    assert!(exists(&vault, "/wiki/queen.md").await);
    assert!(exists(&vault, "/wiki/compost.md").await);
    assert!(exists(&vault, "/wiki/bees/hive.md").await);
}

#[tokio::test]
async fn a_second_run_skips_pages_already_in_place() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault.regroup(&bees_and_garden()).await.unwrap();
    let group = text(&vault, "/wiki/bees/bees.md").await;
    let hive = text(&vault, "/wiki/bees/hive.md").await;
    vault.regroup(&bees_and_garden()).await.unwrap();
    assert_eq!(text(&vault, "/wiki/bees/bees.md").await, group);
    assert_eq!(text(&vault, "/wiki/bees/hive.md").await, hive);
    let preview = vault.regroup_preview(&bees_and_garden()).await.unwrap();
    assert_eq!(preview.pages, 0);
    assert_eq!(
        preview.lines,
        vec![
            "Group page /wiki/bees/bees gets the summary \"Bees and hives\"".to_string(),
            "Group page /wiki/garden/garden gets the summary \"The garden\"".to_string(),
        ]
    );
}

#[tokio::test]
async fn an_existing_group_page_gets_the_new_summary() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\nsummary: Old\nupdated: 2026-01-01\n---\n# Bees\n\n- [[hive]]\n",
    )
    .await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees and hives",
        &["/wiki/hive", "/wiki/queen"],
    )]);
    vault.regroup(&plan).await.unwrap();
    let group = "/wiki/bees/bees.md";
    assert_eq!(
        property(&vault, group, "summary").await,
        Some(PropertyValue::Text("Bees and hives".to_string()))
    );
    assert_eq!(property(&vault, group, "updated").await, Some(today()));
    let body = text(&vault, group).await;
    assert_eq!(body.matches("[[hive]]").count(), 1, "{body}");
    assert!(body.contains("- [[queen]]"), "{body}");
}

#[tokio::test]
async fn a_page_with_a_shared_name_is_linked_by_its_shortest_unique_form() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/notes/hive.md", "# Another hive\n").await;
    let plan = plan(vec![folder("/wiki/bees", "Bees", &["/wiki/hive"])]);
    vault.regroup(&plan).await.unwrap();
    let body = text(&vault, "/wiki/bees/bees.md").await;
    assert!(body.contains("- [[bees/hive]]\n"), "{body}");
}

#[tokio::test]
async fn the_regroup_action_runs_the_regroup() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault
        .apply_action(&VaultAction::Regroup(bees_and_garden()))
        .await
        .unwrap();
    assert!(exists(&vault, "/wiki/bees/hive.md").await);
    assert!(exists(&vault, "/wiki/bees/bees.md").await);
}

#[tokio::test]
async fn wiki_check_accepts_the_new_group_pages() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault.regroup(&bees_and_garden()).await.unwrap();
    let report = vault.wiki_check().await.unwrap();
    let on_group: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.path.is_like(&VaultPath::new("/wiki/bees/bees.md")))
        .collect();
    assert!(on_group.is_empty(), "{on_group:?}");
    assert!(!report
        .findings
        .iter()
        .any(|f| f.rule == crate::WikiRule::MissingGroupPage));
}

#[tokio::test]
async fn a_group_page_named_like_a_page_left_at_the_top_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(
        &vault,
        "/wiki/bees.md",
        "# Bees\n\n[[hive]] and [[queen]]\n",
    )
    .await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees and hives",
        &["/wiki/hive", "/wiki/queen"],
    )]);
    let err = assert_refused(
        &vault,
        &plan,
        &["/wiki/hive.md", "/wiki/queen.md", "/wiki/bees.md"],
    )
    .await;
    assert!(err.to_string().contains("/wiki/bees.md"), "{err}");
    assert!(!exists(&vault, "/wiki/bees/bees.md").await);
}

#[tokio::test]
async fn a_group_page_named_like_a_note_elsewhere_is_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/notes/bees.md", "# My bees\n").await;
    let err = assert_refused(
        &vault,
        &bees_and_garden(),
        &["/wiki/hive.md", "/wiki/queen.md", "/wiki/compost.md"],
    )
    .await;
    assert!(err.to_string().contains("/notes/bees.md"), "{err}");
    assert!(!exists(&vault, "/wiki/bees/bees.md").await);
}

#[tokio::test]
async fn a_page_that_takes_the_place_of_its_group_page_is_still_refused() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/wiki/bees.md", "# Bees\n").await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees",
        &["/wiki/hive", "/wiki/bees"],
    )]);
    let err = assert_refused(&vault, &plan, &["/wiki/hive.md", "/wiki/bees.md"]).await;
    assert!(err.to_string().contains("take the place"), "{err}");
}

#[tokio::test]
async fn a_page_already_in_its_folder_is_skipped() {
    let (_d, vault) = vault().await;
    add(&vault, "/wiki/bees/hive.md", "# Hive\n").await;
    add(&vault, "/wiki/queen.md", "# Queen\n").await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees",
        &["/wiki/bees/hive", "/wiki/queen"],
    )]);
    let preview = vault.regroup_preview(&plan).await.unwrap();
    assert_eq!(preview.pages, 1);
    vault.regroup(&plan).await.unwrap();
    assert_eq!(text(&vault, "/wiki/bees/hive.md").await, "# Hive\n");
    assert!(exists(&vault, "/wiki/bees/queen.md").await);
    let group = text(&vault, "/wiki/bees/bees.md").await;
    assert!(group.contains("- [[hive]]\n- [[queen]]\n"), "{group}");
}

#[tokio::test]
async fn a_parent_named_for_a_folder_that_never_existed_is_refused() {
    let (_d, vault) = vault().await;
    let top = "---\nsummary: The hub\n---\n# Bees\n";
    add(&vault, "/wiki/bees.md", top).await;
    add(&vault, "/wiki/hive.md", "# Hive\n").await;
    add(&vault, "/wiki/honey.md", "# Honey\n").await;
    let plan = RegroupPlan {
        folders: vec![
            folder("/wiki/bees-biology", "Bee biology", &["/wiki/hive"]),
            folder("/wiki/bees-keeping", "Beekeeping", &["/wiki/honey"]),
        ],
        parent: Some(RegroupParent {
            group_page: VaultPath::new("/wiki/bees/bees"),
            summary: "Bees, in two groups".to_string(),
        }),
    };
    assert_refused(&vault, &plan, &["/wiki/hive.md", "/wiki/honey.md"]).await;
    assert_eq!(text(&vault, "/wiki/bees.md").await, top);
}

#[tokio::test]
async fn the_preview_shows_each_summary_and_the_parent_move() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    let mut plan = split();
    plan.folders[0].summary = "Bees from egg to queen, with the hive and its seasons".to_string();
    let preview = vault.regroup_preview(&plan).await.unwrap();
    assert_eq!(
        preview.lines,
        vec![
            "/wiki/bees/hive to /wiki/bees-biology".to_string(),
            "/wiki/bees/honey to /wiki/bees-keeping".to_string(),
            "New group page /wiki/bees-biology/bees-biology: \"Bees from egg to queen, with the hive...\"".to_string(),
            "New group page /wiki/bees-keeping/bees-keeping: \"Beekeeping\"".to_string(),
            "Move /wiki/bees/bees to /wiki/bees, summary \"Bees, in two groups\"".to_string(),
        ]
    );
}

#[tokio::test]
async fn wiki_check_accepts_the_parent_page_of_a_split() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    vault.regroup(&split()).await.unwrap();
    let report = vault.wiki_check().await.unwrap();
    let on_parent: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.path.is_like(&VaultPath::new("/wiki/bees.md")))
        .filter(|f| {
            matches!(
                f.rule,
                crate::WikiRule::MissingProperty | crate::WikiRule::Orphan
            )
        })
        .collect();
    assert!(on_parent.is_empty(), "{on_parent:?}");
}

#[test]
fn regroup_paths_follow_the_group_naming_rule() {
    let folder = VaultPath::new("/wiki/bees");
    assert_eq!(
        crate::group_page_path(&folder),
        VaultPath::note_path_from("/wiki/bees/bees")
    );
    assert_eq!(
        crate::regroup_target(&folder, &VaultPath::note_path_from("/wiki/hive")),
        VaultPath::note_path_from("/wiki/bees/hive")
    );
    assert_eq!(
        crate::split_parent_target(&VaultPath::note_path_from("/wiki/insects/insects")),
        VaultPath::note_path_from("/wiki/insects")
    );
}

#[tokio::test]
async fn a_split_that_leaves_a_page_in_the_folder_is_refused() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    add(&vault, "/wiki/bees/swarm.md", "# Swarm\n").await;
    let err = assert_refused(
        &vault,
        &split(),
        &[
            "/wiki/bees/bees.md",
            "/wiki/bees/hive.md",
            "/wiki/bees/honey.md",
            "/wiki/bees/swarm.md",
        ],
    )
    .await;
    assert!(err.to_string().contains("/wiki/bees/swarm"), "{err}");
    let err = vault.regroup_preview(&split()).await.unwrap_err();
    assert!(err.to_string().contains("/wiki/bees/swarm"), "{err}");
    assert!(!exists(&vault, "/wiki/bees.md").await);
}

#[tokio::test]
async fn a_split_whose_pages_come_from_another_folder_is_refused() {
    let (_d, vault) = vault().await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\nsummary: Bees\n---\n# Bees\n",
    )
    .await;
    add(&vault, "/wiki/hive.md", "# Hive\n").await;
    add(&vault, "/wiki/honey.md", "# Honey\n").await;
    let plan = RegroupPlan {
        folders: vec![
            folder("/wiki/bees-biology", "Bee biology", &["/wiki/hive"]),
            folder("/wiki/bees-keeping", "Beekeeping", &["/wiki/honey"]),
        ],
        parent: Some(RegroupParent {
            group_page: VaultPath::new("/wiki/bees/bees"),
            summary: "Bees, in two groups".to_string(),
        }),
    };
    let err = assert_refused(
        &vault,
        &plan,
        &["/wiki/hive.md", "/wiki/honey.md", "/wiki/bees/bees.md"],
    )
    .await;
    assert!(err.to_string().contains("no page of the regroup"), "{err}");
}
