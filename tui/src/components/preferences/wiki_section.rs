//! Preferences > **Wiki**: the wiki declaration of the open vault
//! (`.kimun/wiki.toml`), as five fields and one button.
//!
//! The section acts at once, outside the Preferences Save step, as Indexing
//! does: its button applies the declaration to the vault. The rules (the
//! state, the defaults, the checks, the effect note, the button label) are the
//! `WikiSettings` model's, shared with the desktop app. This view draws it and
//! runs `wiki_settings::load` and `wiki_settings::apply` off the UI thread.
//! The view never writes a file or makes a folder.
//!
//! The screen calls [`WikiSection::enter`] when the user opens the section.
//! Each read and apply carries the vault folder it ran on, and a result for a
//! folder that the section no longer names is dropped.
//!
//! The words are the desktop Wiki section's (`gui/.../preferences/wiki.rs`),
//! so both apps say the same.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use kimun_core::system::SystemPath;
use kimun_core::workspace::Workspace;

use crate::components::Component;
use crate::components::event_state::EventState;
use crate::components::events::InputEvent;
use crate::components::single_line_input::{InputOutcome, SingleLineInput};
use crate::logic::message::{AppMessage, AppTx};
use crate::logic::wiki_settings::{self, Loaded, WikiSettings, WikiState};
use crate::settings::themes::Theme;

use super::{ClickMap, SectionMouse, text_rect};

/// What a wiki is, shown while the vault is not a wiki. The desktop app has
/// a third line; the terminal keeps the two that fit a narrow screen.
const INTRO: [&str; 2] = [
    "An AI agent writes the wiki pages and keeps them up to date from your sources.",
    "Kimün saves web pages as sources and protects them from automated edits.",
];

/// The note under the button for a vault that is not a wiki.
const SET_UP_NOTE: &str = "Set up wiki makes the two folders and the two notes above, and marks this vault as a wiki. It never changes a note that exists.";

/// The note under the button for a wiki.
const APPLY_NOTE: &str = "Apply saves these values. It makes any folder or note that is missing. It never moves or deletes a note.";

/// Above the words of the declaration reader.
const DETAIL_HEAD: &str = "The reader said:";

/// The state line while the declaration is read.
const READING: &str = "Reading the wiki settings.";

/// What the section says without a vault.
const NEEDS_WORKSPACE: &str = "Needs an open workspace.";

/// The element that holds the keyboard: a field, or the button.
const BUTTON: usize = 5;

/// One field of the section, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WikiField {
    Sources,
    Wiki,
    Log,
    Schema,
    Properties,
}

impl WikiField {
    pub const ALL: [WikiField; 5] = [
        WikiField::Sources,
        WikiField::Wiki,
        WikiField::Log,
        WikiField::Schema,
        WikiField::Properties,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WikiField::Sources => "Sources folder",
            WikiField::Wiki => "Wiki folder",
            WikiField::Log => "Log note",
            WikiField::Schema => "Schema note",
            WikiField::Properties => "Required properties",
        }
    }

    /// What the field is for.
    pub fn hint(self) -> &'static str {
        match self {
            WikiField::Sources => {
                "Raw material goes here, such as saved web pages. Kimün protects this folder from automated edits."
            }
            WikiField::Wiki => {
                "The pages that the agent writes and keeps up to date from your sources."
            }
            WikiField::Log => "A note where the agent adds one entry for each piece of work.",
            WikiField::Schema => {
                "A note with the rules for the agent: page names, properties, and how to read a source."
            }
            WikiField::Properties => {
                "Every wiki page needs these properties. The wiki check reports a page that lacks one. Separate the names with commas."
            }
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    /// The draft's text for this field.
    fn text(self, settings: &WikiSettings) -> &str {
        let d = settings.draft();
        match self {
            WikiField::Sources => &d.sources,
            WikiField::Wiki => &d.wiki,
            WikiField::Log => &d.log,
            WikiField::Schema => &d.schema,
            WikiField::Properties => &d.properties,
        }
    }

    /// Put `text` into the draft through the model's setter.
    fn set(self, settings: &mut WikiSettings, text: &str) {
        match self {
            WikiField::Sources => settings.set_sources(text),
            WikiField::Wiki => settings.set_wiki(text),
            WikiField::Log => settings.set_log(text),
            WikiField::Schema => settings.set_schema(text),
            WikiField::Properties => settings.set_properties(text),
        }
    }
}

/// What the last apply gave.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// One line for each item, such as `Created folder /wiki/sources.`
    Lines(Vec<String>),
    /// The core's error. Nothing changed.
    Failed(String),
}

/// The workspace and the cache directory its index lives in, which a read or
/// apply runs on.
type Target = (Workspace, SystemPath);

pub struct WikiSection {
    inputs: [SingleLineInput; 5],
    /// The model of what the section shows.
    settings: WikiSettings,
    /// The last read, for the effect note.
    loaded: Option<Loaded>,
    /// The vault the state belongs to, or is being read for.
    target: Option<Target>,
    loading: bool,
    running: bool,
    /// The result of the last apply.
    outcome: Option<Outcome>,
    /// The field or the button that holds the keyboard (`0..=BUTTON`).
    focus: usize,
    clicks: ClickMap,
}

