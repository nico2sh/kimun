//! Core runs on any executor (design/adr/0092): this test drives a vault with
//! `futures_executor::block_on` and no tokio runtime anywhere. Nothing in this
//! file may name tokio, even though tokio is a dev-dependency of the crate.

use futures_util::TryStreamExt;
use kimun_core::nfs::VaultPath;
use kimun_core::workspace::Workspace;
use kimun_core::{EditOrigin, ResultType, SystemPath, VaultBrowseOptionsBuilder};

#[test]
fn a_vault_works_without_a_tokio_runtime() {
    let notes = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let root = SystemPath::try_absolute(notes.path()).unwrap();
    let cache_dir = SystemPath::try_absolute(cache.path()).unwrap();

    futures_executor::block_on(async {
        let vault = Workspace::new("plain", root)
            .open(&cache_dir, EditOrigin::Person)
            .await
            .expect("open the workspace");
        vault.validate_and_init().await.expect("validate and init");

        let path = VaultPath::note_path_from("hello.md");
        vault
            .create_note(&path, "# Hello\n")
            .await
            .expect("create the note");
        let (_, version) = vault
            .load_note_versioned(&path)
            .await
            .expect("load the note");
        vault
            .save_note_checked(&path, "# Hello\nexecutorless words\n", version)
            .await
            .expect("checked save");

        let found = vault
            .search_notes("executorless")
            .await
            .expect("search notes");
        assert!(
            found.iter().any(|(entry, _)| entry.path.is_like(&path)),
            "the search finds the note: {found:?}"
        );

        let options = VaultBrowseOptionsBuilder::new(&VaultPath::root())
            .recursive(true)
            .build();
        let entries: Vec<_> = vault
            .browse_vault_stream(options)
            .try_collect()
            .await
            .expect("browse the vault");
        assert!(
            entries
                .iter()
                .any(|e| matches!(e.rtype, ResultType::Note(_)) && e.path.is_like(&path)),
            "the browse finds the note: {entries:?}"
        );

        let first = vault.vault_id().await.expect("vault id");
        let again = vault.vault_id().await.expect("vault id again");
        assert_eq!(first, again, "the vault id is stable");
    });
}
