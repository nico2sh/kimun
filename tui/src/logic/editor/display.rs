//! The editor's display state, terminal-free: the parse and layout caches,
//! the viewport, overlays, and the [`EditorFrame`] they produce.
//!
//! A front end owns one, feeds it an `EditorSnapshot` and a pane size each
//! frame ([`EditorDisplay::update_sized`]), and paints [`EditorDisplay::frame`].
//! The TUI's painter wraps it as `MarkdownEditorView`. See ADR-0049.

use crate::logic::editor::frame::{EditorFrame, FrameRow};
use crate::logic::editor::frontmatter_reveal::FrontmatterReveal;
use crate::logic::editor::markdown::runs::{
    FrontmatterFence, as_frontmatter_text, box_runs, frontmatter_fence_runs,
    frontmatter_summary_runs, mark_overlay, render_runs,
};
use crate::logic::editor::markdown::{
    ElementKind, ParsedBuffer, VisualSlice, opener_shape, reveal,
};
use crate::logic::editor::overlay::{Overlay, OverlayKind};
use crate::logic::editor::rope_buffer::RopeBuffer;
use crate::ropetext::{Column, Layout, Metrics, RowHints, Viewport, motion};
use kimun_core::note::scan::Footnotes;
use std::num::NonZeroU64;
use std::sync::Arc;

use crate::logic::editor::footnote::footnotes_from_parse;

use crate::logic::editor::markdown::StampChange;
use std::ops::Range;

#[cfg(test)]
mod oracle;
mod tables;
use tables::TableState;

/// Terminal cursor shape the editor requests while focused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Bar,
    Block,
}

/// Describes how `view.update`'s Gate 1 modified the parse caches this
/// frame. Read by Gate 2 to decide what subset of `rendered_cache` and
/// `WordWrapLayout` needs to be rebuilt.
#[derive(Debug, Clone)]
enum TextChangeKind {
    /// No text change this frame (cursor-only update). Gate 2 may keep
    /// its caches and only refresh the cursor-row entry.
    None,
    /// Gate 1 took the incremental splice path; only rows in this
    /// range had their ParsedLine entries replaced. Gate 2 should
    /// rebuild rendered_cache only for these rows + the cursor rows.
    Incremental(std::ops::Range<usize>),
    /// Full rebuild (initial parse, line-count change, cap trip,
    /// structural-marker change, post-slice verification miss). Gate 2
    /// must rebuild rendered_cache for every row.
    Full,
}

/// An **Inline image**'s embed line, as a frontend hands it to
/// [`EditorDisplay::set_image_lines`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageLine {
    /// The logical row of the embed line.
    pub row: usize,
    /// How many lines tall the image draws. Zero for an image that cannot be
    /// drawn: its one-line note takes the embed line itself.
    pub rows: usize,
}

/// Where an **Inline image** draws on screen, as
/// [`EditorDisplay::image_spots`] reports it to the frontend that paints it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageSpot {
    /// The logical row of the embed line.
    pub row: usize,
    /// The first line it takes, counted from the pane's top line: negative
    /// when it starts above the pane.
    pub top: isize,
    /// How many lines it takes: off the cursor row the embed line and its
    /// pads, on the cursor row the pads under the markdown.
    pub lines: usize,
    /// An image that cannot be drawn, off the cursor row: its one-line note
    /// takes the embed line.
    pub note: bool,
}

enum RenderedCacheRebuild {
    Full,
    Rows(Vec<usize>),
    None,
}

/// Where a note's frontmatter block sits and how wide its box is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FrontmatterBox {
    /// Buffer rows from the opening fence through the closing fence, as
    /// `kimun_core::note::scan::frontmatter_lines` reports them.
    lines: Range<usize>,
    /// Display columns of the property rows' box: the widest row, capped at
    /// the pane width.
    box_width: u16,
    /// The property keys, as written, for the folded summary row.
    keys: Vec<String>,
}

/// What a buffer row is within a frontmatter block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrontmatterRow {
    Fence(FrontmatterFence),
    Property,
}

impl FrontmatterBox {
    fn row(&self, row: usize) -> Option<FrontmatterRow> {
        if !self.lines.contains(&row) {
            None
        } else if row == self.lines.start {
            Some(FrontmatterRow::Fence(FrontmatterFence::Opening))
        } else if row + 1 == self.lines.end {
            Some(FrontmatterRow::Fence(FrontmatterFence::Closing))
        } else {
            Some(FrontmatterRow::Property)
        }
    }

    /// The block of `text`, or `None` when it has none. Reads rows only up to
    /// the first row that repeats the opening fence, so an edit in a long note
    /// costs the size of its frontmatter and no more. The fence rule itself
    /// stays in core: the rows read go to `frontmatter_lines`.
    fn locate(text: &crate::ropetext::Text) -> Option<(Range<usize>, Vec<String>)> {
        let first = text.line(0)?;
        let opening = first.trim_start_matches('\u{feff}').trim_end_matches('\r');
        if opening != "---" && opening != "+++" {
            return None;
        }
        let mut head = String::new();
        for (row, line) in text.lines().enumerate() {
            head.push_str(&line);
            head.push('\n');
            if row > 0 && line.trim_end_matches('\r') == opening {
                break;
            }
        }
        let block = kimun_core::note::scan::frontmatter_lines(&head)?;
        let keys = kimun_core::note::NoteDetails::properties_of(&head)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        Some((block.lines, keys))
    }
}

/// Where the viewport sits over the laid-out note, in visual lines: what a
/// scrollbar shows ([`EditorDisplay::scroll_extent`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrollExtent {
    /// The visual line on the viewport's first row.
    pub top: usize,
    /// The rows the viewport shows.
    pub rows: usize,
    /// The visual lines of the whole note.
    pub lines: usize,
}

#[derive(Clone)]
pub struct EditorDisplay {
    pub layout: Layout,
    /// The visible rows. Its height is the last `update`'s, so overlay
    /// derivation can bound itself to what is on screen.
    viewport: Viewport,
    /// Set by a wheel scroll that moved the view: `update` stops dragging the
    /// viewport to the cursor, so the reader can look elsewhere without the
    /// cursor moving. Cleared by [`Self::follow_cursor`], or by `update` seeing
    /// a different `last_drawn`.
    detached: bool,
    /// (revision, cursor, width) of the last `update`. Any change — an edit, a
    /// cursor jump from outside the keyboard path, a rewrap — re-attaches the
    /// viewport, since the detached top no longer means what it did.
    last_drawn: (u64, (usize, usize), u16),
    /// The text the caches below were built from.
    ///
    /// Held rather than borrowed because `render` runs without the frame's
    /// snapshot in scope. Keeping it costs nothing: a `Text` clone shares its
    /// structure, so this is the same text rather than a copy of it — which is why
    /// the twenty lines that used to copy changed rows into a `Vec<String>` are
    /// now one assignment.
    pub text_snapshot: crate::ropetext::Text,
    pub cursor_snapshot: (usize, usize),
    /// Whether the caret's row shows as raw source, as in an editor. A
    /// read-only view turns it off ([`Self::set_reveal_caret_row`]) so its
    /// text always draws styled.
    reveal_caret_row: bool,
    /// Line ranges of every fenced code block in the buffer. Text-keyed
    /// (rebuilt only when `text_revision` changes); `is_in_code_block`
    /// does a cheap point lookup against this list per row so all fenced
    /// blocks render `force_raw` regardless of where the cursor is.
    fence_ranges: Vec<Range<usize>>,
    /// The note's frontmatter block, drawn as a box. `None` when the note has
    /// no closed block. Rebuilt whenever the text changes.
    frontmatter: Option<FrontmatterBox>,
    /// What keeps the frontmatter block open: pointer, cursor, find, pin.
    fm_reveal: FrontmatterReveal,
    /// The rows the layout hides: a folded block's rows after its opening
    /// fence. `None` while the block is open or absent.
    fm_hidden: Option<Range<usize>>,
    /// Per-logical-row code-box width (display cols), or `None` when the row
    /// is not in a code block. All rows of one block share the block's
    /// widest-rendered-line width, capped at the editor width. Rebuilt in
    /// `update()` whenever text or width changes.
    code_box_width: Vec<Option<u16>>,
    /// Per-logical-row left gutter width (display cols) for the blockquote
    /// bar: `depth + 1` on blockquote rows that are NOT the cursor row, else
    /// 0. Cursor-dependent (the cursor row reveals raw `> `), so rebuilt with
    /// the same cursor-affected-row logic as `rendered_cache`.
    gutter_insets: Vec<usize>,
    /// Per-logical-row count of blank pad lines the layout reserves under the
    /// row, for a frontend to paint an inline image over. Empty (no pads
    /// anywhere) unless a frontend hands image lines in through
    /// [`Self::set_image_lines`]; the TUI never does.
    image_reserves: Vec<usize>,
    /// Per-logical-row image height in lines for an inline image's embed
    /// row, `None` on every other row. Empty unless a frontend hands lines in
    /// through [`Self::set_image_lines`]; the TUI never does. Off the cursor
    /// row an embed row draws nothing (its rendered mask hides every char)
    /// and reserves one pad line fewer than the image is tall, so the image
    /// covers the row and its pads. On the cursor row the raw markdown shows
    /// and the image takes pads below it.
    image_lines: Vec<Option<usize>>,
    /// Per-line parse cache built in `update()`. Eliminates redundant pulldown-cmark
    /// invocations across `render()`, cursor placement, and click mapping.
    /// Either a Real or Placeholder parse — see [`ParseState`].
    parse_state: ParseState,
    /// Last `text_revision` seen — gates the lines clone and parse-cache rebuild.
    /// Cursor-only moves do not bump `text_revision`, so navigating with the
    /// arrow keys reuses the parse cache instead of re-running pulldown-cmark
    /// over the whole buffer.
    last_seen_generation: u64,
    /// `text_revision`/width/cursor at which the layout was last computed.
    /// Used to skip `WordWrapLayout::compute()` when nothing affecting wrap has changed:
    /// horizontal cursor movement within the same element (or plain text) is free.
    last_layout_generation: u64,
    last_layout_width: u16,
    last_layout_cursor: (usize, usize),
    /// Visual row of the cursor, cached after layout so `render()` doesn't call
    /// `logical_to_visual` a second time.
    cursor_vrow: usize,
    /// Per-line rendered-position bitmask, cached between layout recomputes.
    /// Only the two cursor rows (old and new) are rebuilt when just the cursor row changes;
    /// all rows are rebuilt when content or width changes.
    rendered_cache: Vec<Vec<bool>>,
    /// Every **overlay** to paint this frame, from outside. The view derives
    /// task and needle overlays itself (they come from the lines it already
    /// holds, and only visible rows are worth scanning).
    overlays: Vec<Overlay>,
    /// Vault-search **needles** to emphasise, lower-cased.
    needles: Vec<String>,
    /// The **footnote** model of this display's own parse: every marker and
    /// definition the parse tagged, outside the frontmatter. Rebuilt after
    /// every parse change, so a marker far from an edit turns broken or
    /// back, and takes its new number, on the next frame with no re-parse
    /// of its row. The follow, the peek and the jumps read it too, so all
    /// of them agree with what the rows draw.
    footnotes: Arc<Footnotes>,
    /// The content revision `footnotes` describes. `None` while the parse
    /// is a placeholder: no marker is followable before the real parse.
    footnotes_revision: Option<u64>,
    /// The model of the whole note a facet chunk comes from, set from
    /// outside. A chunk shows part of a note, but its markers pair with,
    /// and number by, the whole note.
    footnote_source: Option<Arc<Footnotes>>,
    /// The next update rebuilds every mask and the layout although the
    /// text did not change: the footnote numbers changed out of band
    /// ([`Self::set_footnote_source`], [`Self::install_full_parse`]).
    full_rebuild_pending: bool,
    /// Set when the next update follows an edit that touched rows the cursor
    /// does not identify — a **replace all**, not a keystroke. Consumed by the
    /// next `update`, which then skips `compute_damage_range`'s cursor fast
    /// path: that path assumes the cursor row is the only edited row, and a
    /// bulk edit violates it silently, leaving distant rows with a stale parse.
    bulk_edit_pending: bool,
    /// Diagnostic: true when the most recent Gate 1 invocation used the
    /// incremental splice path, false when it took the full-parse fallback.
    /// Read by tests; not part of the production observable surface.
    last_parse_was_incremental: bool,
    /// Diagnostic: which widener tier (`Strict` / `Heuristic`)
    /// produced the most recent successful incremental
    /// splice. `None` when no incremental splice has happened yet
    /// (first parse or full-rebuild fallbacks). Read by unit tests
    /// asserting the chosen widener path.
    last_splice_path: Option<SplicePath>,
    /// Tracks how Gate 1 changed (or did not change) the parse caches.
    /// Gate 2 reads this to decide the scope of rendered_cache rebuild.
    last_text_change: TextChangeKind,
    /// The cell a run of ↑/↓ is aiming at.
    ///
    /// Vim calls it `curswant`: without it, passing through a short drawn line
    /// clamps the column and the next press continues from there, so a column is
    /// lost permanently rather than borrowed. Cleared by any other cursor move —
    /// the component says when, because only it sees the other keys.
    visual_goal: Option<usize>,
    /// Rows the last edits changed, as the **rope buffer** reported them.
    ///
    /// Consumed by the next `update`, which then has no reason to compare the
    /// buffer against a copy of its previous self. `None` means nobody told us —
    /// the **nvim** backend hands over lines rather than changes, and whole-buffer
    /// replacements report nothing — and the diff is the fallback for exactly
    /// those.
    reported_damage: Option<std::ops::Range<usize>>,
    /// Set when Gate 2 installed a cheap `Layout::unwrapped` stub instead of
    /// blocking on `Layout::compute`, mirroring `ParseState::Placeholder`.
    /// While this is `Some`, every content-changing edit re-stubs and
    /// re-arms for the new generation rather than relaying just the edited
    /// rows — the same discipline Gate 1 applies via `is_placeholder()`, so
    /// a run of edits can never leave the untouched rows of a large buffer
    /// permanently unwrapped because one of them happened to parse
    /// incrementally. Cleared by `install_full_layout`.
    layout_pending: Option<PendingLayout>,
    /// The tables of the note and how each draws ([`TableState`]).
    tables: TableState,
}

/// A `Layout::unwrapped` stub awaiting a background `Layout::compute`, the
/// layout-side twin of `ParseState::Placeholder`. `generation` is the
/// `content_revision` the stub was installed for; `spawned` flips true once
/// `take_pending_full_layout` has handed the job out, so it is claimed
/// exactly once per stub.
#[derive(Debug, Clone)]
struct PendingLayout {
    generation: u64,
    spawned: bool,
    /// The rows of the table revealed when the job was handed out: the
    /// job laid that table out with the hints of that moment.
    revealed: Option<Range<usize>>,
}

/// Everything a background task needs to compute the real `Layout` for a
/// stubbed generation, fully owned so it can move into `tokio::spawn`.
/// `RowHints` borrows, so it is rebuilt from `rendered_cache`/`gutter_insets`
/// *inside* the task rather than carried across the boundary itself.
pub struct PendingLayoutJob {
    pub generation: u64,
    pub text: crate::ropetext::Text,
    pub width: usize,
    pub rendered_cache: Vec<Vec<bool>>,
    pub gutter_insets: Vec<usize>,
    /// The pad lines reserved per row, as of capture.
    pub image_reserves: Vec<usize>,
    /// The rows a folded frontmatter block hides, as of capture.
    pub hidden: Option<Range<usize>>,
    /// The rows that draw as a grid and do not wrap, as of capture.
    pub no_wrap: Vec<bool>,
}

/// True when `KIMUN_VIEW_VERIFY_INCREMENTAL=1` is set. Reads the
/// env var once per process and caches. Gates the debug-only
/// full-kinds assertion in Gate 1 that compares every incremental
/// splice against a fresh whole-buffer parse. (The per-splice
/// undamaged-row verify on the heuristic path runs in release
/// unconditionally — see `try_incremental_parse`.)
///
/// `cfg`-gated to match its only caller: without this, the release and bench
/// profiles compile the function with the assertion it exists for gated out,
/// and warn it is dead.
#[cfg(debug_assertions)]
fn verify_incremental_enabled() -> bool {
    use std::sync::OnceLock;
    static VERIFY: OnceLock<bool> = OnceLock::new();
    *VERIFY.get_or_init(|| {
        std::env::var("KIMUN_VIEW_VERIFY_INCREMENTAL")
            .map(|v| !v.is_empty() && v != "0")
            .unwrap_or(false)
    })
}

/// Which widener produced the splice for the most recent successful
/// incremental parse. Test telemetry — read by `last_splice_path`
/// in unit tests to assert the chosen path. Mirror of the widener's
/// own `SuccessPath` but kept separate since callers shouldn't depend
/// on widener internals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplicePath {
    /// Strict reset-boundary widener (`reset_boundaries`) succeeded.
    Strict,
    /// `widen_to_safe` heuristic succeeded after the strict
    /// reset-boundary widener returned `FullRebuild`.
    Heuristic,
}

/// The editor's per-buffer parse cache: either a fully-styled **Real
/// parse** or an unstyled **Placeholder parse** awaiting a background
/// full parse (see `CONTEXT.md`). Modelling the distinction as a type
/// makes the wrong-splice hazard unrepresentable: splicing is only
/// reachable through [`ParseState::splice_real`], whose `Placeholder`
/// arm is unreachable because Gate 1 declines the incremental path for
/// placeholders. The placeholder's all-`Plain` line kinds would
/// otherwise defeat the structural guards and accept a wrong splice.
#[derive(Clone)]
enum ParseState {
    Real(ParsedBuffer),
    /// `generation` is the `content_revision` the placeholder was
    /// installed for — handed to the owning component so it knows which
    /// buffer to parse on the background task. `spawned` flips true once
    /// that task has been requested, so `take_pending_full_parse` hands
    /// the generation out exactly once.
    Placeholder {
        buf: ParsedBuffer,
        generation: u64,
        spawned: bool,
    },
}

impl ParseState {
    /// State-agnostic buffer access. Render and Gate 2 read the buffer
    /// in both states — the placeholder has valid row counts, so the
    /// downstream path stays in-bounds; only the markdown styling is
    /// missing while it is a placeholder.
    fn buf(&self) -> &ParsedBuffer {
        match self {
            Self::Real(b) | Self::Placeholder { buf: b, .. } => b,
        }
    }

    fn is_placeholder(&self) -> bool {
        matches!(self, Self::Placeholder { .. })
    }

    /// Mutable buffer access, for the footnote stamps. A stamp never
    /// changes what a parse compares, so it is safe in both states.
    fn buf_mut(&mut self) -> &mut ParsedBuffer {
        match self {
            Self::Real(b) | Self::Placeholder { buf: b, .. } => b,
        }
    }

    /// Splice an incremental slice into a Real parse. Called only after
    /// the `is_placeholder()` gate in Gate 1 has declined the
    /// incremental path for placeholders, so the `Placeholder` arm is
    /// unreachable.
    fn splice_real(&mut self, range: std::ops::Range<usize>, slice: ParsedBuffer) {
        match self {
            Self::Real(b) => b.splice(range, slice),
            Self::Placeholder { .. } => {
                debug_assert!(false, "splice on placeholder parse");
            }
        }
    }
}

impl EditorDisplay {
    pub fn new() -> Self {
        Self {
            layout: Layout::compute(&crate::ropetext::Text::new(), 0, Metrics::default(), &[]),
            viewport: Viewport::default(),
            detached: false,
            last_drawn: (0, (0, 0), 0),
            text_snapshot: crate::ropetext::Text::new(),
            cursor_snapshot: (0, 0),
            reveal_caret_row: true,
            fence_ranges: Vec::new(),
            frontmatter: None,
            fm_reveal: FrontmatterReveal::default(),
            fm_hidden: None,
            code_box_width: Vec::new(),
            gutter_insets: Vec::new(),
            image_reserves: Vec::new(),
            image_lines: Vec::new(),
            // Empty buffer, spliceable — preserves the previous
            // `placeholder_active: false` initial state.
            parse_state: ParseState::Real(ParsedBuffer::placeholder(&crate::ropetext::Text::new())),
            last_seen_generation: u64::MAX, // force rebuild on first update
            last_layout_generation: u64::MAX,
            last_layout_width: 0,
            last_layout_cursor: (usize::MAX, usize::MAX),
            cursor_vrow: 0,
            rendered_cache: Vec::new(),
            overlays: Vec::new(),
            needles: Vec::new(),
            footnotes: Arc::default(),
            footnotes_revision: None,
            footnote_source: None,
            full_rebuild_pending: false,
            bulk_edit_pending: false,
            last_parse_was_incremental: false,
            last_splice_path: None,
            last_text_change: TextChangeKind::Full, // first update is a full rebuild
            visual_goal: None,
            reported_damage: None,
            layout_pending: None,
            tables: TableState::default(),
        }
    }

    /// Threshold above which a fallback to full parse runs
    /// asynchronously instead of blocking the typing thread. On
    /// buffers below this size the full parse is fast enough
    /// (<2ms for a paragraph-only 1000-line buffer per bench) that
    /// blocking is preferable to the one-frame-of-unstyled-text
    /// the async path imposes.
    const LARGE_BUFFER_THRESHOLD: usize = 1000;

    /// Returns `Some(generation)` if Gate 1 just installed a
    /// placeholder `ParsedBuffer` and the owning component should
    /// spawn a background full parse for this generation. Consumes
    /// the flag so the owner does not spawn twice; the owner is
    /// responsible for calling `install_full_parse` when the task
    /// completes.
    /// Whether the most recent Gate 1 invocation took the incremental
    /// splice path. Read-only diagnostic for the incremental-parse
    /// property tests (`tui/tests/incremental_property.rs`); not part
    /// of the production render path.
    pub fn last_parse_was_incremental(&self) -> bool {
        self.last_parse_was_incremental
    }

    pub fn take_pending_full_parse(&mut self) -> Option<u64> {
        if let ParseState::Placeholder {
            generation,
            spawned,
            ..
        } = &mut self.parse_state
            && !*spawned
        {
            *spawned = true;
            return Some(*generation);
        }
        None
    }

    /// Install the result of a background full parse. No-op when
    /// the editor has advanced past `generation` — that result is
    /// stale and a fresh spawn is already in flight. Invalidates the
    /// layout + rendered_cache so the next `update()` rebuilds Gate
    /// 2 against the fresh `ParsedBuffer`.
    pub fn install_full_parse(&mut self, generation: u64, buf: ParsedBuffer) {
        if generation != self.last_seen_generation {
            return; // stale
        }
        self.parse_state = ParseState::Real(buf);
        self.fence_ranges = crate::logic::editor::parse_incremental::fence_ranges_from_kinds(
            &self.parse_state.buf().kinds,
        );
        let text = std::mem::take(&mut self.text_snapshot);
        self.rebuild_footnotes(&text, generation, None);
        self.tables.rebuild(self.parse_state.buf(), &text);
        self.text_snapshot = text;
        // Force Gate 2 full rebuild on the next update: the
        // placeholder's all-Plain kinds produced different fence
        // ranges and rendered masks than the real parse will. That
        // update has the same generation, so it would take no text
        // change: the pending flag carries the rebuild through.
        self.full_rebuild_pending = true;
        self.last_layout_generation = u64::MAX;
    }

    /// Returns `Some(job)` if Gate 2 just installed a `Layout::unwrapped`
    /// stub and the owning component should spawn a background
    /// `Layout::compute` for it. Consumes the flag so the owner does not
    /// spawn twice; the owner is responsible for calling
    /// `install_full_layout` when the task completes.
    pub fn take_pending_full_layout(&mut self) -> Option<PendingLayoutJob> {
        let pending = self.layout_pending.as_mut()?;
        if pending.spawned {
            return None;
        }
        pending.spawned = true;
        pending.revealed = self.tables.revealed_rows();
        Some(PendingLayoutJob {
            generation: pending.generation,
            text: self.text_snapshot.clone(),
            width: self.last_layout_width as usize,
            rendered_cache: self.rendered_cache.clone(),
            gutter_insets: self.gutter_insets.clone(),
            image_reserves: self.image_reserves.clone(),
            hidden: self.fm_hidden.clone(),
            no_wrap: self.tables.no_wrap().to_vec(),
        })
    }

    /// Install the result of a background `Layout::compute`. No-op when the
    /// editor has advanced past `generation` (a fresh spawn is already in
    /// flight — mirrors `install_full_parse`'s staleness gate) or when the
    /// pane was resized since the job was captured (`layout.width()` no
    /// longer matches `last_layout_width` — a generation match alone
    /// cannot catch this, since a resize with no content change never
    /// bumps `content_revision`).
    pub fn install_full_layout(&mut self, generation: u64, layout: Layout) {
        if generation != self.last_seen_generation
            || layout.width() != self.last_layout_width as usize
        {
            return; // stale
        }
        self.layout = layout;
        let captured = self.layout_pending.take().and_then(|p| p.revealed);
        // The job was laid out with the block as it stood at capture; the
        // reader may have opened or folded it since.
        let text = self.text_snapshot.clone();
        self.relayout_frontmatter(&text);
        // Likewise the pads: the reserves may have changed since capture.
        self.relayout_reserved_rows(&text, &[]);
        // And the tables: one may have revealed or hidden since capture.
        self.relayout_revealed_tables(&text, captured);
        // The wrapped layout numbers visual rows differently from the stub, so
        // a detached top would now point somewhere else in the note.
        self.detached = false;
        self.last_layout_generation = generation;
    }

    /// Full (non-incremental) layout rebuild: synchronous on a small
    /// buffer, deferred to a background task on a large one — the
    /// layout-side twin of Gate 1's placeholder-parse fallback. Called
    /// from every Gate 2 branch that would otherwise call
    /// `Layout::compute` unconditionally.
    fn full_layout_rebuild(
        &mut self,
        text: &crate::ropetext::Text,
        width: u16,
        row_count: usize,
        generation: u64,
    ) {
        if row_count >= Self::LARGE_BUFFER_THRESHOLD {
            self.layout = Layout::unwrapped(text);
            self.layout_pending = Some(PendingLayout {
                generation,
                spawned: false,
                revealed: None,
            });
        } else {
            let hints = row_hints(
                &self.rendered_cache,
                &self.gutter_insets,
                &self.image_reserves,
                self.fm_hidden.as_ref(),
                self.tables.no_wrap(),
            );
            self.layout = Layout::compute(text, width as usize, Metrics::default(), &hints);
            self.layout_pending = None;
        }
    }

    /// Hand the view this frame's **overlays**, in logical coordinates. Must be
    /// called *after* `update`, which clears them.
    ///
    /// The view appends the two kinds it derives itself — task decorations and
    /// **needle** emphasis. Those come from the lines it already holds, and it
    /// is the only thing that knows which rows are visible, so scanning them
    /// anywhere else would mean shipping the viewport outward.
    pub fn set_overlays(&mut self, overlays: Vec<Overlay>) {
        self.overlays = overlays;
        self.derive_content_overlays();
    }

    /// Derive task and needle overlays for the visible rows only.
    ///
    /// This replaces a post-pass over drawn terminal cells, which reconstructed
    /// row text with a byte→column map purely because it ran after render. That
    /// put it in a different coordinate space from everything else, and cost a
    /// defect: a find pattern targeting concealed markdown counted and stepped
    /// to matches it could never paint.
    fn derive_content_overlays(&mut self) {
        let scroll = self.viewport.top();
        let height = self.viewport.height();
        let rows: Vec<usize> = self
            .layout
            .visual_lines()
            .iter()
            .skip(scroll)
            .take(height)
            .map(|vl| vl.logical_row)
            .collect();
        let mut seen = usize::MAX;
        for row in rows {
            if row == seen {
                continue; // wrapped continuation of a row already handled
            }
            seen = row;
            let Some(line) = self.text_snapshot.line(row) else {
                continue;
            };
            // Task checkboxes: optional indent, then `- [ ] ` / `- [x] `.
            let indent = line.len() - line.trim_start().len();
            let after = &line[indent..];
            let done = after.starts_with("- [x] ") || after.starts_with("- [X] ");
            if done || after.starts_with("- [ ] ") {
                let box_start = line[..indent].chars().count() + 2;
                self.overlays.push(Overlay::new(
                    row,
                    box_start,
                    box_start + 3,
                    OverlayKind::TaskBox,
                ));
                if done {
                    self.overlays.push(Overlay::new(
                        row,
                        box_start + 3,
                        line.chars().count(),
                        OverlayKind::TaskDone,
                    ));
                }
            }
            // Needle emphasis, over the logical line rather than drawn cells.
            let line = line.as_ref();
            for (s, e) in crate::logic::text_match::match_ranges(line, &self.needles) {
                let start = line[..s].chars().count();
                let end = start + line[s..e].chars().count();
                self.overlays
                    .push(Overlay::new(row, start, end, OverlayKind::Needle));
            }
            // Follow targets: the whole link element, so emphasis inside a
            // link label (`[**a**](u)`, whose innermost role is Bold) is
            // still the link. Skipped for the element under the caret and
            // for a row revealed in full, which draw raw source. A
            // frontmatter row is force-raw too, so a `[^x]` in a property
            // is plain text (spec rule 7).
            if self.is_force_raw(row) {
                continue;
            }
            let Some(parsed) = self.parse_state.buf().lines.get(row) else {
                continue;
            };
            let caret = (self.cursor_snapshot.0 == row).then_some(self.cursor_snapshot.1);
            if reveal::row_reveals_whole(line, parsed, caret, false) {
                continue;
            }
            for e in &parsed.elements {
                let target = matches!(
                    e.kind,
                    ElementKind::Link
                        | ElementKind::WikiLink
                        | ElementKind::Image
                        | ElementKind::Label
                        | ElementKind::FootnoteMarker
                        | ElementKind::FootnoteDefinition
                );
                let edited = caret.is_some_and(|c| e.start_char <= c && c < e.end_char);
                if !target || edited || e.start_char >= e.end_char {
                    continue;
                }
                self.overlays.push(Overlay::new(
                    row,
                    e.start_char,
                    e.end_char,
                    OverlayKind::FollowTarget,
                ));
                let broken = e.kind == ElementKind::FootnoteMarker
                    && parsed
                        .footnote_spans()
                        .iter()
                        .find(|(span, definition)| !definition && span.start == e.start_char)
                        .is_some_and(|(span, _)| !self.footnote_defined(&span.key));
                if broken {
                    self.overlays.push(Overlay::new(
                        row,
                        e.start_char,
                        e.end_char,
                        OverlayKind::BrokenFootnote,
                    ));
                }
            }
        }
    }

    /// Whether a **footnote** marker with label key `key` has a definition.
    /// True while the parse is a placeholder, so no marker turns red before
    /// the real parse lands.
    fn footnote_defined(&self, key: &str) -> bool {
        match &self.footnote_source {
            Some(source) => source.is_defined(key),
            None => self.parse_state.is_placeholder() || self.footnotes.is_defined(key),
        }
    }

    /// The number a **footnote** marker with label key `key` draws, if any.
    #[cfg(test)]
    fn footnote_number(&self, key: &str) -> Option<usize> {
        self.footnote_facts().number(key)
    }

    /// The footnote model of this display's own parse, if that parse
    /// describes the text of `revision`. `None` while the parse is a
    /// placeholder, and after an edit until `update` runs for it: a follow
    /// then finds no footnote, and never one of the old text.
    pub fn footnotes(&self, revision: NonZeroU64) -> Option<Arc<Footnotes>> {
        (self.footnotes_revision == Some(revision.get())).then(|| Arc::clone(&self.footnotes))
    }

    /// The model of the whole note set with [`Self::set_footnote_source`],
    /// if any.
    pub fn footnote_source(&self) -> Option<&Arc<Footnotes>> {
        self.footnote_source.as_ref()
    }

    /// The model that numbers and definedness come from, if this
    /// display's own model describes the text of `revision`: the source
    /// when one is set, else the own model. `None` while the own model is
    /// stale or the parse is a placeholder, with a source set or not.
    pub fn footnote_facts_at(&self, revision: NonZeroU64) -> Option<&Footnotes> {
        (self.footnotes_revision == Some(revision.get())).then(|| self.footnote_facts())
    }

    /// The model that numbers and definedness come from, unchecked: the
    /// rows draw from it. A reader from outside goes through
    /// [`Self::footnote_facts_at`].
    fn footnote_facts(&self) -> &Footnotes {
        self.footnote_source.as_deref().unwrap_or(&self.footnotes)
    }

