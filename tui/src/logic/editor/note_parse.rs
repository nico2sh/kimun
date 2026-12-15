//! The parse of one note (ADR 0079): everything that a fresh parse of the
//! text gives again, and the incremental splice that keeps it current.
//!
//! The display owns one [`NoteParse`]. It forwards the edit reports to it
//! and calls [`NoteParse::update`] with each new text. The update answers
//! with one [`ParseChange`], and the display acts on that answer alone.

use std::ops::Range;
use std::sync::Arc;

use kimun_core::toolkit::scan::Footnotes;

use crate::logic::editor::footnote::footnotes_from_parse;
use crate::logic::editor::markdown::{ParsedBuffer, opener_shape};
use crate::logic::editor::parse_incremental::fence_ranges_from_kinds;
use crate::ropetext::Text;

#[cfg(test)]
pub(crate) mod soak;
#[cfg(test)]
mod tests;

/// A note of this many rows or more parses in the background: a full
/// parse installs a placeholder parse and hands the real parse to a
/// background task. The row-look store also lays out such a note in the
/// background. Below it, a full parse is fast enough (under 2 ms for 1000
/// paragraph rows, per the bench) that blocking beats one frame of
/// unstyled text.
pub const LARGE_BUFFER_THRESHOLD: usize = 1000;

/// The front matter block of the text: its rows and its property keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmatterRows {
    /// Buffer rows from the opening fence through the closing fence, as
    /// `kimun_core::toolkit::scan::frontmatter_lines` reports them.
    pub lines: Range<usize>,
    /// The property keys, as written, for the folded summary row.
    pub keys: Vec<String>,
}

impl FrontmatterRows {
    /// The first row after `block`, where the body starts: 0 without one.
    pub fn body_row(block: Option<&FrontmatterRows>) -> usize {
        block.map_or(0, |block| block.lines.end)
    }

    /// The block of `text`, or `None` when it has none. Reads rows only up to
    /// the first row that repeats the opening fence, so an edit in a long note
    /// costs the size of its frontmatter and no more. The fence rule itself
    /// stays in core: the rows read go to `frontmatter_lines`.
    pub fn locate(text: &Text) -> Option<FrontmatterRows> {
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
        let block = kimun_core::toolkit::scan::frontmatter_lines(&head)?;
        let keys = kimun_core::note::NoteDetails::properties_of(&head)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        Some(FrontmatterRows {
            lines: block.lines,
            keys,
        })
    }
}

/// What an update of the note parse changed (ADR 0079).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseChange {
    /// The parse did not change.
    Nothing,
    /// Only the rows of `parsed` were parsed again. `edit` is the reported
    /// damage, or `None` when nobody reported it.
    Rows {
        parsed: Range<usize>,
        edit: Option<Range<usize>>,
    },
    /// The whole parse changed. `edit` as above. `line_delta` is the change
    /// in the row count since the last update: 0 after an install.
    All {
        edit: Option<Range<usize>>,
        line_delta: isize,
    },
}

impl ParseChange {
    /// The reported edit, when it fits the new text.
    pub fn edit(&self) -> Option<&Range<usize>> {
        match self {
            Self::Nothing => None,
            Self::Rows { edit, .. } | Self::All { edit, .. } => edit.as_ref(),
        }
    }

    /// The change in the row count. 0 for `Nothing` and `Rows`, because a
    /// splice never changes the row count.
    pub fn line_delta(&self) -> isize {
        match self {
            Self::All { line_delta, .. } => *line_delta,
            Self::Nothing | Self::Rows { .. } => 0,
        }
    }
}

/// True when `KIMUN_VIEW_VERIFY_INCREMENTAL=1` is set. Reads the
/// env var once per process and caches. Gates the debug-only
/// full-kinds assertion in [`NoteParse::update`] that compares every incremental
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
/// arm is unreachable because [`NoteParse::update`] declines the incremental path for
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

    /// Mutable buffer access, for tests that break a parse on purpose.
    #[cfg(test)]
    fn buf_mut(&mut self) -> &mut ParsedBuffer {
        match self {
            Self::Real(b) | Self::Placeholder { buf: b, .. } => b,
        }
    }

    /// Splice an incremental slice into a Real parse. Called only after
    /// the `is_placeholder()` gate in `update` has declined the
    /// incremental path for placeholders, so the `Placeholder` arm is
    /// unreachable.
    fn splice_real(&mut self, range: Range<usize>, slice: ParsedBuffer) {
        match self {
            Self::Real(b) => b.splice(range, slice),
            Self::Placeholder { .. } => {
                debug_assert!(false, "splice on placeholder parse");
            }
        }
    }
}

