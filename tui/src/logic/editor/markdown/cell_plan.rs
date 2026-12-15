//! One cell plan per row: what each logical character of a markdown row
//! draws as, and in which cell. The wrap mask, the renderer and both column
//! mappings read it, so they cannot disagree. See ADR 0076.
//!
//! The plan is per call and keeps no cache. [`RowPlan::new`] decides the
//! row facts once: the element under the caret, the sigil ends and the
//! whole-row reveal. A walk then decides each cluster as it goes, with one
//! rule per char: [`RowPlan::for_each_placed`] for the renderer, and a lean
//! walk without looks for the mask and the column mappings.

use super::runs::LIST_BULLET;
use super::table::{Align, TableGrid, TableRow, TableRowRole};
use super::{ImagePlaceholder, ParsedLine, RowFacts, cluster_width_at};
use kimun_core::toolkit::scan::{Container, container_prefix};
use unicode_segmentation::{Graphemes, UnicodeSegmentation};

/// How a row draws as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// Markdown with concealment.
    Markdown,
    /// Inside a code fence, or a frontmatter property: every char as written.
    Raw,
    /// `---`, `***` or `___`: every char counts as drawn. `render_runs`
    /// draws the rule on the first visual line with the caret off the row.
    Rule,
    /// A row of a top-level table with a grid stamp: its cells pad to the
    /// column widths and its pipes draw as lines. The caret reveals nothing.
    Grid,
}

/// What one placed item draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Draw<'a> {
    /// A hidden char: no cell.
    Hidden,
    /// The char as written. A tab draws as spaces to the next tab stop.
    Source,
    /// A substitute glyph of the same width: a list bullet or a footnote digit.
    Glyph(char),
    /// An image placeholder, drawn before the image's first char.
    Placeholder(&'a str),
    /// Cells that are no char of the note: the padding and the lines of a
    /// table grid. `glyph` fills every cell of the item.
    Fill { glyph: char },
}

/// The style key of a placed char. `render_runs` starts a new run when it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Look {
    /// The innermost element, as `ParsedLine::elem_at` gives it.
    pub(crate) elem: Option<usize>,
    pub(crate) sigil: bool,
    pub(crate) revealed: bool,
    pub(crate) mods: u8,
    /// Text inside a header cell of a table.
    pub(crate) header: bool,
    /// A line of a table grid: a pipe glyph, the delimiter rule or a cut
    /// edge.
    pub(crate) line: bool,
}

/// One grapheme cluster, or one placeholder, placed in a visual slice.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placed<'a> {
    /// The logical char position where the cluster starts. Only the tests
    /// read it: the renderer stops at its slice end inside the walk.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) pos: usize,
    /// The cluster's source text. Empty for a placeholder.
    pub(crate) text: &'a str,
    /// The first cell, counted from the slice start. Only the round-trip
    /// tests read it: the renderer needs no cell, and the mappings walk
    /// their own steps.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) cell: usize,
    /// The cells it takes. Zero for a hidden cluster.
    pub(crate) width: usize,
    pub(crate) draw: Draw<'a>,
    pub(crate) look: Look,
    /// The logical column that a click on this item lands on. Only the
    /// round-trip tests read it, as for `cell`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) snap: usize,
}

/// The cell plan of one row with its caret.
pub(crate) struct RowPlan<'a> {
    line: &'a str,
    facts: RowFacts<'a>,
    caret: Option<usize>,
    kind: RowKind,
    draws: DrawRule,
    /// The row carries a footnote number, so a char can draw a digit.
    stamped: bool,
    /// The list sigil end on its own, for the bullet.
    list_sigil_end: Option<usize>,
    reveals_whole: bool,
    /// The table facts of a table row: its pipes draw muted, and so does a
    /// delimiter row. A header cell draws bold.
    table: Option<&'a TableRow>,
    /// What each char and each fill of a grid row draws.
    grid: Option<GridPlan>,
}

/// What one char of a grid row draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GridChar {
    /// A space around the cell text, or a char of a delimiter cell.
    Hidden,
    /// Cell text: drawn by the markdown rules.
    Text,
    /// A pipe, drawn as this line glyph.
    Pipe(char),
}

/// Cells drawn before the char at `pos`, or at the row end when `pos` is
/// the row length.
#[derive(Debug, Clone, Copy)]
struct GridFill {
    pos: usize,
    glyph: char,
    width: usize,
    /// The column a click on the fill lands on.
    snap: usize,
    line: bool,
}

/// The grid of one row: what each char draws, and the fills in order.
struct GridPlan {
    chars: Vec<GridChar>,
    fills: Vec<GridFill>,
    /// The cells the grid is scrolled to the left.
    offset: usize,
}

impl GridPlan {
    /// The grid of `table`, one row of a table stamped with `grid`. `flat`
    /// is the same row planned with no grid and the caret off it, which
    /// measures the cell text.
    fn new(flat: &RowPlan, table: &TableRow, grid: &TableGrid) -> GridPlan {
        let n = flat.line.chars().count();
        let delim = table.role == TableRowRole::Delimiter;
        let missing = grid.widths.len().saturating_sub(table.cells.len());
        let mut chars = vec![GridChar::Hidden; n];
        let last = table.pipes.len().saturating_sub(1);
        for (i, &pipe) in table.pipes.iter().enumerate() {
            let left_end = i == 0 && table.leading_pipe;
            // With missing cells, the last separator is the outer line.
            let right_end = i == last && table.trailing_pipe && missing == 0;
            let glyph = line_glyph(delim, left_end, right_end);
            if pipe < n {
                chars[pipe] = GridChar::Pipe(glyph);
            }
        }
        if !delim {
            for cell in &table.cells {
                for pos in cell.clone().take_while(|&p| p < n) {
                    chars[pos] = GridChar::Text;
                }
            }
        }
        let pad = if delim { '─' } else { ' ' };
        let fill = |pos, glyph, width, line| GridFill {
            pos,
            glyph,
            width,
            snap: pos,
            line,
        };
        let mut fills = Vec::new();
        // A row without an outer pipe gets a blank cell in its place (rule 7a).
        if !table.leading_pipe {
            fills.push(fill(0, pad, 1, delim));
        }
        for (i, cell) in table.cells.iter().enumerate() {
            let w = grid.widths.get(i).copied().unwrap_or(0);
            if delim || cell.is_empty() {
                fills.push(fill(cell.start, pad, w + 2, delim));
                continue;
            }
            let extra = w.saturating_sub(flat.cell_text_width(cell.clone()));
            let (left, right) = match table.align.get(i).copied().unwrap_or(Align::Left) {
                Align::Left => (0, extra),
                Align::Right => (extra, 0),
                Align::Center => (extra / 2, extra - extra / 2),
            };
            fills.push(fill(cell.start, ' ', 1 + left, false));
            fills.push(fill(cell.end, ' ', right + 1, false));
        }
        // Missing cells draw at the row end. A trailing pipe stays the
        // outer line: the new separator comes after the fill.
        for k in 0..missing {
            let w = grid.widths[table.cells.len() + k];
            let right_end = table.trailing_pipe && k + 1 == missing;
            let glyph = line_glyph(delim, false, right_end);
            let (sep, cells) = (fill(n, glyph, 1, true), fill(n, pad, w + 2, delim));
            if table.trailing_pipe {
                fills.extend([cells, sep]);
            } else {
                fills.extend([sep, cells]);
            }
        }
        // A row without a trailing pipe gets a blank cell at the right end
        // (rule 7a), so every row of the grid has the same width.
        if !table.trailing_pipe {
            fills.push(fill(n, pad, 1, delim));
        }
        // A stable sort: the fills at one position keep the order above,
        // so each separator stays next to its cells.
        fills.sort_by_key(|f| f.pos);
        GridPlan {
            chars,
            fills,
            offset: grid.offset,
        }
    }
}

