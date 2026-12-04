use crate::system::SystemPath;
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use futures_channel::mpsc::UnboundedSender as Sender;

use ignore::{ParallelVisitor, ParallelVisitorBuilder};
use log::{debug, error, warn};

use crate::{
    index::IndexDiff,
    nfs::{EntryData, NoteEntryData, VaultEntry, VaultPath},
    note::NoteContentData,
    NotesValidation, SearchResult,
};

struct NoteListVisitor {
    workspace_path: SystemPath,
    validation: NotesValidation,
    notes_to_delete: Arc<Mutex<HashMap<VaultPath, (NoteEntryData, NoteContentData)>>>,
    notes_to_modify: Arc<Mutex<Vec<(NoteEntryData, String)>>>,
    notes_to_add: Arc<Mutex<Vec<(NoteEntryData, String)>>>,
    /// Set when the walk could not read a folder or a note, so some notes
    /// in scope may be missing from the result.
    read_errors: Arc<AtomicBool>,
    sender: Option<Sender<SearchResult>>,
}

impl NoteListVisitor {
    fn verify_cache(&self, entry: &VaultEntry, os_path: &Path) {
        let result = match &entry.data {
            EntryData::Note(note_data) => match self.verify_cached_note(note_data, os_path) {
                Some(content) => SearchResult::note(&note_data.path, &content),
                // Read failed on a NEW (uncached) note; it simply isn't
                // indexed this pass and is retried on the next one. (A read
                // failure on a cached note returns `Some` with the cached
                // content — its index row is kept.) Don't emit a misleading
                // SearchResult to the UI.
                None => return,
            },
            EntryData::Directory(directory_data) => SearchResult::directory(&directory_data.path),
            EntryData::Attachment => SearchResult::attachment(&entry.path),
        };
        if let Some(sender) = &self.sender {
            if sender.unbounded_send(result).is_err() {
                // The consumer dropped its end mid-walk (navigated away,
                // re-sorted). Normal; the walk still finishes so the index
                // sync lands.
                debug!("browse consumer gone; entry not delivered");
            }
        }
    }

    fn has_changed_fast_check(cached: &NoteEntryData, disk: &NoteEntryData) -> bool {
        cached.size != disk.size || cached.modified_secs != disk.modified_secs
    }

    /// Returns `None` only when the file could not be read; the caller treats
    /// that as "skip this iteration" so the cached entry (if any) survives
    /// untouched and will be re-checked next time.
    fn verify_cached_note(&self, data: &NoteEntryData, os_path: &Path) -> Option<NoteContentData> {
        // Match against the canonical key: the cached rows are keyed canonical
        // (vault-relative), while a walked entry's path is absolute. Without
        // this the same note would fail to match and churn (delete + re-add)
        // on every sync.
        let cached_option = self
            .notes_to_delete
            .lock()
            .expect("notes_to_delete lock poisoned")
            .remove(&data.path.canonical());

        match cached_option {
            Some((cached_data, cached_details)) => {
                let needs_reload = match self.validation {
                    NotesValidation::Full => true,
                    NotesValidation::Fast => Self::has_changed_fast_check(&cached_data, data),
                    NotesValidation::None => false,
                };
                if !needs_reload {
                    return Some(cached_details);
                }
                match data.load_details_from_os_path(os_path) {
                    Ok(details) => {
                        let new_content = details.get_content_data();
                        if self.validation == NotesValidation::Full
                            && new_content.hash == cached_details.hash
                        {
                            return Some(cached_details);
                        }
                        self.notes_to_modify
                            .lock()
                            .expect("notes_to_modify lock poisoned")
                            .push((data.to_owned(), details.raw_text));
                        Some(new_content)
                    }
                    Err(e) => {
                        self.read_errors.store(true, Ordering::Relaxed);
                        warn!(
                            "Could not read note {}: {}; keeping its index entry",
                            data.path, e
                        );
                        // The entry stays REMOVED from `notes_to_delete` (the
                        // residue of that map becomes `IndexDiff::to_delete`)
                        // and is pushed to neither `to_add` nor `to_modify`,
                        // so the cached index row survives untouched and is
                        // re-checked on the next sync pass.
                        Some(cached_details)
                    }
                }
            }
            None => match data.load_details_from_os_path(os_path) {
                Ok(details) => {
                    let content = details.get_content_data();
                    self.notes_to_add
                        .lock()
                        .expect("notes_to_add lock poisoned")
                        .push((data.to_owned(), details.raw_text));
                    Some(content)
                }
                Err(e) => {
                    self.read_errors.store(true, Ordering::Relaxed);
                    warn!("Could not read new note {}: {}; skipping", data.path, e);
                    None
                }
            },
        }
    }
}