/// The parse of one note, and the edit reports that the next update reads.
#[derive(Clone)]
pub struct NoteParse {
    /// The parse of `text`: a real parse, or a placeholder parse that
    /// waits for a background parse. See [`ParseState`].
    state: ParseState,
    /// The text of the last update. The guards and the damage diff of the
    /// next update read it as the previous text. A `Text` clone shares its
    /// structure, so keeping it costs nothing.
    text: Text,
    /// The content revision of the last update. `u64::MAX` before the
    /// first update, so the first update always parses.
    generation: u64,
    /// Rows the last edits changed, as the **rope buffer** reported them.
    ///
    /// Consumed by the next `update`, which then has no reason to compare the
    /// buffer against a copy of its previous self. `None` means nobody told us —
    /// the **nvim** backend hands over lines rather than changes, and whole-buffer
    /// replacements report nothing — and the diff is the fallback for exactly
    /// those.
    reported_damage: Option<Range<usize>>,
    /// Set when the next update follows an edit that touched rows the cursor
    /// does not identify — a **replace all**, not a keystroke. Consumed by the
    /// next `update`, which then skips `compute_damage_range`'s cursor fast
    /// path: that path assumes the cursor row is the only edited row, and a
    /// bulk edit violates it silently, leaving distant rows with a stale parse.
    bulk_edit_pending: bool,
    /// Diagnostic: true when the most recent update used the incremental
    /// splice path, false when it took the full-parse fallback.
    last_was_incremental: bool,
    /// Diagnostic: which widener tier (`Strict` / `Heuristic`) produced the
    /// most recent successful incremental splice. `None` when no splice
    /// happened in the last update.
    last_splice_path: Option<SplicePath>,
    /// Line ranges of every fenced code block. Rebuilt after a full parse
    /// only: a splice never flips a row into or out of a fence, because the
    /// structural-marker and opener-shape guards refuse such an edit.
    fence_ranges: Vec<Range<usize>>,
    /// The front matter block of the text, or `None`. Located on every text
    /// change, because it follows the text, not the parse.
    frontmatter: Option<FrontmatterRows>,
    /// The **footnote** model of this parse: every marker and definition the
    /// parse tagged, outside the frontmatter. Rebuilt after every parse
    /// change, so a marker far from an edit turns broken or back, and takes
    /// its new number, with no re-parse of its row.
    footnotes: Arc<Footnotes>,
    /// The content revision `footnotes` describes. `None` while the parse
    /// is a placeholder: no marker is followable before the real parse.
    footnotes_revision: Option<u64>,
    /// Set when [`Self::install_full_parse`] installed a background parse.
    /// The next update answers `All`, whatever else it found: the real parse
    /// replaced the placeholder on every row.
    install_pending: bool,
}

impl Default for NoteParse {
    fn default() -> Self {
        Self::new()
    }
}

impl NoteParse {
    pub fn new() -> Self {
        Self {
            // Empty buffer, spliceable — preserves the previous
            // `placeholder_active: false` initial state.
            state: ParseState::Real(ParsedBuffer::placeholder(&Text::new())),
            text: Text::new(),
            generation: u64::MAX,
            reported_damage: None,
            bulk_edit_pending: false,
            last_was_incremental: false,
            last_splice_path: None,
            fence_ranges: Vec::new(),
            frontmatter: None,
            footnotes: Arc::default(),
            footnotes_revision: None,
            install_pending: false,
        }
    }