    /// Number and pair the markers by `source`, the model of the whole note
    /// a facet chunk comes from, or by this display's own model with
    /// `None`. Sticky across frames. Returns whether the source changed:
    /// false for the same model or an equal one. When a row's number
    /// changes width, the next update rebuilds every mask and the layout.
    pub fn set_footnote_source(&mut self, source: Option<Arc<Footnotes>>) -> bool {
        let same = match (&self.footnote_source, &source) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new) || old == new,
            _ => false,
        };
        if same {
            return false;
        }
        self.footnote_source = source;
        let text = std::mem::take(&mut self.text_snapshot);
        let changed = self.stamp_footnote_numbers(&text, None);
        self.text_snapshot = text;
        if changed {
            self.full_rebuild_pending = true;
            self.last_layout_generation = u64::MAX;
        }
        true
    }

    /// Rebuild the own model from the parse of `text`, the text of content
    /// revision `generation`, then stamp the numbers on the rows. `parsed`
    /// holds the rows this update parsed again, and `None` means no range:
    /// every row counts as outside it. Returns whether a row outside
    /// `parsed` changed its slots: its mask and wrap must then rebuild too.
    fn rebuild_footnotes(
        &mut self,
        text: &crate::ropetext::Text,
        generation: u64,
        parsed: Option<&std::ops::Range<usize>>,
    ) -> bool {
        if self.parse_state.is_placeholder() {
            self.footnotes = Arc::default();
            self.footnotes_revision = None;
            return false;
        }
        let frontmatter = self.frontmatter.as_ref().map(|f| f.lines.clone());
        self.footnotes = Arc::new(footnotes_from_parse(
            self.parse_state.buf(),
            frontmatter,
            |row| text.line(row).map(std::borrow::Cow::into_owned),
        ));
        self.footnotes_revision = Some(generation);
        self.stamp_footnote_numbers(text, parsed)
    }

    /// Stamp each row's footnote spans with the numbers of
    /// [`Self::footnote_facts`], and clear the stamp of a row that has none
    /// now. While the parse is a placeholder, no row is stamped. Returns
    /// whether a row outside `parsed` (`None`: every row counts as outside)
    /// changed its slots. A change of digits alone draws again and needs no
    /// rebuild.
    fn stamp_footnote_numbers(
        &mut self,
        text: &crate::ropetext::Text,
        parsed: Option<&std::ops::Range<usize>>,
    ) -> bool {
        if self.parse_state.is_placeholder() {
            return false;
        }
        let facts = self
            .footnote_source
            .clone()
            .unwrap_or_else(|| Arc::clone(&self.footnotes));
        let numbers = &facts.index().numbers;
        let frontmatter = self.frontmatter.as_ref().map(|f| f.lines.clone());
        let mut pairs_of: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();
        for (row, line) in self.parse_state.buf().lines.iter().enumerate() {
            let spans = line.footnote_spans();
            if spans.is_empty() || frontmatter.as_ref().is_some_and(|f| f.contains(&row)) {
                // A row stamped before that holds no footnote now: clear it.
                if !line.footnote_numbers().is_empty() {
                    pairs_of.push((row, Vec::new()));
                }
                continue;
            }
            // The parse folded each key, so it reads the numbers as is.
            let pairs = spans
                .iter()
                .filter_map(|(span, _)| numbers.get(&span.key).map(|n| (span.start, *n)))
                .collect();
            pairs_of.push((row, pairs));
        }
        let mut far_change = false;
        for (row, pairs) in pairs_of {
            let Some(line_text) = text.line(row) else {
                continue;
            };
            let Some(line) = self.parse_state.buf_mut().lines.get_mut(row) else {
                continue;
            };
            // A digit change that keeps the cells only draws again: the
            // frame reads the digits from the stamp each time.
            let change = line.set_footnote_numbers(&line_text, &pairs);
            if change == StampChange::Slots && !parsed.is_some_and(|range| range.contains(&row)) {
                far_change = true;
            }
        }
        far_change
    }

    /// Vault-search **needles** to emphasise. Sticky across frames, unlike
    /// overlays: they come from the query that opened the note.
    pub fn set_needles(&mut self, needles: Vec<String>) {
        self.needles = needles;
    }

    /// Reserve blank pad lines under rows, as `(logical row, pad count)`, for a
    /// frontend to paint an inline image over. Rows not named reserve nothing,
    /// so an empty list removes every pad. Sticky across frames, in the current
    /// text's row numbering: call it after each `update`, before drawing.
    ///
    /// Only rows whose pads changed are laid out again. Tests only: a
    /// frontend hands image lines in through [`Self::set_image_lines`].
    #[cfg(test)]
    pub fn set_image_reserves(&mut self, reserves: Vec<(usize, usize)>) {
        let mut dense = vec![0; self.layout.row_count()];
        for (row, pads) in reserves {
            if let Some(entry) = dense.get_mut(row) {
                *entry = pads;
            }
        }
        if dense == self.image_reserves {
            return;
        }
        self.image_reserves = dense;
        let text = self.text_snapshot.clone();
        self.relayout_reserved_rows(&text, &[]);
    }

    /// Name the rows that embed an **Inline image** and how tall each image
    /// draws, in lines. Rows not named are plain text, so an empty list
    /// turns every image line back into text. Sticky across frames, in the
    /// current text's row numbering: call it after each `update`, before
    /// drawing.
    ///
    /// The cursor row decides the rest (**Reveal**): off the cursor row an
    /// embed row draws nothing and reserves `rows - 1` pad lines, so the image
    /// takes the row and its pads; on the cursor row the raw markdown shows
    /// and the row reserves `rows` pad lines below it. An image of zero rows
    /// (one that cannot be drawn) reserves nothing, and off the cursor row
    /// its row still draws nothing: the frontend writes its note there.
    ///
    /// Only rows whose pads or drawn text changed are laid out again; the
    /// same lines again cost one pass over the rows and no layout.
    pub fn set_image_lines(&mut self, lines: &[ImageLine]) {
        let rows = self.layout.row_count();
        let mut dense = vec![None; rows];
        for line in lines {
            if let Some(entry) = dense.get_mut(line.row) {
                *entry = Some(line.rows);
            }
        }
        // Unchanged lines still go on: `update` may have moved the cursor,
        // which moves a pad line between the rows it left and entered.
        let cursor = self.cursor_snapshot;
        // `update` built every mask with the lines as they stood, so only a
        // change of lines can flip one.
        let concealed_before: Vec<bool> = if dense == self.image_lines {
            Vec::new()
        } else {
            (0..rows).map(|row| self.conceals(row)).collect()
        };
        self.image_lines = dense;
        let reserves: Vec<usize> = self
            .image_lines
            .iter()
            .enumerate()
            .map(|(row, image)| match *image {
                Some(n) if row == cursor.0 => n,
                Some(n) => n.saturating_sub(1),
                None => 0,
            })
            .collect();
        // The rows whose mask flips between drawn and hidden: their mask is
        // rebuilt here, as `update` builds it, and their wrap is redone.
        let text = self.text_snapshot.clone();
        let mut flipped = vec![false; concealed_before.len()];
        if self.rendered_cache.len() == rows {
            for (row, was) in concealed_before.into_iter().enumerate() {
                if was == self.conceals(row) {
                    continue;
                }
                flipped[row] = true;
                let line = text.line(row).unwrap_or_default();
                self.rendered_cache[row] = self.row_mask(row, &line, cursor);
            }
        }
        if reserves == self.image_reserves && !flipped.contains(&true) {
            return;
        }
        self.image_reserves = reserves;
        self.relayout_reserved_rows(&text, &flipped);
    }

    /// Whether `row` is an inline image's embed row drawn as nothing: it
    /// embeds an image and is not the cursor row.
    fn conceals(&self, row: usize) -> bool {
        row != self.cursor_snapshot.0 && self.image_lines.get(row).is_some_and(Option::is_some)
    }

    /// The image lines that draw something in the pane, top to bottom, and
    /// the lines each one takes. A row the layout hides draws nothing, and
    /// neither does an image that cannot be drawn on the cursor row (its
    /// markdown shows, no note).
    pub fn image_spots(&self) -> Vec<ImageSpot> {
        let lines = self.layout.visual_lines();
        let scroll = self.viewport.top();
        let bottom = scroll + self.viewport.height();
        let mut spots = Vec::new();
        for (row, image) in self.image_lines.iter().enumerate() {
            let Some(rows) = *image else { continue };
            let Some(start) = self.layout.row_start(row) else {
                continue;
            };
            let own: Vec<(usize, bool)> = lines
                .iter()
                .enumerate()
                .skip(start)
                .take_while(|(_, l)| l.logical_row == row)
                .map(|(i, l)| (i, l.pad))
                .collect();
            let Some(&(first, _)) = own.first() else {
                continue;
            };
            let concealed = self.conceals(row);
            let (top, count, note) = if rows == 0 {
                (first, usize::from(concealed), concealed)
            } else if concealed {
                (first, own.len(), false)
            } else {
                let pads: Vec<usize> = own
                    .iter()
                    .filter(|(_, pad)| *pad)
                    .map(|(i, _)| *i)
                    .collect();
                (pads.first().copied().unwrap_or(first), pads.len(), false)
            };
            if count == 0 || top + count <= scroll || top >= bottom {
                continue;
            }
            spots.push(ImageSpot {
                row,
                top: top as isize - scroll as isize,
                lines: count,
                note,
            });
        }
        spots
    }

    /// The rendered mask of `row` (its text `line`): which chars draw, by the
    /// markdown reveal rules, or none at all on a concealed image row.
    fn row_mask(&self, row: usize, line: &str, cursor: (usize, usize)) -> Vec<bool> {
        if self.conceals(row) {
            return vec![false; line.chars().count()];
        }
        let cursor_col = (row == cursor.0).then_some(cursor.1);
        reveal::visible_positions_with(
            line,
            &self.parse_state.buf().lines[row],
            cursor_col,
            self.is_force_raw(row),
        )
    }

    /// Declare that the edit just performed was a *bulk* one — it changed rows
    /// the cursor does not point at.
    ///
    /// `compute_damage_range`'s fast path trusts the cursor row to be the only
    /// edited row and will otherwise under-report the damage, leaving distant
    /// rows rendered from a stale parse. Every edit that rewrites more than the
    /// cursor's neighbourhood must call this.
    /// Forget where a run of ↑/↓ was aiming. Any other cursor movement ends it.
    pub fn clear_visual_goal(&mut self) {
        self.visual_goal = None;
    }

    /// Move the cursor one *drawn* line, which is what an arrow key means in a
    /// wrapped editor: one press moves one line the reader can see, not past the
    /// whole remainder of a soft-wrapped paragraph.
    ///
    /// Lives on the view because only the view has the layout — the buffer holds
    /// the text and the cursor, and neither alone can answer "which line is this
    /// drawn on". That split is exactly why the incumbent could not do this.
    ///
    /// Returns `false` when the layout does not describe the buffer's current
    /// text — an edit lands before the frame that re-lays it out — and the caller
    /// falls back to a logical move rather than reading a stale layout.
    pub fn move_cursor_visually(&mut self, buf: &mut RopeBuffer, down: bool, extend: bool) -> bool {
        let text = buf.text().clone();
        // Exactly, not approximately: comparing row counts missed every edit that
        // stayed inside one row, and the stale byte ranges then sliced out of
        // bounds — `end byte index 4 is out of bounds for string of length 1`.
        if !self.layout.describes(&text) {
            return false;
        }
        let Some(cursor) = text.position(buf.cursor().0, Column::new(buf.cursor().1)) else {
            return false;
        };
        let hints = row_hints(
            &self.rendered_cache,
            &self.gutter_insets,
            &self.image_reserves,
            self.fm_hidden.as_ref(),
            self.tables.no_wrap(),
        );
        let goal = self
            .visual_goal
            .unwrap_or_else(|| self.layout.cell_of(&text, &hints, cursor).column);
        let landed = motion::visual_vertical(
            &text,
            &self.layout,
            &hints,
            cursor,
            if down { 1 } else { -1 },
            motion::VisualGoal::Cell(goal),
        );
        self.visual_goal = Some(goal);
        let landed = self.past_folded_frontmatter(&text, cursor, landed, down);

        if extend {
            if buf.selection_range().is_none() {
                buf.start_selection();
            }
        } else {
            buf.cancel_selection();
        }
        buf.move_to(landed);
        true
    }

    /// A visual move across a folded frontmatter block's one row enters the
    /// block instead of stepping over it. Going up from below lands on the
    /// closing fence, the nearest line of the block. Going down from the
    /// opening fence lands on the first property row, the next line of the
    /// note. Either way the cursor is then inside the block, and the next
    /// frame opens it.
    fn past_folded_frontmatter(
        &self,
        text: &crate::ropetext::Text,
        from: crate::ropetext::Position,
        landed: crate::ropetext::Position,
        down: bool,
    ) -> crate::ropetext::Position {
        let Some(hidden) = &self.fm_hidden else {
            return landed;
        };
        let opening = hidden.start - 1;
        let target = if !down && landed.row() == opening && from.row() >= hidden.end {
            hidden.end - 1
        } else if down && from.row() == opening && landed.row() >= hidden.end {
            hidden.start
        } else {
            return landed;
        };
        text.position(target, Column::new(0)).unwrap_or(landed)
    }

    /// A different note replaced the buffer: the block's pin and the
    /// first-move rule start over.
    pub fn note_loaded(&mut self) {
        self.fm_reveal.note_loaded();
    }

    /// The row of the find bar's current match, or `None`. A match inside the
    /// frontmatter block holds it open.
    pub fn set_frontmatter_find_row(&mut self, row: Option<usize>) {
        self.fm_reveal.set_find_row(row);
    }

    pub fn frontmatter_pinned(&self) -> bool {
        self.fm_reveal.is_pinned()
    }

    /// Hold the frontmatter block open (or stop holding it).
    pub fn pin_frontmatter(&mut self, pinned: bool) {
        self.fm_reveal.pin(pinned);
    }

    /// Whether the visual line on pane row `pane_row` is the first line of a
    /// frontmatter block: its top rule when open, its summary when folded.
    pub fn frontmatter_top_at(&self, pane_row: usize) -> bool {
        let Some(block) = &self.frontmatter else {
            return false;
        };
        self.layout
            .visual_lines()
            .get(self.viewport.top() + pane_row)
            .is_some_and(|vl| vl.logical_row == block.lines.start && vl.first)
    }

    /// The first property row of the frontmatter block, or the closing fence
    /// when the block has no properties.
    pub fn frontmatter_first_property_row(&self) -> Option<usize> {
        self.frontmatter.as_ref().map(|b| b.lines.start + 1)
    }

    /// Record which rows an edit changed, for the next `update` to act on.
    ///
    /// `line_delta` is what this edit did to the row count. Several edits can
    /// land between two frames, and a range recorded before one of them that
    /// moved rows no longer means what it said — so the accumulated hull is
    /// brought into the new numbering first. This matters more than it used to:
    /// the layout now patches across a line-count change rather than rebuilding,
    /// so an under-reported hull leaves rows wrapped as they used to be.
    pub fn note_damage(&mut self, rows: std::ops::Range<usize>, line_delta: isize) {
        self.reported_damage = Some(match self.reported_damage.take() {
            Some(seen) => {
                let seen =
                    crate::logic::editor::rope_buffer::shift_rows(seen, rows.start, line_delta);
                seen.start.min(rows.start)..seen.end.max(rows.end)
            }
            None => rows,
        });
    }

    pub fn note_bulk_edit(&mut self) {
        self.bulk_edit_pending = true;
    }

    /// The next snapshot is not an edit of the last one: a **replace preview**
    /// swapping in, changing, or swapping out. Such a swap rewrites every
    /// matched row at once, wherever the cursor is, so neither the damage the
    /// buffer reported (rows of the *real* text, against which the display
    /// may not have been drawing) nor the cursor-row hint describes it: drop
    /// the report and make the next update find the changed span itself.
    pub fn note_swapped_snapshot(&mut self) {
        self.reported_damage = None;
        self.bulk_edit_pending = true;
    }

    /// Whether the caret's row shows as raw source (the default). Off for a
    /// read-only view, which has no row being edited.
    pub fn set_reveal_caret_row(&mut self, reveal: bool) {
        self.reveal_caret_row = reveal;
    }

    /// `update` without a `Rect`: the editor only ever needs the pane's
    /// size, never its position.
    pub fn update_sized(
        &mut self,
        snap: &crate::logic::editor::snapshot::EditorSnapshot,
        width: u16,
        height: u16,
    ) {
        self.viewport.set_height(height as usize);
        // Snapshot owns the (cursor, lines, content_revision) atomicity
        // — readers below can index `parsed_buffer.lines[cursor.0]`
        // without `.get()` guards once Gate 1 has rebuilt the parse
        // cache from these same `lines`.
        let text = &snap.text;
        let row_count = text.line_count();
        // A display that shows no caret row reads the caret as off the
        // buffer, so no row is revealed as raw source.
        let cursor = if self.reveal_caret_row {
            snap.cursor
        } else {
            (usize::MAX, 0)
        };
        let generation = snap.content_revision.get();
        // Overlays belong to the snapshot they were built from. Clearing here
        // means a caller that stops previewing (or closes the find bar) cannot
        // leave stale ones painted over real text — it simply stops setting
        // them.
        self.overlays.clear();
        if height == 0 {
            return;
        }

        // Gate 1: content changed — rebuild parse cache and snapshots.
        //
        // The layout gate below wants the same report. The parse cache cannot
        // splice across a line-count change — `ParsedBuffer::splice` requires the
        // replacement to have as many rows as it replaces — but the layout can,
        // so the two must not share a verdict. This carries the report past Gate
        // 1's `take` rather than re-deriving it.
        let mut reported_for_layout: Option<std::ops::Range<usize>> = None;
        if generation != self.last_seen_generation {
            let reported = self.reported_damage.take();
            reported_for_layout = reported.clone();
            let incremental = if self.parse_state.is_placeholder() {
                None
            } else {
                self.try_incremental_parse(text, cursor, reported)
            };
            // Consumed here, not inside `try_incremental_parse`: the flag must
            // clear even on the placeholder path above, or a bulk edit
            // followed by a keystroke would still be suppressing the hint.
            self.bulk_edit_pending = false;
            self.last_text_change = match incremental {
                Some((range, slice, path)) => {
                    self.parse_state.splice_real(range.clone(), slice);
                    self.last_parse_was_incremental = true;
                    self.last_splice_path = Some(path);
                    TextChangeKind::Incremental(range)
                }
                None => {
                    if row_count >= Self::LARGE_BUFFER_THRESHOLD {
                        // Async fallback: install a structurally-
                        // correct but unstyled placeholder so this
                        // frame can paint immediately; defer the
                        // real pulldown parse to a background tokio
                        // task spawned by the owning component (see
                        // `take_pending_full_parse` / `install_full_parse`).
                        // The placeholder has the same row count as
                        // `lines`, so the downstream Gate 2 / render
                        // path stays in-bounds; only the markdown
                        // styling is missing for one frame.
                        self.parse_state = ParseState::Placeholder {
                            buf: ParsedBuffer::placeholder(&snap.text),
                            generation,
                            spawned: false,
                        };
                    } else {
                        self.parse_state = ParseState::Real(ParsedBuffer::parse(&snap.text));
                    }
                    self.last_parse_was_incremental = false;
                    self.last_splice_path = None;
                    TextChangeKind::Full
                }
            };
            #[cfg(debug_assertions)]
            if self.last_parse_was_incremental && verify_incremental_enabled() {
                let fresh = ParsedBuffer::parse(&snap.text);
                assert_eq!(
                    self.parse_state.buf().kinds,
                    fresh.kinds,
                    "incremental kinds diverge from full parse at generation={generation}"
                );
                assert_eq!(
                    self.parse_state.buf().lazy_depth,
                    fresh.lazy_depth,
                    "incremental lazy_depth diverges from full parse at generation={generation}"
                );
                assert_eq!(
                    self.parse_state.buf().reset_boundaries,
                    fresh.reset_boundaries,
                    "incremental reset_boundaries diverge from full parse at generation={generation}"
                );
                assert_eq!(
                    self.parse_state.buf().lines.len(),
                    fresh.lines.len(),
                    "incremental lines.len() diverges from full parse at generation={generation}"
                );
                for (i, (got, exp)) in self
                    .parse_state
                    .buf()
                    .lines
                    .iter()
                    .zip(fresh.lines.iter())
                    .enumerate()
                {
                    got.debug_assert_eq_to(exp, i);
                }
            }
            // Skip on a successful incremental splice: `try_incremental_parse`
            // already refuses to splice any edit that could flip a row into
            // or out of a fence/indented-code/HTML-block role (the
            // structural-marker and opener-shape guards bail to a full
            // rebuild first) — so `fence_ranges` is provably identical to
            // before, and re-scanning the whole `kinds` array to confirm
            // that would defeat the point of having taken the fast path.
            if !self.last_parse_was_incremental {
                self.fence_ranges =
                    crate::logic::editor::parse_incremental::fence_ranges_from_kinds(
                        &self.parse_state.buf().kinds,
                    );
            }
            // The frontmatter block follows the text, not the parse. When its
            // rows change (a fence typed or broken), rows far from the edit
            // flip between box and plain text, so the layout and the row cache
            // rebuild in full.
            let located = FrontmatterBox::locate(text);
            if located.as_ref().map(|(lines, _)| lines)
                != self.frontmatter.as_ref().map(|f| &f.lines)
            {
                self.last_text_change = TextChangeKind::Full;
            }
            let box_width = self.frontmatter.as_ref().map_or(0, |f| f.box_width);
            self.frontmatter = located.map(|(lines, keys)| FrontmatterBox {
                lines,
                box_width,
                keys,
            });
            // A marker added or removed renumbers rows far from the edit,
            // and a spliced row arrives with no stamp. A number of another
            // width on a far row changes its mask and its wrap.
            let parsed_rows = match &self.last_text_change {
                TextChangeKind::Incremental(range) => Some(range.clone()),
                TextChangeKind::Full | TextChangeKind::None => None,
            };
            if self.rebuild_footnotes(text, generation, parsed_rows.as_ref())
                && parsed_rows.is_some()
            {
                self.last_text_change = TextChangeKind::Full;
            }
            // Incremental update of `lines_snapshot` mirrors the parse
            // path: on the splice path only the rows in `range` can
            // have changed (try_incremental_parse already bails when
            // line count differs); on the full-parse fallback we lose
            // damage info, so re-clone everything.
            //
            // `String::clone_from` reuses the destination's existing
            // allocation when capacity permits, so the typical
            // single-char insert costs one String reallocation
            // (often zero — capacity stays put) instead of N.
            match &self.last_text_change {
                TextChangeKind::Incremental(_) | TextChangeKind::Full | TextChangeKind::None => {
                    self.text_snapshot = snap.text.clone();
                }
            }
            self.last_seen_generation = generation;
        } else {
            self.last_text_change = TextChangeKind::None;
        }
        // The footnote numbers changed out of band since the last update.
        if std::mem::take(&mut self.full_rebuild_pending) {
            self.last_text_change = TextChangeKind::Full;
        }
        // The table spans follow the parse and the footnote stamps, which
        // change the drawn width of a cell. A text change resets every
        // offset to 0 (rule 18).
        match self.last_text_change.clone() {
            TextChangeKind::Full => self.tables.rebuild(self.parse_state.buf(), text),
            TextChangeKind::Incremental(range) => {
                self.tables.patch(self.parse_state.buf(), text, range)
            }
            TextChangeKind::None => {}
        }
        // A pane that grows until a grid fits shows the grid from its
        // first column again.
        self.tables.clamp(width as usize);
        // Rows whose grid stamp or no-wrap hint changed: their masks and
        // wrap rebuild.
        let text_changed = !matches!(self.last_text_change, TextChangeKind::None);
        let edit_start = reported_for_layout.as_ref().map(|rows| rows.start);
        let restamped_rows = self.tables.stamp(
            &mut self.parse_state.buf_mut().lines,
            cursor.0,
            text_changed,
            edit_start,
        );

        self.cursor_snapshot = cursor;

        // Gate 2: layout rebuild.
        // Skip when content, width, and the *effective element expansion* are all unchanged.
        // Horizontal cursor movement within the same element (or plain text with no elements)
        // does not change any wrap boundary — no recompute needed.
        let new_expanded = self
            .parse_state
            .buf()
            .lines
            .get(cursor.0)
            .and_then(|p| p.elem_at(cursor.1));
        let old_expanded = self
            .parse_state
            .buf()
            .lines
            .get(self.last_layout_cursor.0)
            .and_then(|p| p.elem_at(self.last_layout_cursor.1));
        // Which rows the frontmatter block hides this frame.
        self.fm_reveal.observe(cursor, generation);
        let hidden = self.frontmatter.as_ref().and_then(|block| {
            let open = self.fm_reveal.is_open(&block.lines, cursor);
            (!open).then(|| block.lines.start + 1..block.lines.end)
        });
        let hidden_changed = hidden != self.fm_hidden;
        self.fm_hidden = hidden;
        let need_layout = generation != self.last_layout_generation
            || width != self.last_layout_width
            || cursor.0 != self.last_layout_cursor.0
            || new_expanded != old_expanded
            || hidden_changed
            || !restamped_rows.is_empty();

        if need_layout {
            let width_changed = width != self.last_layout_width;
            let cursor_changed = cursor.0 != self.last_layout_cursor.0;
            let expanded_changed = new_expanded != old_expanded;
            // Rows whose rendered mask depends on cursor state and may
            // have flipped this frame: the old and new cursor rows
            // when the cursor moved between rows, OR the cursor row
            // when an inline element (link/bold/etc.) was just expanded
            // or collapsed by a within-row cursor move. Both shapes
            // change `visible_positions_with`'s `expanded` argument,
            // so both rendered_cache AND wrap need to re-derive that
            // row's mask + visual-line splits.
            let cursor_affected_rows: Vec<usize> = if cursor_changed {
                let mut rows = vec![self.last_layout_cursor.0, cursor.0];
                rows.sort();
                rows.dedup();
                rows
            } else if expanded_changed {
                vec![cursor.0]
            } else {
                vec![]
            };
            // Drop any row past the current buffer end — happens when a
            // stale snapshot's cursor row exceeds `lines.len()`. Both
            // rendered_cache and wrap splices require in-range rows.
            // A table that reveals or hides changes the mask and the wrap of
            // each of its rows, as the cursor rows do.
            let mut cursor_affected_rows: Vec<usize> = cursor_affected_rows
                .into_iter()
                .chain(restamped_rows.iter().copied())
                .filter(|&r| r < row_count)
                .collect();
            cursor_affected_rows.sort_unstable();
            cursor_affected_rows.dedup();
            // Determine the set of rows to rebuild in rendered_cache.
            let rebuild_strategy = if self.rendered_cache.len() != row_count {
                // Line count differs → full rebuild required.
                RenderedCacheRebuild::Full
            } else {
                match &self.last_text_change {
                    TextChangeKind::Full => RenderedCacheRebuild::Full,
                    TextChangeKind::Incremental(range) => {
                        let mut rows: Vec<usize> = range.clone().collect();
                        rows.extend(cursor_affected_rows.iter().copied());
                        rows.sort();
                        rows.dedup();
                        RenderedCacheRebuild::Rows(rows)
                    }
                    TextChangeKind::None => {
                        if cursor_affected_rows.is_empty() {
                            RenderedCacheRebuild::None
                        } else {
                            RenderedCacheRebuild::Rows(cursor_affected_rows.clone())
                        }
                    }
                }
            };

            // Width-only change: masks are width-independent; skip rendered_cache rebuild.
            let _ = width_changed; // acknowledged: width doesn't affect rendered_cache
            // A line-count change rebuilds every mask and inset. The old ones
            // stay, so the relayout below can find the rows outside the edit
            // whose hints changed with them.
            let line_count_changed = self.layout.row_count() != row_count;
            let delta = row_count as isize - self.layout.row_count() as isize;
            let old_masks =
                if line_count_changed && matches!(rebuild_strategy, RenderedCacheRebuild::Full) {
                    std::mem::take(&mut self.rendered_cache)
                } else {
                    Vec::new()
                };
            // Full rebuild only on a genuine full-rebuild frame (or a
            // length mismatch, defensively). Otherwise the rows the cursor
            // just left or entered need a fresh inset, and so do the spliced
            // rows: a splice can change a row's quote depth, as when a letter
            // typed before a lone `*` under a quote makes it a lazy line.
            let rebuild_insets = matches!(self.last_text_change, TextChangeKind::Full)
                || self.gutter_insets.len() != row_count;
            let old_insets = if line_count_changed && rebuild_insets {
                std::mem::take(&mut self.gutter_insets)
            } else {
                Vec::new()
            };
            match rebuild_strategy {
                RenderedCacheRebuild::Full => {
                    self.rendered_cache = text
                        .lines()
                        .enumerate()
                        .map(|(i, l)| self.row_mask(i, &l, cursor))
                        .collect();
                }
                RenderedCacheRebuild::Rows(rows) => {
                    for row in rows {
                        if row >= row_count {
                            continue; // defensive
                        }
                        let new_entry =
                            self.row_mask(row, &text.line(row).unwrap_or_default(), cursor);
                        if let Some(entry) = self.rendered_cache.get_mut(row) {
                            *entry = new_entry;
                        }
                    }
                }
                RenderedCacheRebuild::None => {
                    // Width-only change or no change: masks are width-independent; nothing to rebuild.
                }
            }

            // Width-aware wrap path:
            // - Width change or line-count change: full recompute (wrap
            //   depends on width; visual_lines indexing depends on row count).
            // - TextChangeKind::Full: full recompute.
            // - TextChangeKind::Incremental(range): splice the edited
            //   rows plus any cursor-affected rows whose mask flipped.
            // - TextChangeKind::None: splice only the cursor-affected
            //   rows. Wrap depends on the rendered mask
            //   (`wrap_one_row` reads `rendered_row`), and the mask is
            //   cursor-position-sensitive whenever the cursor crosses
            //   an inline element boundary — same row or different
            //   row.
            if rebuild_insets {
                self.rebuild_gutter_insets(row_count, cursor.0);
            } else {
                let mut rows = cursor_affected_rows.clone();
                if let TextChangeKind::Incremental(range) = &self.last_text_change {
                    rows.extend(range.clone());
                }
                if !rows.is_empty() {
                    self.patch_gutter_insets(&rows, cursor.0);
                }
            }
            // A stub is still outstanding from an earlier full rebuild and
            // content changed again this frame: re-stub for the new
            // generation rather than let an incremental relayout patch a
            // couple of rows while the rest of the buffer stays permanently
            // unwrapped waiting on a background result that will land too
            // late (stale-generation) to matter. Mirrors Gate 1's
            // `is_placeholder()` gate — a cursor-only frame (`None`) leaves
            // an in-flight job alone rather than aborting it for nothing.
            let stub_still_pending = self.layout_pending.is_some()
                && !matches!(self.last_text_change, TextChangeKind::None);
            // A line-count change used to force a full re-wrap. It does not have
            // to: `relayout_rows` takes a delta and renumbers the rows after the
            // edit, and the delta is knowable without plumbing — the layout knows
            // how many rows it was built for, and the text knows how many it has
            // now. What was missing is the damaged range, and Gate 1 was handed
            // one. Only the *parser* is obliged to give up here.
            let relayout_across_line_change = line_count_changed
                .then(|| reported_for_layout.clone())
                .flatten()
                .filter(|rows| rows.end <= row_count)
                // A grid stamp that changed outside the edit changes that
                // row's wrap too. So does a mask or an inset that the full
                // reparse changed, such as a lazy quote that a blank row ends
                // or a fence that a pasted opener starts.
                .map(|rows| {
                    let changed = [
                        changed_rows(&old_masks, &self.rendered_cache, &rows, delta),
                        changed_rows(&old_insets, &self.gutter_insets, &rows, delta),
                        restamped_rows
                            .first()
                            .zip(restamped_rows.last())
                            .map(|(&first, &last)| first..last + 1),
                    ];
                    changed.into_iter().flatten().fold(rows, |rows, more| {
                        rows.start.min(more.start)..rows.end.max(more.end).min(row_count)
                    })
                });
            if width_changed || stub_still_pending {
                self.full_layout_rebuild(&snap.text, width, row_count, generation);
            } else if let Some(rows) = relayout_across_line_change {
                let hints = row_hints(
                    &self.rendered_cache,
                    &self.gutter_insets,
                    &self.image_reserves,
                    self.fm_hidden.as_ref(),
                    self.tables.no_wrap(),
                );
                self.layout.relayout_rows(&snap.text, &hints, rows, delta);
            } else if line_count_changed {
                self.full_layout_rebuild(&snap.text, width, row_count, generation);
            } else {
                match &self.last_text_change {
                    TextChangeKind::Full => {
                        self.full_layout_rebuild(&snap.text, width, row_count, generation);
                    }
                    TextChangeKind::Incremental(range) => {
                        let start = range
                            .start
                            .min(cursor_affected_rows.first().copied().unwrap_or(range.start));
                        let end = range.end.max(
                            cursor_affected_rows
                                .last()
                                .copied()
                                .map(|r| r + 1)
                                .unwrap_or(range.end),
                        );
                        let hints = row_hints(
                            &self.rendered_cache,
                            &self.gutter_insets,
                            &self.image_reserves,
                            self.fm_hidden.as_ref(),
                            self.tables.no_wrap(),
                        );
                        // Line count is unchanged on this path — the caller above
                        // takes the full-recompute branch when it is not — so the
                        // relayout shifts nothing.
                        self.layout.relayout_rows(&snap.text, &hints, start..end, 0);
                    }
                    TextChangeKind::None => {
                        if let (Some(&first), Some(&last)) =
                            (cursor_affected_rows.first(), cursor_affected_rows.last())
                        {
                            let hints = row_hints(
                                &self.rendered_cache,
                                &self.gutter_insets,
                                &self.image_reserves,
                                self.fm_hidden.as_ref(),
                                self.tables.no_wrap(),
                            );
                            self.layout
                                .relayout_rows(&snap.text, &hints, first..last + 1, 0);
                        }
                    }
                }
            }
            // Code-box widths depend only on text content and the wrap width,
            // not the cursor — so skip the (grapheme-walking) rebuild on
            // cursor-only moves, where neither changed. A width change caps
            // every block afresh regardless of content, so it always forces
            // the full rebuild; a successful incremental splice narrows to
            // just the block(s) overlapping the edited range — the same
            // structural guards mean any OTHER block's boundaries (and thus
            // whether it needs re-measuring at all) can't have moved.
            if width_changed
                || matches!(self.last_text_change, TextChangeKind::Full)
                || self.code_box_width.len() != row_count
            {
                self.rebuild_code_box_width(text, width);
            } else if let TextChangeKind::Incremental(range) = &self.last_text_change {
                self.patch_code_box_width(text, width, range.clone());
            }
            if hidden_changed {
                self.relayout_frontmatter(text);
            }
            if width_changed || !matches!(self.last_text_change, TextChangeKind::None) {
                self.refresh_frontmatter_box_width(text, width);
            }
            self.last_layout_generation = generation;
            self.last_layout_width = width;
            self.last_layout_cursor = cursor;
        }

        // Cache cursor_vrow for render() — avoids a second lookup there.
        //
        // Falling back to the last known row, not to zero. The text being asked
        // is not always the buffer's: `render` builds a snapshot from the
        // **replace preview**'s rows paired with the real cursor, and a
        // replacement shorter than what it replaces leaves that cursor past the
        // end of the previewed row. Answering "row 0" then scrolls the note to
        // the top while the user is still typing in the replace field. The
        // preview cannot place a cursor that does not belong to it, so the honest
        // answer is to leave the viewport where it was.
        self.cursor_vrow = snap
            .text
            .position(cursor.0, Column::new(cursor.1))
            .map(|at| self.layout.visual_row_of(at))
            .unwrap_or(self.cursor_vrow);
        let drawn = (generation, cursor, width);
        if drawn != self.last_drawn {
            self.last_drawn = drawn;
            self.detached = false;
        }
        if !self.detached {
            self.viewport.follow_row(self.cursor_vrow);
        }
        // Never leave blank rows below the last line while content sits above
        // the viewport. Without this, a resize that grows the pane keeps the
        // top it had when small, showing only the tail of the note until the
        // cursor moves up. A followed cursor stays visible: it lies below the
        // old top and before the last row.
        self.viewport.clamp(&self.layout);
    }

    /// Where the viewport sits over the laid-out note, as of the last
    /// [`Self::update_sized`]: what a scrollbar shows.
    pub fn scroll_extent(&self) -> ScrollExtent {
        ScrollExtent {
            top: self.viewport.top(),
            rows: self.viewport.height(),
            lines: self.layout.visual_line_count(),
        }
    }

    /// Mouse-wheel scroll: move the viewport by `delta` visual rows without
    /// moving the cursor, never past the first or last line. Only a notch that
    /// moves the view detaches it — a saturated one must not stop the view
    /// following the cursor. Returns whether the view moved.
    pub fn scroll_by(&mut self, delta: isize) -> bool {
        let moved = self.viewport.scroll_by(&self.layout, delta);
        self.detached |= moved;
        moved
    }

    /// Sideways scroll over a table grid: move the grid under screen cell
    /// (`screen_row`, `screen_col`) by `delta_cells` cells (rules 16 and
    /// 17). `None` when the cell is not on a grid row wider than the pane:
    /// the caller then treats the wheel as it would anywhere else.
    /// Otherwise `Some(moved)`. The rows do not wrap, so the layout stays.
    pub fn scroll_table_at(
        &mut self,
        screen_row: usize,
        screen_col: usize,
        delta_cells: isize,
    ) -> Option<bool> {
        let (index, width) = self.grid_at_screen(screen_row, screen_col)?;
        let moved = self.tables.scroll(index, delta_cells, width);
        if moved {
            let cursor_row = self.cursor_snapshot.0;
            self.tables.stamp(
                &mut self.parse_state.buf_mut().lines,
                cursor_row,
                false,
                None,
            );
        }
        Some(moved)
    }

    /// What a pointer event does to the tables, the same for every engine
    /// and app. A left press holds the reveal and any release ends the hold
    /// (rule 13a). A sideways wheel, or Shift with the wheel, scrolls the
    /// grid under the pointer (rule 17). Returns `true` when the event was
    /// a scroll over a grid, and `false` otherwise: the caller then decides
    /// what the event does off a grid.
    pub fn table_pointer(&mut self, pointer: &crate::logic::input::PointerInput) -> bool {
        use crate::logic::input::{Button, PointerKind};
        match pointer.kind {
            PointerKind::Down(Button::Left) => self.hold_table_reveal(true),
            PointerKind::Up(_) => self.hold_table_reveal(false),
            _ => {}
        }
        let Some(cells) = crate::logic::editor::claim::table_scroll_cells(pointer) else {
            return false;
        };
        self.scroll_table_at(pointer.row as usize, pointer.col as usize, cells)
            .is_some()
    }

    /// Whether screen cell (`screen_row`, `screen_col`) is on a grid row
    /// that [`Self::scroll_table_at`] can move.
    pub fn table_scrollable_at(&self, screen_row: usize, screen_col: usize) -> bool {
        self.grid_at_screen(screen_row, screen_col).is_some()
    }

    /// The table of the grid row under a screen cell, and the pane width,
    /// when that grid is wider than the pane.
    fn grid_at_screen(&self, screen_row: usize, screen_col: usize) -> Option<(usize, usize)> {
        let width = self.last_layout_width as usize;
        if screen_col >= width {
            return None;
        }
        let vl = self
            .layout
            .visual_lines()
            .get(screen_row + self.viewport.top())?;
        let index = self.tables.scrollable_at(vl.logical_row, width)?;
        Some((index, width))
    }

    /// Re-attach the viewport to the cursor: the next `update` scrolls the
    /// least amount that brings it on screen. For any input that acts on the
    /// cursor — including one that leaves it where it was, like a find-next
    /// wrapping onto the same match.
    pub fn follow_cursor(&mut self) {
        self.detached = false;
    }

    /// Attempt an incremental Gate-1 parse.
    ///
    /// Returns `Some((range, slice, path))` when the damage can be
    /// cheaply isolated and widened to safe boundaries; `None` when
    /// the caller should fall back to a fresh full-buffer
    /// `ParsedBuffer::parse`. The `path` indicates which widener
    /// tier produced the splice (see [`SplicePath`]).
    fn try_incremental_parse(
        &self,
        text: &crate::ropetext::Text,
        cursor: (usize, usize),
        reported: Option<std::ops::Range<usize>>,
    ) -> Option<(std::ops::Range<usize>, ParsedBuffer, SplicePath)> {
        use crate::logic::editor::parse_incremental::{
            LineConstructKind, WidenResult, compute_damage_range, expand_to_reset_boundary,
            widen_to_safe,
        };
        use crate::logic::editor::widener_metrics::{BailReason, METRICS, SuccessPath};

        if self.parse_state.buf().lines.is_empty() {
            return None; // First parse — no snapshot to diff against. Uncategorised.
        }
        // Line count changes (insertions/deletions) require a full rebuild:
        // the widened range covers the same number of lines in the new buffer
        // as in the old kinds array, so a splice cannot reconcile the length
        // mismatch.
        if text.line_count() != self.parse_state.buf().lines.len() {
            return METRICS.bail(BailReason::LineCountChange);
        }
        // The row-by-row guards below read the previous content, so it has to
        // describe the same buffer shape. It does not on the first update, and an
        // empty text still has one row — so "no previous state" cannot be inferred
        // from the parse cache being empty.
        if self.text_snapshot.line_count() != text.line_count() {
            return METRICS.bail(BailReason::LineCountChange);
        }
        // A bulk edit invalidates the cursor hint: pass `usize::MAX` so the
        // fast path's `cursor_row < old.len()` test fails and the LCP/LCS slow
        // path computes the real span. The flag is cleared by `update` whether
        // or not the incremental attempt gets this far.
        let hint = if self.bulk_edit_pending {
            usize::MAX
        } else {
            cursor.0
        };
        // Told, not found: the engine knows which rows its own edit touched, so the
        // only reason to compare the buffer with a copy of its previous self is
        // that nobody told us — a whole-buffer replacement, or the **nvim**
        // backend, which reports lines rather than changes.
        // Set when the lazy-depth relaxation admits a kind that is only safe
        // because of the downstream verify after the splice. `ListMarker` never
        // sets it: it was proven safe without one, and making it pay for the
        // verify regressed blank-free buffers ~7x, because a sparse boundary set
        // sends the verify to the end of the note.
        let mut needs_downstream_verify = false;
        let damaged = match reported {
            Some(rows) if rows.end <= text.line_count() => rows,
            _ => {
                // Only this path needs the previous content as rows, and only
                // because it has to compare. Materialising it here keeps that cost
                // where the comparison is, rather than on every edit.
                let previous: Vec<String> =
                    self.text_snapshot.lines().map(|l| l.to_string()).collect();
                let current: Vec<String> = text.lines().map(|l| l.to_string()).collect();
                let Some(damaged) = compute_damage_range(&previous, &current, hint) else {
                    return METRICS.bail(BailReason::NoDamage);
                };
                damaged
            }
        };
        if damaged.is_empty() {
            return METRICS.bail(BailReason::NoDamage);
        }

        // Structural-marker change guard: any edit that converts a fence
        // marker line into a non-marker (or vice versa) can shift the
        // fence's extent beyond the widening window. Same for setext
        // underlines. Conservative fallback to full parse for correctness.
        for row in damaged.clone() {
            let old_kind = self.parse_state.buf().kinds[row];
            let previous_row = self.text_snapshot.line(row).unwrap_or_default();
            let old_line = previous_row.as_ref();
            let current_row = text.line(row).unwrap_or_default();
            let new_line = current_row.as_ref();

            // Old kind was a structural marker whose role an in-place edit
            // can change (fence opener↔closer↔content, setext underline
            // re-heading the line above) or which lazy-extends past the
            // widening window (indented code / HTML block per CommonMark
            // §4.4 / §4.6). These read pulldown's real classification, so
            // any edit on such a row punts to a full parse.
            if matches!(
                old_kind,
                LineConstructKind::FenceMarker
                    | LineConstructKind::SetextUnderline
                    | LineConstructKind::IndentedCode
                    | LineConstructKind::HtmlBlock
            ) {
                return METRICS.bail(BailReason::KindGuard);
            }
            // Context-free block-opener shape flip: the edit gained or lost
            // a fence / setext / indented-code / HTML / list / blockquote
            // opener shape. Any such flip can open or close a (possibly
            // lazy-continuable) construct that reshapes the document beyond
            // the widening window — e.g. `"x"` → `"* x"` next to a
            // blank-separated list leaks a loose-list merge. Comparing the
            // whole `OpenerShape` catches a flip in any field at once.
            if opener_shape(new_line) != opener_shape(old_line) {
                return METRICS.bail(BailReason::KindGuard);
            }

            // V2 lazy-construct neighbourhood guard: edit at row R
            // can re-shape a lazy construct open at R-1, R, or R+1.
            // R-1: blockquote paragraph lazy-continuation across a
            // former blank (CommonMark §5.1). R: edit inside the construct. R+1:
            // paragraph eating a would-be IndentedCode start.
            //
            // Conditional relaxation (intra-construct reset boundaries):
            // when the damaged row's old kind is ListMarker AND
            // lazy_depth[row] == 1 (a top-level list, not nested inside
            // an outer lazy construct), the bail is skipped. List-marker
            // content edits are safe by construction: per-row
            // ListMarker/ListContinuation classification stays identical
            // across slice-vs-parent, and rows past widened.end are
            // unaffected by the slice's list-vs-non-list determination.
            // The widener's heuristic tier (widen_to_safe over the
            // loose-list blanks; or, on small buffers, the strict tier
            // widening to the whole buffer) takes the splice. The
            // post-slice verify backs this. The opener-shape /
            // blank-transition flips run as
            // separate guards above and below this check, so the relax
            // only ever fires on pure content edits.
            //
            // Initial relaxation also accepted ListContinuation +
            // Blockquote + Plain and arbitrary lazy_depth; both unlocks
            // reverted after the 100k proptest soak exposed downstream-
            // row-classification flips past widened.end that the
            // post-slice verify (which only covers rows INSIDE widened)
            // doesn't catch. The deeper fix is a post-widening sanity
            // check on `widened.end + 1`; until then those unlocks stay off.
            let lazy = &self.parse_state.buf().lazy_depth;
            if lazy.is_empty() {
                // (see `needs_downstream_verify` below)
                // Defensive: invariant violation (lazy_depth.len() should
                // match lines.len()). Count as KindGuard to keep the
                // attempted-vs-success accounting consistent.
                return METRICS.bail(BailReason::KindGuard);
            }
            let lo = row.saturating_sub(1);
            let hi = (row + 1).min(lazy.len() - 1);
            if lazy[lo..=hi].iter().any(|&d| d > 0) {
                // Conditional relaxation — TIGHT VERSION.
                // Qualifying conditions (narrowed across two soak
                // rounds):
                //   - old_kind == ListMarker (NOT ListContinuation)
                //   - lazy_depth[row] == 1 (top-level list only)
                //
                // ListContinuation rows are excluded after the 100k
                // soak surfaced a case where an edit on a
                // ListContinuation row (specifically a `>     ` row
                // inside a list, lazy_depth=1) caused the row AT
                // `damaged.end` (a blank, lazy_depth=0 in pre-edit)
                // to flip to ListContinuation in post-edit fresh
                // parse. The strict reset boundary at that row was
                // valid pre-edit but became invalid post-edit, and
                // the splice chose a widened range based on
                // pre-edit boundaries that didn't capture the new
                // row past `widened.end`.
                //
                // ListMarker rows are immune: a content edit on
                // "- a" → "- aX" cannot change row+1's classification
                // because the row+1 was either (a) Plain → became
                // ListContinuation via the post-pass regardless of
                // the edit, or (b) Blank/something-else that's outside
                // the list and unaffected by item-content changes.
                //
                // The depth==1 clause blocks edits on lists nested
                // inside another lazy construct (a list inside a
                // blockquote) where the OUTER construct can shift.
                //
                // Blockquote / Plain / ListContinuation unlocks remain
                // deferred. A post-widening sanity check on
                // `widened.end + 1` was the proposed fix — re-parse one
                // extra row and compare it against the parent to catch a
                // downstream flip. It was built and measured against the
                // soak in `widener_soak` below, and it does NOT work:
                // with the unlock applied, the soak still diverges on
                // `lazy_depth` within a few thousand cases, whether the
                // check compares `kinds` alone or `kinds` and
                // `lazy_depth` together. The flip lands further out than
                // one row, so a fixed one-row lookahead cannot see it.
                // Whatever closes this has to bound how far a
                // reclassification can travel, or verify to the next
                // reset boundary rather than to the next row.
                //
                // Unlocked kinds and their price. `ListMarker` is safe on its
                // own — a content edit on `- a` cannot reclassify row+1 — and a
                // 100k soak backs that, so it pays nothing extra. `Blockquote`
                // and `ListContinuation` are not safe on their own: they
                // reclassify rows past `widened.end`, and they are admitted here
                // only because the downstream verify below covers exactly that
                // distance. The flag is what keeps that cost on the splices that
                // need it rather than on every splice.
                let relaxed_kind = matches!(
                    old_kind,
                    LineConstructKind::Blockquote(_) | LineConstructKind::ListContinuation
                );
                let kind_qualifies =
                    matches!(old_kind, LineConstructKind::ListMarker) || relaxed_kind;
                let depth_qualifies = row < lazy.len() && lazy[row] == 1;
                if kind_qualifies && depth_qualifies {
                    // Don't bail — let blank-transition guard run
                    // and reach the widener stage.
                    needs_downstream_verify = relaxed_kind;
                } else {
                    return METRICS.bail(BailReason::LazyDepth);
                }
            }

            // V2 blank-transition guard: a row flipping between blank
            // and non-blank invalidates the pre-edit reset boundary
            // at that row in the post-edit world (paragraph lazy-
            // continuation, empty list-item shapes like `*` that
            // parse as ListMarker in slice but as paragraph
            // continuation in full). Use the pre-edit `kinds` for
            // the "blank" classification instead of `line.trim()` so
            // the predicate matches the parser's view exactly.
            let old_blank = matches!(old_kind, LineConstructKind::Blank);
            let new_blank = new_line.trim().is_empty();
            if old_blank != new_blank {
                let above_non_blank = row > 0
                    && !matches!(
                        self.parse_state.buf().kinds[row - 1],
                        LineConstructKind::Blank
                    );
                let below_non_blank = row + 1 < self.parse_state.buf().kinds.len()
                    && !matches!(
                        self.parse_state.buf().kinds[row + 1],
                        LineConstructKind::Blank
                    );
                if above_non_blank || below_non_blank {
                    return METRICS.bail(BailReason::BlankTransition);
                }
            }
        }

        // Two-tier widener:
        //
        //   1. `expand_to_reset_boundary(reset_boundaries, ...)` —
        //      strict. Provably equivalent to a fresh parse; no
        //      post-slice verify needed.
        //   2. `widen_to_safe` — heuristic fallback. NOT provably
        //      equivalent; the post-slice verify (below, release-on)
        //      is the correctness mechanism and bails to a full
        //      rebuild on any divergence.
        //
        // After the relaxation fires the strict widener usually
        // cap-trips (lazy_depth > 0 around the edit means no nearby
        // blank-with-depth-0 reset boundary), but we still try strict
        // first — it costs only a binary search and succeeds in
        // degenerate cases (e.g. small buffers where strict widens
        // safely to the whole buffer). On failure we fall to
        // widen_to_safe.
        //
        // A former middle tier (`intra_construct_boundaries`, the V3
        // "IntraConstruct" path) was removed: it fired only on loose-
        // list edits and `widen_to_safe` covers every such case with
        // zero extra full rebuilds (measured), differing only in
        // reparse span (~11 vs ~2 rows — both far under the 256 cap).
        let mut splice_path = SplicePath::Strict;
        let widened = match expand_to_reset_boundary(
            &self.parse_state.buf().reset_boundaries,
            self.parse_state.buf().lines.len(),
            damaged.clone(),
        ) {
            WidenResult::Widened(r) => r,
            WidenResult::FullRebuild => {
                match widen_to_safe(&self.parse_state.buf().kinds, damaged.clone()) {
                    WidenResult::Widened(r) => {
                        splice_path = SplicePath::Heuristic;
                        r
                    }
                    WidenResult::FullRebuild => return METRICS.bail(BailReason::CapTrip),
                }
            }
        };
        let slice = ParsedBuffer::parse_range(text, widened.clone());

        // Downstream verification, bounded by the next reset boundary.
        //
        // Only for the kinds admitted by the relaxation above. The in-window
        // verify below cannot see a row the splice does not replace, and a
        // one-row lookahead is not enough — measured, the flip travels further.
        // `reset_boundaries` is the bound that is not a guess: at such a row
        // pulldown's state is provably reset, so no reclassification crosses it.
        //
        // Evidence: with `Blockquote`/`ListContinuation` admitted and this block
        // removed, `widener_soak` diverges within a few thousand cases; with it,
        // 100 000 cases pass.
        if needs_downstream_verify {
            let next_boundary = self
                .parse_state
                .buf()
                .reset_boundaries
                .iter()
                .copied()
                .find(|&b| b > widened.end)
                .unwrap_or_else(|| text.line_count())
                .min(text.line_count());
            if next_boundary > widened.end {
                let probe = ParsedBuffer::parse_range(text, widened.start..next_boundary);
                let parent = self.parse_state.buf();
                for row in widened.end..next_boundary {
                    let idx = row - widened.start;
                    if probe.kinds[idx] != parent.kinds[row]
                        || probe.lazy_depth[idx] != parent.lazy_depth[row]
                    {
                        return METRICS.bail(BailReason::DownstreamFlip);
                    }
                }
            }
        }

        // Post-slice undamaged-row verification.
        //
        // - Strict path: skipped. Provably equivalent to a fresh
        //   parse (see `reset_boundaries` docstring).
        // - Heuristic path: NOT provably equivalent, so this verify
        //   is the correctness mechanism and runs in release. It is
        //   cheap: `slice` was already parsed above
        //   (unconditionally), and the loop only compares
        //   kinds/elements.len()/content_vis over the `widened` rows —
        //   bounded by the widen cap (≤256), negligible against the
        //   parse_range that already ran. A divergence (e.g. a pulldown
        //   version bump changing tokenisation) bails to a full rebuild
        //   rather than shipping a corrupt splice. The 600k proptest
        //   cases (100k × 6 strategies, 0 verify_failed) stay in the
        //   regression harness; this guard is the release backstop.
        let verify_eligible_path = matches!(splice_path, SplicePath::Heuristic);
        if verify_eligible_path {
            for row in widened.clone() {
                if damaged.contains(&row) {
                    continue; // Damaged row: kind change is expected/irrelevant.
                }
                let idx = row - widened.start;
                if slice.kinds[idx] != self.parse_state.buf().kinds[row] {
                    return METRICS.bail(BailReason::VerifyFailed);
                }
                if slice.lines[idx].elements.len()
                    != self.parse_state.buf().lines[row].elements.len()
                {
                    return METRICS.bail(BailReason::VerifyFailed);
                }
                if slice.lines[idx].content_vis != self.parse_state.buf().lines[row].content_vis {
                    return METRICS.bail(BailReason::VerifyFailed);
                }
            }
        }

        METRICS.ok(match splice_path {
            SplicePath::Strict => SuccessPath::ResetBoundary,
            SplicePath::Heuristic => SuccessPath::WidenToSafe,
        });
        Some((widened, slice, splice_path))
    }

    /// The terminal-free half of drawing: the visible rows as semantic runs and
    /// the pane-relative cursor cell. Reads the state the last `update` left.
    pub fn frame(&self, width: u16, focused: bool) -> EditorFrame {
        let text = &self.text_snapshot;
        let cursor = self.cursor_snapshot;
        let scroll = self.viewport.top();
        let height = self.viewport.height();
        let vlines = self.layout.visual_lines();

        let parsed_lines = &self.parse_state.buf().lines;

        // The rows the visible lines draw from, materialised for this frame.
        // Bounded by the pane's height rather than the note's length.
        let window: Vec<String> = vlines
            .iter()
            .skip(scroll)
            .take(height)
            .map(|vl| text.line(vl.logical_row).unwrap_or_default().into_owned())
            .collect();

        let rows: Vec<FrameRow> = vlines
            .iter()
            .skip(scroll)
            .take(height)
            .zip(window.iter())
            .map(|(vl, row_text)| {
                // An inline image's embed row off the cursor draws nothing:
                // the frontend paints the image (or its note) there. A pad
                // line draws nothing of its own either (no quote bar, box
                // fill or highlight): the image covers it.
                if vl.pad || self.conceals(vl.logical_row) {
                    return FrameRow {
                        logical_row: vl.logical_row,
                        first: vl.first,
                        runs: Vec::new(),
                    };
                }
                let cursor_col = if vl.logical_row == cursor.0 {
                    Some(cursor.1)
                } else {
                    None
                };
                let force_raw = self.is_force_raw(vl.logical_row);
                let frontmatter_row = self
                    .frontmatter
                    .as_ref()
                    .and_then(|block| block.row(vl.logical_row));
                // Snapshot invariant: every `vl.logical_row` is < lines.len()
                // because `layout` and `lines_snapshot` were rebuilt from
                // the same `EditorSnapshot` in the last `update()`.
                let logical_line = row_text.as_str();
                let parsed = &parsed_lines[vl.logical_row];
                let content = &logical_line[vl.bytes.clone()];
                let runs = match frontmatter_row {
                    Some(FrontmatterRow::Fence(FrontmatterFence::Opening))
                        if vl.first && self.fm_hidden.is_some() =>
                    {
                        let keys = self.frontmatter.as_ref().map_or(&[][..], |b| &b.keys);
                        frontmatter_summary_runs(keys, width)
                    }
                    Some(FrontmatterRow::Fence(fence)) if vl.first => {
                        frontmatter_fence_runs(fence, content, cursor_col.is_some(), width)
                    }
                    Some(FrontmatterRow::Property) => as_frontmatter_text(render_runs(
                        content,
                        logical_line,
                        parsed,
                        VisualSlice {
                            start_col: vl.chars.start,
                            is_first: vl.first,
                            force_raw,
                        },
                        cursor_col,
                        width,
                    )),
                    _ => render_runs(
                        content,
                        logical_line,
                        parsed,
                        VisualSlice {
                            start_col: vl.chars.start,
                            is_first: vl.first,
                            force_raw,
                        },
                        cursor_col,
                        width,
                    ),
                };

                // Apply code-block background before selection so selection bg wins on selected text.
                let runs = if frontmatter_row == Some(FrontmatterRow::Property) {
                    let box_width = self.frontmatter.as_ref().map_or(0, |b| b.box_width);
                    box_runs(runs, box_width)
                } else if let Some(bw) = self.code_box_width.get(vl.logical_row).copied().flatten()
                {
                    box_runs(runs, bw)
                } else {
                    runs
                };

                // Every highlight this row carries, painted in one pass.
                // `OverlayKind`'s declaration order is the stacking order, so
                // "preview wins over selection" is a property of the enum
                // rather than of where the code happens to sit.
                let runs = {
                    // Skip the hidden `> ` and add the bar back, rather than
                    // zeroing the offset and letting the mapper credit the
                    // sigils as the cells the bar occupies. The credit is exact
                    // only for clusters whose width is column-independent: a tab
                    // consumes it, measuring to a nearer stop from the inflated
                    // column, and every overlay at or after it lands short by
                    // the bar. `click_to_logical_u16` already skips rather than
                    // credits — this is the same basis, in the same direction.
                    let gutter_off = self.gutter_insets.get(vl.logical_row).copied().unwrap_or(0);
                    let effective_start_col = if gutter_off > 0 && vl.first {
                        parsed.blockquote_sigil_end().unwrap_or(vl.chars.start)
                    } else {
                        vl.chars.start
                    };
                    let to_rendered = |col: usize| {
                        reveal::rendered_col_with_reveal(
                            logical_line,
                            parsed,
                            VisualSlice {
                                start_col: effective_start_col,
                                is_first: vl.first,
                                force_raw,
                            },
                            col,
                            cursor_col,
                        ) + gutter_off
                    };
                    let mut row_overlays: Vec<&Overlay> = self
                        .overlays
                        .iter()
                        .filter(|o| o.row == vl.logical_row)
                        .collect();
                    row_overlays.sort_by_key(|o| o.kind);

                    let mut runs = runs;
                    for o in row_overlays {
                        let start = to_rendered(o.start);
                        let mut end = to_rendered(o.end);
                        // A zero-width overlay would paint nothing — which is
                        // exactly the case where the user most needs to see
                        // where they are (an empty replacement previews a match
                        // as nothing at all). Give it one cell, like a caret.
                        if end == start && o.kind == OverlayKind::PreviewCurrent {
                            end = start + 1;
                        }
                        runs = mark_overlay(runs, start..end, o.kind);
                    }
                    runs
                };

                FrameRow {
                    logical_row: vl.logical_row,
                    first: vl.first,
                    runs,
                }
            })
            .collect();

        // The `EditorSnapshot` the last `update()` consumed guarantees
        // `cursor.0` is in-bounds for `parsed_buffer.lines` and
        // `layout.visual_lines()` — both were rebuilt from the same snapshot.
        // The one remaining edge case is an empty buffer (no rows at all).
        let mut cursor_cell = None;
        if focused
            && !self.parse_state.buf().lines.is_empty()
            && !self.layout.visual_lines().is_empty()
        {
            let cursor_vrow = self.cursor_vrow;
            // `get`, not an index: a cached row that outlived a layout change
            // must hide the caret for a frame, not panic.
            if let Some(vl) = self
                .layout
                .visual_lines()
                .get(cursor_vrow)
                .filter(|_| cursor_vrow >= scroll && cursor_vrow < scroll + height)
            {
                let parsed = &self.parse_state.buf().lines[cursor.0];
                let row_text = text.line(cursor.0).unwrap_or_default();
                let logical_line = row_text.as_ref();
                let force_raw = self.is_force_raw(cursor.0);
                let rendered_col = reveal::rendered_cursor_col_with(
                    logical_line,
                    parsed,
                    vl.chars.start,
                    cursor.1,
                    vl.first,
                    force_raw,
                );
                cursor_cell = Some((rendered_col as u16, (cursor_vrow - scroll) as u16));
            }
        }
        EditorFrame {
            rows,
            cursor: cursor_cell,
        }
    }

    /// Test accessor: the kinds vector of the current parsed buffer.
    /// Used by the proptest harness to assert incremental = full parse.
    pub fn parsed_buffer_kinds(
        &self,
    ) -> &[crate::logic::editor::parse_incremental::LineConstructKind] {
        &self.parse_state.buf().kinds
    }

    /// Test accessor: the parsed lines of the current parsed buffer.
    pub fn parsed_buffer_lines(&self) -> &[crate::logic::editor::markdown::ParsedLine] {
        &self.parse_state.buf().lines
    }

    /// Test accessor: the rendered-position bitmask cache.
    /// Used by tests to construct a fresh `WordWrapLayout` from the same
    /// masks the view is using, for equivalence checks.
    #[cfg(test)]
    pub(crate) fn rendered_cache_for_testing(&self) -> &[Vec<bool>] {
        &self.rendered_cache
    }

    #[cfg(test)]
    pub(crate) fn code_box_width_for_testing(&self) -> &[Option<u16>] {
        &self.code_box_width
    }

    #[cfg(test)]
    pub(crate) fn gutter_insets_for_testing(&self) -> &[usize] {
        &self.gutter_insets
    }

    /// Whether `row` renders raw, with no markdown styling: a row of a fenced
    /// code block or of a frontmatter block.
    fn is_force_raw(&self, row: usize) -> bool {
        self.is_in_code_block(row)
            || self
                .frontmatter
                .as_ref()
                .is_some_and(|block| block.lines.contains(&row))
    }

    /// Re-lay the frontmatter block's rows with the rows `fm_hidden` names
    /// hidden, leaving every other row alone. Folding or opening the block
    /// changes how many visual lines sit above the rest of the note, so a view
    /// scrolled below the block moves by the difference and keeps showing the
    /// same text.
    fn relayout_frontmatter(&mut self, text: &crate::ropetext::Text) {
        let Some(rows) = self.frontmatter.as_ref().map(|b| b.lines.clone()) else {
            return;
        };
        if rows.end > self.layout.row_count() || !self.layout.describes(text) {
            return;
        }
        let top = self.viewport.top();
        let below = self.layout.row_start(rows.end);
        let before = self.layout.visual_line_count();
        let hints = row_hints(
            &self.rendered_cache,
            &self.gutter_insets,
            &self.image_reserves,
            self.fm_hidden.as_ref(),
            self.tables.no_wrap(),
        );
        self.layout.relayout_rows(text, &hints, rows, 0);
        let delta = self.layout.visual_line_count() as isize - before as isize;
        if delta != 0 && below.is_some_and(|start| top >= start) {
            self.viewport.scroll_by(&self.layout, delta);
        }
    }

    /// Re-lay every row whose pad lines differ from `image_reserves`, and
    /// every row `flipped` marks (its rendered mask changed), leaving every
    /// other row alone. Like [`Self::relayout_frontmatter`], a view
    /// scrolled below a changed row moves by the difference and keeps showing
    /// the same text.
    ///
    /// Skipped while a `Layout::unwrapped` stub is installed: the background
    /// job captured the reserves, and `install_full_layout` comes back here.
    fn relayout_reserved_rows(&mut self, text: &crate::ropetext::Text, flipped: &[bool]) {
        // Never handed reserves (the TUI): no row can hold a pad.
        if self.image_reserves.is_empty()
            || self.layout_pending.is_some()
            || !self.layout.describes(text)
        {
            return;
        }
        let rows = self.layout.row_count();
        let mut laid = vec![0; rows];
        for line in self.layout.visual_lines().iter().filter(|l| l.pad) {
            if let Some(count) = laid.get_mut(line.logical_row) {
                *count += 1;
            }
        }
        let hints = row_hints(
            &self.rendered_cache,
            &self.gutter_insets,
            &self.image_reserves,
            self.fm_hidden.as_ref(),
            self.tables.no_wrap(),
        );
        // A hidden row lays out no pads, whatever it reserves.
        let wanted = |row: usize| {
            hints
                .get(row)
                .filter(|h| !h.hidden)
                .map_or(0, |h| h.reserve)
        };
        let stale =
            |row: usize| laid[row] != wanted(row) || flipped.get(row).copied().unwrap_or(false);
        let mut changed = false;
        let mut row = 0;
        while row < rows {
            if !stale(row) {
                row += 1;
                continue;
            }
            let start = row;
            while row < rows && stale(row) {
                row += 1;
            }
            let top = self.viewport.top();
            let below = self.layout.row_start(row);
            let before = self.layout.visual_line_count();
            self.layout.relayout_rows(text, &hints, start..row, 0);
            changed = true;
            let delta = self.layout.visual_line_count() as isize - before as isize;
            if delta != 0 && below.is_some_and(|start| top >= start) {
                self.viewport.scroll_by(&self.layout, delta);
            }
        }
        if changed {
            // The caret's visual row was cached by `update` against the
            // layout before the pads changed: find it again, as `update`
            // does, and keep it on screen.
            let (row, col) = self.cursor_snapshot;
            self.cursor_vrow = text
                .position(row, Column::new(col))
                .map(|at| self.layout.visual_row_of(at))
                .unwrap_or(self.cursor_vrow);
            if !self.detached {
                self.viewport.follow_row(self.cursor_vrow);
            }
        }
    }

    /// Size the frontmatter box to its widest property row, capped at the
    /// pane width, as a code box is sized.
    fn refresh_frontmatter_box_width(&mut self, text: &crate::ropetext::Text, width: u16) {
        let Some(block) = self.frontmatter.as_mut() else {
            return;
        };
        let widest = (block.lines.start + 1..block.lines.end.saturating_sub(1))
            .filter_map(|row| text.line(row))
            .map(|line| crate::logic::editor::markdown::raw_display_width(&line))
            .max()
            .unwrap_or(0);
        block.box_width = widest.min(width as usize) as u16;
    }

    pub(crate) fn is_in_code_block(&self, row: usize) -> bool {
        // Every line inside any fenced block renders force-raw (no markdown
        // re-styling, distinct fg color). Previously this checked only the
        // fence the cursor was sitting in, so fenced blocks elsewhere in
        // the buffer looked like plain text until the cursor moved into
        // them.
        self.fence_ranges.iter().any(|r| r.contains(&row))
    }

    /// Rebuild `code_box_width` from the current parse kinds and snapshot
    /// lines. Box width per block = max rendered display width of its lines,
    /// capped at `width`.
    fn rebuild_code_box_width(&mut self, text: &crate::ropetext::Text, width: u16) {
        let mut out = vec![None; text.line_count()];
        let ranges = crate::logic::editor::parse_incremental::code_block_ranges_from_kinds(
            &self.parse_state.buf().kinds,
        );
        for r in ranges {
            let mut max_w = 0usize;
            for row in r.clone() {
                if let Some(line) = text.line(row) {
                    max_w = max_w.max(crate::logic::editor::markdown::raw_display_width(&line));
                }
            }
            let boxed = (max_w.min(width as usize)) as u16;
            for row in r {
                if row < out.len() {
                    out[row] = Some(boxed);
                }
            }
        }
        self.code_box_width = out;
    }

    /// Update `code_box_width` for just the code-block range(s) overlapping
    /// `damaged` — the incremental-path sibling of `rebuild_code_box_width`.
    /// Safe because the structural guards in `try_incremental_parse` already
    /// refuse to splice an edit that adds, removes, or moves a code-block
    /// boundary; a block that doesn't overlap the edit can only have kept
    /// the same lines it had before, so its width can't have changed. A
    /// block's own content growing or shrinking *can* change its width, and
    /// that only happens inside `damaged`.
    fn patch_code_box_width(
        &mut self,
        text: &crate::ropetext::Text,
        width: u16,
        damaged: std::ops::Range<usize>,
    ) {
        let ranges = crate::logic::editor::parse_incremental::code_block_ranges_from_kinds(
            &self.parse_state.buf().kinds,
        );
        for r in ranges {
            if r.start >= damaged.end || r.end <= damaged.start {
                continue; // no overlap — this block's width can't have changed
            }
            let mut max_w = 0usize;
            for row in r.clone() {
                if let Some(line) = text.line(row) {
                    max_w = max_w.max(crate::logic::editor::markdown::raw_display_width(&line));
                }
            }
            let boxed = (max_w.min(width as usize)) as u16;
            for row in r {
                if let Some(entry) = self.code_box_width.get_mut(row) {
                    *entry = Some(boxed);
                }
            }
        }
    }

    /// Hold the table reveal while a drag runs over the note (rule 13a):
    /// the revealed table stays as it is, and no grid changes its look.
    /// Releasing it lets the next update decide again.
    pub fn hold_table_reveal(&mut self, hold: bool) {
        self.tables.hold(hold);
    }

    #[cfg(test)]
    pub(crate) fn table_rows_for_testing(&self) -> Vec<Range<usize>> {
        self.tables.rows().collect()
    }

    #[cfg(test)]
    pub(crate) fn revealed_table_for_testing(&self) -> Option<Range<usize>> {
        self.tables.revealed_rows()
    }

    /// Lay out the table revealed at the capture of a background layout
    /// (`captured`) and the table revealed now again, with the current
    /// hints. Between capture and install the text did not change, so only
    /// a reveal can change a hint, and only on those two tables.
    fn relayout_revealed_tables(
        &mut self,
        text: &crate::ropetext::Text,
        captured: Option<Range<usize>>,
    ) {
        let now = self.tables.revealed_rows();
        if self.tables.is_empty() || captured == now || !self.layout.describes(text) {
            return;
        }
        let hints = row_hints(
            &self.rendered_cache,
            &self.gutter_insets,
            &self.image_reserves,
            self.fm_hidden.as_ref(),
            self.tables.no_wrap(),
        );
        for rows in [captured, now].into_iter().flatten() {
            self.layout.relayout_rows(text, &hints, rows, 0);
        }
    }

    /// Rebuild `gutter_insets` from parse state + cursor. A blockquote row
    /// that is not the cursor row reserves `depth + 1` cols for the bar; the
    /// cursor row reserves 0 (its markers are revealed raw). Full
    /// `O(row_count)` rebuild — see `patch_gutter_insets` for the
    /// incremental-path sibling that only touches the rows that can
    /// plausibly have changed.
    fn rebuild_gutter_insets(&mut self, row_count: usize, cursor_row: usize) {
        let parsed = &self.parse_state.buf().lines;
        self.gutter_insets = (0..row_count)
            .map(|row| {
                if row == cursor_row {
                    return 0;
                }
                match parsed.get(row).and_then(|p| p.blockquote_depth()) {
                    Some(d) => crate::logic::editor::markdown::blockquote_gutter_width(d),
                    None => 0,
                }
            })
            .collect();
    }

    /// Update `gutter_insets` for exactly `rows`, in place. Safe whenever
    /// the parse took the incremental splice path: the structural guards in
    /// `try_incremental_parse` (opener-shape / lazy-depth) already refuse
    /// to splice an edit that could change a row's blockquote depth, so the
    /// only thing that can legitimately change `gutter_insets` between two
    /// incrementally-linked frames is which row the cursor is on.
    fn patch_gutter_insets(&mut self, rows: &[usize], cursor_row: usize) {
        let parsed = &self.parse_state.buf().lines;
        for &row in rows {
            let inset = if row == cursor_row {
                0
            } else {
                match parsed.get(row).and_then(|p| p.blockquote_depth()) {
                    Some(d) => crate::logic::editor::markdown::blockquote_gutter_width(d),
                    None => 0,
                }
            };
            if let Some(entry) = self.gutter_insets.get_mut(row) {
                *entry = inset;
            }
        }
    }

    /// Markdown-aware mouse click: maps a rendered screen column to
    /// the correct logical column, accounting for hidden markdown
    /// sigils (links, bold markers, etc.).
    ///
    /// Reads `self`'s view-internal caches (`layout`, `lines_snapshot`,
    /// `parsed_buffer`), all rebuilt from the same `EditorSnapshot`
    /// in the last `update()` call. The snapshot invariant guarantees
    /// `vl.logical_row` is a valid index into both `lines_snapshot`
    /// and `parsed_buffer.lines`, so direct indexing is safe — the
    /// previous defensive `(Some, Some) else fallback` block (Fix #2
    /// in the holistic review) is no longer needed.
    /// Map a screen-relative click (row/col offset from the editor's
    /// top-left corner) to logical (row, col). Owns the
    /// visual-scroll-offset arithmetic so callers do not reach into
    /// viewport's top — the view knows where it is scrolled.
    pub fn click_at_screen(&self, screen_row: usize, screen_col: usize) -> (u16, u16) {
        let vrow = screen_row + self.viewport.top();
        self.click_to_logical_u16(vrow, screen_col)
    }

    /// The logical (row, col) of the text drawn in screen cell
    /// (`screen_row`, `screen_col`), or `None` when the cell draws no text:
    /// below the last row, on a pad line, in a gutter, or right of the text on
    /// its visual row. Unlike [`Self::click_at_screen`] it never clamps to the nearest
    /// text, so a host can ask what lies under the pointer without placing
    /// the caret.
    pub fn text_at_screen(&self, screen_row: usize, screen_col: usize) -> Option<(usize, usize)> {
        let vrow = screen_row + self.viewport.top();
        let vl = self.layout.visual_lines().get(vrow)?;
        if vl.pad {
            return None;
        }
        let (row, col, end, gutter) = self.cell_to_logical(vrow, screen_col);
        (screen_col >= gutter && col < end).then_some((row, col))
    }

    fn click_to_logical_u16(&self, vrow: usize, vcol: usize) -> (u16, u16) {
        if self.layout.visual_lines().is_empty() {
            return (0, 0);
        }
        let vrow = vrow.min(self.layout.visual_lines().len() - 1);
        // A click on a pad line (over an inline image) lands on the start of
        // the row the pads are reserved under, as `Layout::position_at_cell`
        // does.
        let vl = &self.layout.visual_lines()[vrow];
        if vl.pad {
            return (vl.logical_row.min(u16::MAX as usize) as u16, 0);
        }
        let (row, logical_col, end, _) = self.cell_to_logical(vrow, vcol);
        let row_u16 = row.min(u16::MAX as usize) as u16;
        // Clamp to the visual line clicked. `rendered_col_to_logical_with` maps a
        // cell to a column in the whole logical row, so a click in the blank
        // space right of a soft-wrapped line walks straight into the span of the
        // line below and the cursor lands a row further on than the one under the
        // pointer. `crate::ropetext::Layout::position_at_cell` clamps for this reason;
        // this is the TUI's own mapper and had drifted from it.
        let logical_col = logical_col.min(end);
        let col = logical_col.min(u16::MAX as usize) as u16;
        (row_u16, col)
    }

    /// Map cell `vcol` of visual line `vrow` (which must exist) to its
    /// logical row and its unclamped logical column, with the visual line's
    /// end column and the row's gutter width.
    fn cell_to_logical(&self, vrow: usize, vcol: usize) -> (usize, usize, usize, usize) {
        let vl = &self.layout.visual_lines()[vrow];
        let row_text = self.text_snapshot.line(vl.logical_row).unwrap_or_default();
        let logical_line = row_text.as_ref();
        let parsed = &self.parse_state.buf().lines[vl.logical_row];
        let force_raw = self.is_force_raw(vl.logical_row);
        let gutter = self
            .gutter_insets
            .get(vl.logical_row)
            .copied()
            .unwrap_or(self.cursor_vrow);
        let vcol = vcol.saturating_sub(gutter);
        // When a blockquote gutter is drawn (gutter > 0), the ">" and space
        // sigil chars are hidden and replaced by the "│ " bar. On the first
        // visual line, skip those hidden sigil chars so that rendered_col 0
        // maps to the first content char, not to the hidden ">".
        let effective_start_col = if gutter > 0 && vl.first {
            parsed.blockquote_sigil_end().unwrap_or(vl.chars.start)
        } else {
            vl.chars.start
        };
        // The same rule the render loop uses to decide `cursor_col`: only the
        // caret's own row is revealed, so only there does the mapping have to
        // account for a revealed element's sigils occupying cells.
        let reveal_col =
            (vl.logical_row == self.cursor_snapshot.0).then_some(self.cursor_snapshot.1);
        let logical_col = reveal::rendered_col_to_logical_with(
            logical_line,
            parsed,
            VisualSlice {
                start_col: effective_start_col,
                is_first: vl.first,
                force_raw,
            },
            vcol,
            reveal_col,
        );
        (vl.logical_row, logical_col, vl.chars.end, gutter)
    }

    #[cfg(test)]
    pub(crate) fn click_to_logical_for_testing(&self, vrow: usize, vcol: usize) -> (u16, u16) {
        self.click_to_logical_u16(vrow, vcol)
    }
}

