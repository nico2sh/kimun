//! Following links (M5b-2 G4): the `FollowLink` chord and the editor's
//! double-click (ADR-0043) follow the **follow target** under the caret.
//!
//! The rules are the logic's ([`resolve`], shared with the TUI); this file
//! runs the lookup on tokio, applies the outcome on the main thread (the
//! note session's pattern, see [`super::note`]), and acts:
//!
//! - a note opens through the session (save before the switch; the FILES
//!   marker follows), as any other open;
//! - several notes of that name: the link chooser lists every one of them,
//!   and the one chosen opens ([`super::picker`], M6 G4);
//! - no note of that name: the create dialog offers to make it, and the
//!   note made opens ([`super::create`], M6 G4);
//! - an image or a markdown link to an attachment (`[x](doc.pdf)`) inside
//!   the vault shows it in the editor Panel ([`super::attachment`], M7a
//!   G3); a URL (or a file outside the vault) goes to the system's default
//!   program; on an **Inline image**'s line, the file the image draws;
//! - a label (`#tag`) opens the search browser on that label
//!   ([`super::search`], M7b G4).
//!
//! A follow takes an [`OpenAt`]: where the note or attachment it leads to
//! opens ([`Workspace::follow_link_from`]). The chord and the double-click
//! open it in place; a follow that starts in a facet view (ADR-0061)
//! resolves from the view's source note and opens in a new tab; the Link
//! menu ([`super::link_menu`]) passes the place its item names.
//!
//! A newer follow replaces one still looking up.

use std::ffi::OsStr;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::Context;
use kimun_core::nfs::VaultPath;
use kimun_core::note::scan::LinkSpanKind;
use kimun_notes::logic::editor::claim::FollowTarget;
use kimun_notes::logic::editor::footnote::follow::FootnoteFollow;
use kimun_notes::logic::follow::{FollowOutcome, resolve};
use tokio::task::JoinError;

use super::Workspace;
use super::note::OpenAt;

/// Hands a URL or a file to the system's default program. The app's is
/// [`system_opener`]; tests record instead of opening.
pub(crate) type Opener = Rc<dyn Fn(&OsStr) -> std::io::Result<()>>;

/// The system's default program (`open::that_detached`): the OS handoff,
/// at the edge.
pub(crate) fn system_opener() -> Opener {
    Rc::new(|target| open::that_detached(target))
}

impl Workspace {
    /// The `FollowLink` chord: follow what is under the caret. False when
    /// nothing there is followable. On the attachment view, open the
    /// attachment externally (there is no caret).
    pub(crate) fn follow_at_cursor(&mut self, cx: &mut Context<Self>) -> bool {
        // With the footnote peek open here (in the editor or in a facet
        // view), the chord jumps to its definition.
        let group = self.layout.active_group();
        if self.footnote_peek_in(group) {
            return self.footnote_peek_jump(cx);
        }
        if self.active_state().attachment.is_some() {
            self.open_attachment_externally(cx);
            return true;
        }
        // On an **Inline image**'s line: the file the image draws, which a
        // bare `![[name]]` finds by the closest-file rule.
        let editor = self.active_state().editor.read(cx);
        if let Some(image) = editor.image_at_cursor() {
            self.open_attachment_at(&image, OpenAt::Here, cx);
            return true;
        }
        // On a **Remote image**'s line: its address, in the browser.
        if let Some(url) = editor.remote_image_at_cursor() {
            self.open_remote_image(&url, cx);
            return true;
        }
        let target = editor.editor.follow_target_at_cursor();
        match target {
            Some(target @ (FollowTarget::Link { .. } | FollowTarget::Label(_))) => {
                // The footnote follow forgets the jump back, and gives
                // `NotFootnote`: the link or the label follows as usual.
                let outcome = self
                    .active_state()
                    .editor
                    .clone()
                    .update(cx, |view, _| view.editor.follow_footnote(&target));
                if outcome != Some(FootnoteFollow::NotFootnote) {
                    return false;
                }
                match target {
                    FollowTarget::Link { target, kind } => self.follow_link(target, kind, cx),
                    FollowTarget::Label(name) => self.follow_label(&name, cx),
                    _ => {}
                }
            }
            // A marker opens the peek at the caret; a definition label
            // jumps back to its marker.
            Some(target) => return self.follow_footnote_in_editor(group, target, None, cx),
            None => return false,
        }
        true
    }

    /// A label (`#tag`): the search browser on it.
    pub(crate) fn follow_label(&mut self, name: &str, cx: &mut Context<Self>) {
        self.search_label(name, cx);
    }

    /// Follow the link `target` of `kind`, from the open note: a wikilink
    /// names a note, a markdown link is a path (see [`resolve`]).
    pub(crate) fn follow_link(
        &mut self,
        target: String,
        kind: LinkSpanKind,
        cx: &mut Context<Self>,
    ) {
        // Links are followed from a note; without one there is no text.
        let Some(from) = self
            .active_state()
            .notes
            .as_ref()
            .and_then(|host| host.note.clone())
        else {
            return;
        };
        self.follow_link_from(&from, target, kind, OpenAt::Here, cx);
    }

