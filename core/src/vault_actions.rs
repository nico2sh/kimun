//! The note actions the Ask model may propose, and the one place that runs
//! them. Every action runs as an automated edit: backed up, and refused inside
//! the wiki sources folder, whatever the vault's own configuration says.

use chrono::{DateTime, NaiveDate, Utc};

use crate::error::VaultError;
use crate::nfs::{self, BackupLog, BackupRef, VaultPath};
use crate::note::content_extractor::has_frontmatter_block;
use crate::note::properties::{keys_match, NoteProperties};
use crate::note::{rendered_span, FrontmatterFormat, PropertyInput, PropertyValue, RenderedMatch};
use crate::vault_wiki::{stamp_state, StampState};
use crate::{ActionEffect, AppliedAction, NoteChange, NoteVault, RegroupPlan, UndoRecord, Zone};

/// One change to the vault that the user confirmed.
#[derive(Debug, Clone, PartialEq)]
pub enum VaultAction {
    /// Create a new note. Fails when the note exists. `source` says where
    /// the text came from (a URL, the path of a note, or `pasted`): a note
    /// outside the wiki gets it as [`SOURCE_PROPERTY`], with the day of the
    /// run as [`SOURCE_DATE_PROPERTY`]; see [`with_source_properties`]. A
    /// wiki page records its sources in its own `sources` list instead.
    CreateNote {
        path: VaultPath,
        text: String,
        source: Option<String>,
    },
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
    /// Add a source to a wiki page's `sources` list; see
    /// [`NoteVault::wiki_cite_source`].
    CiteSource { page: VaultPath, source: VaultPath },
    /// Add one entry to the wiki log under today's heading; see
    /// [`NoteVault::wiki_add_log_entry`].
    AddLogEntry { text: String },
    /// Replace the whole text of a note. `expected_hash`, when given, is
    /// [`note_text_hash`] of the text the caller read: a note that changed
    /// since is refused with [`VaultError::NoteChanged`]. Ask always gives
    /// it; the MCP server, which has no read step to pin, gives `None`, and
    /// then only that check is skipped. Empty text, text whose frontmatter
    /// does not parse, text with no frontmatter block for a note that has
    /// one (it would drop the properties), a protected source, and a wiki
    /// page edited by hand ([`VaultError::HandEditedPage`]) are refused
    /// either way.
    OverwriteNote {
        path: VaultPath,
        text: String,
        expected_hash: Option<String>,
    },
    /// Delete a note, after a backup. `expected_hash` works as for
    /// [`VaultAction::OverwriteNote`], `None` included. A protected source
    /// and a wiki page edited by hand ([`VaultError::HandEditedPage`]) are
    /// refused either way.
    DeleteNote {
        path: VaultPath,
        expected_hash: Option<String>,
    },
    /// Append text to the journal entry of `date` (`YYYY-MM-DD`), or of
    /// today when `None`, creating it with a `# <date>` heading; see
    /// [`NoteVault::journal_entry_path`]. A date that does not parse is
    /// refused before any write.
    JournalAppend { date: Option<String>, text: String },
}

/// The hash an overwrite or a delete expects: the hash of the note text the
/// caller read, as 16 lowercase hex digits. It is the same value as
/// [`NoteVault::note_source_hash`] gives for that text.
pub fn note_text_hash(text: &str) -> String {
    crate::card::source_hash_of(text)
}

/// The property of a note made from a source that names the source: a URL,
/// the path of a note, or `pasted` (spec Q7).
pub const SOURCE_PROPERTY: &str = "source";
/// The property of a note made from a source that holds the day it was
/// made, `YYYY-MM-DD`.
pub const SOURCE_DATE_PROPERTY: &str = "source_date";

/// `text` with [`SOURCE_PROPERTY`] set to `source` and
/// [`SOURCE_DATE_PROPERTY`] set to `date`, each only when the frontmatter
/// does not have that key yet (case ignored): a value the writer put there
/// stays. An existing block keeps its format. A text with no block gets a
/// new one in the format [`NoteVault`] gives any note that is not a wiki
/// page (TOML), as an Ask property edit does. A block that does not parse
/// is refused.
pub fn with_source_properties(
    text: &str,
    source: &str,
    date: NaiveDate,
) -> Result<String, VaultError> {
    let mut out = text.to_string();
    for (key, value) in [
        (SOURCE_PROPERTY, PropertyValue::Text(source.to_string())),
        (SOURCE_DATE_PROPERTY, PropertyValue::Date(date)),
    ] {
        let props = NoteProperties::new(&out, FrontmatterFormat::Toml);
        let has = props
            .property_set()
            .into_entries()
            .iter()
            .any(|(k, _)| keys_match(k, key));
        if has {
            continue;
        }
        out = props
            .set(key, &value)
            .map_err(|e| VaultError::InvalidProperty {
                key: key.to_string(),
                message: e.message().to_string(),
            })?;
    }
    Ok(out)
}

