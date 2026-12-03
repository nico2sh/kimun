use std::sync::Arc;

use kimun_core::NoteVault;
use kimun_core::nfs::VaultPath;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyEvent, MouseEvent};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;
use tokio::task::JoinHandle;

use crate::components::Component;
use crate::components::dialogs::ValidationState;
use crate::components::event_state::EventState;
use crate::components::hint_row::HintRow;
use crate::components::panel::{ModalSpec, modal_chrome};
use crate::components::single_line_input::{InputOutcome, SingleLineInput};
use crate::logic::file_ops;
use crate::logic::message::{AppMessage, AppTx, OverlayData};
use crate::settings::themes::Theme;

// ---------------------------------------------------------------------------
// RenameDialog
// ---------------------------------------------------------------------------

/// Modal dialog that lets the user rename a note or directory.
///
/// The input is pre-filled with the current filename.  As the user types,
/// an async task checks whether the new name already exists in the vault and
/// updates `validation_state` accordingly.  Pressing `Enter` while the name
/// is `Available` triggers the actual rename operation.
pub struct RenameDialog {
    /// The vault path being renamed.
    pub path: VaultPath,
    /// Shared reference to the vault for existence checks and the rename op.
    pub vault: Arc<NoteVault>,
    /// Pre-computed `"  {path}"` for zero-allocation rendering.
    pub path_display: String,
    /// Current text in the input field.
    pub input: SingleLineInput,
    /// Result of the most-recent validation check.
    pub validation_state: ValidationState,
    /// Handle to the running validation task so we can abort it on new input.
    pub validation_task: Option<JoinHandle<()>>,
    /// Optional error message surfaced from a failed rename attempt.
    pub error: Option<String>,
    /// Why the typed name cannot name a sibling (empty, or a path); shown in
    /// the status row, and Enter does nothing while it is set.
    pub refusal: Option<String>,
    hints: HintRow,
}

impl RenameDialog {
    /// Create a new `RenameDialog` for `path`.
    ///
    /// The input field is pre-filled with the filename component of `path`.
    pub fn new(path: VaultPath, vault: Arc<NoteVault>) -> Self {
        let (_, filename) = path.get_parent_path();
        let path_display = format!("  {}", path);
        Self {
            path,
            vault,
            path_display,
            input: SingleLineInput::with_value(filename),
            validation_state: ValidationState::Idle,
            validation_task: None,
            error: None,
            refusal: None,
            hints: super::confirm_hints("Rename"),
        }
    }

    // -----------------------------------------------------------------------
    // Validation helpers
    // -----------------------------------------------------------------------

    /// Abort any in-flight validation task, then validate the current value
    /// of `self.input`.  A name that cannot name a sibling is refused (the
    /// reason is stored, the state goes `Idle`, nothing is checked).
    /// Otherwise a new availability task runs; its result is sent as
    /// [`OverlayData::RenameValidation`] so that state updates happen in
    /// `handle_app_message` rather than in `render`.
    fn spawn_validation(&mut self, tx: &AppTx) {
        // Abort the previous task if it is still running.
        if let Some(handle) = self.validation_task.take() {
            handle.abort();
        }

        let candidate = match file_ops::rename_target(&self.path, self.input.value()) {
            Ok(candidate) => candidate,
            Err(reason) => {
                self.refusal = Some(reason);
                self.validation_state = ValidationState::Idle;
                return;
            }
        };
        self.refusal = None;

        let vault = Arc::clone(&self.vault);
        let tx_clone = tx.clone();

        let handle = tokio::spawn(async move {
            let available = file_ops::availability(&vault, &candidate).await.is_free();
            tx_clone
                .send(AppMessage::OverlayData(OverlayData::RenameValidation {
                    available,
                }))
                .ok();
        });

        self.validation_task = Some(handle);
        self.validation_state = ValidationState::Pending;
    }

    // -----------------------------------------------------------------------
    // Input handling
    // -----------------------------------------------------------------------

    /// A click on a hint chip runs its key. Modal: every mouse event is
    /// consumed.
    pub fn handle_mouse(&mut self, m: &MouseEvent, tx: &AppTx) -> EventState {
        if let Some(key) = self.hints.hit(m) {
            self.handle_key(key, tx);
        }
        EventState::Consumed
    }

