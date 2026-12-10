//! Built-in vim emulation: a modal input interpreter over the **rope buffer**.
//! Pure over `&mut RopeBuffer` — no component state, no async.

use super::vim_objects::{self as objects, TextObject};
use crate::logic::editor::markdown_edits;
use crate::logic::editor::rope_buffer::{CursorMove, RopeBuffer};
use crate::logic::editor::snapshot::EditorMode;
use crate::logic::input::{Key, KeyInput, Mods};

/// Screen-level actions the host performs on the engine's behalf.
///
/// The clipboard variants exist because the engine must not link `arboard`
/// (the OS clipboard is deliberately kept out of the engine) but *is* the only thing
/// that knows the vim-inclusive selection and owns the mode transition. So the
/// engine does the editing and names the clipboard operation; the host performs
/// the I/O and reports the outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VimHostAction {
    OpenPalette, // `:`
    OpenSearch {
        forward: bool,
    }, // `/` (true) `?` (false)
    SearchNext,  // `n`
    SearchPrev,  // `N`
    /// Ctrl-C in Visual: the selection's text, already lifted by the engine.
    /// The buffer is unchanged and the engine has returned to Normal.
    ClipboardCopy(String),
    /// Ctrl-X in Visual: as Copy, but the engine has already removed the text —
    /// the host must bump the content revision.
    ClipboardCut(String),
    /// Ctrl-V: insert the OS clipboard at the cursor. Any visual selection has
    /// already been removed by the engine, so the host inserts into a clean
    /// cursor position.
    ClipboardPaste,
}

/// What a key did, so the host can bump the right revision counters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VimKeyOutcome {
    /// Buffer text changed — host calls `bump_content()`.
    TextMutated,
    /// Only the cursor/selection moved — host refreshes view, not content.
    CursorOnly,
    /// Nothing happened (unmapped key in Normal mode).
    NoOp,
    /// Insert mode: defer to the existing `handle_textarea_key` path.
    PassThrough,
    /// The host must perform a screen-level action.
    Host(VimHostAction),
}

// ── Reified command model ────────────────────────────────────────

/// A cursor motion. Operators consume a motion to form a range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordForward,
    WordBack,
    WordEnd,
    WordForwardBig,            // W — WORD: any non-blank run
    WordBackBig,               // B
    WordEndBig,                // E
    WordEndBack { big: bool }, // ge / gE
    LineStart,
    FirstNonBlank,
    LastNonBlank, // g_
    LineEnd,
    FileStart,
    FileEnd,
    GotoLine(usize), // 5gg / 5G (1-based)
    ParagraphForward,
    ParagraphBack,
    MatchingPair,                                     // %
    FindChar { ch: char, till: bool, forward: bool }, // f/F/t/T
}

/// An operator awaiting a motion or text object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Lowercase,  // gu
    Uppercase,  // gU
    ToggleCase, // g~
}

/// How a motion forms an operator range (vim `:h exclusive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpanKind {
    /// Half-open `[start, end)` char range.
    Exclusive,
    /// Includes the char at `end` (`[start, end]`).
    Inclusive,
    /// Whole lines from `start.row` through `end.row`.
    Linewise,
}

/// Where an insert-entry command places the cursor before entering Insert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertEntry {
    Here,      // i
    After,     // a
    LineStart, // I
    LineEnd,   // A
    OpenBelow, // o
    OpenAbove, // O
    /// Bare `<CR>` — not a vim mnemonic; the host's smart-Enter (continue a
    /// list, carry/dedent an indent) falling back to a plain split of the
    /// row at the cursor when none of those apply.
    SmartEnter,
}

/// What a Visual operator key does to the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionOp {
    Operate(Operator),                     // d x c s y u U g~
    Shift { outdent: bool, steps: usize }, // > < (a count shifts that many steps)
    Join { spaced: bool },                 // J / gJ
    Put,                                   // p P
}

/// A selection's shape, measured from its start. A `Command::OnSelection`
/// rebuilds it from the cursor, so `.` elsewhere acts on a region of the same
/// shape (vim).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    /// Whole lines: this many, from the cursor's row.
    Lines(usize),
    /// Charwise on one row: this many characters (grapheme clusters — `❤️`
    /// is one) from the cursor.
    Chars(usize),
    /// Charwise across rows: `rows` further down, through column `end_col`.
    Span { rows: usize, end_col: usize },
}

/// The fully-parsed unit of work. `apply` is the only door that
/// mutates the buffer; dot-repeat (and future macros) replay these values
/// through that same door, so first press and replay cannot diverge.
#[derive(Debug, Clone)]
pub enum Command {
    Move(Motion, usize),
    OperateMotion(Operator, Motion, usize),      // e.g. 2dw
    OperateLine(Operator, usize),                // dd / cc / yy with count
    OperateObject(Operator, TextObject),         // diw, ci"
    OperateToLineEnd(Operator),                  // D / C / Y
    IndentLines { outdent: bool, count: usize }, // >> / <<
    DeleteChar { forward: bool, count: usize },  // x / X
    ReplaceChar(char),                           // r<ch>
    SubstituteChar(usize),                       // s
    SubstituteLine,                              // S
    JoinLines { count: usize, spaced: bool },    // J (spaced) / gJ (raw)
    ToggleCase(usize),                           // ~
    Paste { after: bool, count: usize },         // p / P
    Undo(usize),                                 // u
    Redo(usize),                                 // Ctrl-r
    EnterInsert(InsertEntry),                    // i a I A o O
    EnterReplace,                                // R — overwrite until Esc
    EnterVisual { line: bool },                  // v / V
    ReselectVisual,                              // gv
    OnSelection(SelectionOp, Extent),            // a Visual operator key
    Repeat,                                      // .
}

/// One key of the g-command grammar (the key AFTER a pending `g`). Produced
/// by `g_key_for`, consumed by both the Normal parser and the Visual handler.
enum GKey {
    /// `gg` — file start, or line N when a count is pending.
    GotoLine,
    /// `ge` / `gE` / `g_` — plain motions.
    Motion(Motion),
    /// `gu` / `gU` / `g~` — case operators.
    CaseOp(Operator),
    /// `gJ` — join without space handling.
    Join,
    /// `gv` — reselect the last Visual selection.
    Reselect,
}

/// What one Normal-mode key parsed into. Parsing never touches the buffer;
/// `Cmd` is the only variant that leads to mutation — via `apply`.
enum Parsed {
    /// Accumulated pending state; wait for more keys.
    Pending,
    Cmd(Command),
    Host(VimHostAction),
    /// Esc — pending state cleared, host-side selection cleanup applies.
    Cancel,
    /// Unmapped key.
    Nothing,
}

// ── Pending-state helper types ───────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
struct PendingFind {
    operator: Option<Operator>,
    till: bool,
    forward: bool,
}

/// A one-key continuation: the parser saw a prefix and waits for exactly one
/// more key. One field holds them all, so every ceremony site (clear,
/// space_leads, the footer hint) checks a single state instead of a drifting
/// list of flags — and a future `q`/`"`/`m` prefix is one new variant.
#[derive(Debug, Clone, Copy)]
enum Awaiting {
    /// `g` — the g-command grammar (`g_key_for`).
    G,
    /// `r` — the replacement char.
    ReplaceChar,
    /// `f`/`F`/`t`/`T` — the find target (the operator was captured at entry).
    Find(PendingFind),
    /// `i`/`a` after an operator (or in charwise Visual) — the object key.
    ObjectScope { around: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegisterKind {
    Charwise,
    Linewise,
}

/// One register's value — content and kind live together so they cannot
/// desync (the register is internal vim state, kept separate from
/// the textarea's yank buffer and the OS clipboard).
#[derive(Debug, Clone)]
struct RegisterValue {
    text: String,
    kind: RegisterKind,
}

/// The engine-owned register file. Only the unnamed register exists today;
/// named registers (v2) add a map alongside without touching operator code.
#[derive(Debug, Default)]
struct Registers {
    unnamed: Option<RegisterValue>,
}

impl Registers {
    /// Vim rule: every yank AND every delete/change fills the unnamed
    /// register. Empty text never overwrites it (a no-op delete keeps the
    /// previous content, matching vim).
    fn fill(&mut self, text: String, kind: RegisterKind) {
        if text.is_empty() {
            return;
        }
        self.unnamed = Some(RegisterValue { text, kind });
    }

    fn read(&self) -> Option<&RegisterValue> {
        self.unnamed.as_ref()
    }
}

#[derive(Debug, Clone)]
struct Change {
    command: Command,
    inserted: Option<String>,
}

#[derive(Debug, Clone)]
struct InsertCapture {
    command: Command,
    start: (usize, usize),
}

/// What `gv` needs besides the selection's ends (the `<`/`>` marks): the
/// Visual mode, and which end the cursor was on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LastVisual {
    line: bool,
    cursor_at_start: bool,
}

/// A live Visual selection: which Visual mode, and both ends — the anchor
/// apart from the cursor, since the side the cursor was on is the side the
/// selection keeps extending from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VisualSelection {
    line: bool,
    anchor: (usize, usize),
    cursor: (usize, usize),
}

// ── VimEngine ────────────────────────────────────────────────────────────────

/// Modal vim state layered over the textarea buffer.
#[derive(Debug)]
pub struct VimEngine {
    mode: EditorMode,
    // pending-state + dot-repeat fields
    pending_count: Option<usize>,
    /// Count typed BEFORE the operator (`2` in `2d3w`); multiplied with the
    /// motion count at completion (vim: `2d3w` deletes 6 words).
    pending_op_count: Option<usize>,
    pending_operator: Option<Operator>,
    /// The one-key continuation the parser is waiting on (g-prefix, find
    /// target, replace char, object key) — mutually exclusive by type.
    awaiting: Option<Awaiting>,
    last_find: Option<(char, bool, bool)>, // (ch, till, forward) for ; and ,
    registers: Registers,
    /// The last mutating command + captured insert delta, for `.`.
    last_change: Option<Change>,
    /// While in Insert via a vim command, the text typed is accumulated here
    /// (resulting delta) so `.` can replay it.
    insert_capture: Option<InsertCapture>,
    /// Replace mode's restore stack: what each overwritten position held
    /// (`None` = the char was appended past EOL). Backspace pops it.
    replace_stack: Vec<Option<char>>,
    /// The live Visual selection as of the last key or mouse sync. The key or
    /// click that ends Visual may already have cancelled or edited the
    /// selection away, so this — not the buffer — is what Visual ended with.
    live_visual: Option<VisualSelection>,
    /// How the last Visual selection is restored by `gv`. Its ends are not
    /// here: they are the buffer's `<` and `>` marks, which follow the text.
    last_visual: Option<LastVisual>,
}

impl Default for VimEngine {
    fn default() -> Self {
        Self {
            mode: EditorMode::Normal,
            pending_count: None,
            pending_op_count: None,
            pending_operator: None,
            awaiting: None,
            last_find: None,
            registers: Registers::default(),
            last_change: None,
            insert_capture: None,
            replace_stack: Vec::new(),
            live_visual: None,
            last_visual: None,
        }
    }
}

impl VimEngine {
    pub fn mode(&self) -> &EditorMode {
        &self.mode
    }

    /// Footer label for the current mode (e.g. "NORMAL").
    pub fn mode_label(&self) -> String {
        self.mode.label().to_string()
    }

    /// Whether a Normal-mode count, operator, or one-key continuation is
    /// mid-sequence — the shared gate behind the footer hint, the Space
    /// leader, and bare Enter's smart-continue (a count or pending operator
    /// keeps its own meaning, e.g. `3d` or a future `d<CR>`, rather than
    /// having Enter guess one).
    fn nothing_pending(&self) -> bool {
        self.pending_count.is_none()
            && self.pending_op_count.is_none()
            && self.pending_operator.is_none()
            && self.awaiting.is_none()
    }