impl Default for EditorDisplay {
    fn default() -> Self {
        Self::new()
    }
}

/// Per-row hints for the layout: what the syntax layer draws, how far each
/// row is inset by its gutter, and how many pad lines it reserves below.
///
/// Built per rebuild rather than stored, because both halves already live on the
/// view and a third copy would be a third thing to keep in step.
///
/// `pub(crate)`: the background wrap task spawned by the owning
/// `TextEditorComponent` (`mod.rs`) rebuilds the same hints from a
/// [`PendingLayoutJob`]'s owned `rendered_cache`/`gutter_insets`/`image_reserves` clones —
/// `RowHints` borrows, so it cannot cross the `tokio::spawn` boundary
/// itself and has to be reconstructed on the other side from owned data.
pub(crate) fn row_hints<'a>(
    rendered: &'a [Vec<bool>],
    insets: &'a [usize],
    reserves: &[usize],
    hidden: Option<&Range<usize>>,
    no_wrap: &[bool],
) -> Vec<RowHints<'a>> {
    let rows = rendered.len().max(insets.len()).max(reserves.len());
    (0..rows)
        .map(|row| RowHints {
            visible: rendered.get(row).map(Vec::as_slice).unwrap_or(&[]),
            inset: insets.get(row).copied().unwrap_or(0),
            hidden: hidden.is_some_and(|rows| rows.contains(&row)),
            reserve: reserves.get(row).copied().unwrap_or(0),
            no_wrap: no_wrap.get(row).copied().unwrap_or(false),
        })
        .collect()
}