    /// Parse `text`, the text of content revision `generation`, and answer
    /// what changed. `cursor_row` is the row of the cursor, the hint of the
    /// damage diff. It is `usize::MAX` for a display that reveals no caret
    /// row.
    pub fn update(&mut self, text: &Text, generation: u64, cursor_row: usize) -> ParseChange {
        if generation == self.generation {
            return if std::mem::take(&mut self.install_pending) {
                ParseChange::All {
                    edit: None,
                    line_delta: 0,
                }
            } else {
                ParseChange::Nothing
            };
        }
        let reported = self.reported_damage.take();
        // The front matter block follows the text, not the parse. When its
        // rows change (a fence typed or broken), rows far from the edit flip
        // between box and plain text, and between frontmatter and body for
        // the Labels: the window parse cannot see them, so the whole note is
        // parsed again.
        let located = FrontmatterRows::locate(text);
        let block_moved =
            located.as_ref().map(|b| &b.lines) != self.frontmatter.as_ref().map(|b| &b.lines);
        let body_row = FrontmatterRows::body_row(located.as_ref());
        // A window parse never takes a change of row count (see
        // `try_incremental_parse`), so a block that moved under an edit of
        // the same row count had a fence typed or broken.
        let incremental = if self.state.is_placeholder() || block_moved {
            None
        } else {
            self.try_incremental_parse(text, cursor_row, reported.clone(), body_row)
        };
        // Consumed here, not inside `try_incremental_parse`: the flag must
        // clear even on the placeholder path above, or a bulk edit
        // followed by a keystroke would still be suppressing the hint.
        self.bulk_edit_pending = false;
        let row_count = text.line_count();
        let parsed = match incremental {
            Some((range, slice, path)) => {
                self.state.splice_real(range.clone(), slice);
                self.last_was_incremental = true;
                self.last_splice_path = Some(path);
                Some(range)
            }
            None => {
                if row_count >= LARGE_BUFFER_THRESHOLD {
                    // Async fallback: install a structurally-correct but
                    // unstyled placeholder so this frame can paint
                    // immediately; defer the real pulldown parse to a
                    // background task spawned by the owning component (see
                    // `take_pending_full_parse` / `install_full_parse`). The
                    // placeholder has the same row count as the text, so the
                    // readers stay in bounds; only the markdown styling is
                    // missing until the real parse lands.
                    self.state = ParseState::Placeholder {
                        buf: ParsedBuffer::placeholder(text),
                        generation,
                        spawned: false,
                    };
                } else {
                    self.state = ParseState::Real(ParsedBuffer::parse_with_body(text, body_row));
                }
                self.last_was_incremental = false;
                self.last_splice_path = None;
                None
            }
        };
        #[cfg(debug_assertions)]
        if self.last_was_incremental && verify_incremental_enabled() {
            let fresh = ParsedBuffer::parse(text);
            assert_eq!(
                self.state.buf().kinds,
                fresh.kinds,
                "incremental kinds diverge from full parse at generation={generation}"
            );
            assert_eq!(
                self.state.buf().lazy_depth,
                fresh.lazy_depth,
                "incremental lazy_depth diverges from full parse at generation={generation}"
            );
            assert_eq!(
                self.state.buf().reset_boundaries,
                fresh.reset_boundaries,
                "incremental reset_boundaries diverge from full parse at generation={generation}"
            );
            assert_eq!(
                self.state.buf().lines.len(),
                fresh.lines.len(),
                "incremental lines.len() diverges from full parse at generation={generation}"
            );
            for (i, (got, exp)) in self
                .state
                .buf()
                .lines
                .iter()
                .zip(fresh.lines.iter())
                .enumerate()
            {
                got.debug_assert_eq_to(exp, i);
            }
        }
        if parsed.is_none() {
            self.fence_ranges = fence_ranges_from_kinds(&self.state.buf().kinds);
        }
        self.frontmatter = located;
        self.rebuild_footnotes(text, generation);
        // Only a report that fits the new text names the edit.
        let edit = reported.filter(|rows| rows.end <= row_count);
        let line_delta = row_count as isize - self.text.line_count() as isize;
        self.text = text.clone();
        self.generation = generation;
        let installed = std::mem::take(&mut self.install_pending);
        match parsed {
            Some(parsed) if !block_moved && !installed => ParseChange::Rows { parsed, edit },
            _ => ParseChange::All { edit, line_delta },
        }
    }

