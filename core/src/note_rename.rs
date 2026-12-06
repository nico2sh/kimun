//! NoteRename — renames a note and rewrites every note link pointing at it.
//!
//! One call, [`NoteRename::rename`], owns the whole operation: locks, the
//! filesystem move, the link rewrites, the index commit. The stages inside are
//! compiler-enforced — each consumes the previous, so running them out of
//! order is a compile error, not a broken vault:
//!
//! 1. *scout* — one index query for the notes linking to the source (the
//!    victims). When the source is a wiki source, the wiki pages that may
//!    cite it join the victims (see [`NoteRename::citing_pages`]).
//! 2. *lock* — source, destination and every victim are locked for the rest
//!    of the rename (in a stable order, so two overlapping renames can't
//!    deadlock), so a concurrent in-process write to any of them can't
//!    interleave with what follows (lost update / stale backup).
//! 3. *prepare* — look up the notes named like the source or the destination
//!    (the facts the pure rewriter needs: is a name link ambiguous, which
//!    suffix names the destination alone), read every victim, rewrite its
//!    links in memory (and the `sources` entries that cite a renamed wiki
//!    source, in the same text), and take a fail-closed backup of each note
//!    about to change. No filesystem mutation: a failure here aborts the
//!    rename cleanly.
//! 4. *move* — rename the source note on disk. If this fails, victims remain
//!    untouched and the index is unchanged: clean abort.
//! 5. *commit* — write the rewritten victims (concurrency-bounded) and rewrite
//!    the renamed note's self-links at its new path (after a move, its other
//!    relative links and the relative `resource` of each OKF source too, so
//!    they keep their targets).
//! 6. *index* — one atomic index operation: rename the source rows and update
//!    each victim's chunks and links. If this fails, the filesystem is
//!    consistent with the rename but the index is stale — the next sync pass
//!    corrects it.
//!
//! Failure atomicity is therefore: nothing on disk changes before step 4;
//! after step 4 the vault is renamed and the rest is convergent.

use crate::system::SystemPath;

use futures_util::stream::StreamExt;

use crate::error::{FSError, VaultError};
use crate::index::NoteIndex;
use crate::nfs::{self, NoteEntryData, VaultPath};
use crate::note;
use crate::note_locks::NoteLocks;

/// Maximum number of concurrent FS read/write tasks while rewriting. Caps
/// file-descriptor pressure on hub-style notes with thousands of links.
/// Sized well below typical soft `ulimit -n` (256 on macOS, 1024 on Linux)
/// while still parallelizing enough to hide per-syscall latency.
const REWRITE_IO_CONCURRENCY: usize = 32;

/// Entry point: a rename over one vault. Cheap to construct per call.
pub(crate) struct NoteRename<'a> {
    index: &'a NoteIndex,
    workspace_path: &'a SystemPath,
    /// Whether `prepare` takes a pre-change backup of every note about to be
    /// rewritten (rename's collateral rewrites are automated edits).
    backup: bool,
    locks: &'a NoteLocks,
    /// Set when the renamed note is a wiki source: the wiki pages that may
    /// cite it. Each one joins the victims, and its `sources` entries are
    /// rewritten to follow the note.
    citing: Option<Vec<VaultPath>>,
    /// Where each backup `prepare` writes is added, when set.
    backup_log: Option<nfs::BackupLog>,
}

impl<'a> NoteRename<'a> {
    pub(crate) fn new(
        index: &'a NoteIndex,
        workspace_path: &'a SystemPath,
        backup: bool,
        locks: &'a NoteLocks,
    ) -> Self {
        Self {
            index,
            workspace_path,
            backup,
            locks,
            citing: None,
            backup_log: None,
        }
    }

    /// Adds each backup the rename writes to `log`, when it is set.
    pub(crate) fn backup_log(mut self, log: Option<nfs::BackupLog>) -> Self {
        self.backup_log = log;
        self
    }

    /// Marks the rename as the move of a wiki source. `pages` are the wiki
    /// pages that may cite it. They are locked, backed up, written and
    /// re-indexed with the backlinking notes. A page whose `sources` entries
    /// need no change, or whose frontmatter refuses the edit, is not written.
    /// `None` leaves the rename as a plain note rename.
    pub(crate) fn citing_pages(mut self, pages: Option<Vec<VaultPath>>) -> Self {
        self.citing = pages;
        self
    }