/// The rows, in the new numbering, from the first to the last whose entry
/// differs between `old` and `new` outside `damage`, the rows the edit
/// replaced. `old` holds one entry per row before the edit, and `new` one
/// entry per row after it, with `delta` more rows. `None` when no row
/// outside the edit changed, or when `old` was not kept.
fn changed_rows<T: PartialEq>(
    old: &[T],
    new: &[T],
    damage: &Range<usize>,
    delta: isize,
) -> Option<Range<usize>> {
    if old.is_empty() || new.len() as isize != old.len() as isize + delta {
        return None;
    }
    let before = (0..damage.start.min(new.len())).filter(|&row| old.get(row) != new.get(row));
    let after = (damage.end..new.len()).filter(|&row| {
        let old_row = row as isize - delta;
        usize::try_from(old_row).ok().and_then(|r| old.get(r)) != new.get(row)
    });
    let mut changed = before.chain(after);
    let first = changed.next()?;
    Some(first..changed.last().unwrap_or(first) + 1)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::num::NonZeroU64;

    /// A 40-wide pane `h` rows tall, as `(width, height)`.
    pub(crate) fn rect(h: u16) -> (u16, u16) {
        (40, h)
    }

    /// Test-only wrapper that builds an `EditorSnapshot::borrowed`
    /// from the legacy `(lines, cursor, generation)` shape, so the
    /// hundreds of existing call sites don't each have to construct
    /// the snapshot inline.
    ///
    /// Mirrors `snapshot_from_backend`'s producer-side cursor clamp,
    /// so tests that pass an intentionally-stale `cursor` (e.g. the
    /// regression for the Nvim shrink panic) still exercise the
    /// real production path: producer clamps, render trusts.
    /// Tests describe buffers as rows; the view takes the text they make up.
    fn text_of(lines: &[String]) -> crate::ropetext::Text {
        crate::ropetext::Text::from(lines.join("\n").as_str())
    }

    /// Two reports between one pair of frames, the second changing the line
    /// count above the first — the first report's row has moved by the time the
    /// hull is used.
    #[test]
    fn damage_reported_twice_across_a_line_change_is_renumbered() {
        let mut v = EditorDisplay::new();
        // An edit at row 10, then a newline inserted at row 0, which pushes the
        // first edit's row down to 11.
        v.note_damage(10..11, 0);
        v.note_damage(0..2, 1);
        let hull = v.reported_damage.clone().expect("both edits were reported");
        assert!(
            hull.contains(&11),
            "row 10 became row 11; the hull reported was {hull:?}"
        );
    }

    /// Does the engine's `position_at_cell` agree with the TUI's own click
    /// mapper?
    ///
    /// The two compute the same thing by different routes — the TUI walks
    /// rendered columns through `MarkdownSpanner`, the engine walks the same
    /// information as `RowHints` (a visibility mask plus a gutter inset). Keeping
    /// two of these in sync by hand is what let the wrap-clamp drift out of the
    /// TUI copy in the first place. This says where they still differ, and is the
    /// gate for deleting one of them.
    ///
    /// **Currently fails, with six disagreements of exactly two kinds** — and
    /// neither is an algorithmic mismatch. The engine does honour concealment;
    /// `cell_of` skips masked-out chars. What it lacks is data the TUI mapper
    /// holds:
    ///
    /// 1. **Blockquote sigil skip.** On `> quoted ...`, cells 0-2 map to column 2
    ///    in the TUI (it skips the `> ` via `blockquote_sigil_end` on a first
    ///    visual line) and to 0 in the engine, which applies only `inset`. Mark
    ///    those sigil chars invisible in `rendered_cache` and the engine reaches
    ///    2 on its own.
    /// 2. **Tie-breaking at the edge of a concealed run** — which side a click
    ///    between a hidden run and its neighbour falls to. Needs stating as a
    ///    rule in `position_at_cell`, not reproducing.
    ///
    /// A translation layer between the two mappers is the wrong answer — it adds
    /// the seam this exists to remove. But so, for now, is fixing the hints:
    /// `row_hints` feeds `Layout::compute`/`relayout_rows` at six sites, so the
    /// visibility mask is the **wrapping** input. Marking the sigil chars
    /// invisible would change where every line breaks, editor-wide, to fix where
    /// clicks land. The render snapshots would catch it, but that is a re-wrap,
    /// not a tidy-up.
    ///
    /// So this test's job is to be a tripwire, not a plan: it fails if the two
    /// mappers drift *further* apart. Unify them only when the mask has to change
    /// for some other reason, at which point it comes along nearly free. Run with
    /// `--ignored`.
    ///
    /// (An earlier version of this test reported 23 disagreements and concluded
    /// the engine ignored concealment. It parked the cursor on the row under
    /// test, and the cursor's row is *revealed* — so it compared concealment
    /// against its own suspension.)
    /// Now green, and it is the precondition for deleting `click_to_logical_u16`:
    /// the engine's mapper may replace the TUI's exactly when the two agree.
    /// Closing the last six took a change on each side — the TUI resolving a
    /// cell to the drawn column *after* a concealed run rather than to the run's
    /// head, and `position_at_cell` dropping a short circuit that returned the
    /// row's first char for any cell inside the inset, skipping the very loop
    /// that walks past a blockquote's hidden `> `.
    #[test]
    fn the_engine_and_the_tui_click_mappers_agree() {
        let corpus: Vec<Vec<String>> = vec![
            vec!["plain short".to_string()],
            vec!["a long paragraph that certainly wraps more than once here".to_string()],
            vec!["> quoted line that is long enough to wrap at this width".to_string()],
            vec!["- list item with enough text on it to wrap somewhere".to_string()],
            vec!["**bold** and *italic* markers that get concealed".to_string()],
            vec!["# heading that runs on long enough to wrap around".to_string()],
        ];

        let mut disagreements = Vec::new();
        for lines in &corpus {
            // Park the cursor on an appended trailing row: the cursor's row is
            // *revealed* (sigils shown raw), so testing the row it sits on
            // compares concealment against its own suspension.
            let mut lines = lines.clone();
            lines.push(String::new());
            let park = lines.len() - 1;
            let mut v = EditorDisplay::new();
            update_view(&mut v, &lines, (park, 0), rect(20), 1, None);
            let text = v.text_snapshot.clone();
            let hints = row_hints(
                &v.rendered_cache,
                &v.gutter_insets,
                &v.image_reserves,
                v.fm_hidden.as_ref(),
                v.tables.no_wrap(),
            );
            for vrow in 0..v.layout.visual_lines().len() {
                for vcol in 0..24 {
                    let (tui_row, tui_col) = v.click_to_logical_for_testing(vrow, vcol);
                    let engine = v.layout.position_at_cell(
                        &text,
                        &hints,
                        crate::ropetext::Cell {
                            row: vrow,
                            column: vcol,
                        },
                    );
                    let engine = engine.map(|p| (p.row() as u16, p.column().get() as u16));
                    if engine != Some((tui_row, tui_col)) {
                        disagreements.push(format!(
                            "{:?} vrow={vrow} vcol={vcol}: tui={:?} engine={:?}",
                            lines[0],
                            (tui_row, tui_col),
                            engine
                        ));
                    }
                }
            }
        }
        assert!(
            disagreements.is_empty(),
            "{} disagreements, first 5:\n{}",
            disagreements.len(),
            disagreements
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn a_preview_that_cannot_place_the_cursor_leaves_the_viewport_alone() {
        // `render` pairs the replace preview's rows with the real buffer's
        // cursor. A replacement shorter than what it replaces puts that cursor
        // past the end of the previewed row, and answering "visual row 0" threw
        // the note to the top mid-keystroke.
        let mut lines: Vec<String> = (0..200).map(|i| format!("row {i} plain text")).collect();
        lines[150] = "  the configuration value goes here".to_string();

        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (150, 25), rect(20), 1, None);
        let scrolled = v.viewport.top();
        assert!(scrolled > 0, "fixture must have scrolled away from the top");

        // The preview: that row shrinks below the cursor's column.
        let mut preview = lines.clone();
        preview[150] = "  the cfg value".to_string();
        update_view(&mut v, &preview, (150, 25), rect(20), 2, None);

        assert_eq!(
            v.viewport.top(),
            scrolled,
            "the viewport must not jump to the top of the note"
        );
    }

    #[test]
    fn a_click_past_the_end_of_a_wrapped_line_stays_on_that_line() {
        // Clicking the blank space to the right of a soft-wrapped line must land
        // at the end of the line clicked, not inside the continuation below it.
        // `crate::ropetext::Layout::position_at_cell` clamps for exactly this reason;
        // this mapper is the TUI's own copy and had drifted from it.
        let lines = vec![
            "a long paragraph that will certainly wrap more than once at this width".to_string(),
        ];
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), rect(20), 1, None);

        let first = v.layout.visual_lines()[0].clone();
        assert!(
            v.layout.visual_lines().len() > 1,
            "fixture must actually wrap"
        );

        // Far to the right of anything drawn on the first visual line.
        let (row, col) = v.click_to_logical_for_testing(0, 60);
        assert_eq!(row, 0);
        assert!(
            (col as usize) <= first.chars.end,
            "clicked past visual line 0 (chars {:?}) and landed at column {col}",
            first.chars
        );
    }

    /// A newline patched into the layout must give the same layout a fresh
    /// compute would.
    ///
    /// The layout no longer gives up when the line count changes — it patches the
    /// damaged rows and renumbers the rest by the delta. That renumbering is the
    /// part with no second opinion anywhere: a wrong `logical_row` on the rows
    /// *after* the edit paints the right text against the wrong line, and every
    /// existing test looks at the edited row.
    #[test]
    fn a_newline_patches_the_layout_to_match_a_fresh_one() {
        // Rows long enough to wrap at width 20, so the visual lines outnumber the
        // logical rows and a renumbering slip cannot hide.
        let lines: Vec<String> = (0..12)
            .map(|i| format!("row {i} with enough words on it to wrap at this width"))
            .collect();
        let mut split = lines.clone();
        let tail = split[5].split_off(10);
        split.insert(6, tail);

        let mut patched = EditorDisplay::new();
        update_view(&mut patched, &lines, (5, 0), rect(20), 1, None);
        patched.note_damage(5..7, 1);
        update_view(&mut patched, &split, (6, 0), rect(20), 2, None);

        let mut fresh = EditorDisplay::new();
        update_view(&mut fresh, &split, (6, 0), rect(20), 1, None);

        let patched_lines: Vec<_> = patched
            .layout
            .visual_lines()
            .iter()
            .map(|vl| (vl.logical_row, vl.bytes.clone(), vl.first))
            .collect();
        let fresh_lines: Vec<_> = fresh
            .layout
            .visual_lines()
            .iter()
            .map(|vl| (vl.logical_row, vl.bytes.clone(), vl.first))
            .collect();
        assert_eq!(
            patched_lines, fresh_lines,
            "patching a newline must land where a full recompute would"
        );
    }

    pub(crate) fn update_view(
        v: &mut EditorDisplay,
        lines: &[String],
        cursor: (usize, usize),
        rect: (u16, u16),
        generation: u64,
        selection: Option<((usize, usize), (usize, usize))>,
    ) {
        // Selection reaches the view as an **overlay** now.
        let rev = NonZeroU64::new(generation.max(1)).unwrap();
        let clamped = if lines.is_empty() {
            (0, 0)
        } else {
            (cursor.0.min(lines.len() - 1), cursor.1)
        };
        let snap = crate::logic::editor::snapshot::EditorSnapshot::borrowed(lines, clamped, rev);
        v.update_sized(&snap, rect.0, rect.1);
        let overlays = match selection {
            Some(((sr, sc), (er, ec))) => (sr..=er)
                .map(|row| {
                    Overlay::new(
                        row,
                        if row == sr { sc } else { 0 },
                        if row == er { ec } else { usize::MAX },
                        OverlayKind::Selection,
                    )
                })
                .collect(),
            None => Vec::new(),
        };
        v.set_overlays(overlays);
    }

    /// Build a freshly-updated view from `lines` with the cursor at
    /// `cursor` and the given editor `width`, using the real snapshot +
    /// `update()` path. Height is fixed at 24.
    pub(crate) fn make_view_for_lines(
        lines: &[String],
        cursor: (usize, usize),
        width: u16,
    ) -> EditorDisplay {
        let mut v = EditorDisplay::new();
        update_view(&mut v, lines, cursor, (width, 24), 1, None);
        v
    }

    pub(crate) fn frame_row_text(row: &crate::logic::editor::frame::FrameRow) -> String {
        row.runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// The text of the runs carrying `kind` on frame row `row`.
    fn marked(v: &EditorDisplay, row: usize, kind: OverlayKind) -> Vec<String> {
        v.frame(60, true).rows[row]
            .runs
            .iter()
            .filter(|r| r.overlays.contains(kind))
            .map(|r| r.text.clone())
            .collect()
    }

    pub(super) fn rows(text: &[&str]) -> Vec<String> {
        text.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_marker_turns_red_when_its_definition_goes_and_back_when_it_returns() {
        let mut lines = rows(&["a [^x] b", "", "[^x]: def"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (2, 9), (60, 24), 1, None);
        assert!(marked(&v, 0, OverlayKind::BrokenFootnote).is_empty());
        // The marker draws its number.
        assert_eq!(marked(&v, 0, OverlayKind::FollowTarget), vec!["¹"]);

        lines[2].clear();
        update_view(&mut v, &lines, (2, 0), (60, 24), 2, None);
        assert!(v.last_parse_was_incremental, "row 0 is not re-parsed");
        assert_eq!(marked(&v, 0, OverlayKind::BrokenFootnote), vec!["¹"]);

        lines[2] = "[^x]: def".to_string();
        update_view(&mut v, &lines, (2, 9), (60, 24), 3, None);
        assert!(v.last_parse_was_incremental, "row 0 is not re-parsed");
        assert!(marked(&v, 0, OverlayKind::BrokenFootnote).is_empty());
    }

    #[test]
    fn a_label_in_another_case_is_defined() {
        let lines = rows(&["a [^X  Y] b", "", "[^x y]: def"]);
        let v = make_view_for_lines(&lines, (2, 0), 60);
        assert!(marked(&v, 0, OverlayKind::BrokenFootnote).is_empty());
    }

    #[test]
    fn a_marker_under_the_caret_is_not_marked_broken() {
        let lines = rows(&["a [^x] b"]);
        let v = make_view_for_lines(&lines, (0, 3), 60);
        assert!(marked(&v, 0, OverlayKind::BrokenFootnote).is_empty());
    }

    #[test]
    fn a_marker_in_the_frontmatter_is_plain_text() {
        let lines = rows(&["---", "k: [^x]", "---", "body"]);
        let v = make_view_for_lines(&lines, (3, 0), 60);
        assert!(v.overlays.iter().all(|o| o.row != 1), "{:?}", v.overlays);
    }

    #[test]
    fn no_marker_is_broken_before_the_full_parse_lands() {
        let mut lines = rows(&["a [^x] b"]);
        lines.extend((0..1000).map(|i| format!("p {i}")));
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (5, 0), (60, 24), 1, None);
        assert!(v.parse_state.is_placeholder());
        assert!(marked(&v, 0, OverlayKind::BrokenFootnote).is_empty());

        v.install_full_parse(1, ParsedBuffer::parse_lines(&lines));
        update_view(&mut v, &lines, (5, 0), (60, 24), 1, None);
        assert_eq!(marked(&v, 0, OverlayKind::BrokenFootnote), vec!["¹"]);
    }

    #[test]
    fn the_facet_override_decides_definedness() {
        let lines = rows(&["a [^x] b"]);
        let mut v = EditorDisplay::new();
        v.set_footnote_source(source("a [^x] b\n\n[^x]: d"));
        update_view(&mut v, &lines, (0, 0), (60, 24), 1, None);
        assert!(marked(&v, 0, OverlayKind::BrokenFootnote).is_empty());

        v.set_footnote_source(source("a [^x] b"));
        update_view(&mut v, &lines, (0, 0), (60, 24), 1, None);
        assert_eq!(marked(&v, 0, OverlayKind::BrokenFootnote), vec!["¹"]);
    }

    // ── footnote numbers (Task 12) ──────────────────────────────────────

    /// The footnote model of the whole note `text`, as a facet view hands
    /// it to a chunk.
    fn source(text: &str) -> Option<std::sync::Arc<kimun_core::note::scan::Footnotes>> {
        Some(std::sync::Arc::new(
            crate::logic::editor::footnote::note_footnotes(text),
        ))
    }

    /// A whole note where label `c` takes number `n`: `n - 1` other labels
    /// come first, and `c` has a definition.
    fn numbered_c(n: usize) -> Option<std::sync::Arc<kimun_core::note::scan::Footnotes>> {
        let before: String = (1..n).map(|i| format!("[^o{i}] ")).collect();
        source(&format!("{before}see [^c]\n\n[^c]: d"))
    }

    #[test]
    fn a_source_change_reports_a_change() {
        let lines = rows(&["see [^c]", "end"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (1, 0), (40, 24), 1, None);
        let three = numbered_c(3);
        assert!(v.set_footnote_source(three.clone()));
        assert!(!v.set_footnote_source(three), "the same model");
        assert!(!v.set_footnote_source(numbered_c(3)), "an equal model");
        assert!(v.set_footnote_source(numbered_c(4)));
        assert!(v.set_footnote_source(None));
    }

    /// The drawn text of each visual line of logical row `row`, in a frame
    /// tall enough for every row of the tests below.
    fn drawn(v: &EditorDisplay, row: usize) -> Vec<String> {
        v.frame(40, true)
            .rows
            .iter()
            .filter(|r| r.logical_row == row)
            .map(frame_row_text)
            .collect()
    }

    /// `head`, 20 filler paragraphs, then `last`: each its own block, so
    /// an edit of `head` parses no row near `last` again.
    fn far(head: &str, last: &str) -> Vec<String> {
        let mut lines = vec![head.to_string(), String::new()];
        for i in 0..20 {
            lines.push(format!("filler {i}"));
            lines.push(String::new());
        }
        lines.push(last.to_string());
        lines
    }

    #[test]
    fn markers_are_numbered_in_order_of_first_use() {
        let lines = rows(&["a[^x] b[^y] c[^x]", "", "[^x]: 1", "[^y]: 2", "end"]);
        let v = make_view_for_lines(&lines, (4, 0), 40);
        assert_eq!(drawn(&v, 0), ["a¹ b² c¹"]);
        assert_eq!(drawn(&v, 2), ["¹ 1"]);
        assert_eq!(drawn(&v, 3), ["² 2"]);
        assert_eq!(v.footnote_number("y"), Some(2));
    }

    #[test]
    fn a_marker_typed_above_renumbers_a_far_row() {
        let mut lines = far("top", "end[^b]");
        let last = lines.len() - 1;
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (40, 60), 1, None);
        assert_eq!(drawn(&v, last), ["end¹"]);
        lines[0] = "top[^a]".to_string();
        update_view(&mut v, &lines, (0, 7), (40, 60), 2, None);
        assert!(
            v.last_parse_was_incremental,
            "the edit took the splice path"
        );
        assert_eq!(drawn(&v, last), ["end²"]);
        assert_eq!(drawn(&v, 0), ["top¹"]);
        // `¹` to `²` keeps the far row's width: no full rebuild.
        assert!(
            matches!(v.last_text_change, TextChangeKind::Incremental(_)),
            "{:?}",
            v.last_text_change
        );
    }

    #[test]
    fn an_edit_on_a_marker_row_keeps_its_number() {
        let mut lines = rows(&["a [^x] b", "", "[^x]: def"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (40, 24), 1, None);
        assert_eq!(drawn(&v, 0), ["a ¹ b"]);
        lines[0] = "a [^x] bc".to_string();
        update_view(&mut v, &lines, (0, 9), (40, 24), 2, None);
        assert!(v.last_parse_was_incremental);
        assert_eq!(drawn(&v, 0), ["a ¹ bc"], "the spliced row is stamped again");
    }

    #[test]
    fn the_tenth_label_rewraps_a_far_row() {
        let head = "[^a] [^b] [^c] [^d] [^e] [^f] [^g] [^h]";
        // `⁹` and 39 more cells: exactly the 40 columns.
        let last_line = format!("[^i]{}", "x".repeat(39));
        let mut lines = far(head, &last_line);
        let last = lines.len() - 1;
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (1, 0), (40, 60), 1, None);
        assert_eq!(drawn(&v, last).len(), 1, "{:?}", drawn(&v, last));
        assert!(drawn(&v, last)[0].starts_with('⁹'));
        // `z` takes 9, so `i` on the far row takes 10.
        lines[0] = format!("{head} [^z]");
        let end = lines[0].chars().count();
        update_view(&mut v, &lines, (0, end), (40, 60), 2, None);
        assert!(
            v.last_parse_was_incremental,
            "the edit took the splice path"
        );
        // `⁹` to `¹⁰` widens the far row: a full rebuild.
        assert!(matches!(v.last_text_change, TextChangeKind::Full));
        let rows_drawn = drawn(&v, last);
        assert_eq!(rows_drawn.len(), 2, "{rows_drawn:?}");
        assert!(rows_drawn[0].starts_with("¹⁰"), "{rows_drawn:?}");
    }

    #[test]
    fn a_definition_gains_its_number_when_a_marker_appears() {
        let mut lines = rows(&["x", "", "[^d]: def"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (40, 24), 1, None);
        assert_eq!(drawn(&v, 2), ["d def"]);
        lines[0] = "x[^d]".to_string();
        update_view(&mut v, &lines, (0, 5), (40, 24), 2, None);
        assert_eq!(drawn(&v, 2), ["¹ def"]);
    }

    #[test]
    fn the_facet_override_numbers_a_chunk() {
        let lines = rows(&["see [^c]", "end"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (1, 0), (40, 24), 1, None);
        assert_eq!(drawn(&v, 0), ["see ¹"]);
        v.set_footnote_source(numbered_c(3));
        update_view(&mut v, &lines, (1, 0), (40, 24), 1, None);
        assert_eq!(drawn(&v, 0), ["see ³"]);
        v.set_footnote_source(None);
        update_view(&mut v, &lines, (1, 0), (40, 24), 1, None);
        assert_eq!(drawn(&v, 0), ["see ¹"]);
    }

    #[test]
    fn a_wider_override_number_rewraps_the_row() {
        // `¹` and 39 more cells: exactly the 40 columns.
        let lines = rows(&["end", &format!("[^c]{}", "x".repeat(39))]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (40, 24), 1, None);
        assert_eq!(drawn(&v, 1).len(), 1, "{:?}", drawn(&v, 1));
        v.set_footnote_source(numbered_c(12));
        update_view(&mut v, &lines, (0, 0), (40, 24), 1, None);
        let wrapped = drawn(&v, 1);
        assert_eq!(wrapped.len(), 2, "{wrapped:?}");
        assert!(wrapped[0].starts_with("¹²"), "{wrapped:?}");
    }

    #[test]
    fn no_row_is_numbered_before_the_full_parse_lands() {
        let mut lines = rows(&["a [^x] b"]);
        lines.extend((0..1000).map(|i| format!("p {i}")));
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (5, 0), (60, 24), 1, None);
        assert!(v.parse_state.is_placeholder());
        assert_eq!(drawn(&v, 0), ["a [^x] b"], "the placeholder draws raw text");
        v.install_full_parse(1, ParsedBuffer::parse_lines(&lines));
        update_view(&mut v, &lines, (5, 0), (60, 24), 1, None);
        assert_eq!(drawn(&v, 0), ["a ¹ b"], "numbered with no edit");
    }

    #[test]
    fn follow_targets_cover_whole_links_but_not_the_one_being_edited() {
        let lines: Vec<String> = [
            "x",
            "[**a**](u) [[w]] ![i](p.png) #lab plain **b**",
            "```",
            "[c](u)",
            "```",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut v = make_view_for_lines(&lines, (0, 0), 60);
        v.set_overlays(Vec::new());
        // Bold inside a link label is still the link; the image placeholder
        // and the label are targets; plain text and bold outside are not.
        assert_eq!(
            marked(&v, 1, OverlayKind::FollowTarget),
            vec!["a", "w", "[p.png]", "#lab"]
        );
        // Code is not markdown.
        assert!(marked(&v, 3, OverlayKind::FollowTarget).is_empty());
        // The caret inside the link: raw source, no target there; the other
        // targets on the row stay.
        update_view(&mut v, &lines, (1, 3), (60, 24), 2, None);
        v.set_overlays(Vec::new());
        assert_eq!(
            marked(&v, 1, OverlayKind::FollowTarget),
            vec!["w", "[p.png]", "#lab"]
        );
    }

    #[test]
    fn a_display_without_a_caret_row_draws_the_caret_row_styled() {
        let lines = vec!["# Title".to_string(), "body".to_string()];
        let mut v = make_view_for_lines(&lines, (0, 0), 40);
        use crate::logic::editor::markdown::runs::Role;
        let revealed = |v: &EditorDisplay| {
            v.frame(40, false).rows[0]
                .runs
                .iter()
                .any(|r| r.role == Role::Revealed)
        };
        assert!(revealed(&v), "an editor reveals the caret's row");
        v.set_reveal_caret_row(false);
        update_view(&mut v, &lines, (0, 0), (40, 24), 2, None);
        assert!(!revealed(&v), "a read-only view reveals no row");
    }

    #[test]
    fn frame_has_one_row_per_visible_visual_line_and_a_pane_relative_cursor() {
        let lines = vec!["alpha".to_string(), "beta".to_string()];
        let v = make_view_for_lines(&lines, (1, 2), 40);
        let f = v.frame(40, true);
        assert_eq!(f.rows.len(), 2);
        assert_eq!(frame_row_text(&f.rows[1]), "beta");
        assert_eq!(f.cursor, Some((2, 1)));
        assert_eq!(v.frame(40, false).cursor, None);
    }

    #[test]
    fn zero_width_preview_current_is_widened_to_exactly_one_cell() {
        // Without the `end = start + 1` widening in `frame()`, the zero-width
        // overlay would paint nothing and no run would carry the bit.
        let lines = vec!["abcd".to_string()];
        let mut v = make_view_for_lines(&lines, (0, 0), 80);
        v.set_overlays(vec![Overlay::new(0, 2, 2, OverlayKind::PreviewCurrent)]);
        let f = v.frame(80, true);
        assert_eq!(frame_row_text(&f.rows[0]), "abcd");
        let mut col = 0usize;
        let mut marked = Vec::new();
        for run in &f.rows[0].runs {
            let w = unicode_width::UnicodeWidthStr::width(run.text.as_str());
            if run.overlays.contains(OverlayKind::PreviewCurrent) {
                marked.push((col, w, run.text.clone()));
            }
            col += w;
        }
        assert_eq!(marked, vec![(2, 1, "c".to_string())]);
    }

    #[test]
    fn blockquote_gutter_inset_off_cursor_row_only() {
        // Two blockquote lines; cursor on row 0.
        let lines = vec!["> first".to_string(), ">> second".to_string()];
        let view = make_view_for_lines(&lines, (0, 1), 80);
        let g = view.gutter_insets_for_testing();
        assert_eq!(g[0], 0); // cursor row → revealed, no gutter
        assert_eq!(g[1], 3); // depth 2 → 2 bars + 1 space
    }

    #[test]
    fn code_box_width_is_block_max_capped_to_width() {
        let lines = vec![
            "```".to_string(),
            "let x = 1;".to_string(),    // 10
            "let yy = 222;".to_string(), // 13 (widest)
            "```".to_string(),
            "plain".to_string(),
        ];
        let view = make_view_for_lines(&lines, (0, 0), 80); // width 80
        let w = view.code_box_width_for_testing();
        assert_eq!(w[0], Some(13));
        assert_eq!(w[1], Some(13));
        assert_eq!(w[2], Some(13));
        assert_eq!(w[3], Some(13));
        assert_eq!(w[4], None);
    }

    #[test]
    fn new_has_zero_scroll() {
        assert_eq!(EditorDisplay::new().viewport.top(), 0);
    }

    #[test]
    fn zero_height_rect_does_not_panic() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &["hello".to_string()], (0, 0), rect(0), 1, None);
    }

    #[test]
    fn scroll_follows_cursor_down() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..5).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (4, 0), rect(3), 1, None);
        assert!(v.viewport.top() >= 2);
    }

    #[test]
    fn scroll_follows_cursor_up() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..5).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (4, 0), rect(3), 1, None);
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None); // same generation — scroll still adjusts
        assert_eq!(v.viewport.top(), 0);
    }

    #[test]
    fn wheel_scroll_moves_the_viewport_and_survives_the_next_frame() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        v.scroll_by(4);
        assert_eq!(v.viewport.top(), 4);
        // Same cursor, text and size: the redraw must not snap back.
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        assert_eq!(v.viewport.top(), 4);
        v.scroll_by(-1);
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        assert_eq!(v.viewport.top(), 3);
    }

    #[test]
    fn wheel_scroll_is_clamped_to_the_content() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        v.scroll_by(100);
        assert_eq!(v.viewport.top(), 7, "last line sits at the bottom");
        v.scroll_by(-100);
        assert_eq!(v.viewport.top(), 0);
    }

    #[test]
    fn moving_the_cursor_after_a_wheel_scroll_brings_it_back_into_view() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        v.scroll_by(6);
        update_view(&mut v, &lines, (1, 0), rect(3), 1, None);
        assert_eq!(v.viewport.top(), 1);
    }

    #[test]
    fn editing_after_a_wheel_scroll_brings_the_cursor_back_into_view() {
        let mut v = EditorDisplay::new();
        let mut lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        v.scroll_by(6);
        lines[0].push('x');
        update_view(&mut v, &lines, (0, 0), rect(3), 2, None);
        assert_eq!(v.viewport.top(), 0);
    }

    #[test]
    fn follow_cursor_brings_the_view_back_when_nothing_else_changed() {
        // Find-next wrapping onto the match the cursor already sits on changes
        // neither the cursor nor the text; the explicit re-attach must still
        // reveal it.
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        v.scroll_by(6);
        v.follow_cursor();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        assert_eq!(v.viewport.top(), 0);
    }

    #[test]
    fn a_saturated_wheel_notch_does_not_detach_the_view() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        assert!(!v.scroll_by(-3), "already at the top");
        assert!(!v.detached);
    }

    #[test]
    fn a_wheel_scroll_survives_a_height_change_but_stays_within_content() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(3), 1, None);
        v.scroll_by(7);
        update_view(&mut v, &lines, (0, 0), rect(5), 1, None);
        assert_eq!(
            v.viewport.top(),
            5,
            "clamped so the last line is at the bottom"
        );
    }

    #[test]
    fn growing_the_viewport_pulls_content_back_down() {
        // Shrinking to one row pins the cursor's (last) line at the top;
        // growing back must reveal the lines above it, not leave the last
        // line alone on screen with blank rows beneath.
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..5).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (4, 0), rect(1), 1, None);
        assert_eq!(v.viewport.top(), 4);
        update_view(&mut v, &lines, (4, 0), rect(3), 1, None);
        assert_eq!(v.viewport.top(), 2);
        update_view(&mut v, &lines, (4, 0), rect(10), 1, None);
        assert_eq!(v.viewport.top(), 0);
    }

    #[test]
    fn visual_to_logical_u16_accounts_for_scroll() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..10).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (5, 0), rect(3), 1, None);
        let scroll = v.viewport.top();
        let (row, _col) = v.click_to_logical_u16(scroll, 0);
        assert_eq!(row as usize, scroll);
    }

    #[test]
    fn code_block_detection_cursor_inside() {
        let lines = vec![
            "text".to_string(),
            "```rust".to_string(),
            "let x = 1;".to_string(),
            "```".to_string(),
            "more".to_string(),
        ];
        let pb = ParsedBuffer::parse_lines(&lines);
        let ranges = crate::logic::editor::parse_incremental::fence_ranges_from_kinds(&pb.kinds);
        let block = ranges.iter().find(|r| r.contains(&2)).cloned();
        assert!(block.is_some());
        let r = block.unwrap();
        assert_eq!(r.start, 1);
        assert_eq!(r.end, 4);
    }

    #[test]
    fn code_block_detection_cursor_outside() {
        let lines = vec![
            "text".to_string(),
            "```".to_string(),
            "code".to_string(),
            "```".to_string(),
        ];
        let pb = ParsedBuffer::parse_lines(&lines);
        let ranges = crate::logic::editor::parse_incremental::fence_ranges_from_kinds(&pb.kinds);
        assert!(ranges.iter().find(|r| r.contains(&0)).is_none());
    }

    #[test]
    fn click_to_logical_does_not_panic_on_stale_layout() {
        // Regression: click_to_logical_u16 raw-indexed parsed_buffer.lines
        // by vl.logical_row. A stale layout whose visual_lines outlive a
        // shrink of parsed_buffer.lines would panic on mouse click. The
        // guard now falls back to a raw visual-col mapping.
        let mut v = EditorDisplay::new();
        let long: Vec<String> = (0..20).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &long, (0, 0), rect(10), 1, None);
        // Drive a shrink so layout.visual_lines outruns parsed_buffer.lines
        // briefly. update() rebuilds layout from the new lines, so the
        // pure shrink shouldn't desynchronize them — but we still want a
        // black-box test that simulates a click against the last vrow.
        let vrows = v.layout.visual_lines().len();
        if vrows > 0 {
            let _ = v.click_to_logical_u16(vrows.saturating_sub(1), 0);
            let _ = v.click_to_logical_u16(vrows + 5, 0);
        }
    }

    #[test]
    fn cursor_into_link_refreshes_layout_for_same_row() {
        // Regression: when the cursor moves within a row, crossing into
        // or out of an expandable inline element (link/bold/etc.), the
        // rendered mask flips (the element reveals or hides its hidden
        // sigils). Both rendered_cache and the wrap layout depend on
        // the mask. Previously Gate 2 took the `TextChangeKind::None`
        // wrap branch and skipped re-splicing, leaving stale visual
        // lines until the next text edit.
        //
        // Use a link whose hidden URL is long enough that revealing it
        // forces an extra wrap line at width 40 — that lets us
        // black-box detect the mask flip via visual_lines.len().
        let mut v = EditorDisplay::new();
        let lines =
            vec!["see [link](http://example.com/very/long/path/to/some/page) more".to_string()];
        // First update: cursor outside the link (col 0).
        update_view(&mut v, &lines, (0, 0), rect(5), 1, None);
        let n_outside = v.layout.visual_lines().len();

        // Second update: cursor inside the link element.
        update_view(&mut v, &lines, (0, 8), rect(5), 1, None);
        let layout_inside = v.layout.visual_lines().to_vec();

        // Fresh view with cursor already inside must produce the same layout.
        let mut fresh = EditorDisplay::new();
        update_view(&mut fresh, &lines, (0, 8), rect(5), 1, None);
        let layout_fresh = fresh.layout.visual_lines().to_vec();
        assert_eq!(
            layout_inside, layout_fresh,
            "post-move layout must match a fresh full-recompute"
        );
        assert!(
            layout_inside.len() > n_outside,
            "expanding the link's hidden URL must produce more visual lines"
        );
    }

    #[test]
    fn reported_damage_agrees_with_the_diff_it_replaced() {
        // The engine tells the view which rows it changed, so the view no longer
        // compares the buffer against a copy of its previous self. The two must
        // reach the same answer, or "told" quietly means something else than
        // "found" and every parse after an edit is subtly wrong.
        // Blank lines between blocks, so widening stops at a paragraph boundary
        // rather than reaching the buffer's edges. Without them every damage range
        // widens to the whole buffer and this would pass whatever the report says,
        // proving nothing about it being read.
        let mut lines: Vec<String> = Vec::new();
        for block in 0..4 {
            lines.push(format!("block {block} first line"));
            lines.push(format!("block {block} second line"));
            lines.push(String::new());
        }
        let mut edited = lines.clone();
        edited[7].push_str(" more");

        let mut found = EditorDisplay::new();
        update_view(&mut found, &lines, (7, 0), rect(20), 1, None);
        let by_diff = found.try_incremental_parse(&text_of(&edited), (7, 0), None);

        let mut told = EditorDisplay::new();
        update_view(&mut told, &lines, (7, 0), rect(20), 1, None);
        let by_report = told.try_incremental_parse(&text_of(&edited), (7, 0), Some(7..8));

        assert!(by_diff.is_some(), "the diff finds this edit incrementally");
        let (diff_range, diff_slice, _) = by_diff.expect("checked");
        let (report_range, report_slice, _) = by_report.expect("the report must too");
        assert_eq!(diff_range, report_range, "widened ranges diverge");
        assert_eq!(diff_slice.kinds, report_slice.kinds, "parsed kinds diverge");
    }

    #[test]
    fn a_report_past_the_end_of_the_buffer_falls_back_to_the_diff() {
        // A stale report — rows that no longer exist — must not be trusted. The
        // guard is what keeps a report from indexing outside the buffer.
        let lines = vec!["alpha".to_string(), "beta".to_string()];
        let mut edited = lines.clone();
        edited[1].push_str(" more");
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (1, 0), rect(20), 1, None);
        assert!(
            v.try_incremental_parse(&text_of(&edited), (1, 0), Some(0..99))
                .is_some(),
            "an out-of-range report falls back rather than panicking"
        );
    }

    #[test]
    fn try_incremental_parse_falls_back_on_indented_code_flip() {
        // Regression: a Plain row flipping to IndentedCode (4 leading
        // spaces) can lazy-extend an indented-code block across the
        // following Plain rows in the full buffer. The widened slice
        // can't see that context. Guard must trip fallback.
        let mut v = EditorDisplay::new();
        let lines = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(20), 1, None);
        let new_lines = vec![
            "alpha".to_string(),
            "    beta".to_string(),
            "gamma".to_string(),
        ];
        // try_incremental_parse must return None (full-rebuild signal).
        assert!(
            v.try_incremental_parse(&text_of(&new_lines), (1, 0), None)
                .is_none(),
            "indented-code flip must force a full rebuild"
        );
    }

    /// V2 structural guard regression. Buffer `["    code", "",
    /// "    more"]` has lazy_depth `[1, 1, 1]` (indented code
    /// multi-chunk per CommonMark §4.4). An edit at row 1 (the blank
    /// inside the block) must trigger fallback, even though the row
    /// is itself Blank and would otherwise be a safe-looking
    /// boundary candidate.
    #[test]
    fn try_incremental_parse_falls_back_when_damaged_row_is_inside_lazy_block() {
        let mut v = EditorDisplay::new();
        let lines = vec![
            "    code".to_string(),
            "".to_string(),
            "    more".to_string(),
        ];
        update_view(&mut v, &lines, (0, 0), rect(20), 1, None);
        assert_eq!(
            v.parse_state.buf().lazy_depth,
            vec![1, 1, 1],
            "precondition: parsed_buffer.lazy_depth must mark all three rows as inside the block"
        );
        let new_lines = vec![
            "    code".to_string(),
            "x".to_string(),
            "    more".to_string(),
        ];
        assert!(
            v.try_incremental_parse(&text_of(&new_lines), (1, 1), None)
                .is_none(),
            "edit inside an open lazy-continuable block must force a full rebuild"
        );
    }

    #[test]
    fn try_incremental_parse_falls_back_on_html_block_flip() {
        // Regression: a Plain row flipping to an HTML-block opener
        // (`<div>`) starts a block that lazy-extends through subsequent
        // Plain rows in the full buffer.
        let mut v = EditorDisplay::new();
        let lines = vec!["alpha".to_string(), "beta".to_string(), "gamma".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(20), 1, None);
        let new_lines = vec![
            "alpha".to_string(),
            "<div>".to_string(),
            "gamma".to_string(),
        ];
        assert!(
            v.try_incremental_parse(&text_of(&new_lines), (1, 0), None)
                .is_none(),
            "HTML-block opener flip must force a full rebuild"
        );
    }

    #[test]
    fn is_in_code_block_returns_true_for_any_fence_regardless_of_cursor() {
        // Regression: since the fence change, every fenced block renders
        // force-raw — not just the one the cursor sits in. Verify by
        // probing `is_in_code_block` for a row in a fence while the
        // cursor is positioned elsewhere.
        let mut v = EditorDisplay::new();
        let lines = vec![
            "intro".to_string(),
            "```".to_string(),
            "code".to_string(),
            "```".to_string(),
            "outro".to_string(),
        ];
        // Cursor on the prose line; fence interior must still report in-block.
        update_view(&mut v, &lines, (4, 0), rect(10), 1, None);
        assert!(v.is_in_code_block(2), "fence interior is in-block");
        assert!(!v.is_in_code_block(0), "prose line is not in-block");
        assert!(!v.is_in_code_block(4), "trailing prose is not in-block");
    }

    #[test]
    fn parsed_cache_populated_after_update() {
        let mut v = EditorDisplay::new();
        let lines = vec!["hello".to_string(), "**bold**".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(10), 1, None);
        assert_eq!(v.parse_state.buf().lines.len(), 2);
    }

    #[test]
    fn layout_skipped_on_horizontal_cursor_move_in_plain_text() {
        let mut v = EditorDisplay::new();
        let lines = vec!["hello world".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);
        let layout_gen_after_first = v.last_layout_generation;
        // Move cursor right — same row, no elements, same generation → layout must be skipped.
        update_view(&mut v, &lines, (0, 5), rect(40), 1, None);
        assert_eq!(
            v.last_layout_cursor,
            (0, 0),
            "layout cursor unchanged = layout was skipped"
        );
        assert_eq!(v.last_layout_generation, layout_gen_after_first);
    }

    #[test]
    fn layout_recomputed_on_row_change() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..3).map(|i| format!("line{}", i)).collect();
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);
        update_view(&mut v, &lines, (1, 0), rect(40), 1, None); // cursor moves to row 1
        assert_eq!(v.last_layout_cursor.0, 1, "layout recomputed on row change");
    }

    #[test]
    fn layout_recomputed_on_width_change() {
        let mut v = EditorDisplay::new();
        let lines = vec!["hello world foo bar".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);
        update_view(&mut v, &lines, (0, 0), (10, 10), 1, None);
        assert_eq!(v.last_layout_width, 10);
    }

    #[test]
    fn same_generation_skips_snapshot_rebuild() {
        let mut v = EditorDisplay::new();
        let lines = vec!["original".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(10), 1, None);
        // Update with different content but same generation — snapshot must NOT change.
        let lines2 = vec!["changed".to_string()];
        update_view(&mut v, &lines2, (0, 0), rect(10), 1, None);
        assert_eq!(v.text_snapshot.to_string(), "original");
    }

    #[test]
    fn new_generation_triggers_snapshot_rebuild() {
        let mut v = EditorDisplay::new();
        let lines = vec!["original".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(10), 1, None);
        let lines2 = vec!["changed".to_string()];
        update_view(&mut v, &lines2, (0, 0), rect(10), 2, None);
        assert_eq!(v.text_snapshot.to_string(), "changed");
    }

    /// Task and needle decoration moved out of a cell-space post-pass and into
    /// overlay derivation. Same behaviour, logical coordinates, visible rows
    /// only — and now expressible without a terminal buffer.
    #[test]
    fn content_overlays_cover_needles_and_tasks() {
        let mut v = EditorDisplay::new();
        let lines = vec![
            "find the needle here".to_string(),
            "- [x] done task".to_string(),
            "- [ ] open task".to_string(),
        ];
        v.set_needles(vec!["needle".to_string()]);
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);

        let kinds: Vec<_> = v.overlays.iter().map(|o| (o.row, o.kind)).collect();
        assert!(
            kinds.contains(&(0, OverlayKind::Needle)),
            "the needle must be emphasised, got {kinds:?}"
        );
        assert!(kinds.contains(&(1, OverlayKind::TaskBox)));
        assert!(
            kinds.contains(&(1, OverlayKind::TaskDone)),
            "a done task strikes its text"
        );
        assert!(kinds.contains(&(2, OverlayKind::TaskBox)));
        assert!(
            !kinds.contains(&(2, OverlayKind::TaskDone)),
            "an open task does not"
        );

        // "needle" starts at logical char 9 — a logical column, not a cell.
        let needle = v
            .overlays
            .iter()
            .find(|o| o.kind == OverlayKind::Needle)
            .unwrap();
        assert_eq!((needle.start, needle.end), (9, 15));
    }

    #[test]
    fn update_takes_a_selection_overlay() {
        let mut v = EditorDisplay::new();
        let lines = vec!["hello world".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(40), 1, Some(((0, 0), (0, 5))));
        assert_eq!(
            v.overlays,
            vec![Overlay::new(0, 0, 5, OverlayKind::Selection)]
        );
    }

    /// Overlays belong to the frame they were built for: `update` clears them,
    /// so a caller that stops producing one cannot leave it painted.
    #[test]
    fn update_clears_the_previous_frame_s_overlays() {
        let mut v = EditorDisplay::new();
        let lines = vec!["hello world".to_string()];
        update_view(&mut v, &lines, (0, 0), rect(40), 1, Some(((0, 0), (0, 5))));
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);
        assert!(v.overlays.is_empty());
    }

    #[test]
    fn typing_single_char_in_long_buffer_uses_incremental_path() {
        let mut v = EditorDisplay::new();
        let mut lines: Vec<String> = (0..1000).map(|i| format!("paragraph {i}")).collect();
        update_view(&mut v, &lines, (500, 0), rect(40), 1, None);
        // The 1000-line buffer takes the async-parse placeholder path on
        // first parse. Simulate the background task completing before the
        // edit so the next update splices against a real (non-placeholder)
        // buffer; Gate 1 deliberately refuses to incrementally splice the
        // all-`Plain` placeholder.
        v.install_full_parse(1, ParsedBuffer::parse_lines(&lines));

        // Single-char insert at row 500.
        lines[500].push('x');
        let edited_len = lines[500].len();
        update_view(&mut v, &lines, (500, edited_len), rect(40), 2, None);

        // The spliced result must equal a fresh full parse.
        let fresh = ParsedBuffer::parse_lines(&lines);
        assert_eq!(v.parse_state.buf().lines.len(), fresh.lines.len());
        assert_eq!(v.parse_state.buf().kinds, fresh.kinds);
        // Regression: the heuristic widener splices a slice whose
        // local sentinel boundaries (slice rows 0 and len) are NOT
        // genuine reset boundaries of the merged buffer. splice must
        // not promote them — a 1000-line single-paragraph buffer has
        // reset boundaries only at [0, 1000].
        assert_eq!(
            v.parse_state.buf().reset_boundaries,
            fresh.reset_boundaries,
            "heuristic splice must not introduce spurious reset boundaries"
        );
        // And the incremental path was actually taken.
        assert!(
            v.last_parse_was_incremental,
            "single-char paragraph edit should take incremental path"
        );
    }

    #[test]
    fn edit_while_placeholder_active_refuses_incremental_and_rearms() {
        // Regression: a large-buffer edit installs an unstyled placeholder
        // (all-`Plain` kinds) pending a background full parse. If the next
        // edit lands before the parse completes, Gate 1 must NOT splice the
        // placeholder — its all-`Plain` kinds defeat the structural guards
        // and would lock in a wrong parse that install_full_parse then drops
        // as stale. The edit must re-install a placeholder + re-arm pending.
        let mut v = EditorDisplay::new();
        let mut lines: Vec<String> = (0..1000).map(|i| format!("paragraph {i}")).collect();
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);
        assert!(
            v.parse_state.is_placeholder(),
            "first parse installs placeholder"
        );
        assert_eq!(v.take_pending_full_parse(), Some(1));

        // Edit before the background parse resolves the placeholder.
        lines[0].push_str("```");
        update_view(&mut v, &lines, (0, lines[0].len()), rect(40), 2, None);
        assert!(
            !v.last_parse_was_incremental,
            "must not splice the placeholder"
        );
        assert!(
            v.parse_state.is_placeholder(),
            "still placeholder pending parse"
        );
        assert_eq!(
            v.take_pending_full_parse(),
            Some(2),
            "re-armed for new generation"
        );

        // Background parse for the latest generation completes.
        v.install_full_parse(2, ParsedBuffer::parse_lines(&lines));
        assert!(
            !v.parse_state.is_placeholder(),
            "placeholder cleared on install"
        );
        assert_eq!(
            v.parse_state.buf().kinds,
            ParsedBuffer::parse_lines(&lines).kinds
        );
    }

    #[test]
    #[should_panic(expected = "splice on placeholder parse")]
    fn splice_real_on_placeholder_is_rejected() {
        // The type makes the wrong-splice hazard unrepresentable on the
        // Gate 1 path; this guards the `ParseState::splice_real` contract
        // directly so a future caller can't route a splice into a
        // placeholder without tripping the assert.
        let mut state = ParseState::Placeholder {
            buf: ParsedBuffer::placeholder_lines(&["x".to_string()]),
            generation: 1,
            spawned: false,
        };
        state.splice_real(0..1, ParsedBuffer::parse_lines(&["y".to_string()]));
    }

    #[test]
    fn fence_toggle_triggers_full_rebuild_fallback() {
        let mut v = EditorDisplay::new();
        // Use 700 lines so that an unclosed fence at row 350 widens to
        // end-of-buffer (~351 rows), exceeding the absolute cap (256).
        // Below the perf #9 LARGE_BUFFER_THRESHOLD (1000), so the
        // fallback runs synchronously and `parsed_buffer.kinds`
        // matches a fresh full parse immediately.
        let mut lines: Vec<String> = (0..700).map(|i| format!("paragraph {i}")).collect();
        update_view(&mut v, &lines, (350, 0), rect(40), 1, None);

        // Open a fence mid-buffer — structurally invasive, line count changes.
        lines.insert(350, "```".to_string());
        update_view(&mut v, &lines, (350, 3), rect(40), 2, None);

        let fresh = ParsedBuffer::parse_lines(&lines);
        assert_eq!(
            v.parse_state.buf().kinds,
            fresh.kinds,
            "spliced kinds must equal fresh full parse"
        );
        // The unclosed fence at row 350 widens to end-of-buffer (~351 lines,
        // > 256 cap_abs), so the cap trips and the fallback fires.
        assert!(
            !v.last_parse_was_incremental,
            "fence toggle (unclosed fence, 700-line buffer) should fall back to full rebuild"
        );
        // Buffer < LARGE_BUFFER_THRESHOLD → sync fallback, no
        // pending-async signal.
        assert!(
            v.take_pending_full_parse().is_none(),
            "small-buffer fallback must NOT defer to async"
        );
    }

    #[test]
    fn fence_toggle_on_large_buffer_defers_to_async_fallback() {
        // Regression for perf #9: above LARGE_BUFFER_THRESHOLD, the
        // fallback installs a placeholder ParsedBuffer + signals
        // pending instead of blocking the typing thread on
        // ParsedBuffer::parse. The owning component spawns the real
        // parse on tokio and calls install_full_parse when done.
        let mut v = EditorDisplay::new();
        let mut lines: Vec<String> = (0..1500).map(|i| format!("paragraph {i}")).collect();
        update_view(&mut v, &lines, (750, 0), rect(40), 1, None);

        // Force a fallback path on a large buffer.
        lines.insert(750, "```".to_string());
        update_view(&mut v, &lines, (750, 3), rect(40), 2, None);

        assert!(
            !v.last_parse_was_incremental,
            "fence toggle on 1500-line buffer should fall back"
        );
        let pending = v.take_pending_full_parse();
        assert!(
            pending.is_some(),
            "large-buffer fallback must signal pending async parse"
        );
        // Placeholder kinds: every row is Plain — no fence detection yet.
        assert!(
            v.parse_state.buf().kinds.iter().all(|k| matches!(
                k,
                crate::logic::editor::parse_incremental::LineConstructKind::Plain
            )),
            "placeholder must classify every row as Plain"
        );
        assert_eq!(
            v.parse_state.buf().lines.len(),
            lines.len(),
            "placeholder row count must match input"
        );

        // Caller (TextEditorComponent in production) spawns the real
        // parse and installs the result. Simulate that here.
        let real = ParsedBuffer::parse_lines(&lines);
        let generation = pending.unwrap();
        v.install_full_parse(generation, real);
        let fresh = ParsedBuffer::parse_lines(&lines);
        assert_eq!(
            v.parse_state.buf().kinds,
            fresh.kinds,
            "post-install kinds must match fresh full parse"
        );
    }

    /// Rows long enough that a real 40-wide wrap would split them into
    /// more than one visual line each — needed to tell a `Layout::unwrapped`
    /// stub (always exactly one visual line per row) apart from a real
    /// compute that happens not to have wrapped anything.
    fn make_long_lines(n: usize) -> Vec<String> {
        (0..n)
            .map(|i| {
                format!(
                    "paragraph number {i} with quite a bit of extra padding text \
                     so this row is longer than forty columns wide for sure"
                )
            })
            .collect()
    }

    #[test]
    fn layout_defers_to_async_fallback_on_large_buffer() {
        // Layout-side twin of `fence_toggle_on_large_buffer_defers_to_async_fallback`:
        // above LARGE_BUFFER_THRESHOLD, a full-rebuild trigger installs a
        // `Layout::unwrapped` stub + signals pending instead of blocking
        // the typing thread on `Layout::compute`. The owning component
        // spawns the real wrap on tokio and calls install_full_layout
        // when done.
        let mut v = EditorDisplay::new();
        let mut lines = make_long_lines(1500);
        update_view(&mut v, &lines, (750, 0), rect(40), 1, None);

        // Line-count change forces a full layout rebuild regardless of
        // what the parse decided.
        lines.insert(750, "```".to_string());
        update_view(&mut v, &lines, (750, 3), rect(40), 2, None);

        let pending = v.take_pending_full_layout();
        assert!(
            pending.is_some(),
            "large-buffer full layout rebuild must signal pending async wrap"
        );
        assert_eq!(
            v.layout.row_count(),
            lines.len(),
            "stub row count must match input"
        );
        let real_visual_lines = {
            let hints = row_hints(
                &v.rendered_cache,
                &v.gutter_insets,
                &v.image_reserves,
                v.fm_hidden.as_ref(),
                v.tables.no_wrap(),
            );
            Layout::compute(&v.text_snapshot, 40, Metrics::default(), &hints).visual_line_count()
        };
        assert!(
            v.layout.visual_line_count() < real_visual_lines,
            "the installed stub must not have wrapped these long rows yet \
             (stub: {}, real: {})",
            v.layout.visual_line_count(),
            real_visual_lines
        );

        // Caller (TextEditorComponent in production) spawns the real wrap
        // and installs the result. Simulate that here.
        let job = pending.unwrap();
        let hints = row_hints(
            &job.rendered_cache,
            &job.gutter_insets,
            &job.image_reserves,
            job.hidden.as_ref(),
            &job.no_wrap,
        );
        let real = Layout::compute(&job.text, job.width, Metrics::default(), &hints);
        let real_count = real.visual_line_count();
        v.install_full_layout(job.generation, real);
        assert!(v.layout_pending.is_none(), "pending cleared on install");
        assert_eq!(
            v.layout.visual_line_count(),
            real_count,
            "post-install layout must equal a fresh compute"
        );
    }

    #[test]
    fn small_buffer_layout_stays_synchronous() {
        // Mirrors `fence_toggle_triggers_full_rebuild_fallback`: below
        // LARGE_BUFFER_THRESHOLD, layout rebuilds stay synchronous.
        let mut v = EditorDisplay::new();
        let mut lines = make_long_lines(700);
        update_view(&mut v, &lines, (350, 0), rect(40), 1, None);
        assert!(
            v.take_pending_full_layout().is_none(),
            "small buffer must not defer layout on first parse"
        );

        lines.insert(350, "```".to_string());
        update_view(&mut v, &lines, (350, 3), rect(40), 2, None);
        assert!(
            v.take_pending_full_layout().is_none(),
            "small-buffer full rebuild must NOT defer layout to async"
        );
    }

    #[test]
    fn edit_while_layout_pending_rearms() {
        // Layout-side twin of
        // `edit_while_placeholder_active_refuses_incremental_and_rearms`:
        // an edit landing before the async wrap resolves must re-stub and
        // re-arm for the new generation, and a stale (superseded)
        // install must be a no-op.
        let mut v = EditorDisplay::new();
        let mut lines = make_long_lines(1500);
        update_view(&mut v, &lines, (750, 0), rect(40), 1, None);
        assert!(
            v.layout_pending.is_some(),
            "first layout defers on a large buffer"
        );
        assert_eq!(v.take_pending_full_layout().map(|j| j.generation), Some(1));

        // Edit before the background wrap resolves.
        lines[0].push('x');
        update_view(&mut v, &lines, (0, lines[0].len()), rect(40), 2, None);
        assert!(
            v.layout_pending.is_some(),
            "still pending — a content-changing edit must not silently keep the stale stub"
        );
        assert_eq!(
            v.take_pending_full_layout().map(|j| j.generation),
            Some(2),
            "re-armed for the new generation"
        );

        // A stale install (superseded generation) must be dropped.
        let stale = Layout::compute(&text_of(&lines), 40, Metrics::default(), &[]);
        v.install_full_layout(1, stale);
        assert!(
            v.layout_pending.is_some(),
            "stale-generation install must be a no-op"
        );

        // The current generation's install lands.
        let hints = row_hints(
            &v.rendered_cache,
            &v.gutter_insets,
            &v.image_reserves,
            v.fm_hidden.as_ref(),
            v.tables.no_wrap(),
        );
        let real = Layout::compute(&v.text_snapshot, 40, Metrics::default(), &hints);
        v.install_full_layout(2, real);
        assert!(
            v.layout_pending.is_none(),
            "pending cleared on matching-generation install"
        );
    }

    #[test]
    fn install_full_layout_rejects_width_mismatch_from_a_resize() {
        // A resize with no content change never bumps content_revision, so
        // the generation check alone cannot catch a wrap job computed for
        // a width the pane no longer has — `install_full_layout` must also
        // compare `layout.width()` against the current `last_layout_width`.
        let mut v = EditorDisplay::new();
        let lines = make_long_lines(1200);
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);
        let job = v
            .take_pending_full_layout()
            .expect("large buffer defers layout on first parse");
        assert_eq!(job.width, 40);

        // Pane resized before the background wrap for width 40 lands.
        update_view(&mut v, &lines, (0, 0), (80, rect(40).1), 1, None);

        let hints = row_hints(
            &job.rendered_cache,
            &job.gutter_insets,
            &job.image_reserves,
            job.hidden.as_ref(),
            &job.no_wrap,
        );
        let stale_width_layout = Layout::compute(&job.text, job.width, Metrics::default(), &hints);
        v.install_full_layout(job.generation, stale_width_layout);
        assert!(
            v.layout_pending.is_some(),
            "width-mismatched install must be rejected even though the generation matches"
        );
    }

    /// Assert the view's cached parse matches a fresh one.
    ///
    /// The per-line comparison uses `debug_assert_eq_to`, which is
    /// `#[cfg(debug_assertions)]` like its one production caller — so the
    /// *body* is gated, not the function. Gating the whole helper would remove
    /// a symbol six tests call; leaving it ungated stops the lib-test target
    /// compiling under any profile with assertions off, which is why
    /// `cargo bench --no-run` did not build.
    fn full_rebuild_equals_view_state(v: &EditorDisplay, lines: &[String]) {
        #[cfg(not(debug_assertions))]
        let _ = (v, lines);
        #[cfg(debug_assertions)]
        {
            let fresh = ParsedBuffer::parse_lines(lines);
            assert_eq!(v.parse_state.buf().kinds, fresh.kinds, "kinds diverge");
            assert_eq!(
                v.parse_state.buf().lines.len(),
                fresh.lines.len(),
                "row count diverge"
            );
            for (i, (got, exp)) in v
                .parse_state
                .buf()
                .lines
                .iter()
                .zip(fresh.lines.iter())
                .enumerate()
            {
                got.debug_assert_eq_to(exp, i);
            }
        }
    }

    #[test]
    fn incremental_falls_back_when_fence_marker_modified() {
        // Regression: editing a row that is currently a FenceMarker can
        // change the fence's extent across the rest of the buffer.
        // Incremental parsing's window-bounded widening cannot capture
        // this, so we must fall back to a full parse.
        let mut v = EditorDisplay::new();
        let mut lines = vec!["```".to_string(), "".to_string(), "```".to_string()];
        // Fill out the buffer with blank lines so the cap doesn't trip first.
        for _ in 0..31 {
            lines.push(String::new());
        }
        update_view(&mut v, &lines, (2, 0), rect(40), 1, None);

        // Edit the closing fence marker — append a char so it's no longer a closer.
        let mut new_lines = lines.clone();
        new_lines[2].push('0');
        update_view(&mut v, &new_lines, (2, 4), rect(40), 2, None);

        assert!(
            !v.last_parse_was_incremental,
            "fence-marker edit must trigger full-rebuild fallback"
        );
        // And the resulting state must equal a fresh parse (which the
        // fallback path does anyway, but assert defensively).
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn incremental_paste_large_block_falls_back() {
        let mut v = EditorDisplay::new();
        let mut lines: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
        update_view(&mut v, &lines, (25, 0), rect(40), 1, None);

        // Insert 300 lines at row 25.
        let payload: Vec<String> = (0..300).map(|i| format!("pasted {i}")).collect();
        for (offset, p) in payload.into_iter().enumerate() {
            lines.insert(25 + offset, p);
        }
        update_view(&mut v, &lines, (25, 0), rect(40), 2, None);
        assert!(
            !v.last_parse_was_incremental,
            "300-line paste must fall back"
        );
        full_rebuild_equals_view_state(&v, &lines);
    }

    #[test]
    fn incremental_enter_at_line_end() {
        let mut v = EditorDisplay::new();
        let lines = vec!["alpha".to_string(), "beta".to_string()];
        update_view(&mut v, &lines, (0, 5), rect(40), 1, None);

        // Press Enter at end of "alpha".
        let new_lines = vec!["alpha".to_string(), "".to_string(), "beta".to_string()];
        update_view(&mut v, &new_lines, (1, 0), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn incremental_backspace_merging_lines() {
        let mut v = EditorDisplay::new();
        let lines = vec!["alpha".to_string(), "beta".to_string()];
        update_view(&mut v, &lines, (1, 0), rect(40), 1, None);

        // Backspace at start of "beta" merges into "alphabeta".
        let new_lines = vec!["alphabeta".to_string()];
        update_view(&mut v, &new_lines, (0, 5), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn incremental_inside_fence_widens_both_markers() {
        let mut v = EditorDisplay::new();
        let lines = vec![
            "intro".to_string(),
            "".to_string(),
            "```rust".to_string(),
            "let x = 1;".to_string(),
            "let y = 2;".to_string(),
            "```".to_string(),
            "".to_string(),
            "outro".to_string(),
        ];
        update_view(&mut v, &lines, (3, 0), rect(40), 1, None);

        // Edit inside the fence (same-length, no line-count change).
        let mut new_lines = lines.clone();
        new_lines[3] = "let x = 999;".to_string();
        update_view(&mut v, &new_lines, (3, 8), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn incremental_list_continuation_widens_to_outer_marker() {
        let mut v = EditorDisplay::new();
        let lines = vec![
            "- top".to_string(),
            "  body of top".to_string(),
            "  - nested".to_string(),
            "    body of nested".to_string(),
            "    body two".to_string(),
            "".to_string(),
            "outro".to_string(),
        ];
        update_view(&mut v, &lines, (4, 0), rect(40), 1, None);

        // Edit the nested continuation line.
        let mut new_lines = lines.clone();
        new_lines[4] = "    body two changed".to_string();
        update_view(&mut v, &new_lines, (4, 10), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn incremental_setext_underline_edit() {
        let mut v = EditorDisplay::new();
        let lines = vec![
            "heading text".to_string(),
            "====".to_string(),
            "".to_string(),
            "body".to_string(),
        ];
        update_view(&mut v, &lines, (1, 0), rect(40), 1, None);

        // Edit the underline (same line count).
        let mut new_lines = lines.clone();
        new_lines[1] = "======".to_string();
        update_view(&mut v, &new_lines, (1, 6), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn incremental_blockquote_paragraph_edit() {
        let mut v = EditorDisplay::new();
        let lines = vec![
            "intro".to_string(),
            "".to_string(),
            "> quoted line one".to_string(),
            "> quoted line two".to_string(),
            "> quoted line three".to_string(),
            "".to_string(),
            "outro".to_string(),
        ];
        update_view(&mut v, &lines, (3, 0), rect(40), 1, None);

        let mut new_lines = lines.clone();
        new_lines[3] = "> quoted line TWO".to_string();
        update_view(&mut v, &new_lines, (3, 17), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn incremental_html_block_edit() {
        let mut v = EditorDisplay::new();
        let lines = vec![
            "before".to_string(),
            "".to_string(),
            "<div>".to_string(),
            "body".to_string(),
            "</div>".to_string(),
            "".to_string(),
            "after".to_string(),
        ];
        update_view(&mut v, &lines, (3, 0), rect(40), 1, None);

        let mut new_lines = lines.clone();
        new_lines[3] = "body changed".to_string();
        update_view(&mut v, &new_lines, (3, 12), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn g1_nested_list_three_indent_continuation() {
        // Deeply nested continuation: damaged range touches a 3-indent
        // continuation line. Widening must reach the outermost col-0
        // ListMarker — otherwise parse_range sees `      text` as
        // IndentedCode.
        let mut v = EditorDisplay::new();
        let lines = vec![
            "intro".to_string(),
            "".to_string(),
            "- level 0".to_string(),
            "  - level 1".to_string(),
            "    - level 2".to_string(),
            "      continuation at 6 indent".to_string(),
            "".to_string(),
            "after".to_string(),
        ];
        update_view(&mut v, &lines, (5, 0), rect(40), 1, None);

        let mut new_lines = lines.clone();
        new_lines[5] = "      continuation at 6 indent EDITED".to_string();
        update_view(&mut v, &new_lines, (5, 30), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn g3_hashtag_inside_fence_not_labeled_after_incremental_edit() {
        // `#tag` inside a fenced code block must NOT produce a Label element.
        // After an incremental edit fully inside the fence, the widened
        // slice includes both fence markers — the label-suppression scan
        // sees the fence and skips. This test verifies the round-trip.
        let mut v = EditorDisplay::new();
        let lines = vec![
            "intro".to_string(),
            "".to_string(),
            "```".to_string(),
            "let s = \"#tag\";".to_string(),
            "// another #tag".to_string(),
            "```".to_string(),
            "".to_string(),
            "outro".to_string(),
        ];
        update_view(&mut v, &lines, (4, 0), rect(40), 1, None);

        use crate::logic::editor::markdown::ElementKind;

        // Pre-condition: no Label elements in the fence interior.
        for row in 3..5 {
            let has_label = v.parse_state.buf().lines[row]
                .elements
                .iter()
                .any(|e| matches!(e.kind, ElementKind::Label));
            assert!(
                !has_label,
                "row {row} should have no Label inside the fence"
            );
        }

        // Edit one of the in-fence lines.
        let mut new_lines = lines.clone();
        new_lines[4] = "// edited #tag here".to_string();
        update_view(&mut v, &new_lines, (4, 19), rect(40), 2, None);

        // Post-condition: still no Label elements in the fence interior.
        for row in 3..5 {
            let has_label = v.parse_state.buf().lines[row]
                .elements
                .iter()
                .any(|e| matches!(e.kind, ElementKind::Label));
            assert!(
                !has_label,
                "row {row} should still have no Label after incremental edit"
            );
        }
        full_rebuild_equals_view_state(&v, &new_lines);
    }

    #[test]
    fn g8a_typing_into_empty_buffer() {
        let mut v = EditorDisplay::new();
        let empty = vec!["".to_string()];
        update_view(&mut v, &empty, (0, 0), rect(40), 1, None);

        let one = vec!["h".to_string()];
        update_view(&mut v, &one, (0, 1), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &one);

        let two = vec!["he".to_string()];
        update_view(&mut v, &two, (0, 2), rect(40), 3, None);
        full_rebuild_equals_view_state(&v, &two);

        let many = vec!["hello world".to_string()];
        update_view(&mut v, &many, (0, 11), rect(40), 4, None);
        full_rebuild_equals_view_state(&v, &many);
    }

    #[test]
    fn g8b_delete_last_char_one_line_buffer() {
        let mut v = EditorDisplay::new();
        let one = vec!["h".to_string()];
        update_view(&mut v, &one, (0, 1), rect(40), 1, None);

        let empty = vec!["".to_string()];
        update_view(&mut v, &empty, (0, 0), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &empty);
    }

    #[test]
    fn incremental_text_change_produces_same_layout_as_full_recompute() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..200)
            .map(|i| format!("paragraph {i} with some text that may wrap depending on width"))
            .collect();
        update_view(&mut v, &lines, (100, 0), rect(40), 1, None);
        let baseline_visual_lines = v.layout.visual_lines().to_vec();

        // Edit a paragraph mid-buffer (no line count change).
        let mut edited = lines.clone();
        edited[100].push_str(" extra text");
        update_view(&mut v, &edited, (100, edited[100].len()), rect(40), 2, None);

        // After incremental wrap, layout must equal a fresh compute of the edited buffer.
        let fresh_text = crate::ropetext::Text::from(edited.join("\n").as_str());
        let fresh_hints = row_hints(v.rendered_cache_for_testing(), &[], &[], None, &[]);
        let fresh_layout = Layout::compute(&fresh_text, 40, Metrics::default(), &fresh_hints);

        let actual = v.layout.visual_lines();
        let fresh = fresh_layout.visual_lines();
        assert_eq!(actual.len(), fresh.len(), "visual_lines count diverges");
        for (i, (a, f)) in actual.iter().zip(fresh.iter()).enumerate() {
            assert_eq!(a, f, "visual line {i} diverges");
        }

        // Sanity: a row outside the edit should have unchanged visual lines.
        let row_50_before = baseline_visual_lines
            .iter()
            .filter(|vl| vl.logical_row == 50)
            .count();
        let row_50_after = v
            .layout
            .visual_lines()
            .iter()
            .filter(|vl| vl.logical_row == 50)
            .count();
        assert_eq!(
            row_50_before, row_50_after,
            "row 50 visual_lines count should be unchanged"
        );

        assert!(v.last_parse_was_incremental, "expected incremental path");
    }

    /// Paragraphs, each followed by a blank row, with `block` in the middle:
    /// the blanks are reset boundaries, so an edit in `block` can stay on the
    /// incremental path. Returns the lines and the first row of `block`.
    fn note_with_block(block: &[&str]) -> (Vec<String>, usize) {
        let mut lines = Vec::new();
        for i in 0..60 {
            lines.push(format!("paragraph {i}"));
            lines.push(String::new());
        }
        let at = lines.len();
        lines.extend(block.iter().map(|s| s.to_string()));
        lines.push(String::new());
        for i in 0..60 {
            lines.push(format!("tail {i}"));
            lines.push(String::new());
        }
        (lines, at)
    }

    /// A note with one table in rows 2 to 5, a paragraph above it and one
    /// below.
    fn table_note() -> Vec<String> {
        [
            "intro",
            "",
            "| Name | Role |",
            "|------|:----:|",
            "| Ana | ed |",
            "| Bo |",
            "",
            "after",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    const TABLE_GRID: [&str; 4] = [
        "│ Name │ Role │",
        "├──────┼──────┤",
        "│ Ana  │  ed  │",
        "│ Bo   │      │",
    ];

    /// The drawn text of each visual line of the logical rows in `rows`.
    fn drawn_rows(v: &EditorDisplay, rows: Range<usize>, width: u16) -> Vec<String> {
        // A read-only view has no caret row, so it draws no caret.
        v.frame(width, v.reveal_caret_row)
            .rows
            .iter()
            .filter(|r| rows.contains(&r.logical_row))
            .map(frame_row_text)
            .collect()
    }

    /// The visual lines of `row`.
    fn lines_of(v: &EditorDisplay, row: usize) -> usize {
        v.layout
            .visual_lines()
            .iter()
            .filter(|l| l.logical_row == row)
            .count()
    }

    /// The layout of `v` matches a fresh layout of its text and hints.
    fn layout_is_fresh(v: &EditorDisplay, width: u16) {
        let hints = row_hints(
            &v.rendered_cache,
            &v.gutter_insets,
            &v.image_reserves,
            v.fm_hidden.as_ref(),
            v.tables.no_wrap(),
        );
        let fresh = Layout::compute(&v.text_snapshot, width as usize, Metrics::default(), &hints);
        assert_eq!(v.layout.visual_lines(), fresh.visual_lines());
    }

    /// The table state of `v` matches a rebuild of its own parse, and a
    /// fresh view of `lines` with the same cursor and width.
    fn tables_match_a_rebuild(v: &EditorDisplay, lines: &[String], width: u16) {
        let mut rebuilt = v.clone();
        let text = rebuilt.text_snapshot.clone();
        let buf = rebuilt.parse_state.buf().clone();
        rebuilt.tables.rebuild(&buf, &text);
        // The display stamps after each rebuild: the stamp decides the reveal.
        let cursor_row = v.cursor_snapshot.0;
        rebuilt.tables.stamp(
            &mut rebuilt.parse_state.buf_mut().lines,
            cursor_row,
            true,
            None,
        );
        assert_eq!(v.tables, rebuilt.tables, "patched tables diverge");
        let mut fresh = EditorDisplay::new();
        fresh.reveal_caret_row = v.reveal_caret_row;
        update_view(&mut fresh, lines, v.cursor_snapshot, (width, 24), 1, None);
        assert_eq!(v.tables, fresh.tables, "tables diverge from a fresh view");
        // The compare above covers the reveal and the no-wrap hints too.
        assert_eq!(v.layout.visual_lines(), fresh.layout.visual_lines());
    }

    #[test]
    fn an_edit_that_reveals_a_table_lets_its_rows_wrap() {
        // An undo or a replace: one update makes a cell longer and puts the
        // cursor in the table.
        let (mut lines, at) = note_with_block(&["| Name | Role |", "|---|---|", "| Ana | ed |"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        assert_eq!(lines_of(&v, at + 2), 1);
        lines[at + 2].insert_str(5, "xxxx");
        update_view(&mut v, &lines, (at + 2, 3), (10, 24), 2, None);
        assert!(v.last_parse_was_incremental, "expected incremental path");
        assert_eq!(v.revealed_table_for_testing(), Some(at..at + 3));
        assert!(lines_of(&v, at + 2) > 1, "a revealed row wraps");
        tables_match_a_rebuild(&v, &lines, 10);
    }

    #[test]
    fn a_table_that_an_edit_moves_and_reveals_wraps_every_row() {
        // An undo of a Backspace that joined the blank row above a table:
        // the row comes back and the cursor lands on the header.
        let mut lines: Vec<String> = [
            "intro",
            "| Name | Role |",
            "|------|------|",
            "| Ana | ed |",
            "",
            "after",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (5, 0), (10, 24), 1, None);
        lines.insert(1, String::new());
        v.note_damage(0..2, 1);
        update_view(&mut v, &lines, (2, 0), (10, 24), 2, None);
        assert_eq!(v.revealed_table_for_testing(), Some(2..5));
        for row in 2..5 {
            assert!(lines_of(&v, row) > 1, "row {row} wraps");
        }
        tables_match_a_rebuild(&v, &lines, 10);
    }

    /// The view matches a fresh view of `lines` with the same cursor,
    /// width and table offsets: the table state, the masks, the insets,
    /// the layout and, at the same viewport, the frame text.
    pub(super) fn same_as_fresh(v: &EditorDisplay, lines: &[String], width: u16, context: &str) {
        let mut fresh = EditorDisplay::new();
        let cursor = v.cursor_snapshot;
        update_view(&mut fresh, lines, cursor, (width, 24), 1, None);
        fresh
            .tables
            .set_offsets_for_testing(&v.tables.offsets_for_testing());
        fresh.tables.stamp(
            &mut fresh.parse_state.buf_mut().lines,
            cursor.0,
            false,
            None,
        );
        assert_eq!(v.tables, fresh.tables, "tables: {context}");
        assert_eq!(v.rendered_cache, fresh.rendered_cache, "masks: {context}");
        assert_eq!(v.gutter_insets, fresh.gutter_insets, "insets: {context}");
        assert_eq!(
            v.layout.visual_lines(),
            fresh.layout.visual_lines(),
            "layout: {context}"
        );
        if v.viewport.top() == fresh.viewport.top() {
            let text = |d: &EditorDisplay| -> Vec<String> {
                d.frame(width, true)
                    .rows
                    .iter()
                    .map(frame_row_text)
                    .collect()
            };
            assert_eq!(text(v), text(&fresh), "frame: {context}");
        }
    }

    #[test]
    fn random_edits_near_tables_match_a_fresh_view() {
        // A seeded fuzz run: edits with the damage reported, cursor moves
        // into a table in the same update, sideways scrolls and pane
        // widths. It checks that each frame is right, not how many rows a
        // frame lays out again: a relayout wider than needed still passes. `>` stays out of the chars: a lazy quote line has a known
        // wrap error of its own.
        let start: Vec<String> = [
            "intro",
            "",
            "| Name | Role |",
            "|---|:---:|",
            "| Ana | ed |",
            "",
            "middle text here",
            "",
            "| a | bb | ccc |",
            "|---|---|---|",
            "| dddd | e | f |",
            "",
            "end",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let chars: Vec<char> = "ab |-:x".chars().collect();
        let widths = [10u16, 14, 20, 40, 60];
        for seed in 1..=16u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut pick = |n: usize| -> usize {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                ((state >> 33) as usize) % n.max(1)
            };
            let mut lines = start.clone();
            let mut width = 20u16;
            let mut revision = 1;
            let mut cursor = (lines.len() - 1, 0);
            let mut v = EditorDisplay::new();
            update_view(&mut v, &lines, cursor, (width, 24), revision, None);
            for step in 0..40 {
                let op = pick(7);
                let row = pick(lines.len());
                let mut edited = true;
                match op {
                    0 => {
                        let col = pick(lines[row].chars().count() + 1);
                        let at = lines[row]
                            .char_indices()
                            .nth(col)
                            .map_or(lines[row].len(), |(b, _)| b);
                        lines[row].insert(at, chars[pick(chars.len())]);
                        v.note_damage(row..row + 1, 0);
                        cursor = (row, col + 1);
                    }
                    1 if !lines[row].is_empty() => {
                        let col = pick(lines[row].chars().count());
                        let at = lines[row].char_indices().nth(col).map(|(b, _)| b).unwrap();
                        lines[row].remove(at);
                        v.note_damage(row..row + 1, 0);
                        cursor = (row, col);
                    }
                    2 => {
                        let at = pick(lines.len() + 1);
                        lines.insert(at, String::new());
                        v.note_damage(at.saturating_sub(1)..at + 1, 1);
                        cursor = (at, 0);
                    }
                    3 if lines.len() > 2 => {
                        lines.remove(row);
                        let end = (row + 1).min(lines.len());
                        v.note_damage(row.saturating_sub(1)..end, -1);
                        cursor = (row.min(lines.len() - 1), 0);
                    }
                    4 => {
                        let screen = pick(24);
                        let delta = if pick(2) == 0 { 4 } else { -4 };
                        v.scroll_table_at(screen, 0, delta);
                        same_as_fresh(
                            &v,
                            &lines,
                            width,
                            &format!("seed {seed} step {step} scroll"),
                        );
                        continue;
                    }
                    5 => {
                        width = widths[pick(widths.len())];
                        edited = false;
                    }
                    _ => {
                        cursor = (row, 0);
                        edited = false;
                    }
                }
                // Half the edits also put the cursor in a table, as an undo
                // or a replace does.
                if edited && pick(2) == 0 {
                    let rows: Vec<usize> = (0..lines.len())
                        .filter(|&r| lines[r].starts_with('|'))
                        .collect();
                    if !rows.is_empty() {
                        cursor = (rows[pick(rows.len())], 0);
                    }
                }
                if edited {
                    revision += 1;
                }
                cursor.0 = cursor.0.min(lines.len() - 1);
                cursor.1 = cursor.1.min(lines[cursor.0].chars().count());
                update_view(&mut v, &lines, cursor, (width, 24), revision, None);
                same_as_fresh(
                    &v,
                    &lines,
                    width,
                    &format!("seed {seed} step {step} op {op}"),
                );
            }
        }
    }

    #[test]
    fn a_table_that_a_row_insert_breaks_wraps_its_old_rows() {
        // An undo restores a blank row inside a grid: the rows under it
        // are no table any more, and they move down one row.
        let mut lines: Vec<String> = [
            "intro",
            "",
            "| Name | Role | Area |",
            "|---|---|---|",
            "| Ana | editor | north |",
            "",
            "after",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (6, 0), (20, 24), 1, None);
        assert_eq!(lines_of(&v, 4), 1);
        lines.insert(3, String::new());
        v.note_damage(2..4, 1);
        update_view(&mut v, &lines, (3, 0), (20, 24), 2, None);
        assert!(v.table_rows_for_testing().is_empty());
        assert!(lines_of(&v, 5) > 1, "the old body row wraps");
        tables_match_a_rebuild(&v, &lines, 20);
    }

    #[test]
    fn a_background_layout_keeps_a_reveal_made_while_it_ran() {
        let mut lines = make_long_lines(1200);
        let at = lines.len() + 1;
        lines.extend(["", "| Name | Role |", "|---|---|", "| Ana | ed |"].map(String::from));
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        // The real parse lands first, so the note has its table.
        let generation = v
            .take_pending_full_parse()
            .expect("large buffer defers its parse");
        v.install_full_parse(generation, ParsedBuffer::parse_lines(&lines));
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        assert_eq!(v.table_rows_for_testing(), vec![(at..at + 3)]);
        let job = v
            .take_pending_full_layout()
            .expect("large buffer defers its layout");
        // The cursor enters the table while the job runs.
        update_view(&mut v, &lines, (at + 2, 3), (10, 24), 1, None);
        let hints = row_hints(
            &job.rendered_cache,
            &job.gutter_insets,
            &job.image_reserves,
            job.hidden.as_ref(),
            &job.no_wrap,
        );
        let layout = Layout::compute(&job.text, job.width, Metrics::default(), &hints);
        v.install_full_layout(job.generation, layout);
        assert_eq!(v.revealed_table_for_testing(), Some(at..at + 3));
        assert!(lines_of(&v, at) > 1, "a revealed row wraps");
        layout_is_fresh(&v, 10);
    }

    /// The screen row that draws the first visual line of `row`.
    fn screen_row_of(v: &EditorDisplay, row: usize) -> usize {
        let vrow = v
            .layout
            .visual_lines()
            .iter()
            .position(|l| l.logical_row == row)
            .expect("row is laid out");
        vrow - v.viewport.top()
    }

    #[test]
    fn a_wide_grid_scrolls_and_clamps() {
        let lines = table_note();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        let header = screen_row_of(&v, 2);
        assert!(v.table_scrollable_at(header, 3));
        assert_eq!(v.scroll_table_at(header, 3, 4), Some(true));
        assert_eq!(drawn_rows(&v, 2..3, 10), ["‹e │ Role›"]);
        assert_eq!(v.scroll_table_at(header, 3, 4), Some(true));
        assert_eq!(drawn_rows(&v, 2..3, 10), ["‹ │ Role │"]);
        assert_eq!(v.scroll_table_at(header, 3, 4), Some(false), "clamped at 5");
        // Every row of the table scrolls together.
        assert_eq!(drawn_rows(&v, 4..5, 10), ["‹ │  ed  │"]);
        assert_eq!(v.scroll_table_at(header + 2, 0, -20), Some(true));
        assert_eq!(drawn_rows(&v, 2..3, 10), ["│ Name │ ›"]);
        // A scroll keeps the layout as it is: the rows do not wrap.
        layout_is_fresh(&v, 10);
    }

    #[test]
    fn a_grid_that_fits_does_not_scroll() {
        let lines = table_note();
        let mut v = make_view_for_lines(&lines, (0, 0), 40);
        let header = screen_row_of(&v, 2);
        assert!(!v.table_scrollable_at(header, 3));
        assert_eq!(v.scroll_table_at(header, 3, 4), None);
    }

    #[test]
    fn a_paragraph_row_does_not_scroll() {
        let lines = table_note();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (7, 0), (10, 24), 1, None);
        assert_eq!(v.scroll_table_at(screen_row_of(&v, 0), 0, 4), None);
        // Nor does a revealed table.
        update_view(&mut v, &lines, (4, 0), (10, 24), 1, None);
        assert_eq!(v.scroll_table_at(screen_row_of(&v, 2), 0, 4), None);
    }

    /// Two wide tables with a paragraph between them.
    fn two_tables() -> Vec<String> {
        [
            "| Name | Role |",
            "|------|------|",
            "",
            "middle",
            "",
            "| Name | Role |",
            "|------|------|",
            "",
            "end",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn each_table_keeps_its_own_offset() {
        let lines = two_tables();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (3, 0), (10, 24), 1, None);
        assert_eq!(v.scroll_table_at(screen_row_of(&v, 0), 0, 4), Some(true));
        assert_eq!(drawn_rows(&v, 0..1, 10), ["‹e │ Role›"]);
        assert_eq!(drawn_rows(&v, 5..6, 10), ["│ Name │ ›"]);
        // A cursor move keeps the offsets.
        update_view(&mut v, &lines, (8, 0), (10, 24), 1, None);
        assert_eq!(drawn_rows(&v, 0..1, 10), ["‹e │ Role›"]);
    }

    #[test]
    fn an_edit_resets_every_offset() {
        let mut lines = two_tables();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (3, 0), (10, 24), 1, None);
        v.scroll_table_at(screen_row_of(&v, 0), 0, 4);
        v.scroll_table_at(screen_row_of(&v, 5), 0, 4);
        lines[3].push('x');
        update_view(&mut v, &lines, (3, 7), (10, 24), 2, None);
        assert_eq!(drawn_rows(&v, 0..1, 10), ["│ Name │ ›"]);
        assert_eq!(drawn_rows(&v, 5..6, 10), ["│ Name │ ›"]);
    }

    #[test]
    fn a_click_in_a_scrolled_grid_lands_on_the_drawn_char() {
        let lines = table_note();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        let header = screen_row_of(&v, 2);
        v.scroll_table_at(header, 3, 4);
        // `‹e │ Role›`: cell 5 draws `R`, column 9 of `| Name | Role |`.
        assert_eq!(v.click_at_screen(header, 5), (2, 9));
        assert_eq!(v.text_at_screen(header, 5), Some((2, 9)));
    }

    #[test]
    fn a_pane_that_grows_shows_the_first_columns_again() {
        // Amendment of Task 8: the offset clamps on every layout.
        let lines = table_note();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        v.scroll_table_at(screen_row_of(&v, 2), 3, 4);
        update_view(&mut v, &lines, (0, 0), (40, 24), 1, None);
        assert_eq!(drawn_rows(&v, 2..6, 40), TABLE_GRID);
        // A pane that grows part of the way keeps the scroll it can.
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        v.scroll_table_at(screen_row_of(&v, 2), 3, 5);
        update_view(&mut v, &lines, (0, 0), (12, 24), 1, None);
        assert_eq!(drawn_rows(&v, 2..3, 12), ["‹me │ Role │"]);
    }

    #[test]
    fn a_table_off_the_cursor_draws_as_a_grid() {
        let lines = table_note();
        let v = make_view_for_lines(&lines, (0, 0), 40);
        assert_eq!(v.table_rows_for_testing(), vec![(2..6)]);
        assert_eq!(v.revealed_table_for_testing(), None);
        assert_eq!(drawn_rows(&v, 2..6, 40), TABLE_GRID);
    }

    #[test]
    fn the_cursor_in_any_row_reveals_the_whole_table() {
        let lines = table_note();
        let v = make_view_for_lines(&lines, (5, 2), 40);
        assert_eq!(v.revealed_table_for_testing(), Some(2..6));
        assert_eq!(drawn_rows(&v, 2..6, 40), lines[2..6]);
    }

    #[test]
    fn leaving_the_table_brings_the_grid_back() {
        let lines = table_note();
        let mut v = make_view_for_lines(&lines, (5, 2), 40);
        update_view(&mut v, &lines, (7, 0), rect(24), 1, None);
        assert_eq!(v.revealed_table_for_testing(), None);
        assert_eq!(drawn_rows(&v, 2..6, 40), TABLE_GRID);
        layout_is_fresh(&v, 40);
    }

    #[test]
    fn a_jump_into_a_table_reveals_it() {
        let (lines, at) = note_with_block(&["| Name | Role |", "|---|---|", "| Ana | ed |"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), rect(10), 1, None);
        assert_eq!(v.revealed_table_for_testing(), None);
        // The find bar sets the cursor straight onto a cell.
        update_view(&mut v, &lines, (at + 2, 3), rect(10), 1, None);
        assert_eq!(v.revealed_table_for_testing(), Some(at..at + 3));
        let extent = v.scroll_extent();
        assert!(
            (extent.top..extent.top + extent.rows).contains(&v.cursor_vrow),
            "{extent:?} {}",
            v.cursor_vrow
        );
        assert_eq!(drawn_rows(&v, at + 2..at + 3, 40), ["| Ana | ed |"]);
    }

    #[test]
    fn a_held_reveal_does_not_change_during_a_drag() {
        let lines = table_note();
        let mut v = make_view_for_lines(&lines, (0, 0), 40);
        v.hold_table_reveal(true);
        update_view(&mut v, &lines, (4, 3), rect(24), 1, None);
        assert_eq!(v.revealed_table_for_testing(), None);
        assert_eq!(drawn_rows(&v, 2..6, 40), TABLE_GRID);
        v.hold_table_reveal(false);
        update_view(&mut v, &lines, (4, 3), rect(24), 1, None);
        assert_eq!(v.revealed_table_for_testing(), Some(2..6));
        assert_eq!(drawn_rows(&v, 2..6, 40), lines[2..6]);
        layout_is_fresh(&v, 40);
    }

    #[test]
    fn grid_rows_do_not_wrap_but_revealed_rows_do() {
        let lines = table_note();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        assert_eq!(lines_of(&v, 2), 1);
        update_view(&mut v, &lines, (4, 0), (10, 24), 1, None);
        assert!(lines_of(&v, 2) > 1, "a revealed row wraps");
        layout_is_fresh(&v, 10);
        update_view(&mut v, &lines, (0, 0), (10, 24), 1, None);
        assert_eq!(lines_of(&v, 2), 1);
        layout_is_fresh(&v, 10);
    }

    #[test]
    fn column_widths_follow_an_edit() {
        let (mut lines, at) = note_with_block(&["| Name | Role |", "|---|---|", "| Ana | ed |"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (at + 2, 5), rect(24), 1, None);
        lines[at + 2].insert_str(5, "xxxxxxx");
        update_view(&mut v, &lines, (at + 2, 12), rect(24), 2, None);
        assert!(v.last_parse_was_incremental, "expected incremental path");
        full_rebuild_equals_view_state(&v, &lines);
        tables_match_a_rebuild(&v, &lines, 40);
        // Leave the table to the blank row under it.
        update_view(&mut v, &lines, (at + 3, 0), rect(24), 2, None);
        assert_eq!(
            drawn_rows(&v, at..at + 3, 40),
            [
                "│ Name       │ Role │",
                "├────────────┼──────┤",
                "│ Anaxxxxxxx │ ed   │"
            ]
        );
        layout_is_fresh(&v, 40);
    }

    #[test]
    fn a_nested_table_never_gets_a_grid() {
        let lines: Vec<String> = [
            "para",
            "",
            "- item",
            "  | a | b |",
            "  |---|---|",
            "  | c | d |",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let v = make_view_for_lines(&lines, (0, 0), 40);
        assert!(v.table_rows_for_testing().is_empty());
        assert!(drawn_rows(&v, 3..6, 40).iter().all(|r| !r.contains('│')));
    }

    #[test]
    fn a_read_only_display_never_reveals() {
        let lines = table_note();
        let mut v = EditorDisplay::new();
        v.set_reveal_caret_row(false);
        update_view(&mut v, &lines, (4, 3), rect(24), 1, None);
        assert_eq!(v.revealed_table_for_testing(), None);
        assert_eq!(drawn_rows(&v, 2..6, 40), TABLE_GRID);
    }

    #[test]
    fn typing_a_table_line_by_line() {
        let mut lines: Vec<String> = ["intro", "", ""].iter().map(|s| s.to_string()).collect();
        let mut v = make_view_for_lines(&lines, (2, 0), 40);
        let mut revision = 2;
        for (row, text) in [(2, "| a | b |"), (3, "|---|---|")] {
            if row == lines.len() {
                lines.push(String::new());
                update_view(&mut v, &lines, (row, 0), rect(24), revision, None);
                revision += 1;
            }
            for ch in text.chars() {
                lines[row].push(ch);
                let col = lines[row].chars().count();
                update_view(&mut v, &lines, (row, col), rect(24), revision, None);
                revision += 1;
                full_rebuild_equals_view_state(&v, &lines);
                assert!(
                    drawn_rows(&v, 0..lines.len(), 40)
                        .iter()
                        .all(|r| !r.contains('│')),
                    "the table under the cursor stays raw"
                );
                layout_is_fresh(&v, 40);
                tables_match_a_rebuild(&v, &lines, 40);
            }
        }
        assert_eq!(v.revealed_table_for_testing(), Some(2..4));
        update_view(&mut v, &lines, (0, 0), rect(24), revision, None);
        assert_eq!(drawn_rows(&v, 2..4, 40), ["│ a │ b │", "├───┼───┤"]);
    }

    #[test]
    fn a_reveal_after_a_line_count_change_relayouts_the_table() {
        // Enter under the table moves the cursor out of it and adds a row.
        let mut lines = table_note();
        let mut v = make_view_for_lines(&lines, (5, 6), 10);
        lines.insert(6, String::new());
        // The buffer reports the edited rows, so the layout takes the
        // relayout path across the line count change.
        v.reported_damage = Some(5..7);
        update_view(&mut v, &lines, (6, 0), (10, 24), 2, None);
        assert_eq!(v.revealed_table_for_testing(), None);
        assert_eq!(lines_of(&v, 2), 1);
        layout_is_fresh(&v, 10);
    }

    #[test]
    fn incremental_edit_inside_a_table() {
        let (mut lines, at) = note_with_block(&["| Name | Role |", "|---|---|", "| Ana | ed |"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (at + 2, 2), rect(40), 1, None);
        for (revision, ch) in (2..).zip(['x', '|', 'y', ' ']) {
            lines[at + 2].insert(5, ch);
            update_view(&mut v, &lines, (at + 2, 6), rect(40), revision, None);
            full_rebuild_equals_view_state(&v, &lines);
        }
        lines[at].insert(3, 'z');
        update_view(&mut v, &lines, (at, 4), rect(40), 9, None);
        assert!(v.last_parse_was_incremental, "expected incremental path");
        full_rebuild_equals_view_state(&v, &lines);
    }

    #[test]
    fn incremental_edit_that_adds_a_table() {
        // Type the delimiter row under a pipe line, one key at a time.
        let (mut lines, at) = note_with_block(&["| a | b |"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (at, 9), rect(40), 1, None);
        lines.insert(at + 1, String::new());
        update_view(&mut v, &lines, (at + 1, 0), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &lines);
        for (revision, ch) in (3..).zip("|---|---|".chars()) {
            lines[at + 1].push(ch);
            let col = lines[at + 1].chars().count();
            update_view(&mut v, &lines, (at + 1, col), rect(40), revision, None);
            full_rebuild_equals_view_state(&v, &lines);
        }
        assert!(v.last_parse_was_incremental, "expected incremental path");
        assert!(v.parse_state.buf().lines[at].table_row().is_some());
    }

    #[test]
    fn incremental_edit_that_types_a_table_under_a_paragraph() {
        // No blank row between the paragraph and the table.
        let (mut lines, at) = note_with_block(&["intro line", "| a | b |"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (at + 1, 9), rect(40), 1, None);
        lines.insert(at + 2, String::new());
        update_view(&mut v, &lines, (at + 2, 0), rect(40), 2, None);
        full_rebuild_equals_view_state(&v, &lines);
        for (revision, ch) in (3..).zip("|---|---|".chars()) {
            lines[at + 2].push(ch);
            let col = lines[at + 2].chars().count();
            update_view(&mut v, &lines, (at + 2, col), rect(40), revision, None);
            full_rebuild_equals_view_state(&v, &lines);
        }
        assert!(v.last_parse_was_incremental, "expected incremental path");
        assert!(v.parse_state.buf().lines[at].table_row().is_none());
        assert!(v.parse_state.buf().lines[at + 1].table_row().is_some());
    }

    #[test]
    fn incremental_edit_on_the_last_row_with_text_under_it() {
        // GFM makes the text line a body row; a heading under it ends the table.
        let (mut lines, at) = note_with_block(&[
            "| a | b |",
            "|---|---|",
            "| 1 | 2 |",
            "loose text",
            "# head",
        ]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (at + 2, 9), rect(40), 1, None);
        for (revision, ch) in (2..).zip(['x', '|', 'y']) {
            lines[at + 2].push(ch);
            let col = lines[at + 2].chars().count();
            update_view(&mut v, &lines, (at + 2, col), rect(40), revision, None);
            full_rebuild_equals_view_state(&v, &lines);
            assert!(v.last_parse_was_incremental, "expected incremental path");
        }
        let buf = v.parse_state.buf();
        assert!(buf.lines[at + 3].table_row().is_some());
        assert!(buf.lines[at + 4].table_row().is_none());
    }

    #[test]
    fn incremental_edit_that_removes_a_table() {
        let (mut lines, at) = note_with_block(&["| a | b |", "|---|---|", "| 1 | 2 |"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (at + 1, 9), rect(40), 1, None);
        assert!(v.parse_state.buf().lines[at].table_row().is_some());
        let mut revision = 2;
        while !lines[at + 1].is_empty() {
            lines[at + 1].pop();
            let col = lines[at + 1].chars().count();
            update_view(&mut v, &lines, (at + 1, col), rect(40), revision, None);
            full_rebuild_equals_view_state(&v, &lines);
            revision += 1;
        }
        lines.remove(at + 1);
        update_view(&mut v, &lines, (at, 9), rect(40), revision, None);
        full_rebuild_equals_view_state(&v, &lines);
        assert!(v.parse_state.buf().lines[at].table_row().is_none());
    }

    #[test]
    fn incremental_edit_reuses_fence_ranges_without_rescanning() {
        // A fence block plus plain paragraphs elsewhere. An edit inside a
        // plain paragraph (not touching the fence) must take the
        // incremental path — at which point `fence_ranges` is skipped
        // rather than rescanned, per the structural guards that already
        // gate the splice. Verify it stays correct anyway.
        let mut v = EditorDisplay::new();
        let mut lines: Vec<String> = vec![
            "```".to_string(),
            "code line".to_string(),
            "```".to_string(),
        ];
        lines.extend((0..200).map(|i| format!("paragraph {i} with some text")));
        update_view(&mut v, &lines, (100, 0), rect(40), 1, None);

        lines[100].push('x');
        update_view(&mut v, &lines, (100, lines[100].len()), rect(40), 2, None);
        assert!(v.last_parse_was_incremental, "expected incremental path");

        let fresh = ParsedBuffer::parse_lines(&lines);
        assert_eq!(
            v.fence_ranges,
            crate::logic::editor::parse_incremental::fence_ranges_from_kinds(&fresh.kinds),
            "fence_ranges must stay correct after a skipped recompute"
        );
    }

    #[test]
    fn incremental_edit_patches_only_cursor_rows_of_gutter_insets() {
        // Blockquote rows at the top; a content edit far away (row 150)
        // combined with the cursor moving between two blockquote rows in
        // the same frame. The edit alone keeps the parse incremental; the
        // cursor move is what gutter_insets must still react to correctly
        // without re-walking every row.
        let mut v = EditorDisplay::new();
        // Blank line after the blockquote so the paragraph run below gets
        // its own reset boundary instead of lazily continuing the quote —
        // otherwise every row folds into one giant construct and even a
        // distant edit falls back to a full rebuild.
        let mut lines: Vec<String> = vec![
            "> quoted line 0".to_string(),
            "> quoted line 1".to_string(),
            "> quoted line 2".to_string(),
            String::new(),
        ];
        lines.extend((0..200).map(|i| format!("paragraph {i} with some text")));
        update_view(&mut v, &lines, (0, 0), rect(40), 1, None);

        lines[151].push('x');
        update_view(&mut v, &lines, (1, 0), rect(40), 2, None);
        assert!(v.last_parse_was_incremental, "expected incremental path");

        let mut fresh_view = EditorDisplay::new();
        update_view(&mut fresh_view, &lines, (1, 0), rect(40), 1, None);
        assert_eq!(
            v.gutter_insets_for_testing(),
            fresh_view.gutter_insets_for_testing(),
            "patched gutter_insets must match a full rebuild"
        );
    }

    #[test]
    fn incremental_edit_patches_only_the_touched_code_block_of_code_box_width() {
        // Two fenced blocks. Growing a line inside the SECOND block must
        // not touch the first block's cached width, and the result must
        // match a full rebuild.
        let mut v = EditorDisplay::new();
        let mut lines: Vec<String> = vec![
            "```".to_string(),
            "short".to_string(),
            "```".to_string(),
            "paragraph between blocks".to_string(),
            "```".to_string(),
            "also short".to_string(),
            "```".to_string(),
        ];
        update_view(&mut v, &lines, (5, 0), rect(40), 1, None);
        let before_first_block = v.code_box_width_for_testing()[0..3].to_vec();

        lines[5].push_str(" grown considerably wider now");
        update_view(&mut v, &lines, (5, lines[5].len()), rect(40), 2, None);
        assert!(v.last_parse_was_incremental, "expected incremental path");

        assert_eq!(
            v.code_box_width_for_testing()[0..3],
            before_first_block[..],
            "the untouched first block's width must be unchanged"
        );

        let mut fresh_view = EditorDisplay::new();
        update_view(
            &mut fresh_view,
            &lines,
            (5, lines[5].len()),
            rect(40),
            1,
            None,
        );
        assert_eq!(
            v.code_box_width_for_testing(),
            fresh_view.code_box_width_for_testing(),
            "patched code_box_width must match a full rebuild"
        );
    }

    #[test]
    fn incremental_text_change_does_not_rebuild_all_of_rendered_cache() {
        // Verify that after an incremental text edit, rendered_cache rows
        // outside the widened range are NOT re-derived from scratch. We
        // can't directly observe the rebuild, but we CAN verify the cache
        // contents stay correct (matching a full rebuild's output).
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = (0..200)
            .map(|i| format!("paragraph {i} with some text"))
            .collect();
        update_view(&mut v, &lines, (100, 0), rect(40), 1, None);

        // Snapshot rendered_cache before the edit.
        let before: Vec<Vec<bool>> = v
            .rendered_cache
            .iter()
            .enumerate()
            .filter(|(i, _)| *i < 50 || *i > 150)
            .map(|(_, v)| v.clone())
            .collect();

        // Edit a paragraph in the middle.
        let mut edited = lines.clone();
        edited[100].push('x');
        update_view(&mut v, &edited, (100, edited[100].len()), rect(40), 2, None);

        // Rows far outside the damaged range must be byte-identical.
        let after: Vec<Vec<bool>> = v
            .rendered_cache
            .iter()
            .enumerate()
            .filter(|(i, _)| *i < 50 || *i > 150)
            .map(|(_, v)| v.clone())
            .collect();
        assert_eq!(
            before, after,
            "rendered_cache rows outside damaged range must be unchanged"
        );

        // The incremental path must have been taken.
        assert!(v.last_parse_was_incremental);
    }

    // Heuristic widener fires on an in-list content edit.
    //
    // Needs a buffer big enough that strict widener (which on a
    // loose list with no interior reset boundaries expands to
    // `[0, lines.len()]`) cap-trips, so the edit falls to
    // widen_to_safe over the loose-list blanks. With
    // MAX_INCREMENTAL_LINES=256 we use ~500 items.

    fn make_loose_list(n_items: usize) -> Vec<String> {
        let mut out = Vec::with_capacity(n_items * 2);
        for i in 0..n_items {
            out.push(format!("- item {i}"));
            if i + 1 < n_items {
                out.push(String::new());
            }
        }
        out
    }

    #[test]
    fn try_incremental_parse_uses_heuristic_on_in_list_edit() {
        let mut v = EditorDisplay::new();
        let lines = make_loose_list(300);
        let mid_row = 200;
        update_view(&mut v, &lines, (mid_row, 0), rect(20), 1, None);

        let mut edited = lines.clone();
        edited[mid_row].push('x');
        update_view(
            &mut v,
            &edited,
            (mid_row, edited[mid_row].len()),
            rect(20),
            2,
            None,
        );

        assert!(
            v.last_parse_was_incremental,
            "edit inside large loose list must take incremental path \
             (lazy-guard relaxation + widen_to_safe over the loose-list blanks)"
        );
        assert_eq!(
            v.last_splice_path,
            Some(SplicePath::Heuristic),
            "expected Heuristic path on large loose list edit, got {:?}",
            v.last_splice_path
        );
    }

    // Lazy-guard relaxation must NOT skip when the edit is a
    // list-marker flip. The marker-flip guard above the lazy guard
    // should bail first, and even if it didn't, the lazy guard's
    // kind_qualifies check should also bail since ListMarker is the
    // OLD kind but the new line is a different marker (still a list
    // marker, so the `looks_like_list_marker` flip check passes —
    // both old and new look like list markers; the lazy guard would
    // relax). However the kinds-comparison test ensures the edit
    // becomes a divergent classification only via the verify path.
    //
    // Actually re-reading: marker-style flip "- a" → "* a" does NOT
    // change `looks_like_list_marker` (both return true). The lazy
    // guard relaxation lets it through. The widener attempts splice.
    // If the slice's per-row kinds match the parent's, no divergence;
    // splice succeeds. If marker-style switches the classification,
    // verify catches it.
    //
    // The scenario "- a" → "* a" produces ListMarker in
    // both. Slice parses "* a" alone as a list with `*` marker;
    // kinds[0] = ListMarker. Parent had ListMarker too. No
    // divergence. Splice succeeds via the heuristic widener.
    //
    // This test instead asserts the negative: a more-aggressive
    // structural change (e.g. removing the marker entirely, turning
    // a list row into a Plain row) must bail via the existing
    // looks_like_list_marker flip guard (KindGuard bail).
    #[test]
    fn try_incremental_parse_lazy_guard_still_bails_on_marker_removal() {
        let mut v = EditorDisplay::new();
        let lines: Vec<String> = vec!["- a".into(), "".into(), "- b".into()];
        update_view(&mut v, &lines, (0, 3), rect(20), 1, None);

        let mut edited = lines.clone();
        edited[0] = "a".into(); // remove marker — `- a` → `a`
        update_view(&mut v, &edited, (0, 1), rect(20), 2, None);

        // The looks_like_list_marker flip guard above the lazy guard
        // must bail this case (KindGuard). The lazy-guard relaxation
        // never sees it.
        assert!(
            !v.last_parse_was_incremental,
            "list-marker removal must NOT take incremental path \
             — looks_like_list_marker flip guard bails first"
        );
    }

    #[test]
    fn click_on_barred_blockquote_maps_past_gutter() {
        // Blockquote on row 0 is NOT the cursor row (cursor parked on row 1),
        // so row 0 renders "│ hello". vrow 0 is that row's single visual line.
        let lines = vec!["> hello".to_string(), "tail".to_string()];
        let view = make_view_for_lines(&lines, (1, 0), 80);
        // Click screen col 2 ('h' after the 2-col "│ " gutter) → logical col 2.
        let (row, col) = view.click_to_logical_for_testing(0, 2);
        assert_eq!((row, col), (0, 2));
    }
}

/// Differential soak for the incremental parse widener.
///
/// The widener's guards were narrowed to `ListMarker` because a 100 000-case run
/// found `Blockquote`, `Plain` and `ListContinuation` producing classifications
/// that disagreed with a fresh parse — usually on a row *past* `widened.end`,
/// where the in-window post-slice verify does not look. Nothing in the ordinary
/// suite reproduces that: unlocking `Blockquote` leaves every test green. This is
/// the harness that does not.
///
/// Ignored by default because 100k cases is minutes, not milliseconds:
///
/// ```text
/// SOAK_CASES=100000 cargo test -p kimun-notes --lib widener_soak -- --ignored --nocapture
/// ```
///
/// **To evaluate an unlock**, widen `kind_qualifies` in `try_incremental_parse`
/// to the kind under test and re-run. A green soak is the evidence the guard's
/// own comment asks for; anything else is a reason the kind stays excluded.
#[cfg(test)]
mod widener_soak {
    use super::tests::update_view;
    use super::*;
    use proptest::prelude::*;

    /// Blocks, not independent rows.
    ///
    /// The failure this harness exists to reproduce needs a specific
    /// arrangement — a `>` row nested *inside* a list item (so `lazy_depth == 1`)
    /// with a blank immediately after it, which is where `damaged.end` lands and
    /// where the post-edit parse can flip the row to `ListContinuation`. Rows
    /// drawn independently produce blockquotes and lists constantly and that
    /// arrangement almost never, which is why the first version of this soak
    /// passed 20 000 cases of a configuration known to be wrong.
    fn block() -> impl Strategy<Value = Vec<String>> {
        prop_oneof![
            Just(vec!["plain paragraph text".to_string(), String::new()]),
            Just(vec![
                "plain paragraph".to_string(),
                "second line of it".to_string(),
                String::new(),
            ]),
            // A list holding a quote: the nested-lazy shape.
            Just(vec![
                "- list item".to_string(),
                "  > nested quote".to_string(),
                String::new(),
            ]),
            // The same with a marker carrying only whitespace — the exact row the
            // soak's original finding named.
            Just(vec![
                "- list item".to_string(),
                ">     ".to_string(),
                String::new(),
            ]),
            Just(vec![
                "- list item".to_string(),
                "  continuation".to_string(),
                "  > quote inside".to_string(),
                String::new(),
            ]),
            Just(vec![
                "> quoted line".to_string(),
                "lazy continuation".to_string(),
                String::new(),
            ]),
            Just(vec![">     ".to_string(), String::new()]),
            Just(vec!["# heading".to_string(), String::new()]),
            Just(vec![
                "```".to_string(),
                "fenced".to_string(),
                "```".to_string(),
                String::new(),
            ]),
            Just(vec!["    indented code".to_string(), String::new()]),
            Just(vec![
                "setext".to_string(),
                "=====".to_string(),
                String::new()
            ]),
        ]
    }

    /// Edits that keep the row count. Marker-altering ones included: an edit that
    /// flips a kind is *supposed* to be refused by the guards above the
    /// relaxation, and a soak that only appends letters never tests that.
    fn edit(original: &str) -> Vec<String> {
        let mut out = vec![
            format!("{original}x"),
            format!("{original} "),
            format!("> {original}"),
            format!("  {original}"),
        ];
        if !original.is_empty() {
            out.push(original[..original.len() - 1].to_string());
            out.push(original.trim_start().to_string());
            out.push(original.replacen('>', " ", 1));
            out.push(original.replacen('-', " ", 1));
        }
        // Only variants that actually change the row. Several of these are
        // no-ops on some inputs — `trim_start` on an already-trimmed row,
        // `replacen('>')` on a row without one — and filtering here rather than
        // rejecting in the test is what keeps proptest from aborting on global
        // rejects long before it has explored anything.
        out.retain(|candidate| candidate != original);
        out.dedup();
        out
    }

    fn cases() -> u32 {
        std::env::var("SOAK_CASES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(256)
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: cases(), ..ProptestConfig::default() })]

        #[test]
        #[ignore = "soak: run explicitly with SOAK_CASES"]
        fn an_incremental_splice_agrees_with_a_fresh_parse(
            blocks in prop::collection::vec(block(), 2..8),
            row_pick in any::<prop::sample::Index>(),
            edit_pick in any::<prop::sample::Index>(),
        ) {
            let lines: Vec<String> = blocks.concat();
            prop_assume!(lines.len() >= 3);
            let target = row_pick.index(lines.len());
            let variants = edit(&lines[target]);
            prop_assume!(!variants.is_empty());
            let mut edited = lines.clone();
            edited[target] = variants[edit_pick.index(variants.len())].clone();

            let mut view = EditorDisplay::new();
            update_view(&mut view, &lines, (target, 0), (40, 20), 1, None);
            view.note_damage(target..target + 1, 0);
            update_view(&mut view, &edited, (target, 0), (40, 20), 2, None);

            // A full-parse fallback trivially agrees; only a *wrong splice* fails.
            let fresh = ParsedBuffer::parse_lines(&edited);
            prop_assert_eq!(
                &view.parse_state.buf().kinds,
                &fresh.kinds,
                "kinds diverged (incremental={}) for {:?} -> row {} = {:?}",
                view.last_parse_was_incremental(),
                lines,
                target,
                edited[target]
            );
            prop_assert_eq!(
                &view.parse_state.buf().lazy_depth,
                &fresh.lazy_depth,
                "lazy_depth diverged (incremental={})",
                view.last_parse_was_incremental()
            );
            // A right splice can still change a row's quote depth, so the
            // insets drawn from it must follow.
            let mut fresh_view = EditorDisplay::new();
            update_view(&mut fresh_view, &edited, (target, 0), (40, 20), 1, None);
            prop_assert_eq!(
                &view.gutter_insets,
                &fresh_view.gutter_insets,
                "insets diverged (incremental={}) for {:?} -> row {} = {:?}",
                view.last_parse_was_incremental(),
                lines,
                target,
                edited[target]
            );
        }
    }
}

/// How a note's frontmatter block is drawn: a titled top rule, the property
/// rows on a box background, and a bottom rule.
#[cfg(test)]
mod frontmatter_box_tests {
    use super::tests::{rect, update_view};
    use super::*;
    use crate::logic::editor::markdown::runs::Role;

    fn lines(text: &str) -> Vec<String> {
        text.split('\n').map(str::to_string).collect()
    }

    fn row_text(frame: &EditorFrame, row: usize) -> String {
        frame.rows[row]
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect()
    }

    fn roles(frame: &EditorFrame, row: usize) -> Vec<Role> {
        frame.rows[row].runs.iter().map(|r| r.role).collect()
    }

    /// A view of `text` with the cursor at `cursor`, 40 columns wide.
    fn view(text: &str, cursor: (usize, usize)) -> (EditorDisplay, EditorFrame) {
        let mut v = EditorDisplay::new();
        v.pin_frontmatter(true);
        update_view(&mut v, &lines(text), cursor, rect(12), 1, None);
        let frame = v.frame(40, true);
        (v, frame)
    }

    const NOTE: &str = "---\ntags: [a]\ndue: tomorrow\n---\nBody";

    #[test]
    fn the_opening_fence_draws_as_a_titled_rule() {
        let (_, frame) = view(NOTE, (4, 0));
        let text = row_text(&frame, 0);
        assert!(text.starts_with("─ properties "), "got {text:?}");
        assert!(text.ends_with('─'), "got {text:?}");
        assert_eq!(text.chars().count(), 40, "the rule spans the pane");
        assert_eq!(
            roles(&frame, 0),
            vec![Role::Rule, Role::FrontmatterTitle, Role::Rule]
        );
    }

    #[test]
    fn the_closing_fence_draws_as_a_plain_rule() {
        let (_, frame) = view(NOTE, (4, 0));
        assert_eq!(row_text(&frame, 3), "─".repeat(40));
        assert_eq!(roles(&frame, 3), vec![Role::Rule]);
    }

    #[test]
    fn property_rows_sit_on_one_box_that_hugs_the_widest_row() {
        let (_, frame) = view(NOTE, (4, 0));
        for row in [1, 2] {
            assert_eq!(roles(&frame, row)[0], Role::FrontmatterText);
            assert!(frame.rows[row].runs.iter().all(|r| r.code_box));
        }
        // "due: tomorrow" is the widest row, 13 columns.
        assert_eq!(row_text(&frame, 1), "tags: [a]    ");
        assert_eq!(row_text(&frame, 2), "due: tomorrow");
    }

    #[test]
    fn property_rows_keep_their_text_unstyled() {
        // `#tag` and `**x**` in a property value are text, not markdown.
        let (_, frame) = view("---\nnote: **x** #tag\n---\nBody", (3, 0));
        assert_eq!(row_text(&frame, 1), "note: **x** #tag");
        assert_eq!(roles(&frame, 1), vec![Role::FrontmatterText]);
    }

    #[test]
    fn the_body_below_the_block_is_unchanged() {
        let (_, frame) = view(NOTE, (4, 0));
        assert_eq!(row_text(&frame, 4), "Body");
        assert!(frame.rows[4].runs.iter().all(|r| !r.code_box));
        assert_eq!(frame.rows[4].logical_row, 4);
    }

    #[test]
    fn a_fence_that_holds_the_cursor_shows_raw() {
        let (_, frame) = view(NOTE, (0, 1));
        assert_eq!(row_text(&frame, 0), "---");
        let (_, frame) = view(NOTE, (3, 1));
        assert_eq!(row_text(&frame, 3), "---");
    }

    #[test]
    fn an_unclosed_block_is_drawn_as_plain_text() {
        let (_, frame) = view("---\ntags: [a]\n\nBody", (3, 0));
        assert!(!roles(&frame, 1).contains(&Role::FrontmatterText));
        assert!(
            frame
                .rows
                .iter()
                .all(|r| r.runs.iter().all(|run| run.role != Role::FrontmatterTitle))
        );
    }

    #[test]
    fn a_toml_block_gets_the_same_box() {
        let (_, frame) = view("+++\ntitle = \"x\"\n+++\nBody", (3, 0));
        assert!(row_text(&frame, 0).starts_with("─ properties "));
        assert_eq!(roles(&frame, 1)[0], Role::FrontmatterText);
    }

    #[test]
    fn closing_the_block_by_typing_the_fence_draws_the_box() {
        let mut v = EditorDisplay::new();
        v.pin_frontmatter(true);
        update_view(
            &mut v,
            &lines("---\ntags: [a]\n\nBody"),
            (3, 0),
            rect(12),
            1,
            None,
        );
        update_view(
            &mut v,
            &lines("---\ntags: [a]\n---\nBody"),
            (3, 0),
            rect(12),
            2,
            None,
        );
        let frame = v.frame(40, true);
        assert!(row_text(&frame, 0).starts_with("─ properties "));
        assert_eq!(roles(&frame, 1)[0], Role::FrontmatterText);
    }

    #[test]
    fn breaking_the_closing_fence_drops_the_box() {
        let mut v = EditorDisplay::new();
        v.pin_frontmatter(true);
        update_view(&mut v, &lines(NOTE), (4, 0), rect(12), 1, None);
        update_view(
            &mut v,
            &lines("---\ntags: [a]\ndue: tomorrow\nx\nBody"),
            (4, 0),
            rect(12),
            2,
            None,
        );
        let frame = v.frame(40, true);
        assert!(!row_text(&frame, 0).starts_with("─ properties "));
        assert!(!roles(&frame, 1).contains(&Role::FrontmatterText));
    }

    #[test]
    fn editing_a_property_resizes_the_box() {
        let mut v = EditorDisplay::new();
        v.pin_frontmatter(true);
        update_view(&mut v, &lines(NOTE), (4, 0), rect(12), 1, None);
        update_view(
            &mut v,
            &lines("---\ntags: [a]\ndue: tomorrow at noon\n---\nBody"),
            (4, 0),
            rect(12),
            2,
            None,
        );
        let frame = v.frame(40, true);
        assert_eq!(row_text(&frame, 1).chars().count(), 21);
    }

    #[test]
    fn an_edit_far_below_the_block_leaves_the_box_alone() {
        let mut text: Vec<String> = lines(NOTE);
        text.extend((0..100).map(|i| format!("paragraph {i}")));
        let mut v = EditorDisplay::new();
        v.pin_frontmatter(true);
        update_view(&mut v, &text, (8, 0), rect(12), 1, None);
        text[8].push('x');
        update_view(&mut v, &text, (8, 1), rect(12), 2, None);
        assert!(v.last_parse_was_incremental, "expected incremental path");
        let frame = v.frame(40, true);
        assert!(row_text(&frame, 0).starts_with("─ properties "));
        assert_eq!(roles(&frame, 1)[0], Role::FrontmatterText);
    }

    #[test]
    fn a_note_without_frontmatter_is_untouched() {
        let (_, frame) = view("# Title\nBody", (1, 0));
        assert!(frame.rows.iter().all(|r| {
            r.runs
                .iter()
                .all(|run| !matches!(run.role, Role::FrontmatterTitle | Role::FrontmatterText))
        }));
    }
}

/// When the frontmatter block folds to one row and when it opens. Rows below a
/// folded block keep their buffer line numbers, and the cursor never sits on a
/// row that is not drawn.
#[cfg(test)]
mod frontmatter_fold_tests {
    use super::tests::{rect, update_view};
    use super::*;
    use crate::logic::editor::markdown::runs::Role;
    use crate::logic::editor::rope_buffer::RopeBuffer;
    use crate::logic::editor::snapshot::EditorSnapshot;
    use crate::ropetext::{Column, Text};
    use std::num::NonZeroU64;

    const NOTE: &str = "---\ntags: [a]\ndue: tomorrow\n---\nBody\nMore";

    fn lines(text: &str) -> Vec<String> {
        text.split('\n').map(str::to_string).collect()
    }

    fn row_text(frame: &EditorFrame, row: usize) -> String {
        frame.rows[row]
            .runs
            .iter()
            .map(|r| r.text.as_str())
            .collect()
    }

    fn logical_rows(frame: &EditorFrame) -> Vec<usize> {
        frame.rows.iter().map(|r| r.logical_row).collect()
    }

    /// Draw `NOTE` for the first time with the cursor on `cursor`.
    fn drawn(cursor: (usize, usize)) -> (EditorDisplay, EditorFrame) {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines(NOTE), cursor, rect(12), 1, None);
        let frame = v.frame(40, true);
        (v, frame)
    }

    /// Another frame of the same text, as the editor draws one when nothing
    /// was edited: the same `Text`, so the same revision.
    fn redraw(v: &mut EditorDisplay, cursor: (usize, usize)) -> EditorFrame {
        let snap =
            EditorSnapshot::of_buffer(v.text_snapshot.clone(), cursor, NonZeroU64::new(1).unwrap());
        v.update_sized(&snap, 40, 12);
        v.frame(40, true)
    }

    #[test]
    fn a_block_with_the_cursor_below_it_folds_to_one_row() {
        let (_, frame) = drawn((4, 0));
        assert_eq!(logical_rows(&frame), [0, 4, 5]);
        let summary = row_text(&frame, 0);
        assert!(
            summary.starts_with("─ properties · tags, due "),
            "{summary:?}"
        );
        assert_eq!(summary.chars().count(), 40);
        assert_eq!(
            frame.rows[0]
                .runs
                .iter()
                .map(|r| r.role)
                .collect::<Vec<_>>(),
            [
                Role::Rule,
                Role::FrontmatterTitle,
                Role::FrontmatterText,
                Role::Rule
            ]
        );
    }

    #[test]
    fn a_block_with_no_keys_folds_to_a_titled_rule() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines("---\n---\nBody"), (2, 0), rect(12), 1, None);
        let frame = v.frame(40, true);
        let summary = row_text(&frame, 0);
        assert!(summary.starts_with("─ properties ─"), "{summary:?}");
        assert_eq!(logical_rows(&frame), [0, 2]);
    }

    #[test]
    fn a_narrow_pane_cuts_the_keys_with_an_ellipsis() {
        let mut v = EditorDisplay::new();
        let note = "---\nalpha: 1\nbeta: 2\ngamma: 3\n---\nBody";
        update_view(&mut v, &lines(note), (5, 0), (24, 12), 1, None);
        let frame = v.frame(24, true);
        let summary = row_text(&frame, 0);
        assert_eq!(summary.chars().count(), 24, "{summary:?}");
        assert!(summary.contains('…'), "{summary:?}");
        assert!(summary.ends_with('─'), "{summary:?}");
    }

    #[test]
    fn a_pane_too_narrow_for_the_title_gets_a_bare_rule() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines(NOTE), (4, 0), (8, 12), 1, None);
        assert_eq!(row_text(&v.frame(8, true), 0), "─".repeat(8));
    }

    #[test]
    fn the_cursor_inside_the_block_opens_it() {
        let (_, frame) = drawn((2, 3));
        assert_eq!(logical_rows(&frame), [0, 1, 2, 3, 4, 5]);
        assert!(row_text(&frame, 0).starts_with("─ properties ─"));
        assert_eq!(row_text(&frame, 2), "due: tomorrow");
    }

    #[test]
    fn the_cursor_on_line_one_of_a_fresh_note_leaves_the_block_folded() {
        let (_, frame) = drawn((0, 0));
        assert_eq!(logical_rows(&frame), [0, 4, 5]);
    }

    #[test]
    fn once_the_reader_has_moved_line_one_opens_the_block() {
        let (mut v, _) = drawn((0, 0));
        assert_eq!(logical_rows(&redraw(&mut v, (4, 0))), [0, 4, 5]);
        assert_eq!(logical_rows(&redraw(&mut v, (0, 0))), [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn leaving_the_block_folds_it_again() {
        let (mut v, _) = drawn((2, 0));
        assert_eq!(logical_rows(&redraw(&mut v, (2, 1))), [0, 1, 2, 3, 4, 5]);
        assert_eq!(logical_rows(&redraw(&mut v, (5, 0))), [0, 4, 5]);
    }

    #[test]
    fn loading_another_note_starts_the_first_move_rule_over() {
        let (mut v, _) = drawn((0, 0));
        redraw(&mut v, (4, 0));
        v.note_loaded();
        update_view(&mut v, &lines(NOTE), (0, 0), rect(12), 2, None);
        assert_eq!(logical_rows(&v.frame(40, true)), [0, 4, 5]);
    }

    #[test]
    fn a_pin_holds_the_block_open_and_unpinning_folds_it() {
        let (mut v, _) = drawn((5, 0));
        v.pin_frontmatter(true);
        assert_eq!(logical_rows(&redraw(&mut v, (5, 0))), [0, 1, 2, 3, 4, 5]);
        v.pin_frontmatter(false);
        assert_eq!(logical_rows(&redraw(&mut v, (5, 0))), [0, 4, 5]);
    }

    #[test]
    fn a_find_match_inside_the_block_opens_it() {
        let (mut v, _) = drawn((5, 0));
        v.set_frontmatter_find_row(Some(2));
        assert_eq!(logical_rows(&redraw(&mut v, (5, 0))), [0, 1, 2, 3, 4, 5]);
        v.set_frontmatter_find_row(None);
        assert_eq!(logical_rows(&redraw(&mut v, (5, 0))), [0, 4, 5]);
    }

    #[test]
    fn the_top_of_the_block_is_found_by_pane_row() {
        let (mut v, _) = drawn((5, 0));
        assert!(v.frontmatter_top_at(0), "the summary is the top");
        assert!(!v.frontmatter_top_at(1));
        v.pin_frontmatter(true);
        redraw(&mut v, (5, 0));
        assert!(v.frontmatter_top_at(0), "the top rule is the top");
        assert!(!v.frontmatter_top_at(1));
        assert_eq!(v.frontmatter_first_property_row(), Some(1));
    }

    #[test]
    fn a_note_without_frontmatter_has_no_top() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines("a\nb"), (0, 0), rect(12), 1, None);
        assert!(!v.frontmatter_top_at(0));
        assert_eq!(v.frontmatter_first_property_row(), None);
    }

    #[test]
    fn folding_a_block_above_the_view_keeps_the_same_text_on_top() {
        let mut text = lines("---\ntags: [a]\ndue: x\n---");
        text.extend((0..60).map(|i| format!("paragraph {i}")));
        let mut v = EditorDisplay::new();
        v.pin_frontmatter(true);
        update_view(&mut v, &text, (40, 0), rect(10), 1, None);
        let open_top = v.frame(40, true).rows[0].logical_row;
        assert!(open_top > 4, "the view is scrolled below the block");
        v.pin_frontmatter(false);
        update_view(&mut v, &text, (40, 0), rect(10), 1, None);
        let frame = v.frame(40, true);
        assert_eq!(frame.rows[0].logical_row, open_top);
        assert!(frame.rows.iter().any(|r| r.logical_row == 40));
    }

    #[test]
    fn the_cursor_cell_is_on_screen_beside_a_folded_block() {
        let (_, frame) = drawn((5, 2));
        // Rows drawn: summary, Body, More. The cursor is on `More`.
        assert_eq!(frame.cursor, Some((2, 2)));
    }

    /// A buffer of `NOTE` the display has drawn, cursor at `row`.
    fn buffer_at(row: usize) -> (EditorDisplay, RopeBuffer) {
        let mut buf = RopeBuffer::new(Text::from(NOTE));
        let at = buf.text().position(row, Column::new(0)).unwrap();
        buf.move_to(at);
        let mut v = EditorDisplay::new();
        let snap = EditorSnapshot::of_buffer(
            buf.text().clone(),
            buf.cursor(),
            NonZeroU64::new(1).unwrap(),
        );
        v.update_sized(&snap, 40, 12);
        // Move off line one so the block is folded and armed.
        (v, buf)
    }

    #[test]
    fn moving_up_into_a_folded_block_lands_on_its_closing_fence() {
        let (mut v, mut buf) = buffer_at(4);
        assert_eq!(v.fm_hidden, Some(1..4), "folded");
        assert!(v.move_cursor_visually(&mut buf, false, false));
        assert_eq!(buf.cursor().0, 3, "the closing fence");
    }

    #[test]
    fn moving_down_from_the_folded_block_enters_it_at_the_first_property() {
        let (mut v, mut buf) = buffer_at(0);
        assert_eq!(v.fm_hidden, Some(1..4), "folded under the fresh-note rule");
        assert!(v.move_cursor_visually(&mut buf, true, false));
        assert_eq!(buf.cursor().0, 1, "the first property row, not the body");
    }

    #[test]
    fn moving_down_from_the_closing_fence_of_an_open_block_goes_to_the_body() {
        let (mut v, mut buf) = buffer_at(3);
        assert_eq!(v.fm_hidden, None, "the cursor inside opens it");
        assert!(v.move_cursor_visually(&mut buf, true, false));
        assert_eq!(buf.cursor().0, 4);
    }
}

/// Pad lines a frontend reserves under rows (inline images), and the TUI's
/// promise that it never gets any.
#[cfg(test)]
mod image_reserve_tests {
    use super::tests::{rect, update_view};
    use super::*;
    use crate::logic::editor::rope_buffer::RopeBuffer;
    use crate::logic::editor::snapshot::EditorSnapshot;
    use crate::ropetext::{Column, Text};
    use std::num::NonZeroU64;

    fn note() -> Vec<String> {
        ["intro", "![a](x.png)", "after"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    /// `(logical row, pad)` of every visual line.
    fn shape(v: &EditorDisplay) -> Vec<(usize, bool)> {
        v.layout
            .visual_lines()
            .iter()
            .map(|l| (l.logical_row, l.pad))
            .collect()
    }

    fn fresh_layout(v: &EditorDisplay) -> Layout {
        let hints = row_hints(
            &v.rendered_cache,
            &v.gutter_insets,
            &v.image_reserves,
            v.fm_hidden.as_ref(),
            v.tables.no_wrap(),
        );
        Layout::compute(&v.text_snapshot, 40, Metrics::default(), &hints)
    }

    const PADDED: [(usize, bool); 6] = [
        (0, false),
        (1, false),
        (1, true),
        (1, true),
        (1, true),
        (2, false),
    ];

    /// The flag that conceals every embed row whatever the caret is the
    /// read-only display's ([`EditorDisplay::set_reveal_caret_row`] off: a
    /// facet chunk). It is off by default, so the TUI and the note editor
    /// keep revealing the caret row, and a note without images is laid out
    /// as before.
    #[test]
    fn reveal_off_conceals_the_caret_row_embed_and_reveal_on_is_the_default() {
        let image = [ImageLine { row: 1, rows: 3 }];
        // By default the caret row shows its markdown, the image below it.
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (1, 3), rect(10), 1, None);
        v.set_image_lines(&image);
        assert_eq!(shape(&v), PADDED, "the caret row reveals its embed");
        assert_eq!(drawn(&v)[1], "![a](x.png)");

        // A note without images: no pads, no spots, the same lines.
        let mut plain = EditorDisplay::new();
        update_view(&mut plain, &note(), (1, 3), rect(10), 1, None);
        let before = shape(&plain);
        plain.set_image_lines(&[]);
        assert_eq!(shape(&plain), before);
        assert_eq!(before, [(0, false), (1, false), (2, false)]);
        assert!(plain.image_spots().is_empty());

        // Concealing all (a read-only display): the embed on the caret row
        // draws nothing and takes the image's full row count.
        let mut ro = EditorDisplay::new();
        ro.set_reveal_caret_row(false);
        update_view(&mut ro, &note(), (1, 3), rect(10), 1, None);
        ro.set_image_lines(&image);
        assert_eq!(
            shape(&ro),
            [(0, false), (1, false), (1, true), (1, true), (2, false)]
        );
        // A read-only display draws no caret.
        let ro_rows: Vec<String> = ro
            .frame(40, false)
            .rows
            .iter()
            .map(super::tests::frame_row_text)
            .collect();
        assert_eq!(ro_rows[1], "", "no raw text");
        assert_eq!(
            ro.image_spots(),
            [ImageSpot {
                row: 1,
                top: 1,
                lines: 3,
                note: false
            }]
        );
    }

    #[test]
    fn an_image_row_reserves_nothing_until_a_frontend_asks() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (2, 0), rect(10), 1, None);
        assert_eq!(shape(&v), [(0, false), (1, false), (2, false)]);
    }

    #[test]
    fn reserving_pads_a_row_and_an_empty_list_removes_them() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (2, 0), rect(10), 1, None);
        v.set_image_reserves(vec![(1, 3)]);
        assert_eq!(shape(&v), PADDED);
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
        v.set_image_reserves(vec![(7, 2)]); // past the last row: ignored
        assert_eq!(shape(&v), [(0, false), (1, false), (2, false)]);
    }

    #[test]
    fn pads_survive_cursor_moves_and_edits_elsewhere() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (2, 0), rect(10), 1, None);
        v.set_image_reserves(vec![(1, 3)]);
        update_view(&mut v, &note(), (1, 3), rect(10), 1, None);
        assert_eq!(shape(&v), PADDED, "the cursor on the embed row");
        let mut edited = note();
        edited[2].push('x');
        update_view(&mut v, &edited, (2, 6), rect(10), 2, None);
        assert_eq!(shape(&v), PADDED, "an edit on another row");
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
    }

    #[test]
    fn a_click_on_a_pad_row_lands_on_the_row_start() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (2, 0), rect(10), 1, None);
        v.set_image_reserves(vec![(1, 3)]);
        for vrow in 2..5 {
            assert_eq!(
                v.click_to_logical_for_testing(vrow, 6),
                (1, 0),
                "vrow {vrow}"
            );
            assert_eq!(v.text_at_screen(vrow, 0), None, "a pad draws no text");
        }
        assert_eq!(v.click_to_logical_for_testing(5, 2), (2, 2));
    }

    #[test]
    fn visual_motion_through_the_display_skips_pads() {
        let mut buf = RopeBuffer::new(Text::from("intro\n![a](x.png)\nafter"));
        let at = buf.text().position(1, Column::new(0)).unwrap();
        buf.move_to(at);
        let mut v = EditorDisplay::new();
        let snap = EditorSnapshot::of_buffer(
            buf.text().clone(),
            buf.cursor(),
            NonZeroU64::new(1).unwrap(),
        );
        v.update_sized(&snap, 40, 10);
        v.set_image_reserves(vec![(1, 3)]);
        assert!(v.move_cursor_visually(&mut buf, true, false));
        assert_eq!(buf.cursor(), (2, 0));
        v.clear_visual_goal();
        assert!(v.move_cursor_visually(&mut buf, false, false));
        assert_eq!(buf.cursor(), (1, 0));
    }

    #[test]
    fn growing_pads_above_the_view_keep_the_same_text_on_screen() {
        let lines: Vec<String> = (0..30).map(|i| format!("row {i}")).collect();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (20, 0), rect(5), 1, None);
        let top = v.viewport.top();
        assert!(top > 2, "scrolled below row 2");
        v.set_image_reserves(vec![(2, 4)]);
        assert_eq!(v.viewport.top(), top + 4);
        v.set_image_reserves(Vec::new());
        assert_eq!(v.viewport.top(), top);
    }

    #[test]
    fn a_background_layout_job_carries_the_reserves_and_install_catches_up() {
        let mut lines: Vec<String> = (0..1500).map(|i| format!("row {i}")).collect();
        let mut v = EditorDisplay::new();
        update_view(&mut v, &lines, (750, 0), rect(40), 1, None);
        lines.insert(750, "```".to_string());
        update_view(&mut v, &lines, (750, 3), rect(40), 2, None);
        v.set_image_reserves(vec![(10, 2)]);
        let job = v.take_pending_full_layout().expect("a stub is pending");
        assert_eq!(job.image_reserves.get(10), Some(&2));
        // The reserves change while the job is out.
        v.set_image_reserves(vec![(10, 2), (20, 3)]);
        let hints = row_hints(
            &job.rendered_cache,
            &job.gutter_insets,
            &job.image_reserves,
            job.hidden.as_ref(),
            &job.no_wrap,
        );
        let real = Layout::compute(&job.text, job.width, Metrics::default(), &hints);
        v.install_full_layout(job.generation, real);
        let pads = |row: usize| {
            v.layout
                .visual_lines()
                .iter()
                .filter(|l| l.pad && l.logical_row == row)
                .count()
        };
        assert_eq!((pads(10), pads(20)), (2, 3));
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
    }

    #[test]
    fn pads_shrinking_above_the_caret_keep_the_caret_on_its_line() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (2, 0), rect(10), 1, None);
        v.set_image_reserves(vec![(1, 3)]);
        // The next frame's update caches the caret against the padded layout.
        update_view(&mut v, &note(), (2, 0), rect(10), 1, None);
        assert_eq!(v.cursor_vrow, 5);
        v.set_image_reserves(Vec::new());
        assert_eq!(v.cursor_vrow, 2);
        let frame = v.frame(40, true);
        assert_eq!(frame.cursor, Some((0, 2)), "the caret on `after`'s line");
    }

    #[test]
    fn pads_growing_above_the_caret_move_the_caret_with_its_row() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (2, 3), rect(10), 1, None);
        assert_eq!(v.cursor_vrow, 2);
        v.set_image_reserves(vec![(1, 3)]);
        assert_eq!(v.cursor_vrow, 5, "row 2's visual line, after the pads");
        assert!(!v.layout.visual_lines()[v.cursor_vrow].pad);
        assert_eq!(v.frame(40, true).cursor, Some((3, 5)));
    }

    /// `frame` text of each visual line, top to bottom.
    fn drawn(v: &EditorDisplay) -> Vec<String> {
        v.frame(40, true)
            .rows
            .iter()
            .map(super::tests::frame_row_text)
            .collect()
    }

    /// One frame of `text` with the cursor at `cursor`, then the image
    /// lines, as a frontend hands them over. The same `Text` for every frame
    /// of one revision, as an editor's buffer gives it.
    fn show(
        v: &mut EditorDisplay,
        text: &Text,
        cursor: (usize, usize),
        rev: u64,
        lines: &[ImageLine],
    ) {
        let snap = EditorSnapshot::of_buffer(text.clone(), cursor, NonZeroU64::new(rev).unwrap());
        v.update_sized(&snap, 40, 10);
        v.set_image_lines(lines);
    }

    fn note_text() -> Text {
        Text::from(note().join("\n").as_str())
    }

    const IMAGE: [ImageLine; 1] = [ImageLine { row: 1, rows: 3 }];

    #[test]
    fn an_image_line_off_the_cursor_draws_nothing_and_takes_its_row() {
        let mut v = EditorDisplay::new();
        show(&mut v, &note_text(), (0, 0), 1, &IMAGE);
        assert_eq!(
            shape(&v),
            [(0, false), (1, false), (1, true), (1, true), (2, false)]
        );
        assert_eq!(drawn(&v)[1], "", "the embed text is hidden");
        assert!(v.rendered_cache[1].iter().all(|shown| !shown));
        assert_eq!(drawn(&v)[4], "after");
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
    }

    #[test]
    fn the_cursor_on_an_image_line_shows_the_markdown_and_one_pad_more() {
        let mut v = EditorDisplay::new();
        let text = note_text();
        show(&mut v, &text, (0, 0), 1, &IMAGE);
        show(&mut v, &text, (1, 0), 1, &IMAGE);
        assert_eq!(shape(&v), PADDED);
        assert_eq!(drawn(&v)[1], "![a](x.png)");
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
        // And back off it.
        show(&mut v, &text, (2, 0), 1, &IMAGE);
        assert_eq!(drawn(&v)[1], "");
        assert_eq!(shape(&v).len(), 5);
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
    }

    #[test]
    fn an_image_that_cannot_draw_hides_its_text_and_reserves_nothing() {
        let mut v = EditorDisplay::new();
        let text = note_text();
        let failed = [ImageLine { row: 1, rows: 0 }];
        show(&mut v, &text, (0, 0), 1, &failed);
        assert_eq!(shape(&v), [(0, false), (1, false), (2, false)]);
        assert_eq!(drawn(&v)[1], "");
        show(&mut v, &text, (1, 0), 1, &failed);
        assert_eq!(shape(&v), [(0, false), (1, false), (2, false)]);
        assert_eq!(drawn(&v)[1], "![a](x.png)");
    }

    #[test]
    fn dropping_the_image_lines_draws_the_text_again() {
        let mut v = EditorDisplay::new();
        let text = note_text();
        show(&mut v, &text, (0, 0), 1, &IMAGE);
        show(&mut v, &text, (0, 0), 1, &[]);
        assert_eq!(shape(&v), [(0, false), (1, false), (2, false)]);
        assert_ne!(drawn(&v)[1], "", "styled, as any image link");
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
    }

    #[test]
    fn an_edit_that_moves_the_image_line_moves_its_room() {
        let mut v = EditorDisplay::new();
        show(&mut v, &note_text(), (0, 0), 1, &IMAGE);
        // The update still holds the old row numbering; the frontend's lines
        // right after it put the room under the moved row.
        let edited = Text::from(format!("new\n{}", note().join("\n")).as_str());
        show(&mut v, &edited, (0, 3), 2, &[ImageLine { row: 2, rows: 3 }]);
        assert_eq!(
            shape(&v),
            [
                (0, false),
                (1, false),
                (2, false),
                (2, true),
                (2, true),
                (3, false)
            ]
        );
        let rows = drawn(&v);
        assert_eq!((rows[1].as_str(), rows[2].as_str()), ("intro", ""));
        assert_eq!(v.layout.visual_lines(), fresh_layout(&v).visual_lines());
    }

    /// A pad line under an embed row on the cursor row (in a blockquote,
    /// a list item, a code box), with a selection and a zero-width replace
    /// preview at the row's end: no quote bar, no box fill, no highlight of
    /// its own.
    #[test]
    fn a_pad_line_draws_nothing_of_its_own() {
        for (src, cursor) in [
            ("> quote\n> ![a](x.png)\nafter", (1, 3)),
            ("> quote\n![a](x.png)\nafter", (1, 0)),
            ("- item\n  ![a](x.png)\nafter", (1, 2)),
            ("```\n![a](x.png)\n```", (1, 0)),
        ] {
            let mut v = EditorDisplay::new();
            show(&mut v, &Text::from(src), cursor, 1, &IMAGE);
            let end = src.lines().nth(1).unwrap().chars().count();
            v.set_overlays(vec![
                Overlay::new(1, 0, end, OverlayKind::Selection),
                Overlay::new(1, end, end, OverlayKind::PreviewCurrent),
            ]);
            let frame = v.frame(40, true);
            let pads: Vec<usize> = (0..frame.rows.len())
                .filter(|&r| v.layout.visual_lines()[r].pad)
                .collect();
            assert_eq!(pads, [2, 3, 4], "{src:?}");
            assert!(!frame.rows[1].runs.is_empty(), "the embed row draws");
            for r in pads {
                assert!(
                    frame.rows[r].runs.is_empty(),
                    "{src:?}: pad line {r} draws {:?}",
                    frame.rows[r].runs
                );
            }
        }
    }

    fn spots(v: &EditorDisplay) -> Vec<ImageSpot> {
        v.image_spots()
    }

    #[test]
    fn an_image_off_the_cursor_takes_its_row_and_its_pads() {
        let mut v = EditorDisplay::new();
        show(&mut v, &note_text(), (0, 0), 1, &IMAGE);
        assert_eq!(
            spots(&v),
            [ImageSpot {
                row: 1,
                top: 1,
                lines: 3,
                note: false
            }]
        );
    }

    #[test]
    fn an_image_on_the_cursor_takes_the_pads_under_its_markdown() {
        let mut v = EditorDisplay::new();
        show(&mut v, &note_text(), (1, 0), 1, &IMAGE);
        assert_eq!(
            spots(&v),
            [ImageSpot {
                row: 1,
                top: 2,
                lines: 3,
                note: false
            }]
        );
    }

    #[test]
    fn a_failed_image_has_a_note_off_the_cursor_only() {
        let mut v = EditorDisplay::new();
        let failed = [ImageLine { row: 1, rows: 0 }];
        show(&mut v, &note_text(), (0, 0), 1, &failed);
        assert_eq!(
            spots(&v),
            [ImageSpot {
                row: 1,
                top: 1,
                lines: 1,
                note: true
            }]
        );
        show(&mut v, &note_text(), (1, 0), 1, &failed);
        assert_eq!(spots(&v), []);
    }

    #[test]
    fn image_spots_are_the_ones_on_screen_relative_to_its_top() {
        let mut lines: Vec<String> = (0..40).map(|i| format!("row {i}")).collect();
        lines[2] = "![a](x.png)".to_string();
        lines[30] = "![b](y.png)".to_string();
        let text = Text::from(lines.join("\n").as_str());
        let images = [
            ImageLine { row: 2, rows: 3 },
            ImageLine { row: 30, rows: 3 },
        ];
        let mut v = EditorDisplay::new();
        show(&mut v, &text, (0, 0), 1, &images);
        // A 10-line pane at the top: only `a`.
        assert_eq!(spots(&v).iter().map(|s| s.row).collect::<Vec<_>>(), [2]);
        // Scrolled three lines: `a` starts above the pane, still in view.
        v.viewport.scroll_by(&v.layout, 3);
        assert_eq!(
            spots(&v),
            [ImageSpot {
                row: 2,
                top: -1,
                lines: 3,
                note: false
            }]
        );
        // Scrolled past it: nothing.
        v.viewport.scroll_by(&v.layout, 2);
        assert_eq!(spots(&v), []);
    }

    #[test]
    fn a_stale_caret_row_past_the_layout_draws_no_caret() {
        let mut v = EditorDisplay::new();
        update_view(&mut v, &note(), (2, 0), rect(10), 1, None);
        v.cursor_vrow = 9;
        assert_eq!(v.frame(40, true).cursor, None);
    }
}

/// A full reparse after a line-count change can change the gutter inset or
/// the rendered mask of rows outside the reported damage. Those rows must
/// wrap as a fresh view wraps them.
#[cfg(test)]
mod stale_wrap_tests {
    use super::tests::{rows, same_as_fresh, update_view};
    use super::*;

    fn para() -> String {
        "word ".repeat(30).trim_end().to_string()
    }

    fn marked() -> String {
        "**bold** [link](http://example.com/a/long/path) ".repeat(4)
    }

    /// Lay out `before`, apply the edit to `after` with the reported damage,
    /// and compare the masks, the insets, the layout, the tables and the
    /// frame text with a fresh view.
    fn matches_fresh(
        before: &[String],
        after: &[String],
        damage: std::ops::Range<usize>,
        delta: isize,
        cursor: (usize, usize),
    ) {
        let mut v = EditorDisplay::new();
        update_view(&mut v, before, cursor, (40, 24), 1, None);
        v.note_damage(damage.clone(), delta);
        update_view(&mut v, after, cursor, (40, 24), 2, None);
        same_as_fresh(&v, after, 40, &format!("damage {damage:?}, delta {delta}"));
    }

    #[test]
    fn a_blank_row_that_ends_a_lazy_quote_rewraps_the_paragraph() {
        let p = para();
        matches_fresh(
            &rows(&["> a", &p]),
            &rows(&["> a", "", &p]),
            1..2,
            1,
            (0, 0),
        );
    }

    #[test]
    fn a_pasted_fence_opener_rewraps_the_rows_it_takes_in() {
        let q = marked();
        let before = rows(&["intro", &q]);
        let after = rows(&["intro", "```", "code", &q]);
        matches_fresh(&before, &after, 1..3, 2, (2, 4));
        matches_fresh(&before, &after, 1..3, 2, (0, 0));
    }

    #[test]
    fn a_deleted_fence_opener_rewraps_the_rows_it_let_go() {
        let q = marked();
        matches_fresh(
            &rows(&["intro", "```", &q, &q, "```"]),
            &rows(&["intro", &q, &q, "```"]),
            1..2,
            -1,
            (1, 0),
        );
    }

    #[test]
    fn a_deleted_closing_fence_rewraps_the_rows_after_it() {
        let q = marked();
        matches_fresh(
            &rows(&["```", "code", "```", &q, &q]),
            &rows(&["```", "code", &q, &q]),
            2..3,
            -1,
            (2, 0),
        );
    }

    /// Edits that stayed right before the fix, kept as guards.
    #[test]
    fn edits_that_already_matched_still_match() {
        let p = para();
        matches_fresh(
            &rows(&["> a", &p]),
            &rows(&["> a", "b", "", &p]),
            1..3,
            2,
            (2, 0),
        );
        matches_fresh(&rows(&["> a", &p]), &rows(&["a", &p]), 0..1, 0, (0, 0));
        matches_fresh(&rows(&["a", &p]), &rows(&["> a", &p]), 0..1, 0, (0, 0));
        matches_fresh(
            &rows(&["> a", "", &p]),
            &rows(&["> a", &p]),
            1..2,
            -1,
            (0, 3),
        );
        matches_fresh(
            &rows(&["> a", "", &p]),
            &rows(&["> a", &p]),
            1..2,
            -1,
            (1, 0),
        );
        matches_fresh(
            &rows(&[">", "x", ">:#", &p]),
            &rows(&[">", "x", ">:#", "", &p]),
            3..4,
            1,
            (3, 0),
        );
    }
}

#[cfg(test)]
mod lazy_splice_tests {
    use super::tests::{rows, update_view};
    use super::*;

    /// Typing before a lone `*` under a quote turns a thematic break or an
    /// empty list item into a lazy paragraph line: its quote bar and inset
    /// must match a fresh view.
    #[test]
    fn a_letter_before_a_lone_star_under_a_quote_makes_it_lazy() {
        let after = rows(&["> q", "a*", "x"]);
        let mut v = EditorDisplay::new();
        update_view(&mut v, &rows(&["> q", "*", "x"]), (2, 0), (40, 24), 1, None);
        v.note_damage(1..2, 0);
        update_view(&mut v, &after, (2, 0), (40, 24), 2, None);
        let mut fresh = EditorDisplay::new();
        update_view(&mut fresh, &after, (2, 0), (40, 24), 1, None);
        assert_eq!(
            v.parse_state.buf().lazy_depth,
            fresh.parse_state.buf().lazy_depth,
            "lazy depth"
        );
        assert_eq!(v.gutter_insets, fresh.gutter_insets, "insets");
        assert_eq!(v.rendered_cache, fresh.rendered_cache, "masks");
        assert_eq!(
            v.layout.visual_lines(),
            fresh.layout.visual_lines(),
            "layout"
        );
    }
}