    /// Handle a raw [`KeyEvent`].  Returns [`EventState::Consumed`] for keys
    /// this dialog acts on; callers should forward only key events.
    pub fn handle_key(&mut self, key: KeyEvent, tx: &AppTx) -> EventState {
        match self.input.handle_key(&key) {
            InputOutcome::Submit => {
                let target = file_ops::rename_target(&self.path, self.input.value());
                if let (ValidationState::Available, Ok(new_path)) = (self.validation_state, target)
                {
                    let from = self.path.clone();
                    let vault = Arc::clone(&self.vault);
                    let tx2 = tx.clone();
                    tokio::spawn(async move {
                        // Core classifies the entry and routes to the right
                        // rename (note / directory / attachment).
                        match file_ops::rename(&vault, &from, &new_path).await {
                            Ok((op, notice)) => {
                                tx2.send(AppMessage::FileOp(op)).ok();
                                // The wiki declaration followed the move.
                                if let Some(notice) = notice {
                                    tx2.send(AppMessage::LongFlash(notice)).ok();
                                }
                            }
                            Err(e) => {
                                tx2.send(AppMessage::OverlayData(OverlayData::Error(e)))
                                    .ok();
                            }
                        }
                    });
                }
                EventState::Consumed
            }
            InputOutcome::Cancel => {
                tx.send(AppMessage::CloseOverlay).ok();
                EventState::Consumed
            }
            InputOutcome::Changed => {
                self.spawn_validation(tx);
                EventState::Consumed
            }
            InputOutcome::Consumed => EventState::Consumed,
            InputOutcome::NotConsumed => EventState::NotConsumed,
        }
    }
}

// ---------------------------------------------------------------------------
// Component trait
// ---------------------------------------------------------------------------