    /// Renames the note `from` to `to`, rewriting links to it (wikilinks,
    /// Markdown links, and the note's own self-links) in every backlinking
    /// note so they keep pointing at the renamed note — by the rules of
    /// `walk::retarget_links`: an ambiguous name link is left alone, a move
    /// keeping a unique name rewrites no name link. Fails if `to` already
    /// exists. See the module docs for the stage order and what each failure
    /// leaves behind.
    ///
    /// Paths are flattened internally, so callers may pass them as-is.
    pub(crate) async fn rename(self, from: &VaultPath, to: &VaultPath) -> Result<(), VaultError> {
        let from = from.flatten();
        let to = to.flatten();
        let index = self.index;
        let workspace_path = self.workspace_path;
        let locks = self.locks;

        let scouted = self.scout(&from, &to).await?;
        let _guards = locks
            .lock_notes(
                std::iter::once(&from)
                    .chain(std::iter::once(&to))
                    .chain(scouted.victims().iter()),
            )
            .await;

        let prepared = scouted.prepare().await?;

        nfs::rename_note(workspace_path, &from, &to)
            .await
            .map_err(rename_dest_err)?;

        // Stage 4b: the note moved on disk — keep its pin pointing at it.
        // Best-effort: a pin-file failure never fails the rename.
        crate::nfs::pinned_notes::on_note_renamed(workspace_path, &from, &to).await;
        crate::nfs::cards::on_note_renamed(workspace_path, &from, &to).await;

        let notes_with_text = prepared.commit().await?;

        index.rename_note(&from, &to, &notes_with_text).await?;

        Ok(())
    }

    /// The notes other than `from` whose text a rename of `from` to `to`
    /// would change: the scout and prepare stages without a backup, a lock
    /// or a write. The renamed note's own self-links are not counted.
    pub(crate) async fn changed_notes(
        self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let scouted = self.scout(from, to).await?;
        let (_, updates) = scouted.rewrites().await?;
        Ok(updates.into_iter().map(|(path, _)| path).collect())
    }

    /// Every note but `from` and `to` named like either, canonical: what
    /// the pure link rewriter needs to know about the vault.
    async fn namesakes(
        &self,
        from: &VaultPath,
        to: &VaultPath,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let mut names = vec![from.get_name()];
        if to.get_name() != names[0] {
            names.push(to.get_name());
        }
        let (from, to) = (from.canonical(), to.canonical());
        let mut namesakes = Vec::new();
        for name in names {
            namesakes.extend(
                self.index
                    .search_note_by_name(name)
                    .await?
                    .into_iter()
                    .map(|(entry, _)| entry.path.canonical())
                    .filter(|path| *path != from && *path != to),
            );
        }
        Ok(namesakes)
    }

    /// Stage 1: query the index once for the notes linking to `from`. The
    /// source itself is excluded — its self-links are rewritten at the new
    /// path during [`Prepared::commit`], never written back to `from` (which
    /// would resurrect a file at the old path).
    ///
    /// The wiki pages that may cite a renamed source join the victims, once
    /// each, so a page that also links to the note is written once with both
    /// changes.
    async fn scout(mut self, from: &VaultPath, to: &VaultPath) -> Result<Scouted<'a>, VaultError> {
        let from = from.flatten();
        let to = to.flatten();
        let mut victims: Vec<VaultPath> = self
            .index
            .get_backlinks(&from)
            .await?
            .into_iter()
            .map(|(e, _)| e.path)
            .filter(|p| *p != from)
            .collect();
        let citing: Vec<VaultPath> = self
            .citing
            .take()
            .unwrap_or_default()
            .iter()
            .map(VaultPath::flatten)
            .filter(|page| !page.is_like(&from))
            .collect();
        for page in &citing {
            if !victims.iter().any(|v| v.is_like(page)) {
                victims.push(page.clone());
            }
        }
        Ok(Scouted {
            base: self,
            from,
            to,
            victims,
            citing,
        })
    }
}

/// Maps a "destination exists" filesystem error into the vault-level
/// "destination path already exists" error every rename reports.
pub(crate) fn rename_dest_err(e: FSError) -> VaultError {
    match e {
        FSError::AlreadyExists { path } => VaultError::FSError(FSError::InvalidPath {
            path: path.to_string(),
            message: "Destination path already exists".to_string(),
        }),
        other => VaultError::FSError(other),
    }
}

/// Stage 1 output: the victim list is known; nothing has been read or
/// written. The victims (plus source and destination) are locked before
/// [`prepare`](Self::prepare).
struct Scouted<'a> {
    base: NoteRename<'a>,
    from: VaultPath,
    to: VaultPath,
    victims: Vec<VaultPath>,
    /// The wiki pages that may cite the renamed source, also in `victims`.
    /// Their `sources` entries that name it are rewritten too. Empty for a
    /// note that is not a wiki source.
    citing: Vec<VaultPath>,
}