    /// Follow the link `target` of `kind` written in the note `from` (a
    /// relative path resolves from there). The note or attachment it leads to
    /// opens where `at` says.
    pub(crate) fn follow_link_from(
        &mut self,
        from: &VaultPath,
        target: String,
        kind: LinkSpanKind,
        at: OpenAt,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.active_state().notes.as_ref() else {
            return;
        };
        let vault = host.session.vault().clone();
        let lookup = {
            let target = target.clone();
            let from = from.clone();
            tokio::spawn(async move { resolve(&vault, &from, &target, kind).await })
        };
        self.following = Some(cx.spawn(async move |this, cx| {
            let outcome = lookup.await;
            this.update(cx, |workspace, cx| {
                workspace.followed_in(&target, outcome, at, cx)
            })
            .ok();
        }));
    }

    /// The lookup of `target` ended: act on where it leads (tests; the
    /// app's follows land in [`Self::followed_in`]).
    #[cfg(test)]
    pub(crate) fn followed(
        &mut self,
        target: &str,
        outcome: Result<FollowOutcome, JoinError>,
        cx: &mut Context<Self>,
    ) {
        self.followed_in(target, outcome, OpenAt::Here, cx);
    }

    /// `Self::followed`, a note or attachment opening where `at` says.
    fn followed_in(
        &mut self,
        target: &str,
        outcome: Result<FollowOutcome, JoinError>,
        at: OpenAt,
        cx: &mut Context<Self>,
    ) {
        self.following = None;
        let outcome = outcome.unwrap_or_else(|e| FollowOutcome::Error(e.to_string()));
        match outcome {
            FollowOutcome::External(url) => self.open_externally(target, url.as_ref(), cx),
            FollowOutcome::OpenFile(file) => match self.vault_path_of(&file) {
                Some(path) => self.open_attachment_at(&path, at, cx),
                None => self.open_externally(target, file.as_os_str(), cx),
            },
            FollowOutcome::Note(path) => self.follow_to(path, at, cx),
            // A note never goes to the default app (`for_a_note`).
            FollowOutcome::Missing(path) => {
                self.offer_create_opening(path, None, for_a_note(at), cx)
            }
            FollowOutcome::Ambiguous(hits) => {
                let at = for_a_note(at);
                let target = target.to_string();
                self.with_window(cx, move |workspace, window, cx| {
                    if super::modal::dialog_open(window, cx) {
                        workspace.flash_error(format!("{} notes match {target}", hits.len()), cx);
                    } else {
                        workspace.open_link_chooser(&target, hits, at, window, cx);
                    }
                });
            }
            FollowOutcome::Error(e) => {
                self.flash_error(format!("Couldn't follow {target}: {e}"), cx)
            }
        }
    }

    /// Open the note a link led to; a file that is no note shows in the
    /// attachment view. Where `at` says.
    fn follow_to(&mut self, path: VaultPath, at: OpenAt, cx: &mut Context<Self>) {
        if path.is_note() {
            self.open_note_at(path, at, cx);
        } else {
            self.open_attachment_at(&path, at, cx);
        }
    }

    /// The vault path of `file`, an OS path a link resolved to; `None` when
    /// it lies outside the vault.
    fn vault_path_of(&self, file: &Path) -> Option<VaultPath> {
        let host = self.active_state().notes.as_ref()?;
        VaultPath::from_path(host.session.vault().workspace_path(), file).ok()
    }

    /// Open the address of a remote image in the browser, through the
    /// system's handler. Only an `http` or `https` address goes to it.
    pub(crate) fn open_remote_image(&mut self, url: &str, cx: &mut Context<Self>) {
        let url = url.trim();
        let web = ["https://", "http://"].iter().any(|scheme| {
            url.get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        });
        if !web {
            self.flash_error(format!("Couldn't open {url}: not a web address"), cx);
            return;
        }
        self.open_externally(url, OsStr::new(url), cx);
    }

    /// Hand `what` (a URL, a file) to the system's default program.
    pub(super) fn open_externally(&mut self, target: &str, what: &OsStr, cx: &mut Context<Self>) {
        match (self.opener)(what) {
            Ok(()) => self.flash(format!("Opening {target}…"), cx),
            Err(e) => self.flash_error(format!("Couldn't open {target}: {e}"), cx),
        }
    }
}

/// Where a follow that lands on a note opens it: a note never goes to the
/// default app, so `Externally` opens it in place.
pub(super) fn for_a_note(at: OpenAt) -> OpenAt {
    match at {
        OpenAt::Externally => OpenAt::Here,
        at => at,
    }
}
