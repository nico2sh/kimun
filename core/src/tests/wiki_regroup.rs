// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::error::VaultError;
use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::properties::NoteProperties;
use crate::note::{FrontmatterFormat, PropertyValue};
use crate::wiki_okf::{read_generated, GeneratedAt};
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
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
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

fn folder(path: &str, description: &str, pages: &[&str]) -> RegroupFolder {
    RegroupFolder {
        folder: VaultPath::new(path),
        description: description.to_string(),
        pages: pages.iter().map(VaultPath::new).collect(),
    }
}

fn plan(folders: Vec<RegroupFolder>) -> RegroupPlan {
    RegroupPlan {
        folders,
        parent: None,
    }
}

/// The actor the tests run the regroup as.
const ACTOR: &str = "test/1";

fn text_value(s: &str) -> Option<PropertyValue> {
    Some(PropertyValue::Text(s.to_string()))
}

/// One fixed `generated.at`, for the tests that run a plan twice and
/// compare the texts.
fn fixed_now() -> chrono::DateTime<chrono::Utc> {
    use chrono::TimeZone;
    chrono::Utc.with_ymd_and_hms(2026, 12, 3, 10, 0, 0).unwrap()
}

/// Asserts that the note at `path` has a `generated` map by [`ACTOR`] with
/// a time that parses.
async fn assert_generated_by_actor(vault: &NoteVault, path: &str) {
    let text = text(vault, path).await;
    let node = NoteProperties::new(&text, FrontmatterFormat::Yaml)
        .node("generated")
        .unwrap_or_else(|| panic!("no generated in {text}"));
    let generated = read_generated(&node).unwrap();
    assert_eq!(generated.by.as_deref(), Some(ACTOR), "{text}");
    assert!(
        matches!(generated.at, Some(GeneratedAt::DateTime(_))),
        "{text}"
    );
}

/// The flat wiki of the first tests: two bee pages and one garden page.
async fn flat_wiki(vault: &NoteVault) {
    add(
        vault,
        "/wiki/hive.md",
        "---\ndescription: Hives\n---\n# Hive\n",
    )
    .await;
    add(
        vault,
        "/wiki/queen.md",
        "---\ndescription: Queens\n---\n# Queen\n",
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
    let err = vault.regroup(plan, ACTOR).await.unwrap_err();
    for page in unmoved {
        assert!(exists(vault, page).await, "{page} moved: {err}");
    }
    err
}

#[tokio::test]
async fn a_flat_wiki_moves_pages_and_gets_group_pages() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault.regroup(&bees_and_garden(), ACTOR).await.unwrap();

    assert!(exists(&vault, "/wiki/bees/hive.md").await);
    assert!(exists(&vault, "/wiki/bees/queen.md").await);
    assert!(exists(&vault, "/wiki/garden/compost.md").await);
    assert!(!exists(&vault, "/wiki/hive.md").await);

    let group = "/wiki/bees/bees.md";
    assert_eq!(
        property(&vault, group, "description").await,
        text_value("Bees and hives")
    );
    assert_generated_by_actor(&vault, group).await;
    let body = text(&vault, group).await;
    assert!(
        body.starts_with(
            "---\ntype: Topic\ndescription: Bees and hives\ngenerated: { by: \"test/1\", at: \""
        ),
        "{body}"
    );
    assert!(
        body.ends_with("\" }\n---\n# bees\n\n* [hive](hive.md)\n* [queen](queen.md)\n"),
        "{body}"
    );
    assert!(exists(&vault, "/wiki/garden/garden.md").await);
}

#[tokio::test]
async fn a_description_that_needs_quotes_still_parses() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees: hives, queens",
        &["/wiki/hive"],
    )]);
    vault.regroup(&plan, ACTOR).await.unwrap();
    assert_eq!(
        property(&vault, "/wiki/bees/bees.md", "description").await,
        text_value("Bees: hives, queens")
    );
}

#[tokio::test]
async fn a_folder_without_a_description_is_refused_before_any_move() {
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
    assert!(err.to_string().contains("description"), "{err}");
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
    vault.regroup(&bees_and_garden(), ACTOR).await.unwrap();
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
    let group = "---\ndescription: Bees\ngenerated: { by: old, at: 2026-01-01 }\n---\n# Bees\n\n- [hive](hive.md)\n- [honey](honey.md)\n";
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
            description: "Bees, in two groups".to_string(),
        }),
    }
}