impl<'a> Scouted<'a> {
    /// The notes whose links will be rewritten. For lock acquisition.
    fn victims(&self) -> &[VaultPath] {
        &self.victims
    }

    /// Reads every victim and rewrites its links to `from` in memory. Returns
    /// the namesakes the rewriter used and the victims whose text changed,
    /// with their new text. I/O is concurrency-bounded. Writes nothing.
    async fn rewrites(&self) -> Result<(Vec<VaultPath>, Vec<(VaultPath, String)>), VaultError> {
        let Self {
            base,
            from,
            to,
            victims,
            citing,
        } = self;

        // The index facts the pure rewriter needs: every other note named
        // like `from` or `to`, so it can tell a link that led to `from` alone
        // from an ambiguous one, and write `to` by a suffix naming it alone.
        let namesakes = base.namesakes(from, to).await?;
        let workspace = base.workspace_path;
        // Owned paths: a closure over `&VaultPath` makes the future fail the
        // `Send` check of callers that spawn a rename.
        let updates: Vec<(VaultPath, String)> = run_bounded(victims.iter().cloned().map(|path| {
            let namesakes = &namesakes;
            async move {
                let text = nfs::load_note(workspace, &path).await?;
                let (mut updated, mut changed) =
                    note::replace_note_links(&text, &path, from, to, namesakes);
                // A page that cites the renamed source follows it in the
                // same write. A refused frontmatter leaves the entries alone.
                if citing.iter().any(|c| c.is_like(&path)) {
                    let moved = |t: &VaultPath| t.relocated(from, to);
                    if let Some(cited) = crate::wiki_okf::retarget_sources(
                        &nfs::to_lf(&updated),
                        &path,
                        &path,
                        moved,
                    ) {
                        updated = cited;
                        changed = true;
                    }
                }
                Ok(changed.then_some((path, updated)))
            }
        }))
        .await?
        .into_iter()
        .flatten()
        .collect();
        Ok((namesakes, updates))
    }

    /// Stage 3: read every victim and rewrite its links to `from` in memory,
    /// keeping only the ones whose content actually changed; then take a
    /// fail-closed backup of each changed victim plus the source (its
    /// self-links are rewritten at the new path during commit). I/O is
    /// concurrency-bounded. No filesystem mutation happens here — a failure
    /// aborts the rename cleanly.
    async fn prepare(self) -> Result<Prepared<'a>, VaultError> {
        let (namesakes, updates) = self.rewrites().await?;
        let Self { base, from, to, .. } = self;

        // Back up the pre-rewrite content of every note this rename will
        // modify — the changed victims, plus the source itself. Done before
        // any FS mutation so a backup failure aborts cleanly (fail-closed).
        // These writes go through nfs directly (not NoteVault::save_note),
        // so the backup gate is applied explicitly here.
        if base.backup {
            for path in updates.iter().map(|(p, _)| p).chain(std::iter::once(&from)) {
                let backup = nfs::backup_note(base.workspace_path, path).await?;
                if let Some(log) = &base.backup_log {
                    log.push(backup.as_ref());
                }
            }
        }

        Ok(Prepared {
            workspace_path: base.workspace_path,
            from,
            to,
            namesakes,
            updates,
        })
    }
}

/// Stage 3 output: every rewritten body is in memory and backed up. The
/// source note is renamed on disk next, then [`commit`](Self::commit).
struct Prepared<'a> {
    workspace_path: &'a SystemPath,
    from: VaultPath,
    to: VaultPath,
    /// The other notes named like `from` or `to` (see [`NoteRename::namesakes`]).
    namesakes: Vec<VaultPath>,
    updates: Vec<(VaultPath, String)>,
}