impl Default for WikiSection {
    fn default() -> Self {
        Self::new()
    }
}

impl WikiSection {
    pub fn new() -> Self {
        let settings = WikiSettings::new(WikiState::NoVault);
        let inputs = WikiField::ALL.map(|f| SingleLineInput::with_value(f.text(&settings)));
        Self {
            inputs,
            settings,
            loaded: None,
            target: None,
            loading: false,
            running: false,
            outcome: None,
            focus: 0,
            clicks: ClickMap::default(),
        }
    }

    /// The element that holds the keyboard: `0..=4` a field, `5` the button.
    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn settings(&self) -> &WikiSettings {
        &self.settings
    }

    /// Whether a read or an apply runs.
    pub fn busy(&self) -> bool {
        self.loading || self.running
    }

    /// The fields and the button take no input: no vault, or a job runs.
    fn off(&self) -> bool {
        matches!(self.settings.state(), WikiState::NoVault) || self.busy()
    }

    fn workspace(&self) -> Option<&SystemPath> {
        self.target.as_ref().map(|(w, _)| w.root())
    }

    // ---- the vault ----------------------------------------------------------

    /// The user opens the section on `target` (the vault the settings name
    /// now). It reads the declaration again, so a change made outside the app
    /// shows. If the user typed something and did not apply it, and the vault
    /// is the same, the typed text stays.
    pub fn enter(&mut self, target: Option<Target>, tx: &AppTx) {
        let same = target.as_ref().map(|(w, _)| w.root()) == self.workspace();
        if same && self.settings.is_edited() {
            self.target = target;
            return;
        }
        if !same {
            self.outcome = None;
            self.running = false;
        }
        self.reload(target, tx);
    }

    /// Read the declaration of `target` off the UI thread. Without a vault
    /// the section shows the "no vault" state.
    fn reload(&mut self, target: Option<Target>, tx: &AppTx) {
        let Some((workspace, cache_dir)) = target.clone() else {
            self.target = None;
            self.loading = false;
            self.loaded = None;
            self.settings = WikiSettings::new(WikiState::NoVault);
            self.sync_inputs();
            return;
        };
        self.target = target;
        self.loading = true;
        let tx = tx.clone();
        tokio::spawn(async move {
            let ran_on = workspace.root().clone();
            let loaded = match tokio::spawn(wiki_settings::load(workspace, cache_dir)).await {
                Ok(loaded) => loaded,
                Err(e) => Loaded {
                    state: WikiState::Broken(e.to_string()),
                    schema_exists: false,
                },
            };
            tx.send(AppMessage::WikiLoaded {
                workspace: ran_on,
                loaded,
            })
            .ok();
        });
    }

    /// A read of the vault at `workspace` landed. Dropped when the section
    /// names another vault now.
    pub fn on_loaded(&mut self, workspace: &SystemPath, loaded: Loaded) {
        if self.workspace() != Some(workspace) {
            return;
        }
        self.loading = false;
        self.settings = WikiSettings::new(loaded.state.clone());
        self.loaded = Some(loaded);
        self.sync_inputs();
    }

    /// The apply on the vault at `workspace` ended. Dropped when the section
    /// names another vault now. A good apply reads the vault again. A failed
    /// one keeps the fields as typed.
    pub fn on_applied(
        &mut self,
        workspace: &SystemPath,
        result: Result<Vec<String>, String>,
        tx: &AppTx,
    ) {
        if self.workspace() != Some(workspace) {
            return;
        }
        self.running = false;
        match result {
            Ok(lines) => {
                self.outcome = Some(Outcome::Lines(lines));
                let target = self.target.clone();
                self.reload(target, tx);
            }
            Err(e) => {
                tracing::warn!("could not apply the wiki declaration: {e}");
                self.outcome = Some(Outcome::Failed(e));
            }
        }
    }

    /// The screen dropped a result because the settings name another vault.
    pub fn stale_result(&mut self) {
        self.loading = false;
        self.running = false;
    }

    /// Run the draft against the vault, off the UI thread. Does nothing while
    /// a job runs or while the draft has an error.
    fn apply(&mut self, tx: &AppTx) {
        if self.off() || !self.settings.can_apply() {
            return;
        }
        let Some((workspace, cache_dir)) = self.target.clone() else {
            return;
        };
        let Ok(declaration) = self.settings.declaration() else {
            return;
        };
        self.outcome = None;
        self.running = true;
        // The keyboard moves to the button, so the view scrolls to the end
        // and the result shows, as it does after a press on the button.
        self.focus = BUTTON;
        let tx = tx.clone();
        tokio::spawn(async move {
            let ran_on = workspace.root().clone();
            let result =
                match tokio::spawn(wiki_settings::apply(workspace, cache_dir, declaration)).await {
                    Ok(result) => result.map(|report| wiki_settings::report_lines(&report)),
                    Err(e) => Err(e.to_string()),
                };
            tx.send(AppMessage::WikiApplied {
                workspace: ran_on,
                result,
            })
            .ok();
        });
    }

    // ---- editing ------------------------------------------------------------