#[tokio::test]
async fn a_split_moves_the_old_group_page_to_the_top() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    vault.regroup(&split(), ACTOR).await.unwrap();

    assert!(exists(&vault, "/wiki/bees.md").await);
    assert!(exists(&vault, "/wiki/bees-biology/hive.md").await);
    assert!(exists(&vault, "/wiki/bees-keeping/honey.md").await);
    assert_eq!(
        property(&vault, "/wiki/bees.md", "description").await,
        text_value("Bees, in two groups")
    );
    assert_eq!(
        property(&vault, "/wiki/bees.md", "type").await,
        text_value("Topic")
    );
    assert_generated_by_actor(&vault, "/wiki/bees.md").await;
    let parent = text(&vault, "/wiki/bees.md").await;
    assert!(
        parent.contains("* [bees-biology](bees-biology/bees-biology.md)\n"),
        "{parent}"
    );
    assert!(
        parent.contains("* [bees-keeping](bees-keeping/bees-keeping.md)\n"),
        "{parent}"
    );
    assert!(!parent.contains("[["), "{parent}");
    // Nothing was deleted from the old text, and its links follow the moves.
    assert!(parent.contains("# Bees"), "{parent}");
    assert!(
        parent.contains("- [hive](bees-biology/hive.md)"),
        "{parent}"
    );
    assert!(
        parent.contains("- [honey](bees-keeping/honey.md)"),
        "{parent}"
    );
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
    vault.regroup(&split(), ACTOR).await.unwrap();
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
    let hub = "---\ndescription: The hub\n---\n# Bees\n";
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
    vault.regroup(&plan, ACTOR).await.unwrap();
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
    vault
        .regroup_at(&split(), ACTOR, fixed_now())
        .await
        .unwrap();
    let parent = text(&vault, "/wiki/bees.md").await;
    vault
        .regroup_at(&split(), ACTOR, fixed_now())
        .await
        .unwrap();
    assert_eq!(text(&vault, "/wiki/bees.md").await, parent);
}

#[tokio::test]
async fn pages_left_out_of_the_map_stay_where_they_are() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = plan(vec![folder("/wiki/bees", "Bees", &["/wiki/hive"])]);
    vault.regroup(&plan, ACTOR).await.unwrap();
    assert!(exists(&vault, "/wiki/queen.md").await);
    assert!(exists(&vault, "/wiki/compost.md").await);
    assert!(exists(&vault, "/wiki/bees/hive.md").await);
}

#[tokio::test]
async fn a_second_run_skips_pages_already_in_place() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    let plan = bees_and_garden();
    vault.regroup_at(&plan, ACTOR, fixed_now()).await.unwrap();
    let group = text(&vault, "/wiki/bees/bees.md").await;
    let hive = text(&vault, "/wiki/bees/hive.md").await;
    vault.regroup_at(&plan, ACTOR, fixed_now()).await.unwrap();
    assert_eq!(text(&vault, "/wiki/bees/bees.md").await, group);
    assert_eq!(text(&vault, "/wiki/bees/hive.md").await, hive);
    let preview = vault.regroup_preview(&bees_and_garden()).await.unwrap();
    assert_eq!(preview.pages, 0);
    assert_eq!(
        preview.lines,
        vec![
            "Group page /wiki/bees/bees gets the description \"Bees and hives\"".to_string(),
            "Group page /wiki/garden/garden gets the description \"The garden\"".to_string(),
        ]
    );
}

#[tokio::test]
async fn an_existing_group_page_gets_the_new_description() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\ntype: Hub\ndescription: Old\ngenerated: { by: old, at: 2026-01-01 }\n---\n# Bees\n\n- [Hive](../hive.md)\n",
    )
    .await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees and hives",
        &["/wiki/hive", "/wiki/queen"],
    )]);
    vault.regroup(&plan, ACTOR).await.unwrap();
    let group = "/wiki/bees/bees.md";
    assert_eq!(
        property(&vault, group, "description").await,
        text_value("Bees and hives")
    );
    // An existing type stays as it is.
    assert_eq!(property(&vault, group, "type").await, text_value("Hub"));
    assert_generated_by_actor(&vault, group).await;
    let body = text(&vault, group).await;
    assert_eq!(body.matches("hive.md").count(), 1, "{body}");
    assert!(body.contains("- [Hive](hive.md)\n"), "{body}");
    assert!(body.contains("* [queen](queen.md)\n"), "{body}");
}