impl Prepared<'_> {
    /// Stage 5: write the rewritten victims (concurrency-bounded, each
    /// file's text moved into its task without cloning), then rewrite any
    /// self-links inside the renamed note at its new location. Returns the
    /// updated `(entry, text)` pairs ready for the index commit.
    async fn commit(self) -> Result<Vec<(NoteEntryData, String)>, VaultError> {
        let Self {
            workspace_path,
            from,
            to,
            namesakes,
            updates,
        } = self;

        let mut out = run_bounded(updates.into_iter().map(|(path, text)| async move {
            // The written body, not `text`: a CRLF note is stored with the
            // endings it had, and what gets indexed has to be what is on disk.
            let (entry, written) = nfs::save_note(workspace_path, &path, &text).await?;
            Ok((entry, written))
        }))
        .await?;

        // Self-links inside the renamed file, rewritten at its new location;
        // after a move its other relative links too, so they keep their
        // targets from the new folder.
        // The relative `resource` of each OKF source is rewritten in the
        // same save, so the one backup of the source covers both.
        let text = nfs::load_note(workspace_path, &to).await?;
        let (mut updated, mut changed) =
            note::replace_note_links(&text, &from, &from, &to, &namesakes);
        // LF first, as for the victims: the frontmatter edit reads LF text.
        // The save puts the note's own endings back.
        if let Some(moved) = crate::wiki_okf::move_sources(&nfs::to_lf(&updated), &from, &to) {
            updated = moved;
            changed = true;
        }
        if changed {
            let (entry, written) = nfs::save_note(workspace_path, &to, &updated).await?;
            out.push((entry, written));
        }

        Ok(out)
    }
}