    /// Each field shows the draft's text. A field that already does is left
    /// alone, so the one being typed in keeps its cursor.
    fn sync_inputs(&mut self) {
        for f in WikiField::ALL {
            let text = f.text(&self.settings).to_string();
            let input = &mut self.inputs[f.index()];
            if input.value() != text {
                input.set_value(text);
            }
        }
    }

    /// Resolve a click: a field takes the keyboard, the button runs the Enter
    /// it stands for. Inert while the fields are off.
    pub fn handle_mouse(&mut self, m: &MouseEvent) -> Option<KeyEvent> {
        if self.off() {
            return None;
        }
        match self.clicks.resolve(m, Some(self.focus), None) {
            SectionMouse::Key(row, key) => {
                self.focus = row;
                Some(key)
            }
            SectionMouse::Select(row) => {
                self.focus = row;
                None
            }
            SectionMouse::Wheel(_) | SectionMouse::None => None,
        }
    }

    // ---- drawing ------------------------------------------------------------

    fn can_press_button(&self) -> bool {
        !self.off() && self.settings.can_apply()
    }

    /// The rows of the section, top to bottom, wrapped to `width`.
    fn rows(&self, width: usize, theme: &Theme) -> Vec<Row> {
        let base = theme.base_style();
        let gray = Style::default()
            .fg(theme.gray.to_ratatui())
            .bg(theme.bg.to_ratatui());
        let red = Style::default()
            .fg(theme.red.to_ratatui())
            .bg(theme.bg.to_ratatui());
        let no_vault = matches!(self.settings.state(), WikiState::NoVault);
        let off = self.off();
        let mut rows = Vec::new();

        if !self.loading && matches!(self.settings.state(), WikiState::NotAWiki) {
            for text in INTRO {
                push_text(&mut rows, text, width, 0, base);
            }
            rows.push(Row::blank());
        }
        let state_line = if self.loading {
            READING.to_string()
        } else {
            self.settings.state_line()
        };
        push_text(&mut rows, &state_line, width, 0, base);
        rows.push(Row::blank());
        if let Some(detail) = self.settings.detail().filter(|_| !self.loading) {
            rows.push(Row::boxed(detail));
            rows.push(Row::blank());
        }
        if no_vault {
            push_text(&mut rows, NEEDS_WORKSPACE, width, 0, gray);
            rows.push(Row::blank());
        }
        for f in WikiField::ALL {
            push_text(&mut rows, f.label(), width, 0, base);
            rows.push(Row::one(RowKind::Field(f.index())));
            push_text(&mut rows, f.hint(), width, 2, gray);
            rows.push(Row::blank());
        }
        if !off && let Some(e) = self.settings.error() {
            push_text(&mut rows, &e, width, 0, red);
            rows.push(Row::blank());
        }
        let schema_exists = self.loaded.as_ref().is_some_and(|l| l.schema_exists);
        let effect = self.settings.effect_note(schema_exists);
        if !self.loading && !effect.is_empty() {
            for line in &effect {
                push_text(&mut rows, line, width, 0, base);
            }
            rows.push(Row::blank());
        }
        rows.push(Row::one(RowKind::Button));
        if !no_vault && !self.loading {
            let note = match self.settings.state() {
                WikiState::Wiki(_) => APPLY_NOTE,
                _ => SET_UP_NOTE,
            };
            push_text(&mut rows, note, width, 0, gray);
        }
        match &self.outcome {
            Some(Outcome::Failed(e)) => {
                rows.push(Row::blank());
                push_text(&mut rows, e, width, 0, red);
            }
            Some(Outcome::Lines(lines)) => {
                rows.push(Row::blank());
                for line in lines {
                    push_text(&mut rows, line, width, 0, gray);
                }
            }
            None => {}
        }
        rows
    }
}

/// One row of the drawn section.
struct Row {
    height: u16,
    kind: RowKind,
}

enum RowKind {
    Text(Line<'static>),
    Field(usize),
    Button,
    /// The reader's words, in a bordered box, one line each as they came.
    Boxed(Vec<String>),
}

impl Row {
    fn one(kind: RowKind) -> Self {
        Self { height: 1, kind }
    }

    fn blank() -> Self {
        Self::one(RowKind::Text(Line::default()))
    }

    fn boxed(text: &str) -> Self {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        Self {
            height: lines.len() as u16 + 2,
            kind: RowKind::Boxed(lines),
        }
    }
}

/// Wrap `text` to `width` and push one row for each line, indented by
/// `indent` columns.
fn push_text(rows: &mut Vec<Row>, text: &str, width: usize, indent: usize, style: Style) {
    for line in wrap(text, width.saturating_sub(indent)) {
        let text = format!("{}{line}", " ".repeat(indent));
        rows.push(Row::one(RowKind::Text(Line::styled(text, style))));
    }
}

/// Break `text` into lines of at most `width` cells at the spaces. A word
/// longer than a line is cut.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for word in text.split_whitespace() {
        let w = word.width();
        if used > 0 && used + 1 + w > width {
            out.push(std::mem::take(&mut line));
            used = 0;
        }
        if used > 0 {
            line.push(' ');
            used += 1;
        }
        if w <= width {
            line.push_str(word);
            used += w;
            continue;
        }
        for ch in word.chars() {
            let cw = ch.width().unwrap_or(0);
            if used + cw > width {
                out.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push(ch);
            used += cw;
        }
    }
    if !line.is_empty() || out.is_empty() {
        out.push(line);
    }
    out
}