impl ParallelVisitor for NoteListVisitor {
    fn visit(&mut self, entry: Result<ignore::DirEntry, ignore::Error>) -> ignore::WalkState {
        match entry {
            Ok(dir) => {
                let os_path = dir.path();
                match VaultEntry::from_path_sync(&self.workspace_path, os_path) {
                    Ok(entry) => self.verify_cache(&entry, os_path),
                    Err(e) => {
                        self.read_errors.store(true, Ordering::Relaxed);
                        error!("{}", e);
                    }
                }
                ignore::WalkState::Continue
            }
            Err(e) => {
                self.read_errors.store(true, Ordering::Relaxed);
                error!("{}", e);
                ignore::WalkState::Continue
            }
        }
    }
}

pub struct NoteListVisitorBuilder {
    workspace_path: SystemPath,
    validation: NotesValidation,
    notes_to_delete: Arc<Mutex<HashMap<VaultPath, (NoteEntryData, NoteContentData)>>>,
    notes_to_modify: Arc<Mutex<Vec<(NoteEntryData, String)>>>,
    notes_to_add: Arc<Mutex<Vec<(NoteEntryData, String)>>>,
    /// Set when the walk could not read a folder or a note, so some notes
    /// in scope may be missing from the result.
    read_errors: Arc<AtomicBool>,
    sender: Option<Sender<SearchResult>>,
}

impl NoteListVisitorBuilder {
    pub fn new(
        workspace_path: &SystemPath,
        validation: NotesValidation,
        cached_notes: Vec<(NoteEntryData, NoteContentData)>,
        sender: Option<Sender<SearchResult>>,
    ) -> Self {
        let mut notes_to_delete = HashMap::new();
        for cached in cached_notes {
            // Key by canonical form so lookups from the walker (absolute paths)
            // match, and so residue keys handed to `IndexDiff::to_delete` are
            // canonical too.
            let path = cached.0.path.canonical();
            notes_to_delete.insert(path, cached);
        }
        Self {
            workspace_path: workspace_path.clone(),
            validation,
            notes_to_delete: Arc::new(Mutex::new(notes_to_delete)),
            notes_to_modify: Arc::new(Mutex::new(Vec::new())),
            notes_to_add: Arc::new(Mutex::new(Vec::new())),
            read_errors: Arc::new(AtomicBool::new(false)),
            sender,
        }
    }

    /// True when the walk could not read a folder or a note. Call it after
    /// the walker has finished.
    pub fn had_read_errors(&self) -> bool {
        self.read_errors.load(Ordering::Relaxed)
    }