/// Drives `futs` with at most [`REWRITE_IO_CONCURRENCY`] in flight and
/// collects the results, failing fast on the first error. The single
/// bounded-I/O loop both [`Scouted::prepare`] (reads) and
/// [`Prepared::commit`] (writes) drain through, so concurrency and
/// error-propagation behaviour cannot drift between the two stages.
async fn run_bounded<T>(
    futs: impl Iterator<Item = impl std::future::Future<Output = Result<T, VaultError>>>,
) -> Result<Vec<T>, VaultError> {
    let mut stream = futures_util::stream::iter(futs).buffered(REWRITE_IO_CONCURRENCY);
    let mut out = Vec::new();
    while let Some(item) = stream.next().await {
        out.push(item?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::NoteRename;
    use crate::index::NoteIndex;
    use crate::nfs::{self, VaultPath};
    use crate::note::NoteDetails;
    use crate::note_locks::NoteLocks;
    use crate::system::{sys, SystemPath};
    use crate::IndexFile;
    use tempfile::TempDir;

    struct Fixture {
        _dir: TempDir,
        ws: SystemPath,
        index: NoteIndex,
        locks: NoteLocks,
    }

    impl Fixture {
        async fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let ws = sys(dir.path());
            let index = NoteIndex::open(&IndexFile::legacy_in_workspace(&ws))
                .await
                .unwrap();
            Self {
                _dir: dir,
                ws,
                index,
                locks: NoteLocks::default(),
            }
        }

        /// Writes a note to disk and indexes it, the way a saved note is.
        async fn note(&self, path: &str, text: &str) -> VaultPath {
            let path = VaultPath::new(path);
            let (entry, written) = nfs::save_note(&self.ws, &path, text).await.unwrap();
            self.index
                .save_note(&entry, &NoteDetails::new(&path, written))
                .await
                .unwrap();
            path
        }

        fn rename(&self, backup: bool) -> NoteRename<'_> {
            NoteRename::new(&self.index, &self.ws, backup, &self.locks)
        }

        async fn text(&self, path: &str) -> String {
            nfs::load_note(&self.ws, &VaultPath::new(path))
                .await
                .unwrap()
        }

        async fn backlinks(&self, path: &str) -> Vec<VaultPath> {
            self.index
                .get_backlinks(&VaultPath::new(path))
                .await
                .unwrap()
                .into_iter()
                .map(|(e, _)| e.path)
                .collect()
        }
    }

    #[tokio::test]
    async fn rename_moves_the_note_and_rewrites_victims_self_links_and_index() {
        let f = Fixture::new().await;
        let target = f
            .note("/target.md", "# Target\nSee [[target]] myself.")
            .await;
        f.note("/referrer.md", "See [[target]] and [link](target.md).")
            .await;
        f.note("/unrelated.md", "Nothing to see [[other]].").await;

        f.rename(false)
            .rename(&target, &VaultPath::new("/renamed.md"))
            .await
            .unwrap();

        assert!(!f.ws.join("target.md").exists());
        assert_eq!(
            f.text("/renamed.md").await,
            "# Target\nSee [[renamed]] myself."
        );
        assert_eq!(
            f.text("/referrer.md").await,
            "See [[renamed]] and [link](renamed.md)."
        );
        assert_eq!(f.text("/unrelated.md").await, "Nothing to see [[other]].");

        assert!(f.backlinks("/target.md").await.is_empty());
        let mut linkers = f.backlinks("/renamed.md").await;
        linkers.sort();
        assert_eq!(
            linkers,
            vec![
                VaultPath::new("/referrer.md"),
                VaultPath::new("/renamed.md")
            ]
        );
    }

    #[tokio::test]
    async fn changed_notes_lists_the_rewritten_victims_and_writes_nothing() {
        let f = Fixture::new().await;
        let target = f.note("/wiki/hive.md", "# Hive\nSee [[hive]].").await;
        f.note("/notes/day.md", "See [[/wiki/hive]].").await;
        f.note("/notes/other.md", "See [[hive]].").await;

        let changed = f
            .rename(true)
            .changed_notes(&target, &VaultPath::new("/wiki/bees/hive.md"))
            .await
            .unwrap();

        // A move that keeps a unique name rewrites no name link.
        assert_eq!(changed, vec![VaultPath::new("/notes/day.md")]);
        assert!(f.ws.join("wiki").join("hive.md").exists());
        assert_eq!(f.text("/notes/day.md").await, "See [[/wiki/hive]].");
        assert!(!backups_dir(&f.ws).exists());
    }

    #[tokio::test]
    async fn move_rewrites_the_relative_resources_of_the_moved_note() {
        let f = Fixture::new().await;
        let page = f
            .note(
                "/wiki/a.md",
                "---\ntitle: A\nsources:\n  - resource: sources/x.md\n    id: x\n  - resource: https://e.com\n# kept\ntags: [a]\n---\n# A\n",
            )
            .await;

        f.rename(true)
            .rename(&page, &VaultPath::new("/wiki/bees/a.md"))
            .await
            .unwrap();

        assert_eq!(
            f.text("/wiki/bees/a.md").await,
            "---\ntitle: A\nsources:\n  - resource: ../sources/x.md\n    id: x\n  - resource: https://e.com\n# kept\ntags: [a]\n---\n# A\n"
        );
    }

    #[tokio::test]
    async fn move_leaves_sources_that_are_not_a_list_of_maps() {
        let f = Fixture::new().await;
        let texts = [
            ("/wiki/a.md", "---\nsources: sources/x.md\n---\n# A\n"),
            ("/wiki/b.md", "---\nsources:\n  - sources/x.md\n---\n# B\n"),
            ("/wiki/c.md", "+++\nsources = \"sources/x.md\"\n+++\n# C\n"),
            ("/wiki/d.md", "# D\n\nresource: sources/x.md\n"),
            (
                "/wiki/e.md",
                "---\nsources:\n  - resource: /sources/x.md\n---\n# E\n",
            ),
        ];
        for (path, text) in texts {
            let page = f.note(path, text).await;
            let to = VaultPath::new("/wiki/bees").append(&VaultPath::new(page.get_name()));
            f.rename(false).rename(&page, &to).await.unwrap();
            assert_eq!(f.text(&to.to_string()).await, text, "{path}");
        }
    }

    fn backups_dir(ws: &SystemPath) -> std::path::PathBuf {
        ws.as_path().join(".kimun").join("backups")
    }

    #[tokio::test]
    async fn rename_backs_up_victims_and_source_before_touching_disk() {
        let f = Fixture::new().await;
        let target = f.note("/target.md", "I am target").await;
        f.note("/referrer.md", "See [[target]].").await;
        f.note("/unrelated.md", "See [[other]].").await;

        f.rename(true)
            .rename(&target, &VaultPath::new("/renamed.md"))
            .await
            .unwrap();

        let date = crate::dates::format_iso_date(chrono::Utc::now().date_naive());
        let day = backups_dir(&f.ws).join(date);
        assert_eq!(
            std::fs::read_to_string(day.join("referrer.md")).unwrap(),
            "See [[target]]."
        );
        assert_eq!(
            std::fs::read_to_string(day.join("target.md")).unwrap(),
            "I am target"
        );
        assert!(
            !day.join("unrelated.md").exists(),
            "a note whose links did not change is not backed up"
        );
    }

    #[tokio::test]
    async fn rename_with_backups_off_writes_no_backup() {
        let f = Fixture::new().await;
        let target = f.note("/target.md", "I am target").await;
        f.note("/referrer.md", "See [[target]].").await;

        f.rename(false)
            .rename(&target, &VaultPath::new("/renamed.md"))
            .await
            .unwrap();

        assert!(!backups_dir(&f.ws).exists());
    }

    #[tokio::test]
    async fn rename_to_existing_destination_fails_leaving_victims_and_index_untouched() {
        let f = Fixture::new().await;
        let target = f.note("/target.md", "I am target").await;
        f.note("/taken.md", "already here").await;
        f.note("/referrer.md", "See [[target]].").await;

        let err = f
            .rename(false)
            .rename(&target, &VaultPath::new("/taken.md"))
            .await
            .unwrap_err();

        assert!(
            err.to_string().contains("already exists"),
            "unexpected error: {err}"
        );
        assert_eq!(f.text("/target.md").await, "I am target");
        assert_eq!(f.text("/taken.md").await, "already here");
        assert_eq!(f.text("/referrer.md").await, "See [[target]].");
        assert_eq!(
            f.backlinks("/target.md").await,
            vec![VaultPath::new("/referrer.md")]
        );
    }

    #[tokio::test]
    async fn unreadable_victim_aborts_before_any_disk_change() {
        let f = Fixture::new().await;
        let target = f.note("/target.md", "I am target").await;
        f.note("/referrer.md", "See [[target]].").await;
        f.note("/other.md", "Also [[target]].").await;
        // The index still lists referrer as a victim, but on disk it is now a
        // directory: reading it during prepare fails.
        let referrer = f.ws.as_path().join("referrer.md");
        std::fs::remove_file(&referrer).unwrap();
        std::fs::create_dir(&referrer).unwrap();

        f.rename(true)
            .rename(&target, &VaultPath::new("/renamed.md"))
            .await
            .unwrap_err();

        assert_eq!(f.text("/target.md").await, "I am target");
        assert!(!f.ws.as_path().join("renamed.md").exists());
        assert_eq!(f.text("/other.md").await, "Also [[target]].");
        assert!(
            !backups_dir(&f.ws).exists(),
            "no backup is taken when prepare aborts"
        );
        let mut linkers = f.backlinks("/target.md").await;
        linkers.sort();
        assert_eq!(
            linkers,
            vec![VaultPath::new("/other.md"), VaultPath::new("/referrer.md")]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unwritable_victim_fails_after_the_move_with_the_index_still_at_the_old_path() {
        use std::os::unix::fs::PermissionsExt;

        let f = Fixture::new().await;
        let target = f.note("/target.md", "I am target").await;
        f.note("/referrer.md", "See [[target]].").await;
        let referrer = f.ws.as_path().join("referrer.md");
        std::fs::set_permissions(&referrer, std::fs::Permissions::from_mode(0o444)).unwrap();

        let result = f
            .rename(false)
            .rename(&target, &VaultPath::new("/renamed.md"))
            .await;
        // Restore so the temp dir can be cleaned up even if the assertions fail.
        std::fs::set_permissions(&referrer, std::fs::Permissions::from_mode(0o644)).unwrap();
        result.unwrap_err();

        // The move happened; the victim keeps its old link; the index was not
        // committed, so it still describes the old path.
        assert!(!f.ws.as_path().join("target.md").exists());
        assert_eq!(f.text("/renamed.md").await, "I am target");
        assert_eq!(f.text("/referrer.md").await, "See [[target]].");
        assert_eq!(
            f.backlinks("/target.md").await,
            vec![VaultPath::new("/referrer.md")]
        );
        assert!(f.backlinks("/renamed.md").await.is_empty());
    }

    #[tokio::test]
    async fn rename_keeps_the_pin_on_the_note() {
        let fx = Fixture::new().await;
        let from = fx.note("old.md", "body").await;
        crate::nfs::pinned_notes::write_pinned_notes(&fx.ws, std::slice::from_ref(&from))
            .await
            .unwrap();
        let to = VaultPath::new("new.md");
        NoteRename::new(&fx.index, &fx.ws, false, &fx.locks)
            .rename(&from, &to)
            .await
            .unwrap();
        let pins = crate::nfs::pinned_notes::read_pinned_notes(&fx.ws)
            .await
            .unwrap();
        // Pins are stored canonical (vault-absolute), regardless of the
        // relative form `to` was built with.
        assert_eq!(pins, vec![VaultPath::new("/new.md")]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_renames_sharing_a_victim_both_land() {
        let f = Fixture::new().await;
        let a = f.note("/a.md", "A").await;
        let b = f.note("/b.md", "B").await;
        f.note("/hub.md", "[[a]] and [[b]]").await;

        let a2 = VaultPath::new("/a2.md");
        let b2 = VaultPath::new("/b2.md");
        let (ra, rb) = tokio::join!(
            f.rename(false).rename(&a, &a2),
            f.rename(false).rename(&b, &b2),
        );
        ra.unwrap();
        rb.unwrap();

        assert_eq!(f.text("/hub.md").await, "[[a2]] and [[b2]]");
        assert_eq!(f.backlinks("/a2.md").await, vec![VaultPath::new("/hub.md")]);
        assert_eq!(f.backlinks("/b2.md").await, vec![VaultPath::new("/hub.md")]);
    }

    /// The link rows the index would record for `text` at `path`, as
    /// `links_of` reports them.
    fn walked_links(path: &VaultPath, text: &str) -> Vec<(String, String, String)> {
        let (_, links) = crate::note::content_extractor::get_chunks_and_links(path, text);
        let mut rows: Vec<(String, String, String)> = links
            .iter()
            .filter_map(|l| match &l.ltype {
                crate::note::LinkType::Note(t) => {
                    let form = if t.is_name() { "name" } else { "path" };
                    Some((t.path().to_string(), t.name(), form.to_string()))
                }
                _ => None,
            })
            .collect();
        rows.sort();
        rows
    }

    // The rename rewrites every link the index records
    // as pointing at the renamed note — a wikilink with a section, block or
    // padding, a markdown link with a section or spaces in its destination,
    // a reference definition — keeping what surrounds the name as written.
    // Afterwards, for every note, the index's link rows equal what a walk of
    // the text on disk records: no row points where the text does not.
    #[tokio::test]
    async fn rename_rewrites_every_link_the_index_records_and_the_index_matches_the_text() {
        let f = Fixture::new().await;
        let plan = f
            .note("/work/plan.md", "# Plan\n[me](plan.md#top) [[Plan^b]]")
            .await;
        let david = f.note("/people/david h.md", "# David").await;
        let victims = [
            (
                "/work/a.md",
                "[[Plan#Goals|g]] [[ Plan ]] [[Plan^blk]] ![[plan#x]] [x](plan.md#goals)\n\n\
                 [y](/work/plan.md) [z](../work/plan.md \"T\") [r]\n\n[r]: plan.md#s\n",
            ),
            (
                "/journal/b.md",
                "[D](../people/David H.md) and [E](../people/david h.md#bio) `[[Plan]]`\n\n\
                 ```\n[[Plan]]\n```\n\n\t- [[plan]] in an outline\n",
            ),
            ("/work/c.md", "Only [[plan#Goals]] here, and [[other]]."),
        ];
        for (path, text) in victims {
            f.note(path, text).await;
        }

        f.rename(false)
            .rename(&plan, &VaultPath::new("/work/roadmap.md"))
            .await
            .unwrap();
        f.rename(false)
            .rename(&david, &VaultPath::new("/people/david hu.md"))
            .await
            .unwrap();

        assert_eq!(
            f.text("/work/a.md").await,
            "[[roadmap#Goals|g]] [[ roadmap ]] [[roadmap^blk]] ![[roadmap#x]] \
             [x](roadmap.md#goals)\n\n[y](/work/roadmap.md) [z](../work/roadmap.md \"T\") \
             [r]\n\n[r]: roadmap.md#s\n"
        );
        assert_eq!(
            f.text("/journal/b.md").await,
            "[D](../people/david hu.md) and [E](../people/david hu.md#bio) `[[Plan]]`\n\n\
             ```\n[[Plan]]\n```\n\n\t- [[roadmap]] in an outline\n"
        );
        assert_eq!(
            f.text("/work/c.md").await,
            "Only [[roadmap#Goals]] here, and [[other]]."
        );
        assert_eq!(
            f.text("/work/roadmap.md").await,
            "# Plan\n[me](roadmap.md#top) [[roadmap^b]]"
        );
        for path in [
            "/work/a.md",
            "/journal/b.md",
            "/work/c.md",
            "/work/roadmap.md",
        ] {
            let path = VaultPath::new(path);
            let text = nfs::load_note(&f.ws, &path).await.unwrap();
            assert_eq!(
                f.index.links_of(&path).await,
                walked_links(&path, &text),
                "{path}: {text:?}"
            );
        }
    }

    /// After a rename, every listed note's index link rows equal what a walk
    /// of its text on disk records.
    async fn assert_index_matches_text(f: &Fixture, paths: &[&str]) {
        for path in paths {
            let path = VaultPath::new(path);
            let text = nfs::load_note(&f.ws, &path).await.unwrap();
            assert_eq!(
                f.index.links_of(&path).await,
                walked_links(&path, &text),
                "{path}: {text:?}"
            );
        }
    }

    /// Two notes named `dup`, and a linker using every form.
    async fn duplicates() -> Fixture {
        let f = Fixture::new().await;
        f.note("/dup.md", "root dup").await;
        f.note("/work/dup.md", "# Work dup\n[s](sibling.md) [[sibling]]")
            .await;
        f.note("/work/sibling.md", "sibling").await;
        f.note("/other/dup.md", "other dup").await;
        f.note(
            "/journal/today.md",
            "[[dup]] [[work/dup]] [x](/work/dup.md) [[other/dup]] [y](../work/dup.md#s)",
        )
        .await;
        f
    }

    // Renaming one of several same-named notes: the ambiguous bare link
    // is left alone, the suffix and path links follow it, a link naming
    // another `dup` is untouched.
    #[tokio::test]
    async fn rename_of_a_duplicate_rewrites_only_the_links_that_led_to_it() {
        let f = duplicates().await;
        f.rename(false)
            .rename(
                &VaultPath::new("/work/dup.md"),
                &VaultPath::new("/work/dup2.md"),
            )
            .await
            .unwrap();

        assert_eq!(
            f.text("/journal/today.md").await,
            "[[dup]] [[work/dup2]] [x](/work/dup2.md) [[other/dup]] [y](../work/dup2.md#s)"
        );
        assert_eq!(
            f.text("/work/dup2.md").await,
            "# Work dup\n[s](sibling.md) [[sibling]]"
        );
        assert_eq!(
            f.backlinks("/work/dup2.md").await,
            vec![VaultPath::new("/journal/today.md")]
        );
        // The bare `[[dup]]` still leads to the other `dup`s.
        assert_eq!(
            f.backlinks("/dup.md").await,
            vec![VaultPath::new("/journal/today.md")]
        );
        assert_index_matches_text(&f, &["/journal/today.md", "/work/dup2.md"]).await;
    }

    // A move keeping the name: the ambiguous bare link needs no rewrite,
    // the suffix link names the new folder, and the moved note's own
    // relative markdown link keeps pointing at its old sibling.
    #[tokio::test]
    async fn move_of_a_duplicate_rewrites_its_suffix_and_its_own_relative_links() {
        let f = duplicates().await;
        f.rename(false)
            .rename(
                &VaultPath::new("/work/dup.md"),
                &VaultPath::new("/archive/dup.md"),
            )
            .await
            .unwrap();

        assert_eq!(
            f.text("/journal/today.md").await,
            "[[dup]] [[archive/dup]] [x](/archive/dup.md) [[other/dup]] \
             [y](../archive/dup.md#s)"
        );
        assert_eq!(
            f.text("/archive/dup.md").await,
            "# Work dup\n[s](../work/sibling.md) [[sibling]]"
        );
        assert_eq!(
            f.backlinks("/work/sibling.md").await,
            vec![VaultPath::new("/archive/dup.md")]
        );
        assert_index_matches_text(&f, &["/journal/today.md", "/archive/dup.md"]).await;
    }

    // A move keeping a unique name rewrites nothing: the bare link still
    // names the note alone, and no victim is written or backed up.
    #[tokio::test]
    async fn move_keeping_a_unique_name_leaves_its_bare_links() {
        let f = Fixture::new().await;
        f.note("/work/solo.md", "solo").await;
        f.note("/journal/today.md", "[[solo]] and [[Solo#Top]]")
            .await;
        f.rename(true)
            .rename(
                &VaultPath::new("/work/solo.md"),
                &VaultPath::new("/archive/solo.md"),
            )
            .await
            .unwrap();

        assert_eq!(
            f.text("/journal/today.md").await,
            "[[solo]] and [[Solo#Top]]"
        );
        assert_eq!(
            f.backlinks("/archive/solo.md").await,
            vec![VaultPath::new("/journal/today.md")]
        );
        let date = crate::dates::format_iso_date(chrono::Utc::now().date_naive());
        let day = backups_dir(&f.ws).join(date);
        assert!(
            day.join("work").join("solo.md").exists(),
            "the source is backed up"
        );
        assert!(
            !day.join("journal").join("today.md").exists(),
            "the linker is not"
        );
    }

    // A new name another note already has: the rewritten link gets the
    // shortest suffix naming the renamed note alone.
    #[tokio::test]
    async fn rename_onto_a_taken_name_writes_a_unique_suffix() {
        let f = Fixture::new().await;
        f.note("/work/plan.md", "plan").await;
        f.note("/roadmap.md", "another roadmap").await;
        f.note("/journal/today.md", "[[plan]]").await;
        f.rename(false)
            .rename(
                &VaultPath::new("/work/plan.md"),
                &VaultPath::new("/work/roadmap.md"),
            )
            .await
            .unwrap();

        assert_eq!(f.text("/journal/today.md").await, "[[work/roadmap]]");
        assert_eq!(
            f.backlinks("/work/roadmap.md").await,
            vec![VaultPath::new("/journal/today.md")]
        );
        assert!(f.backlinks("/roadmap.md").await.is_empty());
    }
}