    /// Rebuild the footnote model from the parse of `text`, the text of
    /// content revision `generation`. A placeholder parse has no model.
    fn rebuild_footnotes(&mut self, text: &Text, generation: u64) {
        if self.state.is_placeholder() {
            self.footnotes = Arc::default();
            self.footnotes_revision = None;
            return;
        }
        let frontmatter = self.frontmatter.as_ref().map(|f| f.lines.clone());
        self.footnotes = Arc::new(footnotes_from_parse(self.state.buf(), frontmatter, |row| {
            text.line(row).map(std::borrow::Cow::into_owned)
        }));
        self.footnotes_revision = Some(generation);
    }

    /// Record which rows an edit changed, for the next `update` to act on.
    ///
    /// `line_delta` is what this edit did to the row count. Several edits can
    /// land between two frames, and a range recorded before one of them that
    /// moved rows no longer means what it said — so the accumulated hull is
    /// brought into the new numbering first. The layout patches across a
    /// line-count change rather than rebuilding, so an under-reported hull
    /// leaves rows wrapped as they used to be.
    pub fn note_damage(&mut self, rows: Range<usize>, line_delta: isize) {
        self.reported_damage = Some(match self.reported_damage.take() {
            Some(seen) => {
                let seen =
                    crate::logic::editor::rope_buffer::shift_rows(seen, rows.start, line_delta);
                seen.start.min(rows.start)..seen.end.max(rows.end)
            }
            None => rows,
        });
    }

    /// Declare that the edit just performed was a *bulk* one — it changed rows
    /// the cursor does not point at.
    ///
    /// `compute_damage_range`'s fast path trusts the cursor row to be the only
    /// edited row and will otherwise under-report the damage, leaving distant
    /// rows rendered from a stale parse. Every edit that rewrites more than the
    /// cursor's neighbourhood must call this.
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

    /// Returns `Some(generation)` if the last update installed a placeholder
    /// parse and the owning component should spawn a background full parse
    /// for this generation. Hands each generation out once; the owner calls
    /// [`Self::install_full_parse`] when the task completes.
    pub fn take_pending_full_parse(&mut self) -> Option<u64> {
        if let ParseState::Placeholder {
            generation,
            spawned,
            ..
        } = &mut self.state
            && !*spawned
        {
            *spawned = true;
            return Some(*generation);
        }
        None
    }

    /// Install the result of a background full parse. Returns `false`, and
    /// changes nothing, when the text moved past `generation`: that result
    /// is stale and a fresh spawn is already in flight.
    #[must_use]
    pub fn install_full_parse(&mut self, generation: u64, buf: ParsedBuffer) -> bool {
        if generation != self.generation {
            return false;
        }
        self.state = ParseState::Real(buf);
        self.fence_ranges = fence_ranges_from_kinds(&self.state.buf().kinds);
        let text = self.text.clone();
        self.rebuild_footnotes(&text, generation);
        self.install_pending = true;
        true
    }

    /// The parse of the text of the last update. A placeholder parse has
    /// the right row count, so every reader stays in bounds.
    pub fn buf(&self) -> &ParsedBuffer {
        self.state.buf()
    }

    /// Whether the parse is a placeholder that waits for a background parse.
    pub fn is_placeholder(&self) -> bool {
        self.state.is_placeholder()
    }

    /// The content revision of the last update, `u64::MAX` before the first.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Line ranges of every fenced code block.
    pub fn fence_ranges(&self) -> &[Range<usize>] {
        &self.fence_ranges
    }

    /// The front matter block of the text, or `None`.
    pub fn frontmatter(&self) -> Option<&FrontmatterRows> {
        self.frontmatter.as_ref()
    }

    /// The footnote model of the parse. Empty while the parse is a
    /// placeholder.
    pub fn footnotes(&self) -> &Arc<Footnotes> {
        &self.footnotes
    }

    /// The content revision the footnote model describes, or `None` while
    /// the parse is a placeholder.
    pub fn footnotes_revision(&self) -> Option<u64> {
        self.footnotes_revision
    }

    /// Diagnostic: whether the last update took the incremental splice path.
    pub fn last_was_incremental(&self) -> bool {
        self.last_was_incremental
    }

    /// Diagnostic: the widener tier of the last update's splice.
    pub fn last_splice_path(&self) -> Option<SplicePath> {
        self.last_splice_path
    }