/// The glyph of a grid line where a pipe or a separator stands: `│` on a
/// header or body row. On the delimiter row, `├` at the left end, `┤` at
/// the right end and `┼` between, where the rule meets a column line.
fn line_glyph(delim: bool, left_end: bool, right_end: bool) -> char {
    match (delim, left_end, right_end) {
        (false, _, _) => '│',
        (true, true, _) => '├',
        (true, false, true) => '┤',
        (true, false, false) => '┼',
    }
}

/// Whether a plan reads the grid stamp of its row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stamp {
    Read,
    Ignore,
}

/// The walk of a row that is no table: it never reads the table facts.
const PLAIN: u8 = 0;
/// The walk of a table row that draws as text: its pipes draw muted.
const TABLE: u8 = 1;
/// The walk of a grid row: its chars and fills come from the grid plan.
const GRID: u8 = 2;

/// Run `$body` with `$m` a const walk mode for `$plan`: one branch per walk,
/// so a row that is no table pays no grid or table check per char.
macro_rules! by_mode {
    ($plan:expr, $m:ident => $body:expr) => {
        match $plan.mode() {
            GRID => {
                const $m: u8 = GRID;
                $body
            }
            TABLE => {
                const $m: u8 = TABLE;
                $body
            }
            // `mode()` gives only the three modes: any other walks as plain.
            _ => {
                const $m: u8 = PLAIN;
                $body
            }
        }
    };
}

impl<'a> RowPlan<'a> {
    /// The plan for `line`, parsed as `parsed`, with the caret at `caret`
    /// (`None` when the caret is on another row).
    pub(crate) fn new(
        line: &'a str,
        facts: RowFacts<'a>,
        caret: Option<usize>,
        force_raw: bool,
    ) -> Self {
        Self::new_inner(line, facts, caret, force_raw, Stamp::Read)
    }

    /// The plan of `line` with the caret off it and no grid: the row as a
    /// raw table row draws. The display measures the cells of a table on
    /// it with [`Self::cell_text_width`], one flat plan per row.
    pub(crate) fn flat(line: &'a str, facts: RowFacts<'a>) -> Self {
        Self::new_inner(line, facts, None, false, Stamp::Ignore)
    }

    /// [`Self::new`], with the grid stamp read or ignored.
    fn new_inner(
        line: &'a str,
        facts: RowFacts<'a>,
        caret: Option<usize>,
        force_raw: bool,
        stamp: Stamp,
    ) -> Self {
        let parsed = facts.parsed;
        let table = parsed.table_row();
        let stamp = facts
            .stamps
            .grid()
            .filter(|_| stamp == Stamp::Read && !force_raw && table.is_some_and(|t| !t.nested));
        // A grid row ignores the caret: the display reveals the whole table
        // instead, so a caret on a grid row only happens during a drag.
        let caret = if stamp.is_some() { None } else { caret };
        // A table row comes before the rule check, so a delimiter row never
        // draws as a horizontal rule.
        let kind = if force_raw {
            RowKind::Raw
        } else if stamp.is_some() {
            RowKind::Grid
        } else if table.is_some() {
            RowKind::Markdown
        } else if matches!(line.trim(), "---" | "***" | "___") {
            RowKind::Rule
        } else {
            RowKind::Markdown
        };
        let mut plan = RowPlan {
            line,
            facts,
            caret,
            kind,
            draws: DrawRule {
                expanded: caret.and_then(|c| parsed.elem_at(c)).map_or((0, 0), |i| {
                    (parsed.elements[i].start_char, parsed.elements[i].end_char)
                }),
                // A raw row conceals nothing, so it needs no sigil ends.
                // The sigil end is not limited to the first visual line,
                // because a sigil region can outrun the pane, such as a
                // heading whose `#` run is the whole row.
                sigil_end: if kind == RowKind::Raw {
                    0
                } else {
                    [
                        parsed.heading_sigil_end(),
                        parsed.list_sigil_end(),
                        caret.and_then(|_| parsed.blockquote_marks_end()),
                    ]
                    .into_iter()
                    .flatten()
                    .max()
                    .unwrap_or(0)
                },
                quote_hidden_end: if kind == RowKind::Raw || caret.is_some() {
                    0
                } else {
                    quote_prefix_end(line, parsed)
                },
            },
            stamped: !facts.stamps.footnotes().is_empty(),
            list_sigil_end: parsed.list_sigil_end(),
            reveals_whole: false,
            table,
            grid: None,
        };
        if let (Some(table), Some(stamp)) = (table, stamp) {
            plan.grid = Some(GridPlan::new(&Self::flat(line, facts), table, stamp));
        }
        // A row the caret is on must never be invisible: when no char of it
        // draws, the whole row reveals instead.
        plan.reveals_whole = kind == RowKind::Markdown
            && caret.is_some()
            && !line.is_empty()
            && (0..line.chars().count()).all(|pos| !plan.draws.char_draws(facts, pos));
        plan
    }

    pub(crate) fn kind(&self) -> RowKind {
        self.kind
    }

    /// The caret's row draws in full: at the end of a row that is all
    /// concealed markdown, such as `[](u)`, no element is under the caret.
    pub(crate) fn reveals_whole_row(&self) -> bool {
        self.reveals_whole
    }

    /// The drawn width of the chars in `range` on a [`Self::flat`] plan. A
    /// tab counts one cell, as a grid draws it.
    pub(crate) fn cell_text_width(&self, range: std::ops::Range<usize>) -> usize {
        debug_assert!(
            self.caret.is_none() && self.grid.is_none() && self.kind != RowKind::Raw,
            "cell_text_width measures on a flat plan"
        );
        by_mode!(self, M => self
            .steps::<M>(range.start)
            .take_while(|step| step.pos < range.end)
            .map(|step| match step.kind {
                StepKind::Hidden => 0,
                _ if step.text == "\t" => 1,
                _ => step.width,
            })
            .sum())
    }

    /// The chars that stay hidden before the list sigil of a quoted list
    /// item off the caret row, for the agreement tests.
    #[cfg(test)]
    pub(crate) fn quote_hidden_end(&self) -> usize {
        self.draws.quote_hidden_end
    }

    /// The blockquote depth when the row draws the `│` gutter: the caret is off the row.
    pub(crate) fn gutter_depth(&self) -> Option<u8> {
        if self.caret.is_none() {
            self.facts.parsed.blockquote_depth()
        } else {
            None
        }
    }

    /// The wrap mask: per char of the row, whether it draws.
    pub(crate) fn visible(&self) -> Vec<bool> {
        let total = self.line.chars().count();
        if let Some(grid) = &self.grid {
            let (rule, facts) = (self.draws, self.facts);
            return (0..total)
                .map(|pos| match grid.chars[pos] {
                    GridChar::Hidden => false,
                    GridChar::Pipe(_) => true,
                    GridChar::Text => rule.char_draws(facts, pos),
                })
                .collect();
        }
        if self.kind != RowKind::Markdown || self.reveals_whole {
            return vec![true; total];
        }
        // A local copy of the rule keeps the loop tight: it runs for every
        // row on each keystroke.
        let (rule, facts) = (self.draws, self.facts);
        (0..total).map(|pos| rule.char_draws(facts, pos)).collect()
    }