/// The notes an action writes, as the action tells them before it runs; see
/// [`VaultAction::target`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionTarget<'a> {
    /// The note the action creates or changes in place: a create, an
    /// append, a property edit, a revise, an overwrite, and the page of a
    /// cite (the source it cites does not change).
    Note(&'a VaultPath),
    /// A rename: the note leaves `from` for `to`, and the notes that link to
    /// it are rewritten in passing.
    Move {
        from: &'a VaultPath,
        to: &'a VaultPath,
    },
    /// The note a delete removes.
    Delete(&'a VaultPath),
    /// The journal entry of the day (`YYYY-MM-DD`), today when `None`; see
    /// [`NoteVault::journal_entry_path`].
    Journal(Option<&'a str>),
    /// The wiki log; see [`crate::WikiDeclaration::log_path`].
    WikiLog,
    /// Notes the action finds only when it runs: a stamp of the sources and
    /// a regroup.
    FoundAtRun,
}

impl<'a> ActionTarget<'a> {
    /// The note path the action names and writes: the note it creates,
    /// changes or deletes, the page of a cite, or where a rename goes.
    /// `None` for a journal entry (its path comes from the date), the log
    /// and the notes found at run time.
    pub fn note(&self) -> Option<&'a VaultPath> {
        match *self {
            ActionTarget::Note(path) | ActionTarget::Delete(path) => Some(path),
            ActionTarget::Move { to, .. } => Some(to),
            ActionTarget::Journal(_) | ActionTarget::WikiLog | ActionTarget::FoundAtRun => None,
        }
    }
}

impl VaultAction {
    /// The notes this action writes or creates, before it runs. The one
    /// table of them: the touched paths, the undo targets and every
    /// frontend's view of the written note follow from it.
    pub fn target(&self) -> ActionTarget<'_> {
        match self {
            VaultAction::CreateNote { path, .. }
            | VaultAction::AppendNote { path, .. }
            | VaultAction::SetProperty { path, .. }
            | VaultAction::RemoveProperty { path, .. }
            | VaultAction::AddToList { path, .. }
            | VaultAction::OverwriteNote { path, .. }
            | VaultAction::ReviseNote { path, .. } => ActionTarget::Note(path),
            VaultAction::CiteSource { page, .. } => ActionTarget::Note(page),
            VaultAction::RenameNote { from, to } => ActionTarget::Move { from, to },
            VaultAction::DeleteNote { path, .. } => ActionTarget::Delete(path),
            VaultAction::JournalAppend { date, .. } => ActionTarget::Journal(date.as_deref()),
            VaultAction::AddLogEntry { .. } => ActionTarget::WikiLog,
            VaultAction::StampSources | VaultAction::Regroup(_) => ActionTarget::FoundAtRun,
        }
    }

    /// The note of [`ActionTarget::note`], to point the action at another
    /// path before it runs. A test checks that both give the same note for
    /// every kind.
    pub fn target_note_mut(&mut self) -> Option<&mut VaultPath> {
        match self {
            VaultAction::CreateNote { path, .. }
            | VaultAction::AppendNote { path, .. }
            | VaultAction::SetProperty { path, .. }
            | VaultAction::RemoveProperty { path, .. }
            | VaultAction::AddToList { path, .. }
            | VaultAction::OverwriteNote { path, .. }
            | VaultAction::ReviseNote { path, .. }
            | VaultAction::DeleteNote { path, .. } => Some(path),
            VaultAction::CiteSource { page, .. } => Some(page),
            VaultAction::RenameNote { to, .. } => Some(to),
            VaultAction::JournalAppend { .. }
            | VaultAction::AddLogEntry { .. }
            | VaultAction::StampSources
            | VaultAction::Regroup(_) => None,
        }
    }

    /// The notes a successful run changed, for the index refresh, and
    /// whether each one gets a `generated` stamp when it is a wiki page. The
    /// actions that refresh the index themselves (stamp and regroup), the
    /// log entry and the journal entry, which are not pages, give none.
    pub(crate) fn touched(&self) -> (Vec<VaultPath>, bool) {
        match self.target() {
            ActionTarget::Note(path) => (vec![path.clone()], true),
            // A move gets its own stamp, after the links it rewrote; see
            // `stamp_after_action`. A deleted page has nothing to stamp, but
            // the index must drop it.
            ActionTarget::Move { from, to } => (vec![from.clone(), to.clone()], false),
            ActionTarget::Delete(path) => (vec![path.clone()], false),
            ActionTarget::Journal(_) | ActionTarget::WikiLog | ActionTarget::FoundAtRun => {
                (Vec::new(), false)
            }
        }
    }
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

    /// Runs `action` as an automated edit; see [`Self::automated`]. After a
    /// successful run, a wiki page the action created or changed gets a
    /// `generated` map with `actor` and the current time, and the wiki's
    /// index notes are refreshed when the change touched the wiki. The
    /// action has already been applied by then, so a failure of either step
    /// is logged and does not fail it: `wiki check` reports what is stale.
    pub async fn apply_action(&self, action: &VaultAction, actor: &str) -> Result<(), VaultError> {
        self.apply_action_at(action, actor, Utc::now()).await
    }

    /// [`Self::apply_action`] with `now` as the `generated` time.
    pub(crate) async fn apply_action_at(
        &self,
        action: &VaultAction,
        actor: &str,
        now: DateTime<Utc>,
    ) -> Result<(), VaultError> {
        let applied = self
            .apply_logged(action, actor, now, BackupLog::default())
            .await?;
        self.refresh_after_action(&applied.touched).await;
        Ok(())
    }

    /// Everything [`Self::apply_action`] does except the index refresh. It
    /// returns the paths the action touched, which the caller gives to
    /// [`Self::wiki_refresh_index`] once for a whole group of actions. An
    /// action that changed nothing gives an empty list.
    pub async fn apply_action_deferring_index(
        &self,
        action: &VaultAction,
        actor: &str,
    ) -> Result<Vec<VaultPath>, VaultError> {
        let applied = self
            .apply_logged(action, actor, Utc::now(), BackupLog::default())
            .await?;
        Ok(applied.touched)
    }

    /// [`Self::apply_action_deferring_index`] that also adds what the action
    /// did to `rec`, for [`Self::undo`]: the backup of each note it changed
    /// (every backup it wrote, the notes a rename rewrote included), each
    /// note it created, and the hash of each touched note after the write.
    /// A failed action still adds what it wrote before it failed. A stamp of
    /// the sources and a regroup are not recorded: they mark the record
    /// partial and run as usual.
    ///
    /// It gives the touched paths and what the action changed (its
    /// [`ActionEffect`], which is separate from `rec`).
    pub async fn apply_action_recorded(
        &self,
        action: &VaultAction,
        actor: &str,
        rec: &mut UndoRecord,
    ) -> Result<AppliedAction, VaultError> {
        if matches!(action, VaultAction::StampSources | VaultAction::Regroup(_)) {
            rec.partial = true;
            return self
                .apply_logged(action, actor, Utc::now(), BackupLog::default())
                .await;
        }
        let mut targets = action.touched().0;
        match action.target() {
            ActionTarget::WikiLog => {
                if let Ok(Some(declaration)) = self.wiki_declaration().await {
                    targets.push(declaration.log_path());
                }
            }
            ActionTarget::Journal(date) => {
                // A bad date fails the action below, before any write.
                if let Ok((_, entry)) = self.journal_entry_path(date) {
                    targets.push(entry);
                }
            }
            // `touched` holds them, or the action is not recorded.
            ActionTarget::Note(_)
            | ActionTarget::Move { .. }
            | ActionTarget::Delete(_)
            | ActionTarget::FoundAtRun => {}
        }
        let mut existed = Vec::with_capacity(targets.len());
        for path in &targets {
            existed.push(self.exists(path).await);
        }
        let log = BackupLog::default();
        let result = self
            .apply_logged(action, actor, Utc::now(), log.clone())
            .await;
        let backups = log.take();
        if let (Ok(_), ActionTarget::Move { from, to }) = (&result, action.target()) {
            let mut rewritten: Vec<VaultPath> = Vec::new();
            for backup in &backups {
                let note = &backup.note;
                if !note.is_like(from)
                    && !note.is_like(to)
                    && !rewritten.iter().any(|p| p.is_like(note))
                {
                    rewritten.push(note.clone());
                }
            }
            rec.note_rename(from, to, rewritten);
        }
        self.record_step(rec, &targets, &existed, backups).await;
        result
    }

    /// The one path every `apply_action*` takes: runs `action` and stamps on
    /// a handle that adds each backup to `log`, then gives the touched paths
    /// and the effect. The effect is what the edit reported, then each
    /// other note it backed up: a backup comes before every rewrite or
    /// delete of an existing note, so these are the notes a rename rewrote
    /// the links of, and any other note the action wrote in passing. Such a
    /// note that is gone now was deleted.
    async fn apply_logged(
        &self,
        action: &VaultAction,
        actor: &str,
        now: DateTime<Utc>,
        log: BackupLog,
    ) -> Result<AppliedAction, VaultError> {
        let mut logged = self.clone();
        logged.backup_log = Some(log.clone());
        // Read before the edit: a stamp after it must not bless a hand edit
        // made before it.
        let may_stamp = self.may_stamp_before(action).await;
        let Some(mut effect) = logged.run_action(action, actor, now).await? else {
            return Ok(AppliedAction::default());
        };
        // Only the backups of the edit itself, before the stamps add theirs.
        let rewritten = log.refs();
        let touched = logged
            .stamp_after_action(action, actor, now, may_stamp, &rewritten)
            .await;
        for note in log.notes() {
            if effect.names(&note) {
                continue;
            }
            let change = if self.exists(&note).await {
                NoteChange::Changed(note)
            } else {
                NoteChange::Deleted(note)
            };
            effect.push(change);
        }
        Ok(AppliedAction { touched, effect })
    }

    /// Whether the stamp after `action` may go on its page, read before the
    /// action runs. A page edited by hand before the action (see
    /// [`Self::is_hand_edited`]) is not stamped: the stamp would bless the
    /// hand edit, so it stays flagged. A page whose state cannot be read is
    /// not stamped either, and a note that does not exist yet is. For a
    /// move, the moved page is stamped again only when its stamp matched its
    /// body: a page with no hash stays without one.
    async fn may_stamp_before(&self, action: &VaultAction) -> bool {
        match action.target() {
            ActionTarget::Note(path) => match self.is_hand_edited(path).await {
                Ok(hand_edited) => !hand_edited,
                Err(e) => e.is_not_found(),
            },
            ActionTarget::Move { from, .. } => self
                .get_note_text(from)
                .await
                .is_ok_and(|text| stamp_state(&text) == StampState::Matches),
            ActionTarget::Delete(_)
            | ActionTarget::Journal(_)
            | ActionTarget::WikiLog
            | ActionTarget::FoundAtRun => false,
        }
    }

    /// Stamps after a successful `action` and gives the touched paths; see
    /// [`Self::apply_action`]. `may_stamp` is [`Self::may_stamp_before`].
    ///
    /// A move rewrites the links of the notes that point to the moved page
    /// (and the relative links of the page itself), and the body hash covers
    /// links. So after a move, the moved page and each rewritten wiki page
    /// whose stamp matched its body before the move (its `rewritten` backup)
    /// are stamped again, so they do not read as hand-edited. A page that
    /// was hand-edited before the move stays flagged.
    async fn stamp_after_action(
        &self,
        action: &VaultAction,
        actor: &str,
        now: DateTime<Utc>,
        may_stamp: bool,
        rewritten: &[BackupRef],
    ) -> Vec<VaultPath> {
        let (touched, stamp) = action.touched();
        if touched.is_empty() {
            return touched;
        }
        if stamp && may_stamp {
            self.stamp_pages(&touched, actor, now).await;
        }
        if let ActionTarget::Move { from, to } = action.target() {
            let mut again: Vec<VaultPath> = Vec::new();
            if may_stamp {
                again.push(to.clone());
            }
            for backup in rewritten {
                let note = &backup.note;
                if note.is_like(from) || note.is_like(to) || again.iter().any(|p| p.is_like(note)) {
                    continue;
                }
                match nfs::read_backup_text(backup).await {
                    Ok(text) if stamp_state(&text) == StampState::Matches => {
                        again.push(note.clone());
                    }
                    Ok(_) => {}
                    Err(e) => log::warn!("Could not read the backup of {note} to stamp it: {e}"),
                }
            }
            self.stamp_pages(&again, actor, now).await;
        }
        touched
    }

    /// [`Self::replace_in_note`] for an automated writer (the MCP text
    /// replace) that then stamps a wiki page with `actor`, as
    /// [`Self::apply_action`] does, so the writer's own edit does not read
    /// as a hand edit. A page that was already edited by hand before the
    /// replace (see [`Self::is_hand_edited`]) is replaced but not stamped:
    /// the stamp would bless the hand edit, so it stays flagged. A page
    /// with no hash in its stamp counts as not hand-edited and is stamped.
    /// Any other note is never stamped. A failed stamp is logged and never
    /// fails the replace.
    pub async fn replace_in_note_stamped(
        &self,
        path: &VaultPath,
        pattern: &str,
        replacement: &str,
        all: bool,
        regex: bool,
        actor: &str,
    ) -> Result<usize, VaultError> {
        // A page whose state cannot be read is not stamped: when in doubt,
        // keep a hand edit flagged.
        let was_hand_edited = self.is_hand_edited(path).await.unwrap_or(true);
        let count = self
            .replace_in_note(path, pattern, replacement, all, regex)
            .await?;
        if !was_hand_edited {
            self.stamp_pages(std::slice::from_ref(path), actor, Utc::now())
                .await;
        }
        Ok(count)
    }

    /// Stamps each of `paths` that is a wiki page; see
    /// [`Self::apply_action`].
    async fn stamp_pages(&self, paths: &[VaultPath], actor: &str, now: DateTime<Utc>) {
        let vault = self.automated();
        let declaration = match vault.wiki_declaration().await {
            Ok(declaration) => declaration,
            Err(e) => {
                log::warn!("Could not read the wiki declaration to stamp a page: {e}");
                None
            }
        };
        let Some(declaration) = declaration else {
            return;
        };
        for path in paths.iter().filter(|p| declaration.is_page(p)) {
            if let Err(e) = vault.set_generated(path, actor, now).await {
                log::warn!("Could not set generated on {path}: {e}");
            }
        }
    }

    async fn refresh_after_action(&self, touched: &[VaultPath]) {
        if touched.is_empty() {
            return;
        }
        if let Err(e) = self.automated().wiki_refresh_index(touched).await {
            log::warn!("Could not refresh the wiki index: {e}");
        }
    }

    /// The format of a new frontmatter block that an Ask edit gives a note
    /// with none. A wiki page must use YAML, as `wiki check` and the
    /// `generated` stamp read only YAML. Any other note gets TOML.
    async fn new_block_format(&self, path: &VaultPath) -> FrontmatterFormat {
        match self.wiki_declaration().await {
            Ok(Some(declaration)) if declaration.is_page(path) => FrontmatterFormat::Yaml,
            _ => FrontmatterFormat::Toml,
        }
    }

    /// The edit behind [`Self::apply_action`], without the stamp and the
    /// refresh. It gives what the edit changed, or `None` when the action
    /// left the vault as it was: an item already in the list, or a source
    /// the page already cites. The notes an edit rewrites in passing (the
    /// links a rename rewrites) come from the backups instead; see
    /// [`Self::apply_logged`]. `now` is the time of the run, the same as the
    /// `generated` stamp: a create from a source records its local day.
    async fn run_action(
        &self,
        action: &VaultAction,
        actor: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<ActionEffect>, VaultError> {
        let vault = self.automated();
        let change = match action {
            VaultAction::CreateNote { path, text, source } => {
                vault.ensure_not_protected(path).await?;
                // A model writes the text. An unquoted value with a colon
                // breaks the whole YAML block, and the page would then read
                // as having no property at all. Refuse it before any write.
                require_parsing_frontmatter(
                    text,
                    "The frontmatter of the new note does not parse as YAML.",
                )?;
                let text = match source.as_deref().map(str::trim) {
                    // A wiki page cites its sources in `sources` instead.
                    Some(source)
                        if !source.is_empty()
                            && !matches!(vault.zone_of(path).await, Ok(Zone::Wiki)) =>
                    {
                        let day = now.with_timezone(&chrono::Local).date_naive();
                        with_source_properties(text, source, day)?
                    }
                    _ => text.clone(),
                };
                vault.create_note(path, &text).await?;
                NoteChange::Created(path.clone())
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
                NoteChange::Written(path.clone())
            }
            VaultAction::RenameNote { from, to } => {
                // `rename_note` guards only `from`; a move into the sources
                // folder would create a new source.
                vault.ensure_not_protected(to).await?;
                vault.rename_note(from, to).await?;
                NoteChange::Renamed {
                    from: from.clone(),
                    to: to.clone(),
                }
            }
            VaultAction::SetProperty { path, key, value } => {
                let input = PropertyInput::new(vec![value.clone()]);
                let format = self.new_block_format(path).await;
                vault
                    .set_property_from_input(path, key, &input, format)
                    .await?;
                NoteChange::Changed(path.clone())
            }
            VaultAction::AddToList { path, key, item } => {
                let format = self.new_block_format(path).await;
                if !vault.add_to_list_property(path, key, item, format).await? {
                    return Ok(None);
                }
                NoteChange::Changed(path.clone())
            }
            VaultAction::RemoveProperty { path, key } => {
                if !vault.remove_property(path, key).await? {
                    return Err(VaultError::InvalidProperty {
                        key: key.clone(),
                        message: format!("{path} has no property '{key}'"),
                    });
                }
                NoteChange::Changed(path.clone())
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
                NoteChange::Changed(path.clone())
            }
            VaultAction::StampSources => {
                let report = vault.wiki_stamp().await?;
                let changes = report.stamped.into_iter().map(NoteChange::Changed);
                return Ok(Some(ActionEffect {
                    changes: changes.collect(),
                }));
            }
            VaultAction::Regroup(plan) => {
                return vault.regroup_at(plan, actor, now).await.map(Some);
            }
            VaultAction::CiteSource { page, source } => {
                if !vault.cite_source(page, source).await? {
                    return Ok(None);
                }
                NoteChange::Changed(page.clone())
            }
            VaultAction::AddLogEntry { text } => {
                vault.wiki_add_log_entry(text).await?;
                // The entry went in, so the declaration read; a read that
                // fails now leaves the log to the backups.
                match vault.wiki_declaration().await {
                    Ok(Some(declaration)) => NoteChange::Written(declaration.log_path()),
                    _ => return Ok(Some(ActionEffect::default())),
                }
            }
            VaultAction::OverwriteNote {
                path,
                text,
                expected_hash,
            } => {
                vault.ensure_not_protected(path).await?;
                // An empty text would wipe the note.
                if text.trim().is_empty() {
                    return Err(VaultError::InvalidInput(format!(
                        "Refusing to overwrite {path} with empty text: it would wipe the note. Delete the note to remove it."
                    )));
                }
                require_parsing_frontmatter(
                    text,
                    "The frontmatter of the new text does not parse as YAML.",
                )?;
                // The check and the write hold the note lock, so no other
                // write of this app lands between them.
                let _guard = vault.lock_note(path).await;
                let old = vault
                    .text_if_unchanged(path, expected_hash.as_deref())
                    .await?;
                vault.ensure_not_hand_edited(path).await?;
                // A model that drops the block would wipe the note's
                // properties in passing.
                if has_frontmatter_block(&old) && !has_frontmatter_block(text) {
                    return Err(VaultError::InvalidInput(format!(
                        "Replacing all of {path} with text that has no properties block would remove its properties. Keep the properties block in the new text, or edit the note in place instead."
                    )));
                }
                vault.save_note_unlocked(path, text).await?;
                NoteChange::Changed(path.clone())
            }
            VaultAction::DeleteNote {
                path,
                expected_hash,
            } => {
                vault.ensure_not_protected(path).await?;
                // `delete_note` takes the note lock itself, so the check
                // runs just before it, outside the lock.
                vault
                    .text_if_unchanged(path, expected_hash.as_deref())
                    .await?;
                // The user's page: only the user deletes it, in the editor.
                vault.ensure_not_hand_edited(path).await?;
                vault.delete_note(path).await?;
                NoteChange::Deleted(path.clone())
            }
            VaultAction::JournalAppend { date, text } => {
                let (date, entry) = vault.journal_entry_path(date.as_deref())?;
                vault.ensure_not_protected(&entry).await?;
                vault
                    .append_to_note(&entry, text, Some(format!("# {date}\n\n")))
                    .await?;
                NoteChange::Written(entry)
            }
        };
        Ok(Some(ActionEffect {
            changes: vec![change],
        }))
    }

    /// The text of `path`. With an `expected` hash (see [`note_text_hash`]),
    /// refuses with [`VaultError::NoteChanged`] when the text no longer has
    /// it. With `None`, gives the text unchecked.
    async fn text_if_unchanged(
        &self,
        path: &VaultPath,
        expected: Option<&str>,
    ) -> Result<String, VaultError> {
        let text = self.get_note_text(path).await?;
        match expected {
            Some(expected) if !note_text_hash(&text).eq_ignore_ascii_case(expected.trim()) => {
                Err(VaultError::NoteChanged { path: path.clone() })
            }
            _ => Ok(text),
        }
    }
}