#[tokio::test]
async fn a_page_with_a_shared_name_is_linked_by_its_path() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    add(&vault, "/notes/hive.md", "# Another hive\n").await;
    let plan = plan(vec![folder("/wiki/bees", "Bees", &["/wiki/hive"])]);
    vault.regroup(&plan, ACTOR).await.unwrap();
    let body = text(&vault, "/wiki/bees/bees.md").await;
    assert!(body.contains("* [hive](hive.md)\n"), "{body}");
}

#[tokio::test]
async fn the_regroup_action_runs_the_regroup() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault
        .apply_action(&VaultAction::Regroup(bees_and_garden()), "kimun")
        .await
        .unwrap();
    assert!(exists(&vault, "/wiki/bees/hive.md").await);
    // Until the actions take the real actor, the group page is by `kimun`.
    let group = text(&vault, "/wiki/bees/bees.md").await;
    assert!(
        group.contains("generated: { by: \"kimun\", at: "),
        "{group}"
    );
}

#[tokio::test]
async fn wiki_check_accepts_the_new_group_pages() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault.regroup(&bees_and_garden(), ACTOR).await.unwrap();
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
    vault.regroup(&plan, ACTOR).await.unwrap();
    assert_eq!(text(&vault, "/wiki/bees/hive.md").await, "# Hive\n");
    assert!(exists(&vault, "/wiki/bees/queen.md").await);
    let group = text(&vault, "/wiki/bees/bees.md").await;
    assert!(
        group.contains("* [hive](hive.md)\n* [queen](queen.md)\n"),
        "{group}"
    );
}

#[tokio::test]
async fn a_parent_named_for_a_folder_that_never_existed_is_refused() {
    let (_d, vault) = vault().await;
    let top = "---\ndescription: The hub\n---\n# Bees\n";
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
            description: "Bees, in two groups".to_string(),
        }),
    };
    assert_refused(&vault, &plan, &["/wiki/hive.md", "/wiki/honey.md"]).await;
    assert_eq!(text(&vault, "/wiki/bees.md").await, top);
}

#[tokio::test]
async fn the_preview_shows_each_description_and_the_parent_move() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    let mut plan = split();
    plan.folders[0].description =
        "Bees from egg to queen, with the hive and its seasons".to_string();
    let preview = vault.regroup_preview(&plan).await.unwrap();
    assert_eq!(
        preview.lines,
        vec![
            "/wiki/bees/hive to /wiki/bees-biology".to_string(),
            "/wiki/bees/honey to /wiki/bees-keeping".to_string(),
            "New group page /wiki/bees-biology/bees-biology: \"Bees from egg to queen, with the hive...\"".to_string(),
            "New group page /wiki/bees-keeping/bees-keeping: \"Beekeeping\"".to_string(),
            "Move /wiki/bees/bees to /wiki/bees, description \"Bees, in two groups\"".to_string(),
        ]
    );
}

#[tokio::test]
async fn wiki_check_accepts_the_parent_page_of_a_split() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    vault.regroup(&split(), ACTOR).await.unwrap();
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
        crate::wiki::group_page_path(&folder),
        VaultPath::note_path_from("/wiki/bees/bees")
    );
    assert_eq!(
        crate::wiki::regroup_target(&folder, &VaultPath::note_path_from("/wiki/hive")),
        VaultPath::note_path_from("/wiki/bees/hive")
    );
    assert_eq!(
        crate::wiki::split_parent_target(&VaultPath::note_path_from("/wiki/insects/insects")),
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
        "---\ndescription: Bees\n---\n# Bees\n",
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
            description: "Bees, in two groups".to_string(),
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

/// A vault whose sources folder sits inside the wiki folder.
async fn vault_with_inner_sources() -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    let declaration =
        WikiDeclaration::with_folders(&VaultPath::new("/wiki/sources"), &VaultPath::new("/wiki"));
    write_wiki_declaration(&ws, &declaration).await.unwrap();
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

#[tokio::test]
async fn regroup_keeps_the_sources_of_a_moved_page() {
    let (_d, vault) = vault().await;
    add(&vault, "/sources/x.md", "# X\n").await;
    add(
        &vault,
        "/wiki/hive.md",
        "---\ntype: Concept\ndescription: Hives\ngenerated: { by: old, at: 2026-01-01 }\nsources:\n  - resource: ../sources/x.md\n    id: x\n  - resource: https://e.com/hive\n---\n# Hive\n",
    )
    .await;
    let plan = plan(vec![folder("/wiki/bees", "Bees", &["/wiki/hive"])]);
    vault.regroup(&plan, ACTOR).await.unwrap();

    let moved = text(&vault, "/wiki/bees/hive.md").await;
    assert!(
        moved.contains("  - resource: ../../sources/x.md\n    id: x\n"),
        "{moved}"
    );
    assert!(moved.contains("https://e.com/hive"), "{moved}");
    let report = vault.wiki_check().await.unwrap();
    let missing: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.rule == crate::WikiRule::MissingSource)
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[tokio::test]
async fn group_page_gets_type_description_and_generated() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault.regroup(&bees_and_garden(), ACTOR).await.unwrap();
    for (group, description) in [
        ("/wiki/bees/bees.md", "Bees and hives"),
        ("/wiki/garden/garden.md", "The garden"),
    ] {
        assert_eq!(property(&vault, group, "type").await, text_value("Topic"));
        assert_eq!(
            property(&vault, group, "description").await,
            text_value(description)
        );
        assert_generated_by_actor(&vault, group).await;
    }
}