    /// Every cluster and placeholder from `start_col` to the end of the row, in order.
    /// The tests read the plan through it. The renderer uses
    /// [`Self::for_each_placed`], which is faster per item.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn placed(&self, start_col: usize) -> Box<dyn Iterator<Item = Placed<'a>> + '_> {
        by_mode!(self, M => Box::new(
            self.steps::<M>(start_col).map(|step| self.place::<M>(step))
        ))
    }

    /// Call `f` with every cluster and placeholder from `start_col` up to
    /// logical column `end`, in order. The renderer's walk: a loop here,
    /// rather than an iterator chain, keeps each item in place.
    pub(crate) fn for_each_placed(
        &self,
        start_col: usize,
        end: usize,
        mut f: impl FnMut(&Placed<'a>),
    ) {
        // A grid row's fills at the row end belong to the slice that ends there.
        let row_end = match self.grid {
            Some(_) if end >= self.line.chars().count() => end,
            _ => usize::MAX,
        };
        by_mode!(self, M => {
            for step in self.steps::<M>(start_col) {
                if step.pos >= end
                    && !(step.pos == row_end && matches!(step.kind, StepKind::Fill { .. }))
                {
                    break;
                }
                f(&self.place::<M>(step));
            }
        })
    }

    /// The cell of logical column `col`, counted from `start_col`.
    ///
    /// On a scrolled grid row the cell counts from the left pane edge, and
    /// a column left of the edge gets cell 0.
    pub(crate) fn cell_of(&self, start_col: usize, col: usize) -> usize {
        if self.one_cell_per_char(start_col) {
            return col;
        }
        // A fill sits before the char at its position, so it counts.
        let cell: usize = by_mode!(self, M => self
            .steps::<M>(start_col)
            .take_while(|step| {
                step.pos < col || (step.pos == col && matches!(step.kind, StepKind::Fill { .. }))
            })
            .map(|step| step.width)
            .sum());
        cell.saturating_sub(self.grid_offset())
    }

    /// The cells a grid row is scrolled to the left, 0 on any other row.
    pub(crate) fn grid_offset(&self) -> usize {
        self.grid.as_ref().map_or(0, |g| g.offset)
    }

    /// The total cells of a grid row, scrolled or not. `None` on any other
    /// row.
    pub(crate) fn grid_width(&self) -> Option<usize> {
        self.grid
            .as_ref()
            .map(|_| self.steps::<GRID>(0).map(|step| step.width).sum())
    }

    /// The logical column for `cell`, counted from `start_col`. An undrawn
    /// column belongs to the drawn column that follows it, so the cell
    /// resolves past a concealed run rather than to its head.
    pub(crate) fn col_at(&self, start_col: usize, cell: usize) -> usize {
        if self.one_cell_per_char(start_col) {
            return cell;
        }
        // On a scrolled grid, `cell` counts from the left pane edge.
        let cell = cell + self.grid_offset();
        by_mode!(self, M => {
            for step in self.steps::<M>(start_col) {
                if covers(&step, cell) {
                    return self.snap(&step);
                }
            }
        });
        self.line.chars().count()
    }

    /// [`Self::col_at`] for every cell of `0..cells`, in one walk. The cells
    /// a step covers ([`covers`]) are closed downward: every cell left of a
    /// covered cell is covered too. So the first step that covers a cell
    /// never comes before the first step that covers the cell to its left,
    /// and the walk only moves forward.
    pub(crate) fn cols_at(&self, start_col: usize, cells: usize) -> Vec<usize> {
        if self.one_cell_per_char(start_col) {
            return (0..cells).collect();
        }
        // On a scrolled grid, a cell counts from the left pane edge.
        let offset = self.grid_offset();
        let mut out = Vec::with_capacity(cells);
        by_mode!(self, M => {
            for step in self.steps::<M>(start_col) {
                while out.len() < cells {
                    let cell = out.len() + offset;
                    if !covers(&step, cell) {
                        break;
                    }
                    out.push(self.snap(&step));
                }
                if out.len() == cells {
                    break;
                }
            }
        });
        out.resize(cells, self.line.chars().count());
        out
    }

    /// The walk of the slice from `start_col`: whether each item draws, and
    /// its cells. [`Self::place`] adds what it draws and how it looks.
    fn steps<const M: u8>(&self, start_col: usize) -> Steps<'_, 'a, M> {
        let start_byte = self
            .line
            .char_indices()
            .nth(start_col)
            .map_or(self.line.len(), |(b, _)| b);
        let fills = self.grid.as_ref().map_or(&[][..], |g| &g.fills[..]);
        Steps {
            plan: self,
            conceals: self.conceals(start_col),
            clusters: self.line[start_byte..].graphemes(true),
            pos: start_col,
            cell: 0,
            pending: None,
            fills,
            next_fill: fills.partition_point(|f| f.pos < start_col),
        }
    }

    /// The walk mode of the row: [`GRID`], [`TABLE`] or [`PLAIN`].
    fn mode(&self) -> u8 {
        if self.grid.is_some() {
            GRID
        } else if self.table.is_some() {
            TABLE
        } else {
            PLAIN
        }
    }

    /// Whether both mappings count one cell per char on the slice from
    /// `start_col`, with no clamp to the row end: the first visual line
    /// of a rule row, as the old walks measured it.
    fn one_cell_per_char(&self, start_col: usize) -> bool {
        self.kind == RowKind::Rule && start_col == 0
    }

    /// Whether the slice from `start_col` conceals markdown. A rule row
    /// draws as written only on its first visual line, as `render_runs`
    /// draws it.
    fn conceals(&self, start_col: usize) -> bool {
        match self.kind {
            RowKind::Markdown | RowKind::Grid => true,
            RowKind::Raw => false,
            RowKind::Rule => start_col != 0,
        }
    }

    /// The image placeholder drawn before the cluster at `pos`, if any:
    /// none while any char of the image source draws, so a row never shows
    /// both the placeholder and the source. That happens with the image
    /// under the caret, with an outer element under it such as the heading
    /// or the quote, and on a row that reveals in full.
    fn placeholder_at(&self, pos: usize) -> Option<&'a ImagePlaceholder> {
        let img = self
            .facts
            .parsed
            .image_placeholders
            .iter()
            .find(|p| p.start_char == pos)?;
        let source_draws = self.reveals_whole
            || (img.start_char..img.end_char).any(|p| self.draws.char_draws(self.facts, p));
        (!source_draws).then_some(img)
    }

    /// Decide one cluster of a slice: whether it draws, and its cells.
    #[inline]
    fn step<const M: u8>(
        &self,
        conceals: bool,
        pos: usize,
        text: &'a str,
        cell: usize,
    ) -> Step<'a> {
        let grid_char = match &self.grid {
            Some(grid) if M == GRID => Some(grid.chars[pos]),
            _ => None,
        };
        let kind = if !conceals {
            StepKind::Raw
        } else if let Some(grid_char) = grid_char {
            match grid_char {
                GridChar::Hidden => StepKind::Hidden,
                GridChar::Pipe(_) => StepKind::Drawn { revealed: false },
                GridChar::Text if self.draws.char_draws(self.facts, pos) => {
                    StepKind::Drawn { revealed: false }
                }
                GridChar::Text => StepKind::Hidden,
            }
        } else if self.reveals_whole || self.draws.char_draws(self.facts, pos) {
            StepKind::Drawn {
                revealed: self.reveals_whole || self.draws.in_expanded(pos),
            }
        } else {
            StepKind::Hidden
        };
        let width = match kind {
            StepKind::Hidden => 0,
            // A tab in a grid cell draws as one space, so its width does not
            // depend on the padding before it.
            _ if grid_char.is_some() && text == "\t" => 1,
            _ => cluster_width_at(text, cell),
        };
        Step {
            pos,
            text,
            cell,
            width,
            kind,
        }
    }

    /// The logical column that a click on `step` lands on. Every digit of
    /// a footnote number lands at the marker start, so a typed key never
    /// splits the marker.
    fn snap(&self, step: &Step<'a>) -> usize {
        match step.kind {
            StepKind::Placeholder(img) => img.start_char,
            StepKind::Fill { snap, .. } => snap,
            StepKind::Drawn { revealed: false } if self.stamped => self
                .facts
                .stamps
                .stamp_start_at_slot(step.pos)
                .unwrap_or(step.pos),
            _ => step.pos,
        }
    }

    /// What `step` draws and how it looks.
    #[inline]
    fn place<const M: u8>(&self, step: Step<'a>) -> Placed<'a> {
        let pos = step.pos;
        let snap = self.snap(&step);
        let placed = |draw: Draw<'a>, look: Look| Placed {
            pos,
            text: step.text,
            cell: step.cell,
            width: step.width,
            draw,
            look,
            snap,
        };
        let revealed = match step.kind {
            StepKind::Raw => return placed(Draw::Source, Look::default()),
            StepKind::Placeholder(img) => {
                return placed(Draw::Placeholder(&img.placeholder), Look::default());
            }
            // A hidden char draws nothing, so it has no look.
            StepKind::Hidden => return placed(Draw::Hidden, Look::default()),
            StepKind::Fill { glyph, line, .. } => {
                let look = Look {
                    line,
                    ..Look::default()
                };
                return placed(Draw::Fill { glyph }, look);
            }
            StepKind::Drawn { revealed } => revealed,
        };
        if M == GRID
            && let Some(GridChar::Pipe(glyph)) = self.grid.as_ref().map(|g| g.chars[pos])
        {
            let look = Look {
                line: true,
                ..Look::default()
            };
            return placed(Draw::Glyph(glyph), look);
        }
        let facts = self.facts;
        let parsed = facts.parsed;
        let mut look = Look {
            elem: parsed.elem_at(pos),
            sigil: !revealed && self.draws.in_sigil(pos) && !facts.shows_content(pos),
            revealed,
            mods: parsed.modifiers_at(pos),
            header: false,
            line: false,
        };
        if M != PLAIN
            && let Some(table) = self.table
        {
            // Rules 11 and 14: the pipes and the delimiter row draw muted,
            // also in a quote, so the quote element does not color them.
            if M == TABLE
                && !revealed
                && (table.role == TableRowRole::Delimiter
                    || table.pipes.binary_search(&pos).is_ok())
            {
                look.sigil = true;
                look.elem = None;
            }
            look.header = table.role == TableRowRole::Header
                && table
                    .cells
                    .binary_search_by(|cell| {
                        if cell.end <= pos {
                            std::cmp::Ordering::Less
                        } else if cell.start > pos {
                            std::cmp::Ordering::Greater
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .is_ok();
        }
        let bullet = look.sigil
            && self.list_sigil_end.is_some_and(|end| pos < end)
            && self.caret.is_none()
            && matches!(step.text, "-" | "*" | "+");
        let draw = if bullet {
            Draw::Glyph(LIST_BULLET)
        } else if let Some(glyph) = (self.stamped && !revealed)
            .then(|| facts.stamps.glyph_at(pos))
            .flatten()
        {
            Draw::Glyph(glyph)
        } else {
            Draw::Source
        };
        placed(draw, look)
    }
}

/// The row facts that decide whether one char draws.
#[derive(Clone, Copy)]
struct DrawRule {
    /// The range of the element under the caret, empty when there is none.
    expanded: (usize, usize),
    /// The end of the sigil region: the last of the heading, list and
    /// blockquote sigil ends, or 0. The blockquote counts only with the
    /// caret on the row: off it, the gutter stands in.
    sigil_end: usize,
    /// The end of the quote prefix on a quoted list item, off the caret
    /// row: the list sigil reaches past the `> `, but the gutter stands in
    /// for it, so these chars stay hidden. 0 when none.
    quote_hidden_end: usize,
}

/// The chars of the `>` prefix of a quoted list item: the quote ranges
/// before the first list item, as the core container prefix rule reads
/// them (ADR 0086). The indent after the last `>` stays visible, so a
/// nested item keeps it. 0 when the row is not a quoted list item, or
/// when an item comes first, as in `  - > a`.
fn quote_prefix_end(line: &str, parsed: &ParsedLine) -> usize {
    if parsed.blockquote_depth().is_none() || parsed.list_sigil_end().is_none() {
        return 0;
    }
    // The quote ranges hold only `>`, spaces and tabs: ASCII, so the
    // byte end of the last one is the char count.
    container_prefix(line)
        .containers()
        .map_while(|c| match c {
            Container::Quote(range) => Some(range.end),
            Container::Item(_) => None,
        })
        .last()
        .unwrap_or(0)
}

impl DrawRule {
    #[inline(always)]
    fn in_expanded(self, pos: usize) -> bool {
        self.expanded.0 <= pos && pos < self.expanded.1
    }

    #[inline(always)]
    fn in_sigil(self, pos: usize) -> bool {
        pos < self.sigil_end
    }

    /// Whether the char at `pos` draws, before the whole-row reveal.
    #[inline(always)]
    fn char_draws(self, facts: RowFacts<'_>, pos: usize) -> bool {
        pos >= self.quote_hidden_end
            && (facts.shows_content(pos)
                || self.in_sigil(pos)
                || self.in_expanded(pos)
                || !facts.parsed.in_any_element(pos))
    }
}

/// Whether `step` answers a click on `cell`: a placeholder or a fill
/// answers for every cell it spans, a drawn or raw char for every cell up
/// to its own, and a hidden char for none.
fn covers(step: &Step, cell: usize) -> bool {
    match step.kind {
        StepKind::Hidden => false,
        StepKind::Placeholder(_) | StepKind::Fill { .. } => step.cell + step.width > cell,
        StepKind::Raw | StepKind::Drawn { .. } => step.cell >= cell,
    }
}

/// One item of a slice as the walk decides it, before its look.
struct Step<'a> {
    pos: usize,
    text: &'a str,
    cell: usize,
    width: usize,
    kind: StepKind<'a>,
}

#[derive(Clone, Copy)]
enum StepKind<'a> {
    /// A cluster of a slice that conceals nothing.
    Raw,
    /// A hidden cluster.
    Hidden,
    /// A cluster that draws. `revealed`: the caret shows it as source.
    Drawn { revealed: bool },
    /// An image placeholder, before the image's first cluster.
    Placeholder(&'a ImagePlaceholder),
    /// A fill of a grid row, before the cluster at its position.
    Fill {
        glyph: char,
        snap: usize,
        line: bool,
    },
}

/// The walk behind [`RowPlan::steps`].
struct Steps<'p, 'a, const M: u8> {
    plan: &'p RowPlan<'a>,
    /// The result of [`RowPlan::conceals`] for the slice.
    conceals: bool,
    clusters: Graphemes<'a>,
    /// The logical position of the next cluster.
    pos: usize,
    cell: usize,
    /// A cluster held back while its image placeholder goes first.
    pending: Option<(usize, &'a str)>,
    /// The fills of a grid row, in order. Empty on any other row.
    fills: &'p [GridFill],
    /// The next fill to emit.
    next_fill: usize,
}

impl<'a, const M: u8> Iterator for Steps<'_, 'a, M> {
    type Item = Step<'a>;

    #[inline]
    fn next(&mut self) -> Option<Step<'a>> {
        // A fill goes before the cluster at its position, or at the row end.
        if M == GRID
            && self.pending.is_none()
            && let Some(fill) = self.fills.get(self.next_fill)
            && fill.pos <= self.pos
        {
            self.next_fill += 1;
            let step = Step {
                pos: fill.pos,
                text: "",
                cell: self.cell,
                width: fill.width,
                kind: StepKind::Fill {
                    glyph: fill.glyph,
                    snap: fill.snap,
                    line: fill.line,
                },
            };
            self.cell += fill.width;
            return Some(step);
        }
        let (pos, text) = match self.pending.take() {
            Some(held) => held,
            None => {
                let text = self.clusters.next()?;
                let pos = self.pos;
                self.pos += text.chars().count();
                if self.conceals
                    && let Some(img) = self.plan.placeholder_at(pos)
                {
                    self.pending = Some((pos, text));
                    let step = Step {
                        pos,
                        text: "",
                        cell: self.cell,
                        width: img.placeholder_width,
                        kind: StepKind::Placeholder(img),
                    };
                    self.cell += step.width;
                    return Some(step);
                }
                (pos, text)
            }
        };
        let step = self.plan.step::<M>(self.conceals, pos, text, self.cell);
        self.cell += step.width;
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::editor::markdown::runs::{Role, render_runs};
    use crate::logic::editor::markdown::{
        ElementKind, ParsedLine, StampedLine, ViewStamps, VisualSlice, string_display_width,
        tab_width_at,
    };
    use proptest::prelude::*;
    use unicode_segmentation::UnicodeSegmentation;

    /// The text the plan draws from `start`: each `Source` cluster, with a
    /// tab as spaces, each `Glyph` and each `Placeholder`, in order.
    fn drawn(plan: &RowPlan, start: usize) -> String {
        let mut out = String::new();
        for p in plan.placed(start) {
            match p.draw {
                Draw::Hidden => {}
                Draw::Source if p.text == "\t" => out.extend(std::iter::repeat_n(' ', p.width)),
                Draw::Source => out.push_str(p.text),
                Draw::Glyph(c) => out.push(c),
                Draw::Placeholder(s) => out.push_str(s),
                Draw::Fill { glyph } => out.extend(std::iter::repeat_n(glyph, p.width)),
            }
        }
        out
    }

    fn stamped(line: &str, numbers: &[(usize, usize)]) -> StampedLine {
        StampedLine::with_numbers(line, numbers)
    }

    /// A parsed table with a grid of `widths` stamped on every row.
    fn grid_buf(lines: &[&str], widths: &[usize]) -> (Vec<String>, Vec<StampedLine>) {
        use crate::logic::editor::markdown::table::TableGrid;
        let owned: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        let buf = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&owned);
        let rows = buf
            .lines
            .into_iter()
            .map(|parsed| {
                let mut row = StampedLine::of(parsed);
                row.stamps.set_grid(Some(TableGrid {
                    widths: widths.into(),
                    offset: 0,
                }));
                row
            })
            .collect();
        (owned, rows)
    }

    /// The four walks agree on `plan`, a row with no wrap: the cells of the
    /// placed items add up to the drawn width, each drawn char maps to its
    /// cell and back, and every cell maps to the snap of the item on it.
    fn walks_agree(plan: &RowPlan, len: usize) -> Result<(), TestCaseError> {
        let placed: Vec<Placed> = plan.placed(0).collect();
        let sum: usize = placed.iter().map(|p| p.width).sum();
        prop_assert_eq!(sum, string_display_width(&drawn(plan, 0)));
        prop_assert_eq!(plan.cell_of(0, len), sum);
        for p in &placed {
            if p.width == 0 {
                continue;
            }
            if !matches!(p.draw, Draw::Fill { .. } | Draw::Placeholder(_)) {
                prop_assert_eq!(plan.cell_of(0, p.pos), p.cell, "pos {}", p.pos);
            }
            for cell in p.cell..p.cell + p.width {
                let expect = match p.draw {
                    Draw::Fill { .. } | Draw::Placeholder(_) => p.snap,
                    // A wide char's second cell belongs to the next item.
                    _ if cell > p.cell => continue,
                    _ => p.snap,
                };
                prop_assert_eq!(plan.col_at(0, cell), expect, "cell {}", cell);
            }
        }
        Ok(())
    }

    #[test]
    fn the_four_walks_agree_on_a_grid_row() {
        let lines = [
            "| Name | Role |",
            "|------|:----:|",
            "| Ana | ed |",
            "| Bo |",
        ];
        let (owned, parsed) = grid_buf(&lines, &[4, 4]);
        for (i, line) in owned.iter().enumerate() {
            let plan = RowPlan::new(line, parsed[i].facts(), None, false);
            assert_eq!(plan.kind(), RowKind::Grid);
            walks_agree(&plan, line.chars().count()).unwrap();
            // Only the trimmed spaces and the delimiter cells hide.
            let table = parsed[i].parsed.table_row().unwrap();
            let expect: Vec<bool> = (0..line.chars().count())
                .map(|pos| {
                    table.pipes.contains(&pos)
                        || (table.role != TableRowRole::Delimiter
                            && table.cells.iter().any(|c| c.contains(&pos)))
                })
                .collect();
            assert_eq!(plan.visible(), expect, "row {i}");
        }
        // `| Ana | ed |`: the pipes and the cell text draw.
        let plan = RowPlan::new(&owned[2], parsed[2].facts(), None, false);
        let (t, f) = (true, false);
        assert_eq!(plan.visible(), [t, f, t, t, t, f, t, f, t, t, f, t]);
        // A click on the pad before `Ana` lands on `A`, and one on the pad
        // after it lands on the column after `a`.
        let plan = RowPlan::new(&owned[2], parsed[2].facts(), None, false);
        assert_eq!(plan.col_at(0, 1), 2);
        assert_eq!(plan.col_at(0, 5), 5);
        assert_eq!(plan.col_at(0, 6), 5);
        assert_eq!(plan.cell_of(0, 2), 2);
    }

    #[test]
    fn clicks_follow_the_offset() {
        let (owned, mut parsed) = grid_buf(&["| Name | Role |", "|------|:----:|"], &[4, 4]);
        let unscrolled = RowPlan::new(&owned[0], parsed[0].facts(), None, false);
        assert_eq!(unscrolled.grid_width(), Some(15));
        let (unscrolled_col, unscrolled_cell) = (unscrolled.col_at(0, 5), unscrolled.cell_of(0, 9));
        parsed[0].stamps.set_grid(Some(TableGrid {
            widths: [4, 4].into(),
            offset: 4,
        }));
        let plan = RowPlan::new(&owned[0], parsed[0].facts(), None, false);
        // Window cell 1 is grid cell 5, where `e` of `Name` draws.
        assert_eq!(plan.col_at(0, 1), unscrolled_col);
        assert_eq!(plan.col_at(0, 1), 5);
        // `N` draws left of the window, so its cell is 0.
        assert_eq!(plan.cell_of(0, 2), 0);
        assert_eq!(plan.cell_of(0, 9), unscrolled_cell - 4);
        assert_eq!(plan.grid_width(), Some(15));
        let row = ParsedLine::parse("plain text");
        assert_eq!(
            RowPlan::new("plain text", RowFacts::unstamped(&row), None, false).grid_width(),
            None
        );
    }

    #[test]
    fn the_grid_width_of_a_row_is_the_width_of_its_grid() {
        let rows = [
            "| Name | Role |",
            "|------|:----:|",
            "| Ana | ed |",
            "| Bo |",
        ];
        let (owned, parsed) = grid_buf(&rows, &[4, 4]);
        for (i, line) in owned.iter().enumerate() {
            let plan = RowPlan::new(line, parsed[i].facts(), None, false);
            let grid = parsed[i].stamps.grid().unwrap();
            assert_eq!(
                plan.grid_width(),
                Some(super::super::table::grid_width(&grid.widths)),
                "row {i}"
            );
        }
        let (owned, parsed) = grid_buf(&["a | bb", "--|--:", "cc | d | e"], &[2, 2, 1]);
        for (i, line) in owned.iter().enumerate() {
            let plan = RowPlan::new(line, parsed[i].facts(), None, false);
            assert_eq!(plan.grid_width(), Some(15), "row {i}");
        }
    }

    #[test]
    fn a_grid_row_ignores_the_caret() {
        let (owned, parsed) = grid_buf(
            &["| **Name** | Role |", "|---|---|", "| Ana | ed |"],
            &[4, 4],
        );
        for (i, line) in owned.iter().enumerate() {
            let off = RowPlan::new(line, parsed[i].facts(), None, false);
            for caret in 0..=line.chars().count() {
                let on = RowPlan::new(line, parsed[i].facts(), Some(caret), false);
                assert_eq!(drawn(&on, 0), drawn(&off, 0), "row {i} caret {caret}");
            }
        }
    }

    /// A generated table: a header, a delimiter row and body rows, each
    /// cell a short run of text that may hold markup, a tab or a wide char.
    fn table_case() -> impl Strategy<Value = Vec<String>> {
        // Each row picks its own outer pipes, so a table can mix the forms.
        let row = || {
            let cell = proptest::string::string_regex("[a* `\\t日|]{0,5}").unwrap();
            (
                proptest::collection::vec(cell, 1..4),
                any::<bool>(),
                any::<bool>(),
            )
        };
        let aligns = proptest::collection::vec(0..4usize, 4);
        (
            row(),
            proptest::collection::vec(row(), 0..3),
            aligns,
            any::<(bool, bool)>(),
        )
            .prop_map(|(head, body, aligns, (d_lead, d_trail))| {
                let join = |(cells, lead, trail): &(Vec<String>, bool, bool)| {
                    let inner = cells
                        .iter()
                        .map(|c| c.replace('|', "\\|"))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    // With no outer pipe, the outer cell must not be blank.
                    let lead = if *lead { "| " } else { "x" };
                    let trail = if *trail { " |" } else { "y" };
                    format!("{lead}{inner}{trail}")
                };
                let delim: Vec<&str> = (0..head.0.len())
                    .map(|i| [":--", "---", ":-:", "--:"][aligns[i]])
                    .collect();
                let mut lines = vec![join(&head)];
                lines.push(format!(
                    "{}{}{}",
                    if d_lead { "|" } else { "" },
                    delim.join("|"),
                    if d_trail { "|" } else { "" }
                ));
                lines.extend(body.iter().map(join));
                lines
            })
    }

    #[test]
    fn a_delimiter_row_is_never_a_rule() {
        let owned: Vec<String> = ["a | b", "---|---"].iter().map(|s| s.to_string()).collect();
        let buf = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&owned);
        let plan = RowPlan::new(&owned[1], RowFacts::unstamped(&buf.lines[1]), None, false);
        assert_eq!(plan.kind(), RowKind::Markdown);
        assert!(
            plan.placed(0)
                .all(|p| p.look.sigil && p.draw == Draw::Source)
        );
    }

    #[test]
    fn a_heading_hides_nothing_and_marks_its_sigil() {
        let line = "# Title";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        assert_eq!(drawn(&plan, 0), "# Title");
        let sigils: Vec<bool> = plan.placed(0).map(|p| p.look.sigil).collect();
        assert_eq!(sigils, [true, true, false, false, false, false, false]);
        assert!(plan.visible().iter().all(|v| *v));
    }

    #[test]
    fn bold_hides_its_stars_off_the_caret() {
        let line = "a **b** c";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        assert_eq!(drawn(&plan, 0), "a b c");
        assert_eq!(
            plan.visible(),
            [true, true, false, false, true, false, false, true, true]
        );
    }

    #[test]
    fn the_caret_reveals_the_element_under_it() {
        let line = "a **b** c";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(4), false);
        assert_eq!(drawn(&plan, 0), "a **b** c");
        assert!(plan.visible().iter().all(|v| *v));
    }

    #[test]
    fn a_list_marker_draws_a_bullet_off_the_caret() {
        let line = "- item";
        let parsed = ParsedLine::parse(line);
        assert_eq!(
            drawn(
                &RowPlan::new(line, RowFacts::unstamped(&parsed), None, false),
                0
            ),
            "• item"
        );
        assert_eq!(
            drawn(
                &RowPlan::new(line, RowFacts::unstamped(&parsed), Some(0), false),
                0
            ),
            "- item"
        );
    }

    #[test]
    fn a_bare_marker_draws_a_bullet_off_the_caret() {
        let line = "-";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        assert_eq!(drawn(&plan, 0), "•");
    }

    #[test]
    fn a_tab_gap_keeps_its_tab_after_the_bullet() {
        let line = "-\ta";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        let placed: Vec<_> = plan.placed(0).collect();
        assert!(matches!(placed[0].draw, Draw::Glyph('•')));
        // The tab after the marker stays a tab, drawn as source.
        assert!(matches!(placed[1].draw, Draw::Source));
        assert_eq!(placed[1].text, "\t");
    }

    #[test]
    fn a_blockquote_marker_hides_off_the_caret() {
        let line = "> q";
        let parsed = ParsedLine::parse(line);
        let off = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        assert_eq!(drawn(&off, 0), "q");
        assert_eq!(off.gutter_depth(), Some(1));
        let on = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(2), false);
        assert_eq!(drawn(&on, 0), "> q");
        assert_eq!(on.gutter_depth(), None);
    }

    #[test]
    fn a_quoted_list_item_draws_its_bullet_beside_the_gutter() {
        for (line, want) in [
            ("> - a", "\u{2022} a"),
            ("> > - a", "\u{2022} a"),
            ("> 1. a", "1. a"),
            ("> - [ ] t", "\u{2022} [ ] t"),
            (">\t- a", "\u{2022} a"),
        ] {
            let parsed = ParsedLine::parse(line);
            let off = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
            assert_eq!(drawn(&off, 0), want, "{line:?} off the row");
            assert!(off.gutter_depth().is_some(), "{line:?} gutter");
        }
    }

    #[test]
    fn an_indented_item_that_holds_a_quote_keeps_its_indent() {
        // The leading blanks belong to the list, not to a quote prefix.
        let lines = ["- x", "  - > a"];
        let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let parsed = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&text).lines;
        let off = RowPlan::new(lines[1], RowFacts::unstamped(&parsed[1]), None, false);
        assert!(
            drawn(&off, 0).starts_with("  \u{2022}"),
            "{:?}",
            drawn(&off, 0)
        );
    }

    #[test]
    fn a_nested_quoted_item_keeps_its_indent_before_the_bullet() {
        // As an unquoted `  - b` under `- a` keeps its 2-column indent, so
        // does the nested item inside a quote: only the `> ` hides.
        let lines = ["> - a", ">   - b"];
        let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let parsed = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&text).lines;
        let off = RowPlan::new(lines[1], RowFacts::unstamped(&parsed[1]), None, false);
        assert_eq!(drawn(&off, 0), "  \u{2022} b");
    }

    #[test]
    fn a_row_with_mixed_nesting_draws_one_gutter_and_one_bullet() {
        // A known limit (ADR 0086, amendment of 2026-12-13): off the caret
        // row, every quote draws as a bar of the gutter, the first list
        // marker draws as the bullet, and the inner markers stay hidden.
        for (line, depth, want) in [
            ("> - > - > -", 3, "\u{2022} "),
            ("> - > - > - a", 3, "\u{2022} a"),
            ("- > - a", 1, "\u{2022} a"),
        ] {
            let parsed = ParsedLine::parse(line);
            let off = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
            assert_eq!(off.gutter_depth(), Some(depth), "{line:?}");
            assert_eq!(drawn(&off, 0), want, "{line:?}");
        }
    }

    #[test]
    fn a_quoted_item_with_extra_spaces_keeps_them_as_indent() {
        // As an unquoted ` - a` keeps its 1-column indent off the caret row.
        let lines = [">  - a"];
        let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        let parsed = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&text).lines;
        let off = RowPlan::new(lines[0], RowFacts::unstamped(&parsed[0]), None, false);
        assert_eq!(drawn(&off, 0), " \u{2022} a");
    }

    #[test]
    fn a_quoted_list_item_keeps_its_quote_sigil_on_the_caret_row() {
        let line = "> - a";
        let parsed = ParsedLine::parse(line);
        let on = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(4), false);
        assert_eq!(drawn(&on, 0), "> - a");
        assert_eq!(on.gutter_depth(), None);
    }

    #[test]
    fn an_image_draws_its_placeholder() {
        let line = "![a](u) x";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        let placed: Vec<Placed> = plan.placed(0).collect();
        let holders: Vec<&Placed> = placed
            .iter()
            .filter(|p| matches!(p.draw, Draw::Placeholder(_)))
            .collect();
        assert_eq!(holders.len(), 1);
        assert_eq!(holders[0].pos, 0);
        assert_eq!(holders[0].snap, 0);
        let text = parsed.image_placeholders[0].placeholder.clone();
        assert_eq!(drawn(&plan, 0), format!("{text} x"));
    }

    #[test]
    fn a_stamped_marker_draws_its_digits_and_snaps_to_its_start() {
        let line = "a[^woz]b";
        let parsed = stamped(line, &[(1, 12)]);
        let plan = RowPlan::new(line, parsed.facts(), None, false);
        assert_eq!(drawn(&plan, 0), "a¹²b");
        let snaps: Vec<usize> = plan
            .placed(0)
            .filter(|p| matches!(p.draw, Draw::Glyph(_)))
            .map(|p| p.snap)
            .collect();
        assert_eq!(snaps, [1, 1]);
    }

    #[test]
    fn a_row_revealed_in_full_draws_every_char() {
        let line = "[](u)";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(5), false);
        assert!(plan.reveals_whole_row());
        assert_eq!(drawn(&plan, 0), "[](u)");
        assert!(plan.visible().iter().all(|v| *v));
    }

    #[test]
    fn a_rule_row_draws_every_char() {
        let line = "---";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        assert_eq!(plan.kind(), RowKind::Rule);
        assert_eq!(drawn(&plan, 0), "---");
    }

    #[test]
    fn a_raw_row_draws_every_char_and_expands_tabs() {
        let line = "a\tb";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), None, true);
        assert_eq!(plan.kind(), RowKind::Raw);
        let tab = plan.placed(0).find(|p| p.text == "\t").expect("a tab");
        let tab_width = crate::logic::editor::markdown::tab_width_at(1);
        assert_eq!(tab.width, tab_width);
        assert_eq!(drawn(&plan, 0), format!("a{}b", " ".repeat(tab_width)));
    }

    #[test]
    fn a_wrapped_quote_line_measures_the_marker_it_draws() {
        // The caret at the end of `> b`, on a visual line that starts at
        // column 1: the space after `>` draws, so it takes a cell.
        let line = "> b";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(3), false);
        assert_eq!(drawn(&plan, 1), " b");
        let cells: Vec<usize> = (1..=3).map(|col| plan.cell_of(1, col)).collect();
        assert_eq!(cells, [0, 1, 2]);
        let cols: Vec<usize> = (0..=2).map(|cell| plan.col_at(1, cell)).collect();
        assert_eq!(cols, [1, 2, 3]);
    }

    #[test]
    fn an_image_in_a_revealed_quote_draws_its_source_only() {
        let line = "> word![a](u)";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(0), false);
        assert_eq!(drawn(&plan, 0), "> word![a](u)");
        assert_eq!(plan.cell_of(0, 6), 6);
        assert_eq!(plan.col_at(0, 6), 6);
    }

    #[test]
    fn an_image_in_a_revealed_heading_draws_its_source_only() {
        let line = "# ![a](u) x";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(0), false);
        assert_eq!(drawn(&plan, 0), "# ![a](u) x");
        let off = RowPlan::new(line, RowFacts::unstamped(&parsed), None, false);
        let holder = parsed.image_placeholders[0].placeholder.clone();
        assert_eq!(drawn(&off, 0), format!("# {holder} x"));
    }

    // ── property tests ────────────────────────────────────────────────────

    /// One generated row: its text, the caret, `force_raw` and the number
    /// each footnote element draws, chosen in element order.
    #[derive(Debug, Clone)]
    struct RowCase {
        line: String,
        caret: Option<prop::sample::Index>,
        force_raw: bool,
        numbers: Vec<usize>,
    }

    fn fragment() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![
            "**b**",
            "*i*",
            "~~s~~",
            "`c`",
            "[l](u)",
            "[[w]]",
            "![a](u)",
            "[^n]",
            "[](u)",
            "word",
            "two words",
            "\t",
            "世界",
            "e\u{301}",
            "\u{1F1EA}\u{1F1F8}",
        ])
    }

    fn row_case() -> impl Strategy<Value = RowCase> {
        let prefix = prop::sample::select(vec![
            "", "# ", "## ", "- ", "* ", "1. ", "> ", "> > ", "[^a]: ", "> <div>",
        ]);
        let body = prop::collection::vec((fragment(), any::<bool>()), 1..=8);
        let built = (prefix, body).prop_map(|(prefix, body)| {
            let mut line = prefix.to_string();
            for (frag, space) in body {
                line.push_str(frag);
                if space {
                    line.push(' ');
                }
            }
            line
        });
        let whole = prop::sample::select(vec![
            "---", "***", "___", "  ---", "  ***", "  ___", "--- ", "*** ", "___ ",
        ])
        .prop_map(str::to_string);
        let line = prop_oneof![7 => built, 1 => whole];
        let numbers = prop::collection::vec(prop::sample::select(vec![1usize, 12, 123]), 8);
        (
            line,
            prop::option::of(any::<prop::sample::Index>()),
            prop::bool::weighted(0.1),
            numbers,
        )
            .prop_map(|(line, caret, force_raw, numbers)| RowCase {
                line,
                caret,
                force_raw,
                numbers,
            })
    }

    /// A case made concrete: the parsed and stamped row and its caret.
    struct Row {
        line: String,
        row: StampedLine,
        caret: Option<usize>,
        force_raw: bool,
        len: usize,
    }

    impl Row {
        fn of(case: &RowCase) -> Row {
            let line = case.line.clone();
            let parsed = ParsedLine::parse(&line);
            let numbers: Vec<(usize, usize)> = parsed
                .elements
                .iter()
                .filter(|e| {
                    matches!(
                        e.kind,
                        ElementKind::FootnoteMarker | ElementKind::FootnoteDefinition
                    )
                })
                .zip(case.numbers.iter().cycle())
                .map(|(e, n)| (e.start_char, *n))
                .collect();
            let mut row = StampedLine::of(parsed);
            row.stamps.set_footnotes(&row.parsed, &line, &numbers);
            let len = line.chars().count();
            let caret = case.caret.map(|i| i.index(len + 1));
            Row {
                line,
                row,
                caret,
                force_raw: case.force_raw,
                len,
            }
        }

        fn plan(&self) -> RowPlan<'_> {
            RowPlan::new(&self.line, self.row.facts(), self.caret, self.force_raw)
        }

        /// Every cluster boundary of the row, as a slice start.
        fn starts(&self) -> Vec<usize> {
            let mut pos = 0;
            let mut out = Vec::new();
            for cluster in self.line.graphemes(true) {
                out.push(pos);
                pos += cluster.chars().count();
            }
            if out.is_empty() {
                out.push(0);
            }
            out
        }

        fn slice(&self, start: usize, is_first: bool) -> VisualSlice {
            VisualSlice {
                start_col: start,
                is_first,
                force_raw: self.force_raw,
            }
        }

        fn byte_of(&self, col: usize) -> usize {
            self.line
                .char_indices()
                .nth(col)
                .map_or(self.line.len(), |(b, _)| b)
        }
    }

    /// The runs of `row` draw what the plan places: on a markdown row, for
    /// every slice start, the text of `render_runs` without its gutter run
    /// is the drawn text of the plan, and its width is the plan's cells.
    fn runs_draw_what_the_plan_places(row: &Row) -> Result<(), TestCaseError> {
        let plan = row.plan();
        if plan.kind() != RowKind::Markdown {
            return Ok(());
        }
        let line = row.line.as_str();
        for start in row.starts() {
            let content = &line[row.byte_of(start)..];
            let slice = row.slice(start, start == 0);
            let runs = render_runs(content, line, row.row.facts(), slice, row.caret, 80);
            let text: String = runs
                .iter()
                .filter(|r| r.role != Role::BlockquoteBar)
                .map(|r| r.text.as_str())
                .collect();
            prop_assert_eq!(&text, &drawn(&plan, start), "text from start {}", start);
            prop_assert_eq!(
                string_display_width(&text),
                plan.cell_of(start, row.len),
                "width from start {}",
                start
            );
        }
        Ok(())
    }

    #[test]
    fn a_tab_after_a_revealed_image_measures_from_the_source() {
        // The heading under the caret reveals the image source, so the
        // plan hides the placeholder and the tab measures from the source.
        let row = Row::of(&RowCase {
            line: "# ![a](u)\tx".to_string(),
            caret: None,
            force_raw: false,
            numbers: vec![1],
        });
        let row = Row {
            caret: Some(0),
            ..row
        };
        let tab = " ".repeat(tab_width_at(9));
        assert_eq!(drawn(&row.plan(), 0), format!("# ![a](u){tab}x"));
        runs_draw_what_the_plan_places(&row).unwrap();
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn the_runs_draw_what_the_plan_places(case in row_case()) {
            runs_draw_what_the_plan_places(&Row::of(&case))?;
        }

        #[test]
        fn a_drawn_char_maps_to_its_cell_and_back(case in row_case()) {
            let row = Row::of(&case);
            let plan = row.plan();
            for start in row.starts() {
                for p in plan.placed(start) {
                    if matches!(p.draw, Draw::Hidden | Draw::Placeholder(_)) {
                        continue;
                    }
                    prop_assert_eq!(plan.cell_of(start, p.pos), p.cell, "pos {}", p.pos);
                    prop_assert_eq!(plan.col_at(start, p.cell), p.snap, "cell {}", p.cell);
                }
            }
        }

        #[test]
        fn both_mappings_never_go_back(case in row_case()) {
            let row = Row::of(&case);
            let plan = row.plan();
            for start in row.starts() {
                let cells: Vec<usize> =
                    (start..=row.len).map(|col| plan.cell_of(start, col)).collect();
                prop_assert!(cells.windows(2).all(|w| w[0] <= w[1]), "{:?}", cells);
                let total = plan.cell_of(start, row.len);
                let cols: Vec<usize> =
                    (0..=total + 2).map(|cell| plan.col_at(start, cell)).collect();
                prop_assert!(cols.windows(2).all(|w| w[0] <= w[1]), "{:?}", cols);
            }
        }

        #[test]
        fn a_cell_maps_to_a_column_at_or_past_it(case in row_case()) {
            let row = Row::of(&case);
            let plan = row.plan();
            for start in row.starts() {
                let placed: Vec<Placed> = plan.placed(start).collect();
                let total = plan.cell_of(start, row.len);
                for cell in 0..total {
                    let col = plan.col_at(start, cell);
                    // A digit snaps to its marker start, and a cell of an
                    // image placeholder lands on the image start: both sit
                    // left of the cell they stand for.
                    let snapped = placed.iter().any(|p| {
                        p.snap == col
                            && p.cell <= cell
                            && match p.draw {
                                Draw::Glyph(_) => p.pos != p.snap,
                                Draw::Placeholder(_) => cell < p.cell + p.width,
                                _ => false,
                            }
                    });
                    prop_assert!(
                        col == row.len || plan.cell_of(start, col) >= cell || snapped,
                        "start {} cell {} col {}", start, cell, col
                    );
                }
            }
        }

        #[test]
        fn the_walks_agree_on_generated_grid_rows(lines in table_case()) {
            let owned: Vec<String> = lines.clone();
            let buf = crate::logic::editor::markdown::ParsedBuffer::parse_lines(&owned);
            let mut stamps = vec![ViewStamps::default(); buf.lines.len()];
            prop_assume!(buf.lines[0].table_row().is_some());
            // The widths a display measures: the widest drawn cell text of
            // each column over the header and the body rows.
            let mut widths: Vec<usize> = Vec::new();
            for (i, line) in owned.iter().enumerate() {
                let Some(table) = buf.lines[i].table_row() else { continue };
                if table.role == TableRowRole::Delimiter {
                    continue;
                }
                let plan = RowPlan::flat(line, RowFacts::unstamped(&buf.lines[i]));
                for (col, cell) in table.cells.iter().enumerate() {
                    let w = plan.cell_text_width(cell.clone());
                    if widths.len() <= col {
                        widths.push(0);
                    }
                    widths[col] = widths[col].max(w);
                }
            }
            let widths: std::sync::Arc<[usize]> = widths.into();
            for stamp in &mut stamps {
                stamp.set_grid(Some(crate::logic::editor::markdown::table::TableGrid {
                    widths: widths.clone(),
                    offset: 0,
                }));
            }
            let mut width_of_rows = Vec::new();
            for (i, line) in owned.iter().enumerate() {
                if buf.lines[i].table_row().is_none() {
                    continue;
                }
                let plan = RowPlan::new(line, RowFacts { parsed: &buf.lines[i], stamps: &stamps[i] }, None, false);
                walks_agree(&plan, line.chars().count())?;
                width_of_rows.push(plan.cell_of(0, line.chars().count()));
            }
            // A scrolled grid shifts every cell by the offset.
            let offset = width_of_rows.first().copied().unwrap_or(0) / 2;
            for (i, line) in owned.iter().enumerate() {
                if buf.lines[i].table_row().is_none() {
                    continue;
                }
                let unscrolled_walk: Vec<(usize, usize)> = {
                    let plan = RowPlan::new(line, RowFacts { parsed: &buf.lines[i], stamps: &stamps[i] }, None, false);
                    let n = line.chars().count();
                    (0..=n.max(width_of_rows[0]))
                        .map(|k| (plan.cell_of(0, k.min(n)), plan.col_at(0, k)))
                        .collect()
                };
                stamps[i].set_grid(Some(crate::logic::editor::markdown::table::TableGrid {
                    widths: widths.clone(),
                    offset,
                }));
                let plan = RowPlan::new(line, RowFacts { parsed: &buf.lines[i], stamps: &stamps[i] }, None, false);
                let n = line.chars().count();
                for (col, &(cell, _)) in unscrolled_walk.iter().enumerate().take(n + 1) {
                    prop_assert_eq!(plan.cell_of(0, col), cell.saturating_sub(offset));
                }
                for cell in 0..unscrolled_walk.len() - offset {
                    prop_assert_eq!(plan.col_at(0, cell), unscrolled_walk[cell + offset].1);
                }
            }
            // Every row of the grid has the same width.
            prop_assert!(width_of_rows.windows(2).all(|w| w[0] == w[1]), "{:?} {:?}", width_of_rows, owned);
        }

        #[test]
        fn the_drawn_cells_add_up(case in row_case()) {
            let row = Row::of(&case);
            let plan = row.plan();
            for start in row.starts() {
                let sum: usize = plan.placed(start).map(|p| p.width).sum();
                prop_assert_eq!(sum, string_display_width(&drawn(&plan, start)));
            }
        }
    }

    #[test]
    fn a_nested_quote_keeps_its_markers_on_the_caret_row() {
        for line in [
            "> >", "> > a", "> - >", "> - > ", "> - > a", "> - > >", "- > >",
        ] {
            let parsed = ParsedLine::parse(line);
            for caret in [0, line.chars().count()] {
                let on = RowPlan::new(line, RowFacts::unstamped(&parsed), Some(caret), false);
                assert_eq!(drawn(&on, 0), line, "{line:?} with the caret at {caret}");
            }
        }
    }
}