    /// Mutable parse access, for tests that break a parse on purpose.
    #[cfg(test)]
    pub(crate) fn buf_mut(&mut self) -> &mut ParsedBuffer {
        self.state.buf_mut()
    }

    /// Whether the next update ignores the cursor hint. A test reads it
    /// because the slow path often finds the same rows as the hint.
    #[cfg(test)]
    pub(crate) fn bulk_edit_pending(&self) -> bool {
        self.bulk_edit_pending
    }

    /// Mutable fence ranges, for tests that break them on purpose.
    #[cfg(test)]
    pub(crate) fn fence_ranges_mut(&mut self) -> &mut Vec<Range<usize>> {
        &mut self.fence_ranges
    }

    /// The damage reported since the last update.
    #[cfg(test)]
    pub(crate) fn pending_damage(&self) -> Option<&Range<usize>> {
        self.reported_damage.as_ref()
    }

    /// The parse equals a fresh `NoteParse` that ran one update on the same
    /// text: the kinds, the lazy depths, the reset boundaries, the row count
    /// and each row (debug builds). Panics with `context` and the first
    /// difference.
    #[cfg(test)]
    pub(crate) fn assert_matches_fresh(&self, context: &str) {
        let mut fresh = NoteParse::new();
        let _ = fresh.update(&self.text, self.generation, usize::MAX);
        if let Some(generation) = fresh.take_pending_full_parse() {
            let installed = fresh.install_full_parse(generation, ParsedBuffer::parse(&self.text));
            debug_assert!(installed);
        }
        let (got, want) = (self.buf(), fresh.buf());
        assert_eq!(got.kinds, want.kinds, "kinds differ ({context})");
        assert_eq!(
            got.lazy_depth, want.lazy_depth,
            "lazy_depth differs ({context})"
        );
        assert_eq!(
            got.reset_boundaries, want.reset_boundaries,
            "reset_boundaries differ ({context})"
        );
        assert_eq!(
            got.lines.len(),
            want.lines.len(),
            "row count differs ({context})"
        );
        assert_eq!(
            self.fence_ranges, fresh.fence_ranges,
            "fence_ranges differ ({context})"
        );
        assert_eq!(
            self.frontmatter, fresh.frontmatter,
            "frontmatter differs ({context})"
        );
        assert_eq!(
            *self.footnotes, *fresh.footnotes,
            "footnotes differ ({context})"
        );
        #[cfg(debug_assertions)]
        for (row, (got, want)) in got.lines.iter().zip(&want.lines).enumerate() {
            got.debug_assert_eq_to(want, row);
        }
        assert_eq!(
            got.definitions, want.definitions,
            "definitions differ ({context})"
        );
    }