#[tokio::test]
async fn group_page_links_pages_with_markdown_links() {
    let (_d, vault) = vault().await;
    add(
        &vault,
        "/wiki/hive.md",
        "---\ntitle: The Hive\ndescription: Hives\n---\n# Hive\n",
    )
    .await;
    add(&vault, "/wiki/my queen.md", "# Queen\n").await;
    let plan = plan(vec![folder(
        "/wiki/bees",
        "Bees",
        &["/wiki/hive", "/wiki/my queen"],
    )]);
    vault.regroup(&plan, ACTOR).await.unwrap();
    let body = text(&vault, "/wiki/bees/bees.md").await;
    assert!(
        body.ends_with("* [The Hive](hive.md)\n* [my queen](my%20queen.md)\n"),
        "{body}"
    );
    assert!(!body.contains("[["), "{body}");
    // A second run finds the links and adds nothing.
    vault.regroup(&plan, ACTOR).await.unwrap();
    let again = text(&vault, "/wiki/bees/bees.md").await;
    assert_eq!(again.matches("* [").count(), 2, "{again}");
}

#[tokio::test]
async fn regroup_refuses_the_sources_folder() {
    let (_d, vault) = vault_with_inner_sources().await;
    add(&vault, "/wiki/hive.md", "# Hive\n").await;
    add(&vault, "/wiki/sources/x.md", "# X\n").await;
    let into_sources = plan(vec![folder("/wiki/sources", "Sources", &["/wiki/hive"])]);
    let err = assert_refused(&vault, &into_sources, &["/wiki/hive.md"]).await;
    assert!(err.to_string().contains("/wiki/sources"), "{err}");
    assert!(err.to_string().contains("sources folder"), "{err}");
    // A source note is no wiki page either.
    let a_source = plan(vec![folder("/wiki/bees", "Bees", &["/wiki/sources/x"])]);
    let err = assert_refused(&vault, &a_source, &["/wiki/sources/x.md"]).await;
    assert!(err.to_string().contains("/wiki/sources/x"), "{err}");
}

#[tokio::test]
async fn regroup_refuses_a_folder_named_index_or_log() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    for name in ["/wiki/index", "/wiki/Log"] {
        let reserved = plan(vec![folder(name, "Bees", &["/wiki/hive"])]);
        let err = assert_refused(&vault, &reserved, &["/wiki/hive.md"]).await;
        assert!(err.to_string().contains(&name.to_lowercase()), "{err}");
    }
}

#[tokio::test]
async fn split_removes_the_index_of_an_emptied_folder() {
    let (_d, vault) = vault().await;
    bees_group(&vault).await;
    vault.wiki_index().await.unwrap();
    assert!(exists(&vault, "/wiki/bees/index.md").await);
    vault.regroup(&split(), ACTOR).await.unwrap();
    assert!(!exists(&vault, "/wiki/bees/index.md").await);
    assert!(!exists(&vault, "/wiki/bees").await);
    assert!(exists(&vault, "/wiki/bees.md").await);
}

#[tokio::test]
async fn regroup_rewrites_the_index() {
    let (_d, vault) = vault().await;
    flat_wiki(&vault).await;
    vault.wiki_index().await.unwrap();
    vault.regroup(&bees_and_garden(), ACTOR).await.unwrap();
    let root = text(&vault, "/wiki/index.md").await;
    assert!(root.contains("bees/"), "{root}");
    assert!(root.contains("garden/"), "{root}");
    assert!(!root.contains("hive.md"), "{root}");
    let bees = text(&vault, "/wiki/bees/index.md").await;
    assert!(bees.contains("hive.md"), "{bees}");
    let report = vault.wiki_check().await.unwrap();
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.rule == crate::WikiRule::StaleIndex),
        "{:?}",
        report.findings
    );
}