    /// The in-progress command sequence, for the footer hint (e.g. "2d", "f").
    /// Returns `None` when nothing is pending (no display needed).
    pub fn pending_hint(&self) -> Option<String> {
        // Fast path: nothing pending — skip all allocation (common idle-frame case).
        if self.nothing_pending() {
            return None;
        }
        let mut s = String::new();
        if let Some(n) = self.pending_op_count {
            s.push_str(&n.to_string());
        }
        if let Some(op) = self.pending_operator {
            s.push_str(match op {
                Operator::Delete => "d",
                Operator::Change => "c",
                Operator::Yank => "y",
                Operator::Indent => ">",
                Operator::Outdent => "<",
                Operator::Lowercase => "gu",
                Operator::Uppercase => "gU",
                Operator::ToggleCase => "g~",
            });
        }
        if let Some(n) = self.pending_count {
            s.push_str(&n.to_string());
        }
        match self.awaiting {
            Some(Awaiting::G) => s.push('g'),
            Some(Awaiting::ReplaceChar) => s.push('r'),
            Some(Awaiting::Find(pf)) => s.push(match (pf.till, pf.forward) {
                (false, true) => 'f',
                (false, false) => 'F',
                (true, true) => 't',
                (true, false) => 'T',
            }),
            Some(Awaiting::ObjectScope { around }) => s.push(if around { 'a' } else { 'i' }),
            None => {}
        }
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn reset_to_normal(&mut self) {
        self.mode = EditorMode::Normal;
        self.clear_pending();
        // A capture from an interrupted Insert (e.g. note switch mid-`cw`)
        // must not survive: execute() skips dot-recording while one is live,
        // which would silently disable `.` for every later change.
        self.insert_capture = None;
        // `gv` belongs to the note it was made in.
        self.live_visual = None;
        self.last_visual = None;
    }

    /// Reconcile mode after a host-driven selection change (mouse). A live
    /// selection means Visual; losing the selection in Visual returns to Normal.
    /// `ta` is the buffer after the change, so a mouse selection is followed
    /// for `gv` like a keyboard one.
    pub fn sync_mouse_selection(&mut self, has_selection: bool, ta: &mut RopeBuffer) {
        match (has_selection, &self.mode) {
            (true, EditorMode::Normal) => self.mode = EditorMode::Visual,
            (false, EditorMode::Visual) | (false, EditorMode::VisualLine) => {
                self.mode = EditorMode::Normal
            }
            _ => {}
        }
        self.track_visual(ta);
    }

    /// True when a bare Space should start the leader: Normal mode, nothing
    /// pending (so `d<Space>`, `f<Space>`, counts etc. still take Space as an
    /// argument/motion, not the leader).
    pub fn space_leads(&self) -> bool {
        self.mode == EditorMode::Normal && self.nothing_pending()
    }

    /// Interpret one key. In Insert mode everything except `Esc` is
    /// `PassThrough` (the host runs the existing direct textarea path).
    /// In Visual/VisualLine mode, motions extend the selection; operators
    /// act on the live selection. In Normal mode, motions move the cursor
    /// and the insert-entry keys switch to Insert mode.
    pub fn handle_key(&mut self, key: &KeyInput, ta: &mut RopeBuffer) -> VimKeyOutcome {
        let outcome = match self.mode {
            EditorMode::Insert => self.handle_insert(key, ta),
            EditorMode::Replace => self.handle_replace(key, ta),
            EditorMode::Visual | EditorMode::VisualLine => self.handle_visual(key, ta),
            _ => self.handle_normal(key, ta),
        };
        self.track_visual(ta);
        outcome
    }

    /// Follow the Visual selection for `gv`: while Visual lasts, remember the
    /// selection; once it ends, the last one remembered is what `gv` restores.
    fn track_visual(&mut self, ta: &mut RopeBuffer) {
        match self.visual_selection(ta) {
            Some(selection) => self.live_visual = Some(selection),
            None => {
                if let Some(ended) = self.live_visual.take() {
                    self.remember_visual(ended, ta);
                }
            }
        }
    }

    /// Make `sel` what `gv` restores. Its ends go into the buffer as the `<`
    /// and `>` marks (vim's names), so edits elsewhere carry them along.
    fn remember_visual(&mut self, sel: VisualSelection, ta: &mut RopeBuffer) {
        let (start, end) = if sel.anchor <= sel.cursor {
            (sel.anchor, sel.cursor)
        } else {
            (sel.cursor, sel.anchor)
        };
        // Both or neither: a half-set pair would pair a new end with an old.
        if !(ta.set_mark('<', start) && ta.set_mark('>', end)) {
            self.last_visual = None;
            return;
        }
        self.last_visual = Some(LastVisual {
            line: sel.line,
            cursor_at_start: start != end && sel.cursor == start,
        });
    }

    /// The half-open range the live Visual selection covers — what the
    /// highlight shows and what any edit of the selection must take: whole row
    /// bodies in Visual-line, and in charwise Visual the char under the cursor
    /// too (vim's selection is inclusive). `None` outside Visual.
    ///
    /// The one home of that rule, for the engine's clipboard chords and the
    /// host's own selection edits (paste, auto-surround, copy) alike.
    pub fn visual_range(&self, ta: &RopeBuffer) -> Option<((usize, usize), (usize, usize))> {
        let ((sr, sc), (er, ec)) = ta.selection_range()?;
        match self.mode {
            // The whole character under the cursor, however many chars it is.
            EditorMode::Visual => Some(((sr, sc), (er, ta.cluster_at(er, ec).1))),
            EditorMode::VisualLine => Some(((sr, 0), (er, ta.row_len(er)))),
            _ => None,
        }
    }

    /// Whether Visual covers nothing — `v`/`V` on an empty row. There is
    /// nothing there to wrap, so a pair char or an emphasis does nothing
    /// rather than type into the selection. The one home of that rule, for the
    /// engine's pair-char hand-off and the host's emphasis actions alike.
    pub fn visual_is_empty(&self, ta: &RopeBuffer) -> bool {
        self.visual_range(ta).is_some_and(|(from, to)| from == to)
    }

    /// End Visual *before* an edit that consumes the selection: the marks go
    /// down while the selection's coordinates still describe the buffer, and
    /// the edit then carries them along like the cursor. Left to
    /// `track_visual` after the key, they would be set from pre-edit
    /// coordinates in the post-edit buffer.
    ///
    /// Public for the host's own selection edits (the clipboard-image paste),
    /// which reach the buffer without passing through a key.
    pub fn conclude_visual(&mut self, ta: &mut RopeBuffer) {
        if let Some(sel) = self.live_visual.take() {
            self.remember_visual(sel, ta);
        }
    }

    /// The host left a selection on text the user keeps working on — the
    /// inner text of an auto-surround or emphasis wrap, left selected so wraps
    /// chain (`[` `[` builds a wikilink). Take it as a charwise Visual
    /// selection, the cursor on its last character, so the mode agrees with
    /// the highlight and the next wrap covers exactly that text.
    ///
    /// Adopted from Normal (the pair-char hand-off has just left Visual),
    /// Visual, or Visual-line (an emphasis applied to either); a wrap typed in
    /// Insert or Replace stays there. Nothing selected, or text that ends in a
    /// line break — which no Visual range can end on, so a chained wrap would
    /// cover less than the first and come out unbalanced — lands in Normal.
    pub fn adopt_host_selection(&mut self, ta: &mut RopeBuffer) {
        if !matches!(
            self.mode,
            EditorMode::Normal | EditorMode::Visual | EditorMode::VisualLine
        ) {
            return;
        }
        self.clear_pending();
        match ta.selection_range() {
            Some((start, end)) if start != end && end.1 > 0 => {
                let last = Self::char_before(ta, end);
                Self::select_inclusive(ta, start, last);
                self.mode = EditorMode::Visual;
            }
            _ => {
                ta.cancel_selection();
                self.mode = EditorMode::Normal;
            }
        }
        self.track_visual(ta);
    }

    /// A mouse drag from `origin` to `pos`, which covers the text between
    /// them. Select exactly that — the character *at* the far end is not part
    /// of it — as a Visual selection whose cursor is on the dragged side, so
    /// the highlight and what `d`/`y`/a wrap take agree with what was dragged
    /// over. Rebuilt from `origin` on every drag event, so it cannot drift.
    ///
    /// From Normal or Visual it gives charwise Visual. It keeps Visual-line
    /// when already in it. A drag back onto its origin selects nothing and
    /// returns to Normal. In any other mode (Insert, Replace, Command, a
    /// host's own) it returns `false` and touches nothing: in Insert and
    /// Replace the host's plain drag selection stands.
    pub fn select_dragged(
        &mut self,
        ta: &mut RopeBuffer,
        origin: (usize, usize),
        pos: (usize, usize),
    ) -> bool {
        let mode = if self.mode == EditorMode::VisualLine {
            EditorMode::VisualLine
        } else {
            EditorMode::Visual
        };
        self.select_between(ta, origin, pos, mode)
    }

    /// Select the half-open span from `anchor` to `cursor` that a multi-click
    /// or its drag picked (a word or a line), as Visual with the cursor on
    /// the `cursor` side: charwise Visual, or Visual-line when `linewise`.
    /// The span's last char is the last one Visual covers. An empty span
    /// selects nothing and returns to Normal. `false`, touching nothing, in
    /// Insert or Replace, where the host's plain selection stands.
    pub fn select_span(
        &mut self,
        ta: &mut RopeBuffer,
        anchor: (usize, usize),
        cursor: (usize, usize),
        linewise: bool,
    ) -> bool {
        let mode = if linewise {
            EditorMode::VisualLine
        } else {
            EditorMode::Visual
        };
        self.select_between(ta, anchor, cursor, mode)
    }

    /// The one mouse selection rule of [`Self::select_dragged`] and
    /// [`Self::select_span`]: the text between `anchor` and `cursor`, the
    /// char at the far end left out, as `mode` with the cursor on the
    /// `cursor` side. Visual-line covers the rows of that text. An empty
    /// span selects nothing and returns to Normal. `false`, touching
    /// nothing, in Insert or Replace.
    fn select_between(
        &mut self,
        ta: &mut RopeBuffer,
        anchor: (usize, usize),
        cursor: (usize, usize),
        mode: EditorMode,
    ) -> bool {
        if !matches!(
            self.mode,
            EditorMode::Normal | EditorMode::Visual | EditorMode::VisualLine
        ) {
            return false;
        }
        if anchor == cursor {
            ta.cancel_selection();
            ta.jump_to(cursor.0, cursor.1);
            self.mode = EditorMode::Normal;
        } else {
            let (start, end) = if anchor < cursor {
                (anchor, cursor)
            } else {
                (cursor, anchor)
            };
            let last = Self::char_before(ta, end).max(start);
            if anchor < cursor {
                Self::select_inclusive(ta, start, last);
            } else {
                Self::select_inclusive(ta, last, start);
            }
            self.mode = mode;
        }
        self.track_visual(ta);
        true
    }

    /// The last character before the half-open end `end`: the one to its
    /// left, or — at a row start — the last one on the row above (the line
    /// break between them is not a character a Visual range can hold).
    fn char_before(ta: &RopeBuffer, end: (usize, usize)) -> (usize, usize) {
        if end.1 > 0 {
            (end.0, ta.cluster_at(end.0, end.1 - 1).0)
        } else if end.0 > 0 {
            let len = ta.row_len(end.0 - 1);
            (end.0 - 1, ta.cluster_at(end.0 - 1, len.saturating_sub(1)).0)
        } else {
            end
        }
    }

    /// Select from `anchor` to `cursor`, both inclusive in vim's sense.
    fn select_inclusive(ta: &mut RopeBuffer, anchor: (usize, usize), cursor: (usize, usize)) {
        ta.cancel_selection();
        ta.jump_to(anchor.0, anchor.1);
        ta.start_selection();
        ta.jump_to(cursor.0, cursor.1);
    }

    /// The selection `gv` restores, with its ends where the text has taken
    /// them since.
    fn recall_visual(&self, ta: &RopeBuffer) -> Option<VisualSelection> {
        let last = self.last_visual?;
        let (start, end) = (ta.mark('<')?, ta.mark('>')?);
        let (anchor, cursor) = if last.cursor_at_start {
            (end, start)
        } else {
            (start, end)
        };
        Some(VisualSelection {
            line: last.line,
            anchor,
            cursor,
        })
    }

    /// The live Visual selection, or `None` outside Visual mode.
    fn visual_selection(&self, ta: &RopeBuffer) -> Option<VisualSelection> {
        let line = match self.mode {
            EditorMode::Visual => false,
            EditorMode::VisualLine => true,
            _ => return None,
        };
        let cursor = ta.cursor();
        let anchor = match ta.selection_range() {
            Some((start, end)) if cursor == start => end,
            Some((start, _)) => start,
            None => cursor,
        };
        Some(VisualSelection {
            line,
            anchor,
            cursor,
        })
    }

    /// Enter Visual with `sel` selected. Its ends come from the buffer's
    /// marks (or its live selection), which are always positions it has.
    fn restore_visual(&mut self, sel: VisualSelection, ta: &mut RopeBuffer) {
        ta.cancel_selection();
        let placed = ta.jump_to(sel.anchor.0, sel.anchor.1);
        ta.start_selection();
        let placed = ta.jump_to(sel.cursor.0, sel.cursor.1) && placed;
        debug_assert!(placed, "a mark outside the buffer: {sel:?}");
        self.mode = if sel.line {
            EditorMode::VisualLine
        } else {
            EditorMode::Visual
        };
    }

    // ── Visual + Visual-line mode handler ────────────────────────────────────

    fn handle_visual(&mut self, key: &KeyInput, ta: &mut RopeBuffer) -> VimKeyOutcome {
        // One-key continuations consume the next key first, as in Normal mode:
        // the g-command (`gv`, `gJ`), the find target (`vf,` extends through
        // the ','), and the object key after `i`/`a` (`vi(` re-aims the
        // selection at the object). Nothing below may see a key one of these
        // is waiting for.
        // A Ctrl-chord is never the awaited character (`vf` then Ctrl-C must
        // abandon the find, not search for a literal 'c'). Fall through to the
        // handling below, which routes Ctrl-C/X/V to the clipboard chords.
        let ctrl = key.mods.ctrl;
        match self.awaiting {
            Some(Awaiting::G) if !ctrl => {
                self.awaiting = None;
                if let Key::Char(c) = key.key {
                    return self.visual_g_key(c, ta);
                }
                self.clear_pending();
                return VimKeyOutcome::NoOp;
            }
            Some(Awaiting::Find(pf)) if !ctrl => {
                self.awaiting = None;
                if let Key::Char(ch) = key.key {
                    self.last_find = Some((ch, pf.till, pf.forward));
                    let cnt = self.take_count();
                    let motion = Motion::FindChar {
                        ch,
                        till: pf.till,
                        forward: pf.forward,
                    };
                    self.apply_motion(motion, cnt, ta);
                    return VimKeyOutcome::CursorOnly;
                }
                self.clear_pending();
                return VimKeyOutcome::NoOp;
            }
            Some(Awaiting::ObjectScope { around }) if !ctrl => {
                self.awaiting = None;
                if let Key::Char(ch) = key.key
                    && let Some(obj) = objects::object_for_char(ch, around)
                {
                    Self::select_object_visual(obj, ta);
                    self.clear_pending();
                    return VimKeyOutcome::CursorOnly;
                }
                self.clear_pending();
                return VimKeyOutcome::NoOp;
            }
            _ => {}
        }

        // Esc: cancel selection and return to Normal.
        if key.key == Key::Esc {
            ta.cancel_selection();
            self.mode = EditorMode::Normal;
            self.clear_pending();
            return VimKeyOutcome::CursorOnly;
        }

        // Arrow keys: extend the selection, taking a count like `hjkl`.
        let plain = key.mods == Mods::NONE || key.mods == Mods::SHIFT;
        let Key::Char(c) = key.key else {
            let motion = match key.key {
                Key::Left => Motion::Left,
                Key::Right => Motion::Right,
                Key::Up => Motion::Up,
                Key::Down => Motion::Down,
                _ => return VimKeyOutcome::NoOp,
            };
            let count = self.take_count();
            self.apply_motion(motion, count, ta);
            self.clear_pending();
            return VimKeyOutcome::CursorOnly;
        };
        // OS clipboard chords. The engine claims them so the mode and selection
        // transition happens here rather than behind its back — the host used to
        // never see these keys at all, because the filter below swallowed every
        // Ctrl-modified char.
        if key.mods.ctrl && matches!(c, 'c' | 'x' | 'v') {
            return self.clipboard_chord_visual(c, ta);
        }

        if !plain {
            return VimKeyOutcome::NoOp;
        }

        // Count accumulation.
        if self.accumulate_count(c) {
            return VimKeyOutcome::NoOp;
        }

        // Operators act on the EXISTING live selection (already started by v/V).
        // In VisualLine mode: use linewise deletion (preserves newlines correctly).
        // In Visual mode: use charwise cut on the current selection.
        let op = match c {
            'd' | 'x' => Some(Operator::Delete),
            'c' | 's' => Some(Operator::Change),
            'y' => Some(Operator::Yank),
            // vim visual case ops. `~` stays on the auto-surround
            // PassThrough path below (kimün wraps the selection instead).
            'u' => Some(Operator::Lowercase),
            'U' => Some(Operator::Uppercase),
            _ => None,
        };
        if let Some(op) = op {
            return self.operate_on_selection(SelectionOp::Operate(op), ta);
        }

        // 'p'/'P': replace the current visual selection with the register.
        if c == 'p' || c == 'P' {
            return self.operate_on_selection(SelectionOp::Put, ta);
        }

        // 'o': swap cursor and anchor (vim: move to the other end of the
        // selection so it can be extended from there).
        if c == 'o' {
            if let Some((start, end)) = ta.selection_range() {
                let cur = ta.cursor();
                let other = if cur == end { start } else { end };
                ta.cancel_selection();
                ta.jump_to(cur.0, cur.1);
                ta.start_selection();
                ta.jump_to(other.0, other.1);
            }
            self.clear_pending();
            return VimKeyOutcome::CursorOnly;
        }

        // Visual `>`/`<` — shift the selected rows; a count shifts that many
        // steps (vim `V3>`).
        if c == '>' || c == '<' {
            let op = SelectionOp::Shift {
                outdent: c == '<',
                steps: self.take_count(),
            };
            return self.operate_on_selection(op, ta);
        }

        // Pair chars: select exactly what Visual covers, set Normal and return
        // PassThrough so the host's auto-surround path wraps it — the same
        // hand-off as the Ctrl-V chord. (`g~` never gets here: the pending `g`
        // took the `~` above; nor does `<`, which outdents.)
        if matches!(c, '(' | '[' | '{' | '"' | '\'' | '`' | '*' | '_' | '~') {
            // Nothing to wrap (an empty row): stay selecting, type nothing.
            if self.visual_is_empty(ta) {
                self.clear_pending();
                return VimKeyOutcome::NoOp;
            }
            if let Some((from, to)) = self.visual_range(ta) {
                self.conclude_visual(ta);
                ta.cancel_selection();
                Self::select_range(ta, from, to, false);
            }
            self.mode = EditorMode::Normal;
            self.clear_pending();
            return VimKeyOutcome::PassThrough;
        }

        // g prefix — resolved by `visual_g_key` on the next key.
        if c == 'g' {
            self.awaiting = Some(Awaiting::G);
            return VimKeyOutcome::NoOp;
        }
        // J: join the selected lines with vim's space handling.
        if c == 'J' {
            return self.operate_on_selection(SelectionOp::Join { spaced: true }, ta);
        }

        // f/F/t/T: pend a selection-extending find.
        if let Some((till, forward)) = Self::find_spec_for(c) {
            self.awaiting = Some(Awaiting::Find(PendingFind {
                operator: None,
                till,
                forward,
            }));
            return VimKeyOutcome::NoOp;
        }

        // ; and , repeat the last find, extending the selection.
        if c == ';' || c == ',' {
            if let Some(motion) = self.repeat_find_motion(c) {
                let cnt = self.take_count();
                self.apply_motion(motion, cnt, ta);
            }
            self.clear_pending();
            return VimKeyOutcome::CursorOnly;
        }

        // i/a: text-object selection (charwise Visual only — `vi(`, `va"`).
        if (c == 'i' || c == 'a') && self.mode == EditorMode::Visual {
            self.awaiting = Some(Awaiting::ObjectScope { around: c == 'a' });
            return VimKeyOutcome::NoOp;
        }

        // Motions extend the selection. 5G extends to line 5 (count = line
        // number, matching the Normal-mode parser); the count is only
        // consumed for 'G' — every other motion keeps it as a repeat.
        if let Some(m) = Self::motion_for_char(c) {
            let m = if c == 'G' {
                match self.pending_count.take() {
                    Some(n) => Motion::GotoLine(n),
                    None => m,
                }
            } else {
                m
            };
            let count = self.take_count();
            self.apply_motion(m, count, ta);
            self.clear_pending();
            return VimKeyOutcome::CursorOnly;
        }

        self.clear_pending();
        VimKeyOutcome::NoOp
    }

    /// The key after a Visual `g`: the shared g-command grammar
    /// (`g_key_for`), dispatched against the selection. Case ops run on the
    /// selection (bare `~` belongs to auto-surround in kimün, so `g~` is the
    /// visual toggle-case key); `gJ` joins the selected lines raw.
    fn visual_g_key(&mut self, c: char, ta: &mut RopeBuffer) -> VimKeyOutcome {
        match Self::g_key_for(c) {
            Some(GKey::GotoLine) => {
                let m = match self.pending_count.take() {
                    Some(n) => Motion::GotoLine(n),
                    None => Motion::FileStart,
                };
                self.apply_motion(m, 1, ta);
                self.clear_pending();
                VimKeyOutcome::CursorOnly
            }
            Some(GKey::Motion(m)) => {
                let cnt = self.take_count();
                self.apply_motion(m, cnt, ta);
                self.clear_pending();
                VimKeyOutcome::CursorOnly
            }
            Some(GKey::CaseOp(op)) => self.operate_on_selection(SelectionOp::Operate(op), ta),
            Some(GKey::Join) => self.operate_on_selection(SelectionOp::Join { spaced: false }, ta),
            // gv in Visual swaps the live selection with the previous one.
            Some(GKey::Reselect) => {
                self.clear_pending();
                let Some(previous) = self.recall_visual(ta) else {
                    return VimKeyOutcome::NoOp;
                };
                if let Some(current) = self.visual_selection(ta) {
                    self.remember_visual(current, ta);
                }
                self.restore_visual(previous, ta);
                VimKeyOutcome::CursorOnly
            }
            None => {
                self.clear_pending();
                VimKeyOutcome::NoOp
            }
        }
    }

    /// Run a Visual operator key: measure the live selection, put the cursor
    /// on its start and hand the rest to `execute` as a `Command`. The
    /// selection is not read again after this — `apply_on_selection` rebuilds
    /// it from the extent, exactly as a later `.` does, so the first press and
    /// the replay cannot drift apart, and `.` is recorded in one place.
    fn operate_on_selection(&mut self, op: SelectionOp, ta: &mut RopeBuffer) -> VimKeyOutcome {
        self.conclude_visual(ta);
        // Nothing to put: leave Visual without a change for `.` to repeat.
        if op == SelectionOp::Put && self.registers.read().is_none() {
            ta.cancel_selection();
            self.mode = EditorMode::Normal;
            self.clear_pending();
            return VimKeyOutcome::CursorOnly;
        }
        let cursor = ta.cursor();
        let (start, end) = ta.selection_range().unwrap_or((cursor, cursor));
        let extent = if self.mode == EditorMode::VisualLine {
            Extent::Lines(end.0 - start.0 + 1)
        } else if start.0 == end.0 {
            Extent::Chars(ta.clusters_through(start.0, start.1, end.1))
        } else {
            Extent::Span {
                rows: end.0 - start.0,
                end_col: end.1,
            }
        };
        ta.cancel_selection();
        ta.jump_to(start.0, start.1);
        self.execute(Command::OnSelection(op, extent), ta)
    }

    /// Apply `op` to the region of shape `extent` that starts at the cursor,
    /// and land in Normal (Insert for a change). The one home of every Visual
    /// operator, on first press and on `.` alike.
    fn apply_on_selection(
        &mut self,
        op: SelectionOp,
        extent: Extent,
        inserted: Option<&str>,
        ta: &mut RopeBuffer,
    ) -> VimKeyOutcome {
        self.mode = EditorMode::Normal;
        let (row, col) = ta.cursor();
        let last = ta.row_count().saturating_sub(1);
        // The region: first and last row, and for charwise the inclusive end.
        let (end, linewise) = match extent {
            Extent::Lines(n) => (((row + n.max(1) - 1).min(last), 0), true),
            Extent::Chars(n) => ((row, ta.col_after_clusters(row, col, n.max(1) - 1)), false),
            Extent::Span { rows, end_col } => (((row + rows).min(last), end_col), false),
        };
        let lines = end.0 - row + 1;
        match op {
            SelectionOp::Shift { outdent, steps } => {
                ta.jump_to(row, 0);
                // One command, one undo, however many steps.
                let mutated = ta.edit(|ta| {
                    (0..steps.max(1))
                        .fold(false, |any, _| self.indent_lines(outdent, lines, ta) || any)
                });
                // Not `NoOp` when nothing moved: coming from Visual, the host
                // still has to drop the highlight.
                if mutated {
                    VimKeyOutcome::TextMutated
                } else {
                    VimKeyOutcome::CursorOnly
                }
            }
            SelectionOp::Join { spaced } => {
                ta.jump_to(row, 0);
                let count = (lines - 1).max(1);
                self.apply(&Command::JoinLines { count, spaced }, None, ta)
            }
            SelectionOp::Put => self.put_over(linewise, lines, end, ta),
            SelectionOp::Operate(op) if linewise => {
                ta.jump_to(row, 0);
                self.apply_operator_linewise(op, lines, inserted, ta);
                Self::outcome_for(op)
            }
            SelectionOp::Operate(Operator::Change) => {
                Self::select_range(ta, (row, col), end, true);
                ta.cut();
                self.fill_from_textarea(ta, RegisterKind::Charwise);
                let cmd = Command::OnSelection(op, extent);
                self.finish_insert_entry(&cmd, inserted, ta);
                VimKeyOutcome::TextMutated
            }
            SelectionOp::Operate(op) => {
                Self::select_range(ta, (row, col), end, true);
                self.apply_operator_on_selection(op, ta);
                Self::outcome_for(op)
            }
        }
    }

    /// After rows `r0..=r1` of a buffer whose last row was `last` were deleted
    /// linewise, open one empty row where they stood and put the cursor on it
    /// — for `cc` to type into and linewise Visual `p` to fill.
    ///
    /// Where that row goes depends on what the delete took with it: every row
    /// leaves one empty row already; the last rows took the newline *before*
    /// them, so a row is added after the cursor's; anything else took the
    /// newline after them, so one is added before the cursor's row.
    fn reopen_deleted_line(ta: &mut RopeBuffer, r0: usize, r1: usize, last: usize) {
        if r0 == 0 && r1 == last {
            ta.jump_to(0, 0);
        } else if r0 > 0 && r1 == last {
            ta.move_cursor(CursorMove::End);
            ta.insert_newline();
        } else {
            ta.insert_newline();
            ta.move_cursor(CursorMove::Up);
        }
    }

    /// Visual `p`/`P`: replace the region with the register. The region's text
    /// enters the register (vim's swap) while the pasted text is the register
    /// as it was before, read first — the engine owns the register, so the cut
    /// cannot clobber what is being put.
    fn put_over(
        &mut self,
        linewise: bool,
        lines: usize,
        end: (usize, usize),
        ta: &mut RopeBuffer,
    ) -> VimKeyOutcome {
        let Some(reg) = self.registers.read().cloned() else {
            return VimKeyOutcome::NoOp;
        };
        let text = reg.text;
        // Delete then insert is several history entries for one keypress; one
        // `edit()` scope makes visual `p` a single undo.
        ta.edit(|ta| {
            if linewise {
                let (r0, _) = ta.cursor();
                let last = ta.row_count().saturating_sub(1);
                let r1 = (r0 + lines - 1).min(last);
                ta.jump_to(r0, 0);
                self.apply_operator_linewise(Operator::Delete, lines, None, ta);
                Self::reopen_deleted_line(ta, r0, r1, last);
                ta.insert_str(text.strip_suffix('\n').unwrap_or(&text));
                // vim leaves the cursor on the first pasted row.
                ta.jump_to(r0, 0);
            } else {
                let start = ta.cursor();
                Self::select_range(ta, start, end, true);
                ta.cut(); // cursor lands at the deletion gap
                self.fill_from_textarea(ta, RegisterKind::Charwise);
                // vim visual-p leaves the cursor at the start of the pasted text.
                let paste_start = ta.cursor();
                ta.insert_str(&text);
                ta.jump_to(paste_start.0, paste_start.1);
            }
        });
        VimKeyOutcome::TextMutated
    }

    /// Ctrl-C / Ctrl-X / Ctrl-V in Visual or Visual-line.
    ///
    /// The text is lifted through the textarea's yank buffer — a transport only.
    /// The **unnamed register is deliberately not filled**: the OS clipboard and
    /// the register are independent channels, so a Ctrl-X must not clobber what
    /// `y` put in the register any more than `dd` may clobber the OS clipboard.
    ///
    /// All three land in Normal, because vim's Ctrl-C is Esc.
    ///
    /// **Paste does not mutate here.** It leaves the range *selected* and lets
    /// the host replace it as part of the insert, so a failed or empty clipboard
    /// read leaves the selection intact. Cutting first would destroy the user's
    /// text with nothing to put in its place, and the host's read can fail for
    /// ordinary reasons (empty clipboard, X11 hiccup).
    fn clipboard_chord_visual(&mut self, c: char, ta: &mut RopeBuffer) -> VimKeyOutcome {
        if c == 'c' {
            let text = self.copy_visual(ta).unwrap_or_default();
            return VimKeyOutcome::Host(VimHostAction::ClipboardCopy(text));
        }
        self.conclude_visual(ta);
        let linewise = self.mode == EditorMode::VisualLine;
        let Some(((sr, _), (er, _))) = ta.selection_range() else {
            self.mode = EditorMode::Normal;
            self.clear_pending();
            return VimKeyOutcome::CursorOnly;
        };
        let (from, to) = self
            .visual_range(ta)
            .expect("a selection in Visual has a visual range");

        // The text the clipboard receives, computed from the line bodies rather
        // than from whatever range the buffer edit happens to consume — the
        // linewise delete below may swallow the *preceding* newline instead of
        // the trailing one, which would be wrong to hand to another application.
        let clipboard_text = if linewise {
            let body: String = ta.joined_rows(sr, er);
            format!("{body}\n")
        } else {
            String::new() // filled from the selection below
        };

        // The range the chord acts on: what the selection covers.
        let select_content = |ta: &mut RopeBuffer| {
            ta.cancel_selection();
            Self::select_range(ta, from, to, false);
        };

        let action = match c {
            'x' => {
                let text = if linewise {
                    // Take the newline with the lines, or `dd`'s stray-blank-line
                    // bug reappears on the clipboard path.
                    Self::select_lines_for_delete(ta, sr, er);
                    ta.cut();
                    clipboard_text
                } else {
                    select_content(ta);
                    ta.cut();
                    ta.yank_text()
                };
                VimHostAction::ClipboardCut(text)
            }
            // Paste: leave the range selected and let the host's insert replace
            // it atomically. Nothing is destroyed until there is something to
            // put in its place.
            _ => {
                select_content(ta);
                VimHostAction::ClipboardPaste
            }
        };
        self.mode = EditorMode::Normal;
        self.clear_pending();
        VimKeyOutcome::Host(action)
    }

    /// Copy the live Visual selection for the OS clipboard and leave Visual —
    /// vim's Ctrl-C is Esc. `None` outside Visual.
    ///
    /// The one copy path for a Visual selection, whichever gesture asked: the
    /// Ctrl-C chord and the host's right-click both come here, so they cannot
    /// disagree about what was selected. Linewise copies whole lines, newline
    /// included (an empty line copies as `"\n"`); charwise copies the range
    /// the highlight shows. The register is not touched — the clipboard and
    /// the register are separate channels.
    pub fn copy_visual(&mut self, ta: &mut RopeBuffer) -> Option<String> {
        let (from, to) = self.visual_range(ta)?;
        self.conclude_visual(ta);
        let text = if self.mode == EditorMode::VisualLine {
            format!("{}\n", ta.joined_rows(from.0, to.0))
        } else {
            ta.text_between(from, to).unwrap_or_default()
        };
        let (start, _) = ta.selection_range().unwrap_or((from, from));
        ta.cancel_selection();
        // vim leaves the cursor at the start of a yanked range.
        ta.jump_to(start.0, start.1);
        self.mode = EditorMode::Normal;
        self.clear_pending();
        Some(text)
    }

    /// Re-aim the charwise visual selection at the text object under the
    /// cursor. The selection end is left ON the object's last char (visual
    /// selections are inclusive; the operator's inclusive `+1` restores the
    /// half-open range `object_range` computed).
    fn select_object_visual(obj: TextObject, ta: &mut RopeBuffer) {
        let Some((row, start, end)) = objects::object_range_at_cursor(ta, obj) else {
            return;
        };
        if start >= end {
            // Empty object (vi( on "()"): collapsing to one char would make
            // the operator's inclusive +1 grab the closing delimiter. No-op.
            return;
        }
        ta.cancel_selection();
        // Leave the selection end ON the object's last char (visual
        // selections are inclusive; the operator's +1 restores [start, end)).
        Self::select_range(ta, (row, start), (row, end - 1), false);
    }

    // ── Insert + Replace mode handlers ───────────────────────────────────────

    fn handle_insert(&mut self, key: &KeyInput, ta: &mut RopeBuffer) -> VimKeyOutcome {
        if key.key == Key::Esc {
            return self.exit_to_normal(ta);
        }
        VimKeyOutcome::PassThrough
    }

    /// Replace (overwrite) mode — vim `R`. Keys are handled by the engine,
    /// never passed to the host textarea path: R is raw overwrite, with no
    /// auto-surround / smart-Enter underneath.
    fn handle_replace(&mut self, key: &KeyInput, ta: &mut RopeBuffer) -> VimKeyOutcome {
        // A live selection (mouse drag) would make the textarea's delete/
        // insert calls wipe it wholesale on the next keypress — drop it.
        if ta.selection_range().is_some() {
            ta.cancel_selection();
        }
        let plain = key.mods == Mods::NONE || key.mods == Mods::SHIFT;
        match key.key {
            Key::Esc => self.exit_to_normal(ta),
            Key::Enter => {
                ta.insert_newline();
                // The newline starts a fresh replace extent.
                self.replace_stack.clear();
                VimKeyOutcome::TextMutated
            }
            Key::Backspace => {
                // vim's replace stack: Backspace restores what the position
                // held before it was overwritten; an appended char (None) is
                // simply removed. Past the extent it's a plain step back.
                if ta.cursor().1 > 0 {
                    ta.move_cursor(CursorMove::Back);
                    match self.replace_stack.pop() {
                        Some(Some(orig)) => {
                            ta.delete_next_char();
                            ta.insert_char(orig);
                            ta.move_cursor(CursorMove::Back);
                            return VimKeyOutcome::TextMutated;
                        }
                        Some(None) => {
                            ta.delete_next_char();
                            return VimKeyOutcome::TextMutated;
                        }
                        None => {}
                    }
                }
                VimKeyOutcome::CursorOnly
            }
            Key::Left | Key::Right | Key::Up | Key::Down => {
                // vim allows movement in Replace mode and resets the replace
                // extent — restart the dot capture and the restore stack.
                ta.move_cursor(match key.key {
                    Key::Left => CursorMove::Back,
                    Key::Right => CursorMove::Forward,
                    Key::Up => CursorMove::Up,
                    _ => CursorMove::Down,
                });
                let here = ta.cursor();
                if let Some(cap) = self.insert_capture.as_mut() {
                    cap.start = here;
                }
                self.replace_stack.clear();
                VimKeyOutcome::CursorOnly
            }
            Key::Char(c) if plain => {
                // Record what this position held (None = appended past EOL)
                // so Backspace can restore it.
                let (row, col) = ta.cursor();
                let orig = ta.row(row).and_then(|l| l.chars().nth(col));
                self.replace_stack.push(orig);
                Self::overwrite_char(ta, c);
                VimKeyOutcome::TextMutated
            }
            _ => VimKeyOutcome::NoOp,
        }
    }

    /// Overwrite the char under the cursor (plain insert at EOL — vim R
    /// appends once the line runs out), cursor left after the written char.
    fn overwrite_char(ta: &mut RopeBuffer, ch: char) {
        if ch == '\n' {
            ta.insert_newline();
            return;
        }
        let (row, col) = ta.cursor();
        let len = ta.row_len(row);
        if col < len {
            ta.delete_next_char();
        }
        ta.insert_char(ch);
    }

    /// Esc out of Insert/Replace mode: finalize the dot capture and step the
    /// cursor back (vim).
    fn exit_to_normal(&mut self, ta: &mut RopeBuffer) -> VimKeyOutcome {
        self.mode = EditorMode::Normal;
        self.replace_stack.clear();
        // A stray selection (mouse drag mid-Insert/Replace) must not survive
        // into Normal mode, where motions would silently extend it.
        ta.cancel_selection();
        // Compute the typed text once at Esc, slicing from the start cursor
        // recorded when Insert/Replace began to the current cursor.
        if let Some(cap) = self.insert_capture.take() {
            let end = ta.cursor();
            let inserted = Self::text_between(ta, cap.start, end);
            if !inserted.is_empty() || Self::records_when_empty(&cap.command) {
                self.last_change = Some(Change {
                    command: cap.command,
                    inserted: Some(inserted),
                });
            }
        }
        if ta.cursor().1 > 0 {
            ta.move_cursor(CursorMove::Back);
        }
        VimKeyOutcome::CursorOnly
    }

    // ── Normal mode: keys → parse → Command → execute/apply ───────

    fn handle_normal(&mut self, key: &KeyInput, ta: &mut RopeBuffer) -> VimKeyOutcome {
        match self.parse_normal(key) {
            Parsed::Pending | Parsed::Nothing => VimKeyOutcome::NoOp,
            Parsed::Cancel => {
                // Esc also cancels any stray textarea selection left live in
                // Normal mode (e.g. the auto-surround PassThrough path).
                ta.cancel_selection();
                VimKeyOutcome::CursorOnly
            }
            Parsed::Host(action) => {
                self.clear_pending();
                VimKeyOutcome::Host(action)
            }
            Parsed::Cmd(cmd) => self.execute(cmd, ta),
        }
    }

    /// Parse one Normal-mode key into a `Parsed` value. Pure pending-state
    /// accumulation — never touches the buffer.
    fn parse_normal(&mut self, key: &KeyInput) -> Parsed {
        // One-key continuations (g-prefix, find target, replace char, object
        // key) consume the next key before anything else.
        if let Some(aw) = self.awaiting.take() {
            return self.parse_awaiting(aw, key);
        }

        // Esc cancels any pending sequence (operator, counts).
        if key.key == Key::Esc {
            self.clear_pending();
            return Parsed::Cancel;
        }

        // Ctrl-r → redo (before the plain filter so it isn't stripped).
        if key.key == Key::Char('r') && key.mods.ctrl {
            return Parsed::Cmd(Command::Redo(self.take_total_count()));
        }

        // OS clipboard chords, likewise ahead of the plain filter.
        // Ctrl-C is vim's Esc: no selection can exist in Normal, so there is
        // nothing to copy and cancelling the pending sequence is the useful
        // meaning. Ctrl-V pastes at the cursor. Ctrl-X has no Normal-mode
        // meaning here (vim's decrement is not emulated) and stays unmapped.
        if key.mods.ctrl {
            match key.key {
                Key::Char('c') => {
                    self.clear_pending();
                    return Parsed::Cancel;
                }
                Key::Char('v') => {
                    self.clear_pending();
                    return Parsed::Host(VimHostAction::ClipboardPaste);
                }
                _ => {}
            }
        }

        // Bare Enter has no vim motion of its own here (real vim's `<CR>` is a
        // linewise motion we don't implement), so route it through the same
        // door `o`/`O` use: a count or pending operator keeps today's
        // behaviour (unmapped) rather than guess at a meaning for `d<CR>` or
        // `3<CR>`. `awaiting` is already spent by the `take()` above, so
        // `nothing_pending`'s check of it here is always true — kept anyway
        // so this reads as the same gate `space_leads`/`pending_hint` use,
        // not a hand-picked subset of it.
        if key.key == Key::Enter && key.mods == Mods::NONE && self.nothing_pending() {
            return Parsed::Cmd(Command::EnterInsert(InsertEntry::SmartEnter));
        }

        let plain = key.mods == Mods::NONE || key.mods == Mods::SHIFT;
        match key.key {
            Key::Char(c) if plain => self.parse_normal_char(c),
            Key::Left => Parsed::Cmd(Command::Move(Motion::Left, 1)),
            Key::Right => Parsed::Cmd(Command::Move(Motion::Right, 1)),
            Key::Up => Parsed::Cmd(Command::Move(Motion::Up, 1)),
            Key::Down => Parsed::Cmd(Command::Move(Motion::Down, 1)),
            _ => Parsed::Nothing,
        }
    }

    /// Consume the single key a continuation was waiting for. Non-char keys
    /// cancel the whole pending sequence (vim); Esc additionally clears any
    /// stray selection via the `Cancel` path.
    fn parse_awaiting(&mut self, aw: Awaiting, key: &KeyInput) -> Parsed {
        // A Ctrl-chord is never the awaited character — `r` then Ctrl-C must
        // abandon the replace, not overwrite with a literal 'c'. vim's Ctrl-C
        // is Esc, so route it the same way.
        if key.mods.ctrl {
            self.clear_pending();
            return if key.key == Key::Char('c') {
                Parsed::Cancel
            } else {
                Parsed::Nothing
            };
        }
        let Key::Char(c) = key.key else {
            self.clear_pending();
            return if key.key == Key::Esc {
                Parsed::Cancel
            } else {
                Parsed::Nothing
            };
        };
        match aw {
            Awaiting::ReplaceChar => Parsed::Cmd(Command::ReplaceChar(c)),
            Awaiting::Find(pf) => {
                self.last_find = Some((c, pf.till, pf.forward));
                let motion = Motion::FindChar {
                    ch: c,
                    till: pf.till,
                    forward: pf.forward,
                };
                match pf.operator {
                    Some(op) => {
                        Parsed::Cmd(Command::OperateMotion(op, motion, self.take_total_count()))
                    }
                    None => Parsed::Cmd(Command::Move(motion, self.take_count())),
                }
            }
            Awaiting::G => self.parse_g_key(c),
            Awaiting::ObjectScope { around } => {
                if let Some(obj) = objects::object_for_char(c, around)
                    && let Some(op) = self.pending_operator.take()
                {
                    self.clear_pending();
                    return Parsed::Cmd(Command::OperateObject(op, obj));
                }
                self.clear_pending();
                Parsed::Nothing
            }
        }
    }

    /// The key after a pending `g`, dispatched through the shared g-command
    /// grammar (`g_key_for`).
    fn parse_g_key(&mut self, c: char) -> Parsed {
        match Self::g_key_for(c) {
            Some(GKey::GotoLine) => {
                // A count is a line number (5gg → line 5), wherever it was
                // typed relative to a pending operator (d5gg / 5dgg).
                let target = self
                    .pending_count
                    .take()
                    .or_else(|| self.pending_op_count.take());
                let m = match target {
                    Some(n) => Motion::GotoLine(n),
                    None => Motion::FileStart,
                };
                match self.pending_operator.take() {
                    Some(op) => Parsed::Cmd(Command::OperateMotion(op, m, 1)),
                    None => Parsed::Cmd(Command::Move(m, 1)),
                }
            }
            Some(GKey::Motion(m)) => match self.pending_operator.take() {
                Some(op) => Parsed::Cmd(Command::OperateMotion(op, m, self.take_total_count())),
                None => Parsed::Cmd(Command::Move(m, self.take_count())),
            },
            Some(GKey::CaseOp(op)) => {
                // gugu / gUgU / g~g~: the doubled g-form runs linewise.
                if self.pending_operator == Some(op) {
                    self.pending_operator = None;
                    return Parsed::Cmd(Command::OperateLine(op, self.take_total_count()));
                }
                self.pending_operator = Some(op);
                self.pending_op_count = self.pending_count.take();
                Parsed::Pending
            }
            // Not motions: after an operator (`dgJ`, `dgv`) vim aborts both.
            Some(GKey::Join | GKey::Reselect) if self.pending_operator.is_some() => {
                self.clear_pending();
                Parsed::Nothing
            }
            Some(GKey::Join) => Parsed::Cmd(Command::JoinLines {
                count: self.take_count().max(2) - 1,
                spaced: false,
            }),
            Some(GKey::Reselect) => {
                self.clear_pending();
                Parsed::Cmd(Command::ReselectVisual)
            }
            None => {
                // Unmapped g-sequence aborts the whole pending state (vim).
                self.clear_pending();
                Parsed::Nothing
            }
        }
    }

    // ── parse_normal_char: pure Normal-mode key parser ───────────────────────

    /// Parse one plain Normal-mode char. Pure pending-state accumulation —
    /// commands come out as values; nothing here touches the buffer.
    fn parse_normal_char(&mut self, c: char) -> Parsed {
        // Count digits accumulate first.
        if self.accumulate_count(c) {
            return Parsed::Pending;
        }

        // g prefix — the next key resolves through the g-command grammar.
        if c == 'g' {
            self.awaiting = Some(Awaiting::G);
            return Parsed::Pending;
        }

        // guu / gUU / g~~: the doubled-key form runs the case op linewise.
        if let Some(op) = self.pending_operator {
            let doubles = matches!(
                (op, c),
                (Operator::Lowercase, 'u')
                    | (Operator::Uppercase, 'U')
                    | (Operator::ToggleCase, '~')
            );
            if doubles {
                self.pending_operator = None;
                return Parsed::Cmd(Command::OperateLine(op, self.take_total_count()));
            }
        }

        // Operator entry (d/c/y set pending; doubled → linewise).
        let op_for_char = match c {
            'd' => Some(Operator::Delete),
            'c' => Some(Operator::Change),
            'y' => Some(Operator::Yank),
            _ => None,
        };
        if let Some(op) = op_for_char {
            if self.pending_operator == Some(op) {
                return Parsed::Cmd(Command::OperateLine(op, self.take_total_count()));
            }
            if self.pending_operator.is_some() {
                // A different operator while one is pending aborts (vim).
                self.clear_pending();
                return Parsed::Nothing;
            }
            self.pending_operator = Some(op);
            // A count typed so far scopes to the operator; the motion gets
            // its own accumulator (vim multiplies the two).
            self.pending_op_count = self.pending_count.take();
            return Parsed::Pending;
        }
        // D / C / Y → operator to line end.
        if let Some(op) = match c {
            'D' => Some(Operator::Delete),
            'C' => Some(Operator::Change),
            'Y' => Some(Operator::Yank),
            _ => None,
        } {
            if self.pending_operator.is_some() {
                self.clear_pending();
                return Parsed::Nothing; // dD etc. abort (vim)
            }
            return Parsed::Cmd(Command::OperateToLineEnd(op));
        }

        // >>/<< indent/outdent: first key sets the pending operator; the
        // doubled key completes linewise. A motion after the first key (e.g.
        // `>j`) instead forms a range via the motion dispatch below.
        if c == '>' || c == '<' {
            let outdent = c == '<';
            if (outdent && self.pending_operator == Some(Operator::Outdent))
                || (!outdent && self.pending_operator == Some(Operator::Indent))
            {
                self.pending_operator = None;
                return Parsed::Cmd(Command::IndentLines {
                    outdent,
                    count: self.take_total_count(),
                });
            }
            if self.pending_operator.is_some() {
                self.clear_pending();
                return Parsed::Nothing; // d> etc. abort (vim)
            }
            self.pending_operator = Some(if outdent {
                Operator::Outdent
            } else {
                Operator::Indent
            });
            self.pending_op_count = self.pending_count.take();
            return Parsed::Pending;
        }

        // Paste.
        if c == 'p' || c == 'P' {
            if self.pending_operator.is_some() {
                self.clear_pending();
                return Parsed::Nothing; // dp etc. abort (vim)
            }
            return Parsed::Cmd(Command::Paste {
                after: c == 'p',
                count: self.take_count(),
            });
        }

        // f/F/t/T — await the find target (captures the operator so `df,` works).
        if let Some((till, forward)) = Self::find_spec_for(c) {
            self.awaiting = Some(Awaiting::Find(PendingFind {
                operator: self.pending_operator.take(),
                till,
                forward,
            }));
            return Parsed::Pending;
        }

        // ; and , — repeat last find (same / opposite direction); with a
        // pending operator (`d;`) forms a range like any motion.
        if c == ';' || c == ',' {
            if let Some(motion) = self.repeat_find_motion(c) {
                return match self.pending_operator.take() {
                    Some(op) => {
                        Parsed::Cmd(Command::OperateMotion(op, motion, self.take_total_count()))
                    }
                    None => Parsed::Cmd(Command::Move(motion, self.take_count())),
                };
            }
            self.clear_pending();
            return Parsed::Nothing;
        }

        // Text objects — `i`/`a` with an operator pending awaits the object
        // key (so `di`/`ci`/`yi` never enter Insert; the object char is
        // consumed by parse_awaiting, not the motion dispatch).
        if self.pending_operator.is_some() && (c == 'i' || c == 'a') {
            self.awaiting = Some(Awaiting::ObjectScope { around: c == 'a' });
            return Parsed::Pending;
        }

        // Motion dispatch (count-aware; with a pending operator, forms a range).
        if let Some(m) = Self::motion_for_char(c) {
            // 5G goes to line 5 — the count is a line number, not a repeat.
            if c == 'G' {
                let target = self
                    .pending_count
                    .take()
                    .or_else(|| self.pending_op_count.take());
                let m = match target {
                    Some(n) => Motion::GotoLine(n),
                    None => m,
                };
                return match self.pending_operator.take() {
                    Some(op) => Parsed::Cmd(Command::OperateMotion(op, m, 1)),
                    None => Parsed::Cmd(Command::Move(m, 1)),
                };
            }
            return match self.pending_operator.take() {
                Some(op) => Parsed::Cmd(Command::OperateMotion(op, m, self.take_total_count())),
                None => Parsed::Cmd(Command::Move(m, self.take_count())),
            };
        }

        // A pending operator followed by a key that forms no motion, object,
        // find, or doubled form aborts the whole sequence (vim beeps and
        // cancels) — `gUu` must not run Undo, `dx` must not delete a char.
        if self.pending_operator.is_some() {
            self.clear_pending();
            return Parsed::Nothing;
        }

        // Single-key edits, dot, visual entry, host actions, insert entry.
        // NOTE: i/a only reach here when NO operator is pending — operator +
        // i/a is the text-object path above.
        let cmd = match c {
            'x' => Command::DeleteChar {
                forward: true,
                count: self.take_count(),
            },
            'X' => Command::DeleteChar {
                forward: false,
                count: self.take_count(),
            },
            'r' => {
                self.awaiting = Some(Awaiting::ReplaceChar);
                return Parsed::Pending;
            }
            's' => Command::SubstituteChar(self.take_count()),
            'S' => Command::SubstituteLine,
            'R' => Command::EnterReplace,
            'J' => Command::JoinLines {
                count: self.take_count().max(2) - 1,
                spaced: true,
            },
            '~' => Command::ToggleCase(self.take_count()),
            'u' => Command::Undo(self.take_count()),
            '.' => Command::Repeat,
            'v' => Command::EnterVisual { line: false },
            'V' => Command::EnterVisual { line: true },
            'i' => Command::EnterInsert(InsertEntry::Here),
            'a' => Command::EnterInsert(InsertEntry::After),
            'I' => Command::EnterInsert(InsertEntry::LineStart),
            'A' => Command::EnterInsert(InsertEntry::LineEnd),
            'o' => Command::EnterInsert(InsertEntry::OpenBelow),
            'O' => Command::EnterInsert(InsertEntry::OpenAbove),
            // Host actions — `:` `/` `?` `n` `N`. `?` backward-first
            // is deferred; `/` and `?` both open the find bar for v1.
            ':' => return Parsed::Host(VimHostAction::OpenPalette),
            '/' => return Parsed::Host(VimHostAction::OpenSearch { forward: true }),
            '?' => return Parsed::Host(VimHostAction::OpenSearch { forward: false }),
            'n' => return Parsed::Host(VimHostAction::SearchNext),
            'N' => return Parsed::Host(VimHostAction::SearchPrev),
            _ => {
                self.clear_pending();
                return Parsed::Nothing;
            }
        };
        Parsed::Cmd(cmd)
    }

    /// Run a freshly-parsed command through the one mutation door, recording
    /// it for `.` when it is a repeatable change. Change-family commands
    /// defer recording to Esc (the insert capture owns it).
    fn execute(&mut self, cmd: Command, ta: &mut RopeBuffer) -> VimKeyOutcome {
        let outcome = self.apply(&cmd, None, ta);
        if outcome != VimKeyOutcome::NoOp && Self::repeatable(&cmd) && self.insert_capture.is_none()
        {
            self.record(cmd);
        }
        self.clear_pending();
        outcome
    }

    /// Whether `.` repeats this command. Motions, undo/redo, yanks, mode
    /// changes and `.` itself are not changes (vim semantics).
    fn repeatable(cmd: &Command) -> bool {
        match cmd {
            Command::Move(..)
            | Command::Undo(_)
            | Command::Redo(_)
            | Command::EnterVisual { .. }
            | Command::ReselectVisual
            | Command::Repeat => false,
            Command::OnSelection(op, _) => *op != SelectionOp::Operate(Operator::Yank),
            Command::OperateMotion(op, ..)
            | Command::OperateLine(op, _)
            | Command::OperateObject(op, _)
            | Command::OperateToLineEnd(op) => *op != Operator::Yank,
            // Exhaustive on purpose — a new Command variant must decide its
            // dot-repeat policy here, not inherit a silent default.
            Command::IndentLines { .. }
            | Command::DeleteChar { .. }
            | Command::ReplaceChar(_)
            | Command::SubstituteChar(_)
            | Command::SubstituteLine
            | Command::JoinLines { .. }
            | Command::ToggleCase(_)
            | Command::Paste { .. }
            | Command::EnterInsert(_)
            | Command::EnterReplace => true,
        }
    }

    /// Whether Esc with NOTHING typed still records the command for `.`.
    /// Plain insert entries (i/a/I/A, R) don't — an aborted insert is not a
    /// change in vim. o/O do (the opened line IS the change), and the
    /// Change family does (the cut already happened before Insert began).
    /// SmartEnter joins o/O: the continued list / split row IS the change,
    /// same as if it had typed nothing after.
    /// Exhaustive on purpose, like `repeatable` — a new command must decide.
    fn records_when_empty(cmd: &Command) -> bool {
        match cmd {
            Command::EnterInsert(
                InsertEntry::Here
                | InsertEntry::After
                | InsertEntry::LineStart
                | InsertEntry::LineEnd,
            )
            | Command::EnterReplace => false,
            Command::EnterInsert(
                InsertEntry::OpenBelow | InsertEntry::OpenAbove | InsertEntry::SmartEnter,
            )
            | Command::Move(..)
            | Command::OperateMotion(..)
            | Command::OperateLine(..)
            | Command::OperateObject(..)
            | Command::OperateToLineEnd(_)
            | Command::IndentLines { .. }
            | Command::DeleteChar { .. }
            | Command::ReplaceChar(_)
            | Command::SubstituteChar(_)
            | Command::SubstituteLine
            | Command::JoinLines { .. }
            | Command::ToggleCase(_)
            | Command::Paste { .. }
            | Command::Undo(_)
            | Command::Redo(_)
            | Command::EnterVisual { .. }
            | Command::ReselectVisual
            | Command::OnSelection(..)
            | Command::Repeat => true,
        }
    }

    /// The only door that mutates the buffer for Normal-mode commands.
    /// `inserted` is the captured Insert-mode delta when replaying a
    /// Change-family command (dot-repeat); `None` on a first press, which
    /// enters Insert mode and starts capturing instead.
    fn apply(
        &mut self,
        cmd: &Command,
        inserted: Option<&str>,
        ta: &mut RopeBuffer,
    ) -> VimKeyOutcome {
        match *cmd {
            Command::Move(m, n) => {
                self.apply_motion(m, n, ta);
                VimKeyOutcome::CursorOnly
            }
            Command::OperateMotion(op, m, n) => {
                if self.apply_operator_motion(op, m, n, inserted, ta) {
                    Self::outcome_for(op)
                } else {
                    VimKeyOutcome::NoOp
                }
            }
            Command::OperateLine(op, n) => {
                self.apply_operator_linewise(op, n, inserted, ta);
                Self::outcome_for(op)
            }
            Command::OperateObject(op, obj) => {
                if self.apply_operator_object(op, obj, inserted, ta) {
                    Self::outcome_for(op)
                } else {
                    VimKeyOutcome::NoOp
                }
            }
            Command::OperateToLineEnd(op) => {
                self.apply_operator_to_line_end(op, inserted, ta);
                Self::outcome_for(op)
            }
            Command::IndentLines { outdent, count } => {
                if self.indent_lines(outdent, count, ta) {
                    VimKeyOutcome::TextMutated
                } else {
                    VimKeyOutcome::NoOp
                }
            }
            Command::DeleteChar { forward, count } => {
                if self.delete_chars(forward, count, ta) {
                    VimKeyOutcome::TextMutated
                } else {
                    VimKeyOutcome::NoOp
                }
            }
            Command::ReplaceChar(c) => self.replace_char(c, ta),
            Command::SubstituteChar(n) => {
                // vim `s` enters Insert even on an empty line; the delete's
                // success only matters for the outcome's mutation signal.
                let deleted = self.delete_chars(true, n, ta);
                self.finish_insert_entry(cmd, inserted, ta);
                if deleted || inserted.is_some() {
                    VimKeyOutcome::TextMutated
                } else {
                    VimKeyOutcome::CursorOnly
                }
            }
            Command::SubstituteLine => {
                // Linewise register fill (vim: S puts the whole line in the
                // unnamed register, linewise), computed before the cut.
                let (row, _) = ta.cursor();
                if let Some(text) = ta.row(row).map(|l| format!("{l}\n")) {
                    self.registers.fill(text, RegisterKind::Linewise);
                }
                ta.move_cursor(CursorMove::Head);
                ta.start_selection();
                ta.move_cursor(CursorMove::End);
                ta.cut();
                self.finish_insert_entry(cmd, inserted, ta);
                VimKeyOutcome::TextMutated
            }
            Command::JoinLines { count, spaced } => {
                for _ in 0..count.max(1) {
                    Self::join_line(ta, spaced);
                }
                VimKeyOutcome::TextMutated
            }
            Command::ToggleCase(n) => {
                for _ in 0..n {
                    Self::toggle_case_at_cursor(ta);
                }
                VimKeyOutcome::TextMutated
            }
            Command::Paste { after, count } => {
                if self.paste(after, count, ta) {
                    VimKeyOutcome::TextMutated
                } else {
                    VimKeyOutcome::NoOp
                }
            }
            Command::Undo(n) => {
                // The buffer groups by extent, so a bare `u` takes the whole
                // action without the engine reporting anything back to the
                // host. A counted `3u` is still entry-wise.
                for _ in 0..n {
                    ta.undo();
                }
                VimKeyOutcome::TextMutated
            }
            Command::Redo(n) => {
                for _ in 0..n {
                    ta.redo();
                }
                VimKeyOutcome::TextMutated
            }
            Command::EnterInsert(entry) => self.apply_enter_insert(entry, cmd, inserted, ta),
            Command::EnterReplace => match inserted {
                Some(text) => {
                    for ch in text.chars() {
                        Self::overwrite_char(ta, ch);
                    }
                    self.mode = EditorMode::Normal;
                    if ta.cursor().1 > 0 {
                        ta.move_cursor(CursorMove::Back);
                    }
                    VimKeyOutcome::TextMutated
                }
                None => {
                    self.enter_insert_capture(cmd.clone(), ta);
                    self.mode = EditorMode::Replace; // the capture helper sets Insert
                    self.replace_stack.clear();
                    VimKeyOutcome::CursorOnly
                }
            },
            Command::EnterVisual { line } => {
                // Anchor at the cursor's current position — vim leaves the
                // cursor exactly where it was on `v`/`V`; the full-line
                // highlight for VisualLine is derived from the row range
                // downstream, not from jumping the cursor to Head/End here.
                ta.start_selection();
                self.mode = if line {
                    EditorMode::VisualLine
                } else {
                    EditorMode::Visual
                };
                VimKeyOutcome::CursorOnly
            }
            Command::ReselectVisual => match self.recall_visual(ta) {
                Some(sel) => {
                    self.restore_visual(sel, ta);
                    VimKeyOutcome::CursorOnly
                }
                None => VimKeyOutcome::NoOp,
            },
            Command::OnSelection(op, extent) => self.apply_on_selection(op, extent, inserted, ta),
            Command::Repeat => match self.last_change.clone() {
                Some(change) => self.apply(&change.command, change.inserted.as_deref(), ta),
                None => VimKeyOutcome::NoOp,
            },
        }
    }

    /// Shared tail of every command that ends in Insert mode: on a first
    /// press, enter Insert and start capturing the typed delta; on replay,
    /// insert the captured text directly and stay in Normal.
    fn finish_insert_entry(&mut self, cmd: &Command, inserted: Option<&str>, ta: &mut RopeBuffer) {
        match inserted {
            Some(text) => {
                ta.insert_str(text);
                self.mode = EditorMode::Normal;
            }
            None => self.enter_insert_capture(cmd.clone(), ta),
        }
    }

    fn apply_enter_insert(
        &mut self,
        entry: InsertEntry,
        cmd: &Command,
        inserted: Option<&str>,
        ta: &mut RopeBuffer,
    ) -> VimKeyOutcome {
        let opened_line = match entry {
            InsertEntry::Here => false,
            InsertEntry::After => {
                ta.move_cursor(CursorMove::Forward);
                false
            }
            InsertEntry::LineStart => {
                // vim I: insert before the FIRST NON-BLANK char, not col 0.
                Self::first_non_blank(ta);
                false
            }
            InsertEntry::LineEnd => {
                ta.move_cursor(CursorMove::End);
                false
            }
            InsertEntry::OpenBelow => {
                ta.move_cursor(CursorMove::End);
                ta.insert_newline();
                true
            }
            InsertEntry::OpenAbove => {
                ta.move_cursor(CursorMove::Head);
                ta.insert_newline();
                ta.move_cursor(CursorMove::Up);
                true
            }
            InsertEntry::SmartEnter => {
                // Dot-repeat only: anchor to this row's true end first, the
                // same way OpenBelow/LineEnd ignore wherever the cursor
                // started. `exit_to_normal`'s step-back always leaves the
                // cursor one column short of that after typing — which
                // would otherwise make `smart_enter`'s strict end-of-row
                // check decline and silently split mid-word instead of
                // continuing the list (confirmed: typing "bar" after
                // continuing "- foo" into "- bar", Esc, then bare `.` with
                // no repositioning corrupted the text into "- ba\nbarr").
                // A first press gets no such anchor — the live cursor
                // column is the whole point: it is what lets Enter split
                // mid-row instead of only ever continuing a list.
                if inserted.is_some() {
                    ta.move_cursor(CursorMove::End);
                }
                if !markdown_edits::smart_enter(ta) {
                    ta.insert_newline();
                }
                true
            }
        };
        match inserted {
            Some(text) => {
                ta.insert_str(text);
                self.mode = EditorMode::Normal;
                if ta.cursor().1 > 0 {
                    ta.move_cursor(CursorMove::Back);
                }
                VimKeyOutcome::TextMutated
            }
            None => {
                self.enter_insert_capture(cmd.clone(), ta);
                if opened_line {
                    VimKeyOutcome::TextMutated
                } else {
                    VimKeyOutcome::CursorOnly
                }
            }
        }
    }

    /// Map a Normal/Visual motion key to its Motion. Shared by normal_char and handle_visual.
    fn motion_for_char(c: char) -> Option<Motion> {
        match c {
            'h' => Some(Motion::Left),
            'l' => Some(Motion::Right),
            'k' => Some(Motion::Up),
            'j' => Some(Motion::Down),
            'w' => Some(Motion::WordForward),
            'W' => Some(Motion::WordForwardBig),
            'b' => Some(Motion::WordBack),
            'B' => Some(Motion::WordBackBig),
            'e' => Some(Motion::WordEnd),
            'E' => Some(Motion::WordEndBig),
            '0' => Some(Motion::LineStart),
            '^' => Some(Motion::FirstNonBlank),
            '$' => Some(Motion::LineEnd),
            'G' => Some(Motion::FileEnd),
            '{' => Some(Motion::ParagraphBack),
            '}' => Some(Motion::ParagraphForward),
            '%' => Some(Motion::MatchingPair),
            _ => None,
        }
    }

    /// The g-command grammar: what one key after a pending `g` means. Both
    /// the Normal parser and the Visual handler consume this single table
    /// (dispatching per mode), so a new g-command is added exactly once.
    fn g_key_for(c: char) -> Option<GKey> {
        match c {
            'g' => Some(GKey::GotoLine), // gg — file start, or line N with a count
            'e' => Some(GKey::Motion(Motion::WordEndBack { big: false })),
            'E' => Some(GKey::Motion(Motion::WordEndBack { big: true })),
            '_' => Some(GKey::Motion(Motion::LastNonBlank)),
            'u' => Some(GKey::CaseOp(Operator::Lowercase)),
            'U' => Some(GKey::CaseOp(Operator::Uppercase)),
            '~' => Some(GKey::CaseOp(Operator::ToggleCase)),
            'J' => Some(GKey::Join),
            'v' => Some(GKey::Reselect),
            _ => None,
        }
    }

    /// Map a find key to its `(till, forward)` spec. Shared by the Normal
    /// parser and the Visual handler.
    fn find_spec_for(c: char) -> Option<(bool, bool)> {
        match c {
            'f' => Some((false, true)),
            'F' => Some((false, false)),
            't' => Some((true, true)),
            'T' => Some((true, false)),
            _ => None,
        }
    }

    /// The motion `;` / `,` repeats: the last find, same or reversed
    /// direction. Shared by the Normal parser and the Visual handler.
    fn repeat_find_motion(&self, c: char) -> Option<Motion> {
        let (ch, till, fwd) = self.last_find?;
        let forward = if c == ';' { fwd } else { !fwd };
        Some(Motion::FindChar { ch, till, forward })
    }

    // ── count accumulation helpers ───────────────────────────────────────────

    fn take_count(&mut self) -> usize {
        self.pending_count.take().unwrap_or(1)
    }

    /// Operator-scoped count × motion-scoped count (vim: `2d3w` = 6 words).
    fn take_total_count(&mut self) -> usize {
        let op_n = self.pending_op_count.take().unwrap_or(1);
        op_n * self.pending_count.take().unwrap_or(1)
    }

    fn clear_pending(&mut self) {
        self.pending_count = None;
        self.pending_op_count = None;
        self.pending_operator = None;
        self.awaiting = None;
    }

    /// Returns true if `c` was consumed as a count digit.
    fn accumulate_count(&mut self, c: char) -> bool {
        if c.is_ascii_digit() {
            // bare '0' with no pending count is the LineStart motion, not a digit
            if c == '0' && self.pending_count.is_none() {
                return false;
            }
            let d = c as usize - '0' as usize;
            self.pending_count = Some(self.pending_count.unwrap_or(0) * 10 + d);
            return true;
        }
        false
    }

    // ── Motion resolution ────────────────────────────────────────────────────

    /// Where `motion` (× count) would land, as a position value — no net
    /// cursor mutation (the cursor is restored before returning).
    fn resolve_motion(&self, motion: Motion, count: usize, ta: &mut RopeBuffer) -> (usize, usize) {
        let saved = ta.cursor();
        self.apply_motion(motion, count, ta);
        let target = ta.cursor();
        ta.jump_to(saved.0, saved.1);
        target
    }

    /// Vim's motion classification: how a motion forms an operator range.
    /// (`:h exclusive` — every vim motion is exclusive, inclusive, or
    /// linewise when consumed by an operator.)
    fn kind_of(motion: Motion) -> SpanKind {
        match motion {
            Motion::Up
            | Motion::Down
            | Motion::FileStart
            | Motion::FileEnd
            | Motion::GotoLine(_) => SpanKind::Linewise,
            Motion::WordEnd
            | Motion::WordEndBig
            | Motion::WordEndBack { .. }
            | Motion::MatchingPair => SpanKind::Inclusive,
            // d$ / dg_ delete through the char they land on (vim: inclusive).
            Motion::LineEnd | Motion::LastNonBlank => SpanKind::Inclusive,
            // f/t are inclusive; F/T (backward) are exclusive.
            Motion::FindChar { forward: true, .. } => SpanKind::Inclusive,
            _ => SpanKind::Exclusive,
        }
    }

    /// Select `[start, end]` (inclusive) or `[start, end)` on the textarea.
    /// The single home of the vim-inclusive → half-open conversion: inclusive
    /// takes the whole character at `end`, however many chars it is, clamped
    /// to the row. Columns inside a character — a replayed extent can land
    /// there — are widened to its edges, so the selection never splits one.
    fn select_range(
        ta: &mut RopeBuffer,
        start: (usize, usize),
        end: (usize, usize),
        inclusive: bool,
    ) {
        let (er, ec) = end;
        let (end_start, end_end) = ta.cluster_at(er, ec);
        let end_col = if inclusive { end_end } else { end_start };
        ta.jump_to(start.0, ta.cluster_at(start.0, start.1).0);
        ta.start_selection();
        ta.jump_to(er, end_col);
    }

    fn apply_motion(&self, motion: Motion, count: usize, ta: &mut RopeBuffer) {
        // Count-finds are atomic in vim: `2fx` with one 'x' fails the WHOLE
        // motion (cursor stays put) — never "as far as possible". Handled
        // outside the per-count loop, which can't express that.
        if let Motion::FindChar { ch, till, forward } = motion {
            Self::find_char_count(ta, ch, till, forward, count);
            return;
        }
        for _ in 0..count.max(1) {
            match motion {
                Motion::Left => ta.move_cursor(CursorMove::Back),
                Motion::Right => ta.move_cursor(CursorMove::Forward),
                Motion::Up => ta.move_cursor(CursorMove::Up),
                Motion::Down => ta.move_cursor(CursorMove::Down),
                Motion::WordForward => ta.move_cursor(CursorMove::WordForward),
                Motion::WordBack => ta.move_cursor(CursorMove::WordBack),
                Motion::WordEnd => ta.move_cursor(CursorMove::WordEnd),
                Motion::WordForwardBig => ta.move_cursor(CursorMove::WordForwardBig),
                Motion::WordBackBig => ta.move_cursor(CursorMove::WordBackBig),
                Motion::WordEndBig => ta.move_cursor(CursorMove::WordEndBig),
                Motion::WordEndBack { big } => ta.move_cursor(CursorMove::WordEndBack { big }),
                Motion::LineStart => ta.move_cursor(CursorMove::Head),
                Motion::FirstNonBlank => Self::first_non_blank(ta),
                Motion::LastNonBlank => Self::last_non_blank(ta),
                Motion::LineEnd => ta.move_cursor(CursorMove::End),
                Motion::FileStart => ta.move_cursor(CursorMove::Top),
                Motion::FileEnd => ta.move_cursor(CursorMove::Bottom),
                Motion::GotoLine(n) => {
                    let last = ta.row_count().saturating_sub(1);
                    let row = n.saturating_sub(1).min(last);
                    ta.jump_to(row, 0);
                }
                Motion::ParagraphForward => ta.move_cursor(CursorMove::ParagraphForward),
                Motion::ParagraphBack => ta.move_cursor(CursorMove::ParagraphBack),
                Motion::MatchingPair => ta.move_cursor(CursorMove::MatchingPair),
                Motion::FindChar { .. } => unreachable!("handled atomically above"),
            }
        }
    }

    fn first_non_blank(ta: &mut RopeBuffer) {
        let (row, _) = ta.cursor();
        if let Some(line) = ta.row(row) {
            let n = line.chars().take_while(|c| c.is_whitespace()).count();
            ta.jump_to(row, n);
        }
    }

    /// `g_` — last non-blank char of the line (no-op on a blank line, vim).
    fn last_non_blank(ta: &mut RopeBuffer) {
        let (row, _) = ta.cursor();
        let idx = ta.row(row).and_then(|line| {
            line.chars()
                .enumerate()
                .filter(|(_, c)| !c.is_whitespace())
                .map(|(i, _)| i)
                .last()
        });
        if let Some(idx) = idx {
            ta.jump_to(row, idx);
        }
    }

    /// Move to the `count`-th occurrence of `ch` on the current line —
    /// atomically: fewer than `count` occurrences fails the whole motion and
    /// the cursor does not move (vim). `forward`: search right from col+1;
    /// otherwise left from col-1. `till`: stop one column short (t/T).
    fn find_char_count(ta: &mut RopeBuffer, ch: char, till: bool, forward: bool, count: usize) {
        let (row, col) = ta.cursor();
        let Some(line) = ta.row(row) else {
            return;
        };
        let chars: Vec<char> = line.chars().collect();
        let n = count.max(1);
        let pos = if forward {
            ((col + 1)..chars.len())
                .filter(|&i| chars[i] == ch)
                .nth(n - 1)
        } else {
            (0..col).rev().filter(|&i| chars[i] == ch).nth(n - 1)
        };
        let Some(pos) = pos else { return };
        // `t`/`T` stop one *character* short — the whole cluster beside the
        // target, not one char of it.
        let target = if till {
            if forward {
                ta.cluster_at(row, pos.saturating_sub(1)).0
            } else {
                ta.cluster_at(row, pos).1
            }
        } else {
            pos
        };
        ta.jump_to(row, target);
    }

    // ── Operator framework ───────────────────────────────────────────────────

    fn outcome_for(op: Operator) -> VimKeyOutcome {
        match op {
            Operator::Yank => VimKeyOutcome::CursorOnly, // yank doesn't change text
            _ => VimKeyOutcome::TextMutated,
        }
    }

    /// Operate over the range from the cursor through `motion` (× count).
    /// The range's shape is the motion's `SpanKind`: linewise motions (j/k,
    /// gg/G) operate on whole lines, inclusive motions (e, f/t, %, $) take
    /// the char they land on, exclusive motions stop short of it.
    /// Returns `false` when the motion failed and the whole operation was a
    /// vim no-op (nothing deleted, no Insert entry, register untouched).
    fn apply_operator_motion(
        &mut self,
        op: Operator,
        m: Motion,
        count: usize,
        inserted: Option<&str>,
        ta: &mut RopeBuffer,
    ) -> bool {
        // Vim `cw`/`cW` semantics: change + word-forward uses word-end (not
        // word-start of the next word), so the trailing space is preserved.
        // This is vim's well-known `cw = ce` behaviour. Other operators (dw, yw)
        // use the motion as-is (including the trailing space).
        let effective_motion = if op == Operator::Change {
            match m {
                Motion::WordForward => Motion::WordEnd,
                Motion::WordForwardBig => Motion::WordEndBig, // cW = cE
                other => other,
            }
        } else {
            m
        };
        let origin = ta.cursor();
        let target = self.resolve_motion(effective_motion, count, ta);
        match Self::kind_of(effective_motion) {
            SpanKind::Linewise => {
                // j/k must actually traverse `count` rows; at a buffer edge
                // the motion fails and vim no-ops the whole operation (dj on
                // the last line deletes nothing). gg/G always resolve —
                // operating on the current line is valid for them.
                if matches!(effective_motion, Motion::Up | Motion::Down)
                    && origin.0.abs_diff(target.0) < count
                {
                    return false;
                }
                let top = origin.0.min(target.0);
                let lines = origin.0.abs_diff(target.0) + 1;
                ta.jump_to(top, 0);
                self.apply_operator_linewise(op, lines, inserted, ta);
                true
            }
            kind => {
                if target == origin
                    && (kind == SpanKind::Exclusive
                        || matches!(
                            effective_motion,
                            // Inclusive motions that signal failure by not
                            // moving: failed find/pair-match, ge at buffer
                            // start, E at buffer end.
                            Motion::FindChar { .. }
                                | Motion::MatchingPair
                                | Motion::WordEndBack { .. }
                                | Motion::WordEndBig
                        ))
                {
                    // Failed motion or zero-width exclusive range: vim no-op
                    // — nothing deleted, no Insert, register kept.
                    return false;
                }
                let (start, end) = if target < origin {
                    (target, origin)
                } else {
                    (origin, target)
                };
                Self::select_range(ta, start, end, kind == SpanKind::Inclusive);
                // For Change, capture under the actual command (original
                // motion, not the cw=ce substitute) so `.` replays it right.
                if op == Operator::Change {
                    ta.cut();
                    self.fill_from_textarea(ta, RegisterKind::Charwise);
                    self.finish_insert_entry(&Command::OperateMotion(op, m, count), inserted, ta);
                } else {
                    self.apply_operator_on_selection(op, ta);
                }
                true
            }
        }
    }

    /// Select rows `r0..=r1` for a **linewise delete**, consuming one newline so
    /// no empty remnant is left behind: the trailing newline when a line
    /// follows, otherwise the preceding one (last-line case), and the whole
    /// buffer when it is all of it (which leaves the textarea's mandatory `[""]`).
    ///
    /// Shared by `dd`/`cc` and by the OS-clipboard Ctrl-X, which used to select
    /// only the line *bodies* and so left a stray blank line behind every time.
    fn select_lines_for_delete(ta: &mut RopeBuffer, r0: usize, r1: usize) {
        let last = ta.row_count().saturating_sub(1);
        if r1 < last {
            ta.jump_to(r0, 0);
            ta.start_selection();
            ta.jump_to(r1 + 1, 0);
        } else if r0 > 0 {
            let prev_end = ta.row_len(r0 - 1);
            ta.jump_to(r0 - 1, prev_end);
            ta.start_selection();
            let end = ta.row_len(r1);
            ta.jump_to(r1, end);
        } else {
            ta.jump_to(0, 0);
            ta.start_selection();
            let end = ta.row_len(r1);
            ta.jump_to(r1, end);
        }
    }

    fn apply_operator_linewise(
        &mut self,
        op: Operator,
        count: usize,
        inserted: Option<&str>,
        ta: &mut RopeBuffer,
    ) {
        let (r0, _) = ta.cursor();
        let last = ta.row_count().saturating_sub(1);
        let r1 = (r0 + count.saturating_sub(1)).min(last);

        // Register content: the line bodies plus a trailing newline (linewise).
        let body: String = ta.joined_rows(r0, r1);
        let register_text = format!("{body}\n");

        match op {
            Operator::Yank => {
                self.registers.fill(register_text, RegisterKind::Linewise);
                // cursor stays at start of first yanked line
                ta.jump_to(r0, 0);
            }
            Operator::Delete | Operator::Change => {
                Self::select_lines_for_delete(ta, r0, r1);
                ta.cut();
                // The cut selection may include a leading newline on the
                // last-line path; fill the register with the proper linewise
                // content computed above instead.
                self.registers.fill(register_text, RegisterKind::Linewise);
                if op == Operator::Change {
                    // cc: open a fresh empty line to type into, at the right spot
                    Self::reopen_deleted_line(ta, r0, r1, last);
                    self.finish_insert_entry(&Command::OperateLine(op, count), inserted, ta);
                }
            }
            Operator::Indent | Operator::Outdent => {
                // Linewise indent/outdent triggered by e.g. ">>" reaching
                // apply_operator_linewise is handled via normal_char's direct
                // indent_lines path. This arm is a safety net; it should not
                // normally be reached (>> goes through the doubled-operator path).
                let outdent = op == Operator::Outdent;
                self.indent_lines(outdent, count, ta);
            }
            Operator::Lowercase | Operator::Uppercase | Operator::ToggleCase => {
                // guu / gUU / g~~ / guj…: transform whole lines in ONE
                // cut+insert so undo reverts the command in one step, not
                // per line. Case operators never touch the register (vim).
                let transformed = (r0..=r1)
                    .filter_map(|row| ta.row(row))
                    .map(|l| Self::transform_case(&l, op))
                    .collect::<Vec<_>>()
                    .join("\n");
                let end_len = ta.row_len(r1);
                // cut + insert is two history entries; one `edit()` scope makes
                // them one **undo group**, whatever the count turns out to be.
                ta.edit(|ta| {
                    ta.jump_to(r0, 0);
                    ta.start_selection();
                    ta.jump_to(r1, end_len);
                    ta.cut();
                    ta.insert_str(&transformed);
                    ta.jump_to(r0, 0);
                });
            }
        }
    }

    fn apply_operator_to_line_end(
        &mut self,
        op: Operator,
        inserted: Option<&str>,
        ta: &mut RopeBuffer,
    ) {
        ta.start_selection();
        ta.move_cursor(CursorMove::End);
        if op == Operator::Change {
            ta.cut();
            self.fill_from_textarea(ta, RegisterKind::Charwise);
            self.finish_insert_entry(&Command::OperateToLineEnd(op), inserted, ta);
        } else {
            self.apply_operator_on_selection(op, ta);
        }
    }

    /// Indent or outdent the cursor's line by one **indent step**, then `count`
    /// lines in all. Used by `>>`, `<<`, operator-plus-motion forms like `>j`,
    /// and the visual `>`/`<`.
    ///
    /// The step, the dedent rule and the cursor rule are the buffer's
    /// (`RopeBuffer::indent_rows`), so `>>` and the plain backend's Tab move a
    /// line by the same amount and take the same thing back.
    ///
    /// Reports whether any text changed — an outdent with nothing to remove
    /// does not.
    fn indent_lines(&self, outdent: bool, count: usize, ta: &mut RopeBuffer) -> bool {
        let (row, _) = ta.cursor();
        let last = row.saturating_add(count.max(1) - 1);
        ta.indent_rows(row..=last, outdent)
    }

    /// Capture the text the textarea just cut/copied (its yank buffer) into
    /// the engine's unnamed register. The textarea yank buffer is only a
    /// transport here — the engine never reads it back at paste time.
    fn fill_from_textarea(&mut self, ta: &RopeBuffer, kind: RegisterKind) {
        self.registers.fill(ta.yank_text(), kind);
    }

    /// Charwise operator over the live selection. Change never reaches here —
    /// every Change path captures its own command before cutting (so `.`
    /// replays the right thing); linewise flows use apply_operator_linewise.
    fn apply_operator_on_selection(&mut self, op: Operator, ta: &mut RopeBuffer) {
        match op {
            Operator::Yank => {
                let start = ta.selection_range().map(|(s, _)| s);
                ta.copy();
                self.fill_from_textarea(ta, RegisterKind::Charwise);
                ta.cancel_selection();
                if let Some((r, c)) = start {
                    ta.jump_to(r, c);
                }
            }
            Operator::Delete | Operator::Change => {
                ta.cut();
                self.fill_from_textarea(ta, RegisterKind::Charwise);
            }
            Operator::Indent | Operator::Outdent => {
                // Compute the selected row range, cancel the selection, then
                // indent/outdent those rows — operator+motion (e.g. `>j`).
                // Visual `>`/`<` is `SelectionOp::Shift`, not this.
                let outdent = op == Operator::Outdent;
                let (rows, start_row) = if let Some(((sr, _), (er, _))) = ta.selection_range() {
                    (er.saturating_sub(sr) + 1, sr)
                } else {
                    let (r, _) = ta.cursor();
                    (1, r)
                };
                ta.cancel_selection();
                ta.jump_to(start_row, 0);
                self.indent_lines(outdent, rows, ta);
            }
            Operator::Lowercase | Operator::Uppercase | Operator::ToggleCase => {
                // Replace the selection with its case-transformed text and
                // leave the cursor at the start (vim). The cut only passes
                // through the textarea yank buffer — the engine register is
                // deliberately NOT filled (vim: case operators don't yank).
                let start = ta.selection_range().map(|(s, _)| s);
                // cut + insert as one **undo group**.
                ta.edit(|ta| {
                    ta.cut();
                    let transformed = Self::transform_case(&ta.yank_text(), op);
                    ta.insert_str(&transformed);
                });
                if let Some((r, c)) = start {
                    ta.jump_to(r, c);
                }
            }
        }
    }

    /// Flip one char's case. The single home of toggle-case semantics,
    /// shared by bare `~`, visual/operator `g~`, and `transform_case`.
    fn flip_case(ch: char) -> String {
        if ch.is_uppercase() {
            ch.to_lowercase().collect()
        } else {
            ch.to_uppercase().collect()
        }
    }

    fn transform_case(text: &str, op: Operator) -> String {
        match op {
            Operator::Lowercase => text.to_lowercase(),
            Operator::Uppercase => text.to_uppercase(),
            _ => text.chars().map(Self::flip_case).collect(),
        }
    }

    fn enter_insert_capture(&mut self, command: Command, ta: &RopeBuffer) {
        self.mode = EditorMode::Insert;
        self.insert_capture = Some(InsertCapture {
            command,
            start: ta.cursor(),
        });
    }

    /// The text between two `(row, col)` positions, or nothing when they are the
    /// wrong way round.
    ///
    /// Was a hand-walked row loop; the engine answers it directly, and a span is
    /// checked against the text it came from rather than assumed to be in range.
    fn text_between(ta: &RopeBuffer, start: (usize, usize), end: (usize, usize)) -> String {
        if end <= start {
            return String::new();
        }
        ta.text_between(start, end).unwrap_or_default()
    }

    // ── Dot-repeat recording ─────────────────────────────────────────────────

    /// Record a completed mutating command in `last_change` (no inserted text).
    /// Called at every mutating, non-insert completion point.
    fn record(&mut self, command: Command) {
        self.last_change = Some(Change {
            command,
            inserted: None,
        });
    }

    // ── Paste p/P ────────────────────────────────────────────────────────────

    /// Returns `false` when the register is empty (nothing pasted).
    fn paste(&mut self, after: bool, count: usize, ta: &mut RopeBuffer) -> bool {
        // Borrow, don't clone — the body only mutates `ta`, never `self`,
        // so a large register isn't copied on every p/P.
        let Some(reg) = self.registers.read() else {
            return false;
        };
        let text = &reg.text;
        match reg.kind {
            RegisterKind::Linewise => {
                let body = text.strip_suffix('\n').unwrap_or(text);
                let n = count.max(1);
                if after {
                    ta.move_cursor(CursorMove::End);
                    for _ in 0..n {
                        ta.insert_newline();
                        ta.insert_str(body);
                    }
                } else {
                    ta.move_cursor(CursorMove::Head);
                    for _ in 0..n {
                        ta.insert_str(body);
                        ta.insert_newline();
                    }
                }
            }
            RegisterKind::Charwise => {
                if after {
                    // After the whole character under the cursor, however
                    // many chars it is.
                    let (row, col) = ta.cursor();
                    ta.jump_to(row, ta.cluster_at(row, col).1);
                }
                for _ in 0..count.max(1) {
                    ta.insert_str(text);
                }
            }
        }
        true
    }

    // ── Text object helpers ──────────────────────────────────────────────────

    /// Returns `false` when no object exists at the cursor (vim no-op).
    fn apply_operator_object(
        &mut self,
        op: Operator,
        obj: TextObject,
        inserted: Option<&str>,
        ta: &mut RopeBuffer,
    ) -> bool {
        let Some((row, start, end)) = objects::object_range_at_cursor(ta, obj) else {
            return false;
        };
        Self::select_range(ta, (row, start), (row, end), false);
        if op == Operator::Change {
            ta.cut();
            self.fill_from_textarea(ta, RegisterKind::Charwise);
            self.finish_insert_entry(&Command::OperateObject(op, obj), inserted, ta);
        } else {
            self.apply_operator_on_selection(op, ta);
        }
        true
    }

    // ── Single-key edit helpers ──────────────────────────────────────────────

    /// Delete `count` chars at the cursor (`forward`: under-and-after, vim
    /// `x`; otherwise before, vim `X`), clamped to the current line — vim's
    /// x/X never join lines — filling the unnamed register with the deleted
    /// text (vim rule: every delete fills the register; `xp` swaps chars).
    /// Returns `false` when nothing was deleted (empty line, X at col 0).
    fn delete_chars(&mut self, forward: bool, count: usize, ta: &mut RopeBuffer) -> bool {
        let (row, col) = ta.cursor();
        // Borrow, don't clone: all reads of `line` finish before the first
        // mutation, so held-down x on a long line doesn't copy it each press.
        let Some(line) = ta.row(row) else {
            return false;
        };
        // `delete_next_char`/`delete_char` each remove a whole grapheme cluster,
        // so the count that bounds them has to be counted in clusters too.
        // Bounding by scalars let `3x` on a ZWJ emoji — three scalars, one
        // cluster — spend its two remaining steps past the end of the row,
        // joining the next row up and eating into it.
        use unicode_segmentation::UnicodeSegmentation;
        let split = line
            .char_indices()
            .nth(col)
            .map(|(byte, _)| byte)
            .unwrap_or(line.len());
        let (before, after) = line.split_at(split);
        let (n, deleted) = if forward {
            let n = count.min(after.graphemes(true).count());
            (n, after.graphemes(true).take(n).collect::<String>())
        } else {
            let available = before.graphemes(true).count();
            let n = count.min(available);
            (
                n,
                before
                    .graphemes(true)
                    .skip(available - n)
                    .collect::<String>(),
            )
        };
        self.registers.fill(deleted, RegisterKind::Charwise);
        for _ in 0..n {
            if forward {
                ta.delete_next_char();
            } else {
                ta.delete_char();
            }
        }
        n > 0
    }

    /// Replace the char under the cursor with `c`, stay in Normal mode.
    fn replace_char(&mut self, c: char, ta: &mut RopeBuffer) -> VimKeyOutcome {
        if ta.delete_next_char() {
            ta.insert_char(c);
            ta.move_cursor(CursorMove::Back);
            VimKeyOutcome::TextMutated
        } else {
            VimKeyOutcome::NoOp
        }
    }

    /// Join the next line onto the current one. `spaced` (vim `J`): the next
    /// line's leading whitespace is stripped and a single space separates the
    /// parts (none when the current line is empty or already ends in
    /// whitespace), cursor left on the join point. Raw (`gJ`): the newline is
    /// removed verbatim.
    fn join_line(ta: &mut RopeBuffer, spaced: bool) {
        let (row, _) = ta.cursor();
        if row + 1 >= ta.row_count() {
            return;
        }
        let current = ta.row(row).unwrap_or_default();
        let cur_empty = current.is_empty();
        let cur_ends_ws = current.chars().last().is_some_and(|c| c.is_whitespace());
        drop(current);
        ta.move_cursor(CursorMove::End);
        ta.delete_next_char(); // removes the newline
        if !spaced {
            return;
        }
        let (r, c) = ta.cursor();
        let strip = ta
            .row(r)
            .unwrap_or_default()
            .chars()
            .skip(c)
            .take_while(|ch| ch.is_whitespace())
            .count();
        for _ in 0..strip {
            ta.delete_next_char();
        }
        let rest_nonempty = ta.row_len(r) > c;
        if !cur_empty && !cur_ends_ws && rest_nonempty {
            ta.insert_char(' ');
            ta.move_cursor(CursorMove::Back);
        }
    }

    /// Toggle the case of the char under the cursor and advance one char.
    fn toggle_case_at_cursor(ta: &mut RopeBuffer) {
        use unicode_segmentation::UnicodeSegmentation;

        let (row, col) = ta.cursor();
        // `delete_next_char` removes a whole grapheme cluster, so what goes back
        // has to be the whole cluster too. Reading one scalar and re-inserting
        // one scalar destroyed everything after the first: `~` on a decomposed
        // `é` dropped the combining acute, and on a ZWJ emoji collapsed the
        // sequence to its first character.
        let cluster = ta.row(row).and_then(|line| {
            line.chars()
                .skip(col)
                .collect::<String>()
                .graphemes(true)
                .next()
                .map(str::to_owned)
        });
        let Some(cluster) = cluster else {
            return;
        };
        // Case belongs to the base character; the marks that follow ride along
        // unchanged.
        let mut flipped = String::with_capacity(cluster.len());
        let mut scalars = cluster.chars();
        if let Some(base) = scalars.next() {
            flipped.push_str(&Self::flip_case(base));
        }
        flipped.extend(scalars);
        ta.delete_next_char();
        ta.insert_str(&flipped);
    }
}

#[cfg(test)]
#[path = "vim_tests.rs"]
mod tests;