    /// Attempt an incremental parse.
    ///
    /// Returns `Some((range, slice, path))` when the damage can be
    /// cheaply isolated and widened to safe boundaries; `None` when
    /// the caller should fall back to a fresh full-buffer
    /// `ParsedBuffer::parse`. The `path` indicates which widener
    /// tier produced the splice (see [`SplicePath`]).
    fn try_incremental_parse(
        &self,
        text: &Text,
        cursor_row: usize,
        reported: Option<Range<usize>>,
        body_row: usize,
    ) -> Option<(Range<usize>, ParsedBuffer, SplicePath)> {
        use crate::logic::editor::parse_incremental::{
            LineConstructKind, WidenResult, compute_damage_range, expand_to_reset_boundary,
            widen_to_safe,
        };
        use crate::logic::editor::widener_metrics::{BailReason, METRICS, SuccessPath};

        // First parse — no snapshot to diff against. Uncategorised. The
        // start parse has one empty row, as an empty text does, so only the
        // generation tells that no update ran yet.
        if self.generation == u64::MAX || self.state.buf().lines.is_empty() {
            return None;
        }
        // Line count changes (insertions/deletions) require a full rebuild:
        // the widened range covers the same number of lines in the new buffer
        // as in the old kinds array, so a splice cannot reconcile the length
        // mismatch.
        if text.line_count() != self.state.buf().lines.len() {
            return METRICS.bail(BailReason::LineCountChange);
        }
        // The row-by-row guards below read the previous content, so it has to
        // describe the same buffer shape. It does not on the first update, and an
        // empty text still has one row — so "no previous state" cannot be inferred
        // from the parse cache being empty.
        if self.text.line_count() != text.line_count() {
            return METRICS.bail(BailReason::LineCountChange);
        }
        // A bulk edit invalidates the cursor hint: pass `usize::MAX` so the
        // fast path's `cursor_row < old.len()` test fails and the LCP/LCS slow
        // path computes the real span. The flag is cleared by `update` whether
        // or not the incremental attempt gets this far.
        let hint = if self.bulk_edit_pending {
            usize::MAX
        } else {
            cursor_row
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
                let previous: Vec<String> = self.text.lines().map(|l| l.to_string()).collect();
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
            let old_kind = self.state.buf().kinds[row];
            let previous_row = self.text.line(row).unwrap_or_default();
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
            let lazy = &self.state.buf().lazy_depth;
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
                // soak in `note_parse/soak.rs`, and it does NOT work:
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
                let above_non_blank =
                    row > 0 && !matches!(self.state.buf().kinds[row - 1], LineConstructKind::Blank);
                let below_non_blank = row + 1 < self.state.buf().kinds.len()
                    && !matches!(self.state.buf().kinds[row + 1], LineConstructKind::Blank);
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
            &self.state.buf().reset_boundaries,
            self.state.buf().lines.len(),
            damaged.clone(),
        ) {
            WidenResult::Widened(r) => r,
            WidenResult::FullRebuild => {
                match widen_to_safe(&self.state.buf().kinds, damaged.clone()) {
                    WidenResult::Widened(r) => {
                        splice_path = SplicePath::Heuristic;
                        r
                    }
                    WidenResult::FullRebuild => return METRICS.bail(BailReason::CapTrip),
                }
            }
        };
        let known = Arc::clone(&self.state.buf().definition_labels);
        let slice = ParsedBuffer::parse_range_resolving(text, widened.clone(), &known, body_row);

        // A definition reaches every reference of the note, wherever it is.
        // The window must define the same labels on the same rows as the
        // parent: else a definition was added, removed or renamed, or a
        // label the note defines earlier is defined again in the window.
        let parent_defs = &self.state.buf().definitions;
        let first = parent_defs.partition_point(|(row, _)| *row < widened.start);
        let last = parent_defs.partition_point(|(row, _)| *row < widened.end);
        let window_defs = slice
            .definitions
            .iter()
            .map(|(row, label)| (row + widened.start, label));
        if !window_defs.eq(parent_defs[first..last]
            .iter()
            .map(|(row, label)| (*row, label)))
        {
            return METRICS.bail(BailReason::DefinitionChange);
        }

        // Downstream verification, bounded by the next reset boundary.
        //
        // Only for the kinds admitted by the relaxation above. The in-window
        // verify below cannot see a row the splice does not replace, and a
        // one-row lookahead is not enough — measured, the flip travels further.
        // `reset_boundaries` is the bound that is not a guess: at such a row
        // pulldown's state is provably reset, so no reclassification crosses it.
        //
        // Evidence: with `Blockquote`/`ListContinuation` admitted and this block
        // removed, the soak in `note_parse/soak.rs` diverges within a few thousand cases; with it,
        // 100 000 cases pass.
        if needs_downstream_verify {
            let next_boundary = self
                .state
                .buf()
                .reset_boundaries
                .iter()
                .copied()
                .find(|&b| b > widened.end)
                .unwrap_or_else(|| text.line_count())
                .min(text.line_count());
            if next_boundary > widened.end {
                let probe = ParsedBuffer::parse_range_resolving(
                    text,
                    widened.start..next_boundary,
                    &known,
                    body_row,
                );
                let parent = self.state.buf();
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
                if slice.kinds[idx] != self.state.buf().kinds[row] {
                    return METRICS.bail(BailReason::VerifyFailed);
                }
                if slice.lines[idx].elements.len() != self.state.buf().lines[row].elements.len() {
                    return METRICS.bail(BailReason::VerifyFailed);
                }
                if slice.lines[idx].content_vis != self.state.buf().lines[row].content_vis {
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
}