    /// Consumes the builder and returns the accumulated [`IndexDiff`]. Must be
    /// called after the parallel walker has finished — at that point all
    /// visitor clones are dropped, so the inner `Arc<Mutex<...>>` are uniquely
    /// owned and we can move the Vecs out without cloning.
    pub fn into_diff(self) -> IndexDiff {
        IndexDiff {
            to_delete: take_arc_mutex(self.notes_to_delete).into_keys().collect(),
            to_add: take_arc_mutex(self.notes_to_add),
            to_modify: take_arc_mutex(self.notes_to_modify),
            cards: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn get_notes_to_delete(&self) -> Vec<VaultPath> {
        self.notes_to_delete
            .lock()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub fn get_notes_to_add(&self) -> Vec<(NoteEntryData, String)> {
        self.notes_to_add.lock().unwrap().clone()
    }

    #[cfg(test)]
    pub fn get_notes_to_modify(&self) -> Vec<(NoteEntryData, String)> {
        self.notes_to_modify.lock().unwrap().clone()
    }
}

fn take_arc_mutex<T: Default>(arc: Arc<Mutex<T>>) -> T {
    match Arc::try_unwrap(arc) {
        Ok(mutex) => mutex.into_inner().expect("visitor mutex poisoned"),
        // Walker should drop every visitor clone before returning. If a
        // worker thread leaked its visitor (e.g. mid-panic), take the data
        // via the surviving lock so the index op still completes rather
        // than aborting the whole walk.
        Err(arc) => {
            log::warn!("visitor Arc still shared after walker exit — taking via lock");
            std::mem::take(&mut *arc.lock().expect("visitor mutex poisoned"))
        }
    }
}

impl<'s> ParallelVisitorBuilder<'s> for NoteListVisitorBuilder {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(NoteListVisitor {
            workspace_path: self.workspace_path.clone(),
            validation: self.validation,
            notes_to_delete: self.notes_to_delete.clone(),
            notes_to_modify: self.notes_to_modify.clone(),
            notes_to_add: self.notes_to_add.clone(),
            read_errors: self.read_errors.clone(),
            sender: self.sender.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nfs::{create_directory, save_note};
    use futures_channel::mpsc;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_note_list_visitor_builder_new() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let validation = NotesValidation::None;
        let cached_notes = vec![];
        let (sender, _receiver) = mpsc::unbounded();

        let builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            validation,
            cached_notes,
            Some(sender),
        );

        assert_eq!(builder.workspace_path, crate::system::sys(workspace_path));
        assert_eq!(builder.validation, validation);
        assert!(builder.sender.is_some());
    }

    #[tokio::test]
    async fn test_note_list_visitor_builder_without_sender() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let validation = NotesValidation::Fast;
        let cached_notes = vec![];

        let builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            validation,
            cached_notes,
            None,
        );

        assert_eq!(builder.workspace_path, crate::system::sys(workspace_path));
        assert_eq!(builder.validation, validation);
        assert!(builder.sender.is_none());
    }

    #[tokio::test]
    async fn test_note_list_visitor_builder_with_cached_notes() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let validation = NotesValidation::Full;

        // Create some cached notes
        let note_path = VaultPath::new("cached_note.md");
        let note_content = crate::note::NoteContentData::new("Test Note".to_string(), 12345);
        let note_entry = crate::nfs::NoteEntryData {
            path: note_path.clone(),
            size: 100,
            modified_secs: 1234567890,
        };
        let cached_notes = vec![(note_entry, note_content)];

        let builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            validation,
            cached_notes,
            None,
        );

        // Test that notes are initially in the "to delete" list, keyed by their
        // canonical (vault-absolute) index identity.
        let notes_to_delete = builder.get_notes_to_delete();
        assert_eq!(notes_to_delete.len(), 1);
        assert_eq!(notes_to_delete[0], note_path.canonical());