impl Component for WikiSection {
    fn handle_input(&mut self, event: &InputEvent, tx: &AppTx) -> EventState {
        if self.off() {
            return EventState::NotConsumed;
        }
        let InputEvent::Key(key) = event else {
            return EventState::NotConsumed;
        };
        // Tab and Shift+Tab walk the five fields and the button. Past either
        // end they bubble up, so the screen takes the keyboard back to the
        // section list.
        match key.code {
            KeyCode::Tab if key.modifiers.is_empty() => {
                return if self.focus < BUTTON {
                    self.focus += 1;
                    EventState::Consumed
                } else {
                    EventState::NotConsumed
                };
            }
            // Up and Down move between the rows and wrap, as in the sibling
            // sections. Left and Right stay with the field's cursor.
            KeyCode::Down if key.modifiers.is_empty() => {
                self.focus = (self.focus + 1) % (BUTTON + 1);
                return EventState::Consumed;
            }
            KeyCode::Up if key.modifiers.is_empty() => {
                self.focus = (self.focus + BUTTON) % (BUTTON + 1);
                return EventState::Consumed;
            }
            KeyCode::BackTab => {
                return if self.focus > 0 {
                    self.focus -= 1;
                    EventState::Consumed
                } else {
                    EventState::NotConsumed
                };
            }
            KeyCode::Enter if key.modifiers == KeyModifiers::NONE && self.focus == BUTTON => {
                self.apply(tx);
                return EventState::Consumed;
            }
            _ => {}
        }
        if self.focus == BUTTON {
            return EventState::NotConsumed;
        }
        let field = WikiField::ALL[self.focus];
        match self.inputs[self.focus].handle_key(key) {
            InputOutcome::Changed => {
                let text = self.inputs[self.focus].value().to_string();
                field.set(&mut self.settings, &text);
                self.sync_inputs();
                EventState::Consumed
            }
            InputOutcome::Consumed => EventState::Consumed,
            // Enter in a field applies, as in the desktop app.
            InputOutcome::Submit => {
                self.apply(tx);
                EventState::Consumed
            }
            InputOutcome::Cancel | InputOutcome::NotConsumed => EventState::NotConsumed,
        }
    }