impl Component for RenameDialog {
    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, _focused: bool) {
        // Fixed size: 50 wide; height depends on whether there is an error row.
        // Border(2) + spacer + path + separator + label + input(3) + validation
        //           + spacer + hint [+ error] = 11 or 12.
        let height = if self.error.is_some() { 13 } else { 12 };
        let popup_area = super::fixed_centered_rect(50, height, rect);

        let inner = modal_chrome(
            f,
            popup_area,
            theme,
            ModalSpec {
                title: Some(" Rename "),
                border: Some(Style::default().fg(theme.fg.to_ratatui())),
                ..Default::default()
            },
        );

        // ── Vertical layout inside the block ─────────────────────────────────
        //
        // Row 0: spacer
        // Row 1: current path
        // Row 2: separator
        // Row 3: "NEW NAME" label
        // Row 4: input field (height 3, bordered)
        // Row 5: validation status
        // Row 6: spacer
        // Row 7: hint line
        // Row 8 (optional): error line

        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1), // 0: spacer
                Constraint::Length(1), // 1: path
                Constraint::Length(1), // 2: separator
                Constraint::Length(1), // 3: "NEW NAME" label
                Constraint::Length(3), // 4: input field (bordered)
                Constraint::Length(1), // 5: validation status
                Constraint::Length(1), // 6: spacer
                Constraint::Length(1), // 7: hint
                Constraint::Min(0),    // 8: remainder / error
            ])
            .split(inner);

        let bg = theme.bg_panel.to_ratatui();
        let fg = theme.fg.to_ratatui();
        let gray = theme.gray.to_ratatui();

        // Row 1: path.
        super::render_path_row(f, rows[1], &self.path_display, fg, bg);

        // Row 2: separator.
        super::render_separator(f, rows[2], gray, bg);

        // Row 3: "NEW NAME" label.
        f.render_widget(
            Paragraph::new("  NEW NAME").style(Style::default().fg(gray).bg(bg)),
            rows[3],
        );

        // Row 4: input field with cursor and validation indicator.
        super::render_name_field(f, rows[4], &mut self.input, self.validation_state, theme);

        // Row 5: validation status text.
        match &self.refusal {
            // Why the name is refused, where the status would be.
            Some(reason) => f.render_widget(
                Paragraph::new(format!("  {reason}"))
                    .style(Style::default().fg(theme.red.to_ratatui()).bg(bg)),
                rows[5],
            ),
            None => super::render_validation_status(f, rows[5], self.validation_state, theme),
        }

        // Row 7: hint.  Dim the Enter part unless rename is available.
        super::render_confirm_hints(
            f,
            rows[7],
            &mut self.hints,
            self.validation_state == ValidationState::Available,
            // Enter renames only once the name is Available.
            self.validation_state == ValidationState::Available,
            fg,
            theme,
        );

        // Row 8 (optional): error message.
        if let Some(msg) = &self.error {
            super::render_error_row(f, rows[8], msg, theme);
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

impl_dialog!(RenameDialog, error);

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::VaultConfig;
    use tokio::sync::mpsc;

    /// Compile-time smoke test: verify all `ValidationState` variants are
    /// accessible and exhaustively matched without a real vault.
    #[test]
    fn validation_state_variants_compile() {
        let states = [
            ValidationState::Idle,
            ValidationState::Pending,
            ValidationState::Available,
            ValidationState::Taken,
        ];
        for state in states {
            let _label = match state {
                ValidationState::Idle => "idle",
                ValidationState::Pending => "pending",
                ValidationState::Available => "available",
                ValidationState::Taken => "taken",
            };
        }
    }

    /// Verifies that the `input` field is pre-filled with the filename
    /// component of the supplied path.
    ///
    /// This test does not exercise the vault at all — `new()` never calls
    /// any async vault method — so it runs without any file-system setup.
    ///
    /// NOTE: It is gated `#[ignore]` because constructing `NoteVault` requires
    /// a real SQLite database on disk.  Run it explicitly with:
    ///
    /// ```text
    /// cargo test -- --ignored rename_dialog::tests::new_prefills_input
    /// ```
    #[tokio::test]
    #[ignore = "requires a real vault directory with kimun.sqlite"]
    async fn new_prefills_input() {
        use std::path::PathBuf;

        let tmp = std::env::temp_dir().join("kimun_rename_test_vault");
        std::fs::create_dir_all(&tmp).unwrap();

        let vault = Arc::new(
            NoteVault::new(VaultConfig::new(crate::test_support::sys(PathBuf::from(
                &tmp,
            ))))
            .await
            .expect("vault creation failed"),
        );

        let (_tx, _rx) = mpsc::unbounded_channel::<AppMessage>();
        let path = VaultPath::new("notes/projects/kimun.md");
        let (_, expected_filename) = path.get_parent_path();

        let dialog = RenameDialog::new(path, vault);
        assert_eq!(dialog.input.value(), expected_filename);
    }

    /// Verifies that pressing `Esc` sends `AppMessage::CloseOverlay` and returns
    /// `EventState::Consumed`, without touching the vault.
    #[test]
    fn esc_sends_close_dialog() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let tmp = std::env::temp_dir().join("kimun_rename_esc_test");
            std::fs::create_dir_all(&tmp).unwrap();

            let vault_result =
                NoteVault::new(VaultConfig::new(crate::test_support::sys(tmp))).await;
            let Ok(vault) = vault_result else {
                // No vault available in CI — skip gracefully.
                return;
            };

            let vault = Arc::new(vault);
            let (tx, mut rx) = mpsc::unbounded_channel::<AppMessage>();
            let mut dialog = RenameDialog::new(VaultPath::new("notes/test.md"), vault);

            let key = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
            let state = dialog.handle_key(key, &tx);

            assert_eq!(state, EventState::Consumed);
            let event = rx.try_recv().expect("expected AppMessage::CloseOverlay");
            assert!(matches!(event, AppMessage::CloseOverlay));
        });
    }

    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    async fn dialog_for(name: &str) -> (RenameDialog, AppTx, mpsc::UnboundedReceiver<AppMessage>) {
        let vault = crate::test_support::temp_vault("rename-dialog").await;
        vault
            .create_note(&VaultPath::new("a.md"), "x")
            .await
            .unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let d = RenameDialog::new(VaultPath::new(name), vault);
        (d, tx, rx)
    }

    fn press(d: &mut RenameDialog, code: KeyCode, tx: &AppTx) {
        d.handle_key(KeyEvent::new(code, KeyModifiers::NONE), tx);
    }

    fn clear(d: &mut RenameDialog, tx: &AppTx) {
        for _ in 0..32 {
            press(d, KeyCode::Backspace, tx);
        }
    }

    fn type_text(d: &mut RenameDialog, text: &str, tx: &AppTx) {
        for c in text.chars() {
            press(d, KeyCode::Char(c), tx);
        }
    }

    async fn next(rx: &mut mpsc::UnboundedReceiver<AppMessage>) -> AppMessage {
        tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("timed out waiting for a message")
            .expect("channel closed")
    }

    /// Apply the availability result the dialog is waiting for, as the
    /// overlay layer does.
    async fn settle(d: &mut RenameDialog, rx: &mut mpsc::UnboundedReceiver<AppMessage>) {
        loop {
            if let AppMessage::OverlayData(OverlayData::RenameValidation { available }) =
                next(rx).await
            {
                d.validation_state = if available {
                    ValidationState::Available
                } else {
                    ValidationState::Taken
                };
                d.validation_task = None;
                return;
            }
        }
    }

    #[tokio::test]
    async fn a_path_as_a_name_shows_why_and_blocks_enter() {
        let (mut d, tx, mut rx) = dialog_for("/a.md").await;
        type_text(&mut d, "a/b", &tx);
        assert!(matches!(&d.refusal, Some(r) if r.contains("name, not a path")));
        assert_eq!(d.validation_state, ValidationState::Idle);
        press(&mut d, KeyCode::Enter, &tx);
        tokio::task::yield_now().await;
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(rx.try_recv().is_err(), "no check and no rename may run");
    }

    #[tokio::test]
    async fn an_empty_name_shows_why_and_blocks_enter() {
        let (mut d, tx, mut rx) = dialog_for("/a.md").await;
        clear(&mut d, &tx);
        assert!(matches!(&d.refusal, Some(r) if r == "Name cannot be empty"));
        assert_eq!(d.validation_state, ValidationState::Idle);
        press(&mut d, KeyCode::Enter, &tx);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_valid_name_is_checked_and_enter_renames() {
        let (mut d, tx, mut rx) = dialog_for("/a.md").await;
        clear(&mut d, &tx);
        type_text(&mut d, "b", &tx);
        assert!(d.refusal.is_none());
        assert_eq!(d.validation_state, ValidationState::Pending);
        settle(&mut d, &mut rx).await;
        assert_eq!(d.validation_state, ValidationState::Available);
        press(&mut d, KeyCode::Enter, &tx);
        loop {
            match next(&mut rx).await {
                AppMessage::FileOp(_) => break,
                AppMessage::OverlayData(OverlayData::Error(e)) => panic!("rename failed: {e}"),
                _ => {}
            }
        }
    }

    /// Renaming the declared log note: the rename's `FileOp`, then the long
    /// footer flash that says how `.kimun/wiki.toml` followed it.
    #[tokio::test]
    async fn renaming_the_log_note_sends_the_declaration_notice_as_a_long_flash() {
        let vault = crate::test_support::temp_vault("rename-dialog-wiki").await;
        vault
            .wiki_init(kimun_core::WikiInitOptions::default())
            .await
            .unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut d = RenameDialog::new(VaultPath::new("/wiki/log.md"), vault);
        clear(&mut d, &tx);
        type_text(&mut d, "journal", &tx);
        settle(&mut d, &mut rx).await;
        assert_eq!(d.validation_state, ValidationState::Available);
        press(&mut d, KeyCode::Enter, &tx);
        loop {
            match next(&mut rx).await {
                AppMessage::FileOp(_) => break,
                AppMessage::OverlayData(OverlayData::Error(e)) => panic!("rename failed: {e}"),
                _ => {}
            }
        }
        match next(&mut rx).await {
            AppMessage::LongFlash(text) => assert_eq!(
                text,
                "Updated .kimun/wiki.toml to follow the move: log is now /wiki/journal.md."
            ),
            other => panic!("expected the notice, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn fixing_a_refused_name_clears_the_refusal() {
        let (mut d, tx, mut rx) = dialog_for("/a.md").await;
        type_text(&mut d, "/b", &tx);
        assert!(d.refusal.is_some());
        press(&mut d, KeyCode::Backspace, &tx);
        press(&mut d, KeyCode::Backspace, &tx);
        assert!(d.refusal.is_none());
        settle(&mut d, &mut rx).await;
        assert_eq!(d.validation_state, ValidationState::Taken);
    }
}