        // Initially, no notes to add or modify
        assert_eq!(builder.get_notes_to_add().len(), 0);
        assert_eq!(builder.get_notes_to_modify().len(), 0);
    }

    #[tokio::test]
    async fn test_note_list_visitor_builder_getters() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let validation = NotesValidation::None;
        let cached_notes = vec![];

        let builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            validation,
            cached_notes,
            None,
        );

        // Test all getter methods return empty collections initially
        assert_eq!(builder.get_notes_to_delete().len(), 0);
        assert_eq!(builder.get_notes_to_add().len(), 0);
        assert_eq!(builder.get_notes_to_modify().len(), 0);
    }

    #[tokio::test]
    async fn test_note_list_visitor_builder_parallel_visitor_trait() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let validation = NotesValidation::None;
        let cached_notes = vec![];

        let mut builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            validation,
            cached_notes,
            None,
        );

        // Test that we can build a parallel visitor
        let _visitor = builder.build();
        // If this compiles and runs, the trait is implemented correctly
    }

    #[tokio::test]
    async fn test_visitor_with_real_file_operations() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let validation = NotesValidation::None;

        // Create a test note and directory
        let note_path = VaultPath::new("test_note.md");
        let dir_path = VaultPath::new("test_directory");
        let note_content = "# Test Note\n\nThis is a test note.";

        save_note(
            &crate::system::sys(workspace_path),
            &note_path,
            note_content,
        )
        .await
        .unwrap();
        create_directory(&crate::system::sys(workspace_path), &dir_path)
            .await
            .unwrap();

        let cached_notes = vec![];
        let (sender, _receiver) = mpsc::unbounded();

        let mut builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            validation,
            cached_notes,
            Some(sender),
        );

        // Create a visitor and simulate file discovery
        let _visitor = builder.build();

        // After building, we should have notes to add
        let _notes_to_add = builder.get_notes_to_add();
        // Note: The actual file walking would happen when the visitor is used with ignore::WalkParallel
        // This test verifies the builder setup works correctly

        // Cleanup
        tokio::fs::remove_file(workspace_path.join("test_note.md"))
            .await
            .ok();
        tokio::fs::remove_dir_all(workspace_path.join("test_directory"))
            .await
            .ok();
    }

    #[tokio::test]
    async fn test_note_list_visitor_different_validation_modes() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let cached_notes = vec![];

        // Test each validation mode
        let validation_modes = [
            NotesValidation::None,
            NotesValidation::Fast,
            NotesValidation::Full,
        ];

        for validation in validation_modes {
            let builder = NoteListVisitorBuilder::new(
                &crate::system::sys(workspace_path),
                validation,
                cached_notes.clone(),
                None,
            );

            assert_eq!(builder.validation, validation);

            // Ensure builder can create visitor for each validation mode
            let mut builder_mut = builder;
            let _visitor = builder_mut.build();
        }
    }

    #[tokio::test]
    async fn test_channel_communication() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();
        let validation = NotesValidation::None;
        let cached_notes = vec![];
        let (sender, mut receiver) = mpsc::unbounded();

        let _builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            validation,
            cached_notes,
            Some(sender.clone()),
        );

        // Test that we can send a search result through the channel
        let test_path = VaultPath::new("test.md");
        let test_result = SearchResult::directory(&test_path);

        sender.unbounded_send(test_result.clone()).unwrap();
        let received = receiver.try_recv().unwrap();

        assert_eq!(received.path, test_result.path);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn test_scan_multiple_markdown_files() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();

        // Create several markdown files in the root and a subdirectory
        let notes = vec![
            ("note_a.md", "# Note A\n\nFirst note content."),
            ("note_b.md", "# Note B\n\nSecond note with more text."),
            ("note_c.md", "---\ntitle: Note C\n---\n\nFrontmatter note."),
        ];
        let sub_dir = VaultPath::new("subdir");
        let sub_notes = vec![("subdir/deep.md", "# Deep Note\n\nNested note.")];

        create_directory(&crate::system::sys(workspace_path), &sub_dir)
            .await
            .unwrap();
        for (path, content) in &notes {
            save_note(
                &crate::system::sys(workspace_path),
                &VaultPath::new(*path),
                *content,
            )
            .await
            .unwrap();
        }
        for (path, content) in &sub_notes {
            save_note(
                &crate::system::sys(workspace_path),
                &VaultPath::new(*path),
                *content,
            )
            .await
            .unwrap();
        }

        // Scan with the visitor using a recursive walker (no cached notes)
        let (sender, mut receiver) = mpsc::unbounded();
        let mut builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            NotesValidation::None,
            vec![],
            Some(sender),
        );

        let walker = crate::nfs::get_file_walker(
            &crate::system::sys(workspace_path),
            &VaultPath::root(),
            true,
        );
        walker.visit(&mut builder);

        // Collect all SearchResults from the channel
        let mut results: Vec<SearchResult> = Vec::new();
        while let Ok(r) = receiver.try_recv() {
            results.push(r);
        }

        // Separate notes and directories from the results
        let note_paths: Vec<String> = results
            .iter()
            .filter_map(|r| match &r.rtype {
                crate::ResultType::Note(_) => Some(r.path.to_string()),
                _ => None,
            })
            .collect();

        let dir_paths: Vec<String> = results
            .iter()
            .filter_map(|r| match &r.rtype {
                crate::ResultType::Directory => Some(r.path.to_string()),
                _ => None,
            })
            .collect();

        // All four notes should be discovered
        assert_eq!(
            note_paths.len(),
            4,
            "Expected 4 notes, got: {:?}",
            note_paths
        );
        for expected in &["note_a.md", "note_b.md", "note_c.md", "deep.md"] {
            assert!(
                note_paths.iter().any(|p| p.contains(expected)),
                "Missing note {} in {:?}",
                expected,
                note_paths
            );
        }

        // The subdirectory should be found
        assert!(
            dir_paths.iter().any(|p| p.contains("subdir")),
            "Missing subdir in {:?}",
            dir_paths
        );

        // All notes should be in the "to add" list since there were no cached notes
        let to_add = builder.get_notes_to_add();
        assert_eq!(
            to_add.len(),
            4,
            "Expected 4 notes to add, got {}",
            to_add.len()
        );

        // Nothing to delete or modify
        assert!(builder.get_notes_to_delete().is_empty());
        assert!(builder.get_notes_to_modify().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn test_scan_detects_modified_note() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();

        let note_path = VaultPath::new("changing.md");
        let original = "# Original\n\nOriginal content.";
        save_note(&crate::system::sys(workspace_path), &note_path, original)
            .await
            .unwrap();

        // Get the entry as the walker would see it (absolute path via from_path)
        let full_path = workspace_path.join("changing.md");
        let entry = VaultEntry::from_path(&crate::system::sys(workspace_path), &full_path)
            .await
            .unwrap();
        let (note_data, content_data) = match entry.data {
            EntryData::Note(d) => {
                let details = d
                    .load_details(&crate::system::sys(workspace_path), &d.path)
                    .await
                    .unwrap();
                let cd = details.get_content_data();
                (d, cd)
            }
            _ => panic!("Expected note"),
        };

        // Overwrite with different content so the file size changes
        let updated = "# Updated\n\nThis content is deliberately much longer to change the file size on disk.";
        save_note(&crate::system::sys(workspace_path), &note_path, updated)
            .await
            .unwrap();

        // Supply the old cached entry (with the original size) to the builder
        let cached = vec![(note_data, content_data)];

        let mut builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            NotesValidation::Fast,
            cached,
            None,
        );

        let walker = crate::nfs::get_file_walker(
            &crate::system::sys(workspace_path),
            &VaultPath::root(),
            true,
        );
        walker.visit(&mut builder);

        // The note should show up as modified (size changed)
        let modified = builder.get_notes_to_modify();
        assert_eq!(
            modified.len(),
            1,
            "Expected 1 modified note, got {}",
            modified.len()
        );
        assert!(modified[0].0.path.to_string().contains("changing.md"));

        // Nothing to add (it was already cached) and nothing to delete (still on disk)
        assert!(builder.get_notes_to_add().is_empty());
        assert!(builder.get_notes_to_delete().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn test_scan_detects_deleted_note() {
        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();

        // Create a note, get its cached data, then delete it from disk
        let note_path = VaultPath::new("ephemeral.md");
        save_note(
            &crate::system::sys(workspace_path),
            &note_path,
            "# Gone soon",
        )
        .await
        .unwrap();

        let full_path = workspace_path.join("ephemeral.md");
        let entry = VaultEntry::from_path(&crate::system::sys(workspace_path), &full_path)
            .await
            .unwrap();
        let cached = match entry.data {
            EntryData::Note(d) => {
                let details = d
                    .load_details(&crate::system::sys(workspace_path), &d.path)
                    .await
                    .unwrap();
                vec![(d, details.get_content_data())]
            }
            _ => panic!("Expected note"),
        };

        // Remove the file from disk
        tokio::fs::remove_file(workspace_path.join("ephemeral.md"))
            .await
            .unwrap();

        let mut builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            NotesValidation::None,
            cached,
            None,
        );

        let walker = crate::nfs::get_file_walker(
            &crate::system::sys(workspace_path),
            &VaultPath::root(),
            true,
        );
        walker.visit(&mut builder);

        // The note should appear in the delete list (cached but not on disk)
        let to_delete = builder.get_notes_to_delete();
        assert_eq!(to_delete.len(), 1);
        assert!(to_delete[0].to_string().contains("ephemeral.md"));

        assert!(builder.get_notes_to_add().is_empty());
        assert!(builder.get_notes_to_modify().is_empty());
    }

    /// A cached note that is still on disk but momentarily unreadable must
    /// NOT land in `to_delete` (regression: the old error branch re-inserted
    /// it into the delete map, wiping a live note's index rows on a
    /// transient read failure). It must not be added or modified either —
    /// the cached index row survives untouched until the next pass.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn test_unreadable_cached_note_is_not_deleted() {
        use std::os::unix::fs::PermissionsExt;

        let temp_dir = TempDir::new().unwrap();
        let workspace_path = temp_dir.path();

        let note_path = VaultPath::new("locked.md");
        save_note(
            &crate::system::sys(workspace_path),
            &note_path,
            "# Locked\n\nStill here.",
        )
        .await
        .unwrap();

        // Capture the cached entry as a previous index pass would have.
        let full_path = workspace_path.join("locked.md");
        let entry = VaultEntry::from_path(&crate::system::sys(workspace_path), &full_path)
            .await
            .unwrap();
        let cached = match entry.data {
            EntryData::Note(d) => {
                let details = d
                    .load_details(&crate::system::sys(workspace_path), &d.path)
                    .await
                    .unwrap();
                vec![(d, details.get_content_data())]
            }
            _ => panic!("Expected note"),
        };

        // Make the file unreadable, then run a Full-validation scan (which
        // must try to reload the content and hit the read error).
        let mut perms = std::fs::metadata(&full_path).unwrap().permissions();
        perms.set_mode(0o000);
        std::fs::set_permissions(&full_path, perms).unwrap();

        let mut builder = NoteListVisitorBuilder::new(
            &crate::system::sys(workspace_path),
            NotesValidation::Full,
            cached,
            None,
        );
        let walker = crate::nfs::get_file_walker(
            &crate::system::sys(workspace_path),
            &VaultPath::root(),
            true,
        );
        walker.visit(&mut builder);

        // Restore permissions so TempDir cleanup works.
        let mut perms = std::fs::metadata(&full_path).unwrap().permissions();
        perms.set_mode(0o644);
        std::fs::set_permissions(&full_path, perms).unwrap();

        // The note is still on disk: it must survive in the index.
        assert!(
            builder.get_notes_to_delete().is_empty(),
            "transient read failure must not delete a live note from the index"
        );
        assert!(builder.get_notes_to_add().is_empty());
        assert!(builder.get_notes_to_modify().is_empty());
    }
}