    fn render(&mut self, f: &mut Frame, rect: Rect, theme: &Theme, focused: bool) {
        let block = Block::default()
            .title("Wiki")
            .borders(Borders::ALL)
            .border_style(theme.border_style(focused))
            .style(theme.base_style());
        let inner = block.inner(rect);
        f.render_widget(block, rect);
        self.clicks.clear();
        if inner.is_empty() {
            return;
        }

        let rows = self.rows(inner.width as usize, theme);
        // Show the end of the section (the button and the result) when it is
        // taller than the view, but never scroll the focused row off the top.
        let focus_kind = |k: &RowKind| match k {
            RowKind::Field(i) => *i == self.focus,
            RowKind::Button => self.focus == BUTTON,
            _ => false,
        };
        let total: u16 = rows.iter().map(|r| r.height).sum();
        let mut tops = Vec::with_capacity(rows.len());
        let mut y = 0u16;
        for r in &rows {
            tops.push(y);
            y += r.height;
        }
        let focus_top = rows
            .iter()
            .zip(&tops)
            .find(|(r, _)| focus_kind(&r.kind))
            .map_or(0, |(_, t)| *t);
        let want = total.saturating_sub(inner.height).min(focus_top);
        let start = tops.iter().position(|t| *t >= want).unwrap_or(0);

        let off = self.off();
        let base = theme.base_style();
        let mut y = inner.y;
        for row in &rows[start..] {
            if y >= inner.bottom() {
                break;
            }
            let h = row.height.min(inner.bottom() - y);
            let r = Rect::new(inner.x, y, inner.width, h);
            match &row.kind {
                RowKind::Text(line) => {
                    f.render_widget(Paragraph::new(line.clone()).style(base), r);
                }
                RowKind::Field(i) => {
                    let has_keys = focused && *i == self.focus && !off;
                    let style = if has_keys {
                        Style::default()
                            .fg(theme.accent.to_ratatui())
                            .bg(theme.bg.to_ratatui())
                    } else if off {
                        base.add_modifier(Modifier::DIM)
                    } else {
                        base
                    };
                    self.inputs[*i].render(f, r, style, 2, has_keys);
                    if !off {
                        self.clicks.row(r, *i);
                    }
                }
                RowKind::Button => {
                    let label = self.settings.button_label();
                    let label = if focused && self.focus == BUTTON && !off {
                        format!("[ {label} ]")
                    } else {
                        format!("  {label}  ")
                    };
                    let can = self.can_press_button();
                    let style = if can {
                        base.patch(theme.action())
                    } else {
                        base.add_modifier(Modifier::DIM)
                    };
                    if can {
                        self.clicks.control(
                            text_rect(r, 0, label.width() as u16),
                            BUTTON,
                            KeyCode::Enter,
                        );
                    }
                    f.render_widget(Paragraph::new(label).style(style), r);
                }
                RowKind::Boxed(lines) => {
                    let block = Block::default()
                        .title(DETAIL_HEAD)
                        .borders(Borders::ALL)
                        .border_style(theme.border_style(false))
                        .style(base);
                    let body = block.inner(r);
                    f.render_widget(block, r);
                    let text: Vec<Line> = lines.iter().map(|l| Line::raw(l.clone())).collect();
                    f.render_widget(Paragraph::new(text).style(base), body);
                }
            }
            y += h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::WikiDeclaration;
    use kimun_core::system::SystemPath;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState, MouseButton, MouseEventKind};
    use tempfile::TempDir;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    fn key(code: KeyCode) -> InputEvent {
        InputEvent::Key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        })
    }

    fn ws(dir: &TempDir) -> SystemPath {
        SystemPath::try_absolute(dir.path()).unwrap()
    }

    fn target(dir: &TempDir) -> Option<Target> {
        Some((Workspace::new("test", ws(dir)), ws(dir)))
    }

    /// A vault in each state: not a wiki, a wiki, and a broken declaration.
    fn not_a_wiki() -> TempDir {
        TempDir::new().unwrap()
    }

    async fn a_wiki() -> TempDir {
        let dir = TempDir::new().unwrap();
        wiki_settings::setup_defaults(Workspace::new("test", ws(&dir)), ws(&dir))
            .await
            .unwrap();
        dir
    }

    fn broken() -> TempDir {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join(".kimun")).unwrap();
        std::fs::write(dir.path().join(".kimun/wiki.toml"), "not = [valid").unwrap();
        dir
    }

    /// Open the section on `dir` and deliver the read.
    async fn opened(dir: Option<&TempDir>) -> (WikiSection, AppTx, UnboundedReceiver<AppMessage>) {
        let (tx, mut rx) = unbounded_channel();
        let mut s = WikiSection::new();
        s.enter(dir.and_then(target), &tx);
        if dir.is_some() {
            deliver_load(&mut s, &mut rx).await;
        }
        (s, tx, rx)
    }

    async fn deliver_load(s: &mut WikiSection, rx: &mut UnboundedReceiver<AppMessage>) {
        let Some(AppMessage::WikiLoaded { workspace, loaded }) = rx.recv().await else {
            panic!("expected a read result");
        };
        s.on_loaded(&workspace, loaded);
    }

    fn type_text(s: &mut WikiSection, tx: &AppTx, text: &str) {
        for c in text.chars() {
            s.handle_input(&key(KeyCode::Char(c)), tx);
        }
    }

    fn draw(s: &mut WikiSection, w: u16, h: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let theme = Theme::gruvbox_dark();
        terminal
            .draw(|f| s.render(f, f.area(), &theme, true))
            .unwrap();
        let buf = terminal.backend().buffer().clone();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    fn text(s: &mut WikiSection) -> String {
        draw(s, 70, 60).join("\n")
    }

    fn click(col: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn row_of(lines: &[String], needle: &str) -> u16 {
        lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no row with {needle:?} in\n{}", lines.join("\n")))
            as u16
    }

    #[tokio::test]
    async fn the_two_line_explanation_shows_only_for_a_vault_that_is_not_a_wiki() {
        let dir = not_a_wiki();
        let (mut s, _tx, _rx) = opened(Some(&dir)).await;
        let shown = text(&mut s);
        assert!(shown.contains("An AI agent writes the wiki pages"));
        assert!(shown.contains("Kimün saves web pages as sources"));
        assert!(shown.contains("This vault is not a wiki."));
        assert!(shown.contains("Set up wiki"));

        let dir = a_wiki().await;
        let (mut s, _tx, _rx) = opened(Some(&dir)).await;
        let shown = text(&mut s);
        assert!(!shown.contains("An AI agent writes"));
        assert!(shown.contains("This vault is a wiki."));

        let dir = broken();
        let (mut s, _tx, _rx) = opened(Some(&dir)).await;
        assert!(!text(&mut s).contains("An AI agent writes"));

        let (mut s, _tx, _rx) = opened(None).await;
        assert!(!text(&mut s).contains("An AI agent writes"));
    }

    #[tokio::test]
    async fn the_five_fields_hold_the_draft_of_a_wiki() {
        let dir = a_wiki().await;
        let (mut s, _tx, _rx) = opened(Some(&dir)).await;
        let d = WikiDeclaration::defaults();
        assert_eq!(s.inputs[0].value(), d.sources);
        assert_eq!(s.inputs[1].value(), d.wiki);
        assert_eq!(s.inputs[2].value(), d.log);
        assert_eq!(s.inputs[3].value(), d.schema);
        assert_eq!(s.inputs[4].value(), d.required_properties.join(", "));
        let shown = text(&mut s);
        for f in WikiField::ALL {
            assert!(shown.contains(f.label()), "{}", f.label());
        }
        assert!(shown.contains("Raw material goes here"));
        assert!(shown.contains("Apply"));
        assert!(shown.contains(&d.log));
    }

    #[tokio::test]
    async fn tab_and_shift_tab_walk_the_five_fields_and_the_button() {
        let dir = not_a_wiki();
        let (mut s, tx, _rx) = opened(Some(&dir)).await;
        assert_eq!(s.focus(), 0);
        for want in 1..=5 {
            assert!(s.handle_input(&key(KeyCode::Tab), &tx).is_consumed());
            assert_eq!(s.focus(), want);
        }
        // Past the button the key bubbles up to the screen.
        assert_eq!(
            s.handle_input(&key(KeyCode::Tab), &tx),
            EventState::NotConsumed
        );
        assert_eq!(s.focus(), BUTTON);
        for want in (0..5).rev() {
            assert!(s.handle_input(&key(KeyCode::BackTab), &tx).is_consumed());
            assert_eq!(s.focus(), want);
        }
        assert_eq!(
            s.handle_input(&key(KeyCode::BackTab), &tx),
            EventState::NotConsumed
        );
    }

    #[tokio::test]
    async fn typing_edits_the_focused_field_and_the_wiki_folder_moves_the_log() {
        let dir = not_a_wiki();
        let (mut s, tx, _rx) = opened(Some(&dir)).await;
        s.handle_input(&key(KeyCode::Tab), &tx);
        for _ in 0..s.inputs[1].value().len() {
            s.handle_input(&key(KeyCode::Backspace), &tx);
        }
        type_text(&mut s, &tx, "atlas");
        assert_eq!(s.inputs[1].value(), "atlas");
        assert_eq!(s.inputs[2].value(), "/atlas/log.md");
        assert!(s.settings().is_edited());
    }

    #[tokio::test]
    async fn enter_on_the_button_applies_and_shows_the_report() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        for _ in 0..5 {
            s.handle_input(&key(KeyCode::Tab), &tx);
        }
        assert!(s.handle_input(&key(KeyCode::Enter), &tx).is_consumed());
        assert!(s.busy());
        let Some(AppMessage::WikiApplied { workspace, result }) = rx.recv().await else {
            panic!("expected an apply result");
        };
        let lines = result.clone().unwrap();
        assert!(!lines.is_empty());
        s.on_applied(&workspace, result, &tx);
        let shown = text(&mut s);
        for line in &lines {
            assert!(shown.contains(line.as_str()), "{line}");
        }
        assert!(dir.path().join(".kimun/wiki.toml").is_file());
        // The good apply reads the vault again: it is a wiki now.
        deliver_load(&mut s, &mut rx).await;
        assert!(matches!(s.settings().state(), WikiState::Wiki(_)));
        assert!(text(&mut s).contains("Apply"));
    }

    #[tokio::test]
    async fn enter_in_a_field_applies_too() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        s.handle_input(&key(KeyCode::Enter), &tx);
        assert!(matches!(
            rx.recv().await,
            Some(AppMessage::WikiApplied { result: Ok(_), .. })
        ));
    }

    #[tokio::test]
    async fn a_failed_apply_shows_the_error_and_keeps_the_fields() {
        let dir = a_wiki().await;
        std::fs::write(dir.path().join("other"), "a plain file").unwrap();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        let sources = s.inputs[0].value().len();
        for _ in 0..sources {
            s.handle_input(&key(KeyCode::Backspace), &tx);
        }
        type_text(&mut s, &tx, "/other");
        s.handle_input(&key(KeyCode::Enter), &tx);
        let Some(AppMessage::WikiApplied { workspace, result }) = rx.recv().await else {
            panic!("expected an apply result");
        };
        let err = result.clone().unwrap_err();
        s.on_applied(&workspace, result, &tx);
        assert!(!s.busy());
        assert_eq!(s.inputs[0].value(), "/other");
        assert!(text(&mut s).contains(err.split_whitespace().next().unwrap()));
    }

    #[tokio::test]
    async fn a_result_for_another_workspace_is_dropped() {
        let dir = not_a_wiki();
        let other = a_wiki().await;
        let (mut s, tx, _rx) = opened(Some(&dir)).await;
        let loaded = wiki_settings::load(Workspace::new("test", ws(&other)), ws(&other)).await;
        s.on_loaded(&ws(&other), loaded);
        assert_eq!(s.settings().state(), &WikiState::NotAWiki);

        s.on_applied(&ws(&other), Err("late".into()), &tx);
        assert!(!text(&mut s).contains("late"));
        s.on_applied(&ws(&other), Ok(vec!["Created folder /late.".into()]), &tx);
        assert!(!text(&mut s).contains("/late"));
    }

    #[tokio::test]
    async fn a_result_after_the_section_names_another_vault_is_dropped() {
        let first = not_a_wiki();
        let second = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&first)).await;
        s.handle_input(&key(KeyCode::Enter), &tx);
        s.enter(target(&second), &tx);
        // The apply of the first vault lands late.
        // The two results arrive in either order.
        for _ in 0..2 {
            match rx.recv().await {
                Some(AppMessage::WikiApplied { workspace, result }) => {
                    s.on_applied(&workspace, result, &tx);
                }
                Some(AppMessage::WikiLoaded { workspace, loaded }) => {
                    s.on_loaded(&workspace, loaded);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert!(!text(&mut s).contains("Created"));
        assert!(!s.busy());
        assert_eq!(s.settings().state(), &WikiState::NotAWiki);
    }

    #[tokio::test]
    async fn a_broken_declaration_shows_the_reader_words_in_a_box_and_keeps_the_fields_editable() {
        let dir = broken();
        let (mut s, tx, _rx) = opened(Some(&dir)).await;
        let lines = draw(&mut s, 70, 60);
        let head = row_of(&lines, DETAIL_HEAD);
        assert!(lines[head as usize].contains('┌'), "bordered box");
        let words = match s.settings().state() {
            WikiState::Broken(m) => m.clone(),
            other => panic!("expected Broken, got {other:?}"),
        };
        let first = words.lines().next().unwrap().trim();
        assert!(lines.join("\n").contains(first));
        assert!(lines.join("\n").contains("Kimün could not read"));
        type_text(&mut s, &tx, "x");
        assert!(s.inputs[0].value().ends_with('x'));
    }

    #[tokio::test]
    async fn without_a_vault_the_fields_are_off_and_a_line_says_why() {
        let (mut s, tx, mut rx) = opened(None).await;
        let shown = text(&mut s);
        assert!(shown.contains("No vault is open."));
        assert!(shown.contains(NEEDS_WORKSPACE));
        assert_eq!(
            s.handle_input(&key(KeyCode::Char('x')), &tx),
            EventState::NotConsumed
        );
        assert_eq!(s.inputs[0].value(), "/wiki/sources");
        assert_eq!(
            s.handle_input(&key(KeyCode::Enter), &tx),
            EventState::NotConsumed
        );
        assert!(rx.try_recv().is_err(), "no job starts without a vault");
        assert_eq!(s.handle_mouse(&click(3, 3)), None);
    }

    #[tokio::test]
    async fn unapplied_edits_stay_after_leaving_the_section_and_coming_back() {
        let dir = a_wiki().await;
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        type_text(&mut s, &tx, "2");
        let typed = s.inputs[0].value().to_string();
        assert!(typed.ends_with('2'));
        // The user leaves and opens the section again on the same vault.
        s.enter(target(&dir), &tx);
        assert!(rx.try_recv().is_err(), "no new read: the edits stay");
        assert_eq!(s.inputs[0].value(), typed);
        assert!(s.settings().is_edited());

        // Another vault: the edits belong to the old one and go.
        let other = not_a_wiki();
        s.enter(target(&other), &tx);
        deliver_load(&mut s, &mut rx).await;
        assert_eq!(s.inputs[0].value(), "/wiki/sources");
        assert!(!s.settings().is_edited());
    }

    #[tokio::test]
    async fn a_clean_section_reads_again_when_it_opens() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        wiki_settings::setup_defaults(Workspace::new("test", ws(&dir)), ws(&dir))
            .await
            .unwrap();
        s.enter(target(&dir), &tx);
        deliver_load(&mut s, &mut rx).await;
        assert!(matches!(s.settings().state(), WikiState::Wiki(_)));
    }

    #[tokio::test]
    async fn a_click_on_a_field_takes_it_and_a_click_on_the_button_applies() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        let lines = draw(&mut s, 70, 60);
        let wiki_label = row_of(&lines, "Wiki folder");
        // The input is the row under its label.
        assert_eq!(s.handle_mouse(&click(10, wiki_label + 1)), None);
        assert_eq!(s.focus(), 1);

        let button = lines
            .iter()
            .position(|l| l.contains("  Set up wiki  "))
            .expect("button row") as u16;
        let col = lines[button as usize].find("Set up wiki").unwrap() as u16;
        let key = s.handle_mouse(&click(col + 1, button));
        assert_eq!(key, Some(KeyEvent::from(KeyCode::Enter)));
        assert_eq!(s.focus(), BUTTON);
        s.handle_input(&InputEvent::Key(key.unwrap()), &tx);
        assert!(matches!(
            rx.recv().await,
            Some(AppMessage::WikiApplied { result: Ok(_), .. })
        ));
    }

    #[tokio::test]
    async fn a_field_error_shows_and_the_button_is_off() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        for _ in 0..s.inputs[0].value().len() {
            s.handle_input(&key(KeyCode::Backspace), &tx);
        }
        let error = s.settings().error().expect("an empty folder is an error");
        assert!(text(&mut s).contains(error.split_whitespace().next().unwrap()));
        s.handle_input(&key(KeyCode::Enter), &tx);
        assert!(rx.try_recv().is_err(), "no apply with a bad draft");
        let lines = draw(&mut s, 70, 60);
        let button = lines
            .iter()
            .position(|l| l.contains("  Set up wiki  "))
            .unwrap() as u16;
        let col = lines[button as usize].find("Set up wiki").unwrap() as u16;
        assert_eq!(s.handle_mouse(&click(col + 1, button)), None);
    }

    #[tokio::test]
    async fn a_narrow_terminal_still_shows_the_button_and_the_result() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        for _ in 0..5 {
            s.handle_input(&key(KeyCode::Tab), &tx);
        }
        s.handle_input(&key(KeyCode::Enter), &tx);
        let Some(AppMessage::WikiApplied { workspace, result }) = rx.recv().await else {
            panic!("expected an apply result");
        };
        let first = result.clone().unwrap()[0].clone();
        s.on_applied(&workspace, result, &tx);
        deliver_load(&mut s, &mut rx).await;
        for _ in 0..5 {
            s.handle_input(&key(KeyCode::Tab), &tx);
        }
        let shown = draw(&mut s, 24, 14).join("\n");
        assert!(shown.contains("[ Apply ]"), "{shown}");
        assert!(
            shown.contains(first.split_whitespace().next().unwrap()),
            "{shown}"
        );
    }

    #[tokio::test]
    async fn after_enter_in_a_field_the_result_shows_on_a_short_terminal() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        assert_eq!(s.focus(), 0);
        s.handle_input(&key(KeyCode::Enter), &tx);
        let Some(AppMessage::WikiApplied { workspace, result }) = rx.recv().await else {
            panic!("expected an apply result");
        };
        let lines = result.clone().unwrap();
        s.on_applied(&workspace, result, &tx);
        deliver_load(&mut s, &mut rx).await;
        let shown = draw(&mut s, 70, 24).join("\n");
        for line in &lines {
            assert!(shown.contains(line.as_str()), "{line} missing in\n{shown}");
        }
    }

    #[tokio::test]
    async fn a_failed_apply_from_a_field_shows_its_error_on_a_short_terminal() {
        let dir = a_wiki().await;
        std::fs::write(dir.path().join("other"), "a plain file").unwrap();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        for _ in 0..s.inputs[0].value().len() {
            s.handle_input(&key(KeyCode::Backspace), &tx);
        }
        type_text(&mut s, &tx, "/other");
        s.handle_input(&key(KeyCode::Enter), &tx);
        let Some(AppMessage::WikiApplied { workspace, result }) = rx.recv().await else {
            panic!("expected an apply result");
        };
        let err = result.clone().unwrap_err();
        s.on_applied(&workspace, result, &tx);
        let shown = draw(&mut s, 70, 24).join("\n");
        assert!(
            shown.contains(err.split_whitespace().next().unwrap()),
            "{shown}"
        );
        assert!(shown.contains("Apply"), "{shown}");
    }

    #[tokio::test]
    async fn dropping_a_stale_result_unlocks_the_section() {
        let dir = not_a_wiki();
        let (mut s, tx, mut rx) = opened(Some(&dir)).await;
        s.handle_input(&key(KeyCode::Enter), &tx);
        assert!(s.busy());
        let _ = rx.recv().await;
        s.stale_result();
        assert!(!s.busy());
        assert_eq!(
            s.handle_input(&key(KeyCode::BackTab), &tx),
            EventState::Consumed
        );
    }

    #[tokio::test]
    async fn down_walks_the_fields_and_the_button_and_up_walks_back_and_both_wrap() {
        let dir = not_a_wiki();
        let (mut s, tx, _rx) = opened(Some(&dir)).await;
        for want in 1..=5 {
            assert!(s.handle_input(&key(KeyCode::Down), &tx).is_consumed());
            assert_eq!(s.focus(), want);
        }
        // Like the sibling sections, Down on the last row wraps to the first.
        assert!(s.handle_input(&key(KeyCode::Down), &tx).is_consumed());
        assert_eq!(s.focus(), 0);
        // Up on the first row wraps to the last.
        assert!(s.handle_input(&key(KeyCode::Up), &tx).is_consumed());
        assert_eq!(s.focus(), BUTTON);
        for want in (0..5).rev() {
            assert!(s.handle_input(&key(KeyCode::Up), &tx).is_consumed());
            assert_eq!(s.focus(), want);
        }
    }

    #[tokio::test]
    async fn left_and_right_still_move_the_cursor_in_a_field() {
        let dir = not_a_wiki();
        let (mut s, tx, _rx) = opened(Some(&dir)).await;
        let before = s.inputs[0].value().to_string();
        assert!(s.handle_input(&key(KeyCode::Left), &tx).is_consumed());
        type_text(&mut s, &tx, "Z");
        assert_eq!(s.focus(), 0);
        let mut want = before.clone();
        want.insert(want.len() - 1, 'Z');
        assert_eq!(s.inputs[0].value(), want);
        assert!(s.handle_input(&key(KeyCode::Right), &tx).is_consumed());
    }

    #[tokio::test]
    async fn up_and_down_do_nothing_without_a_vault_or_while_busy() {
        let (mut s, tx, _rx) = opened(None).await;
        for code in [KeyCode::Up, KeyCode::Down] {
            assert_eq!(s.handle_input(&key(code), &tx), EventState::NotConsumed);
            assert_eq!(s.focus(), 0);
        }
        let dir = not_a_wiki();
        let (mut s, tx, _rx) = opened(Some(&dir)).await;
        s.handle_input(&key(KeyCode::Enter), &tx);
        assert!(s.busy());
        let at = s.focus();
        for code in [KeyCode::Up, KeyCode::Down] {
            assert_eq!(s.handle_input(&key(code), &tx), EventState::NotConsumed);
            assert_eq!(s.focus(), at);
        }
    }

    #[test]
    fn wrap_breaks_at_spaces_and_cuts_a_long_word() {
        assert_eq!(wrap("aa bb cc", 5), vec!["aa bb", "cc"]);
        assert_eq!(wrap("abcdefgh", 3), vec!["abc", "def", "gh"]);
        assert_eq!(wrap("", 4), vec![""]);
    }
}
