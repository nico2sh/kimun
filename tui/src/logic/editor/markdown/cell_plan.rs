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
use super::{ImagePlaceholder, ParsedLine, cluster_width_at};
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
}

/// The style key of a placed char. `render_runs` starts a new run when it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Look {
    /// The innermost element, as `ParsedLine::elem_at` gives it.
    pub(crate) elem: Option<usize>,
    pub(crate) sigil: bool,
    pub(crate) revealed: bool,
    pub(crate) mods: u8,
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
    parsed: &'a ParsedLine,
    caret: Option<usize>,
    kind: RowKind,
    draws: DrawRule,
    /// The row carries a footnote number, so a char can draw a digit.
    stamped: bool,
    /// The list sigil end on its own, for the bullet.
    list_sigil_end: Option<usize>,
    reveals_whole: bool,
}

impl<'a> RowPlan<'a> {
    /// The plan for `line`, parsed as `parsed`, with the caret at `caret`
    /// (`None` when the caret is on another row).
    pub(crate) fn new(
        line: &'a str,
        parsed: &'a ParsedLine,
        caret: Option<usize>,
        force_raw: bool,
    ) -> Self {
        let kind = if force_raw {
            RowKind::Raw
        } else if matches!(line.trim(), "---" | "***" | "___") {
            RowKind::Rule
        } else {
            RowKind::Markdown
        };
        let mut plan = RowPlan {
            line,
            parsed,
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
                        caret.and_then(|_| parsed.blockquote_sigil_end()),
                    ]
                    .into_iter()
                    .flatten()
                    .max()
                    .unwrap_or(0)
                },
            },
            stamped: !parsed.footnote_numbers().is_empty(),
            list_sigil_end: parsed.list_sigil_end(),
            reveals_whole: false,
        };
        // A row the caret is on must never be invisible: when no char of it
        // draws, the whole row reveals instead.
        plan.reveals_whole = kind == RowKind::Markdown
            && caret.is_some()
            && !line.is_empty()
            && (0..line.chars().count()).all(|pos| !plan.draws.char_draws(parsed, pos));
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

    /// The blockquote depth when the row draws the `│` gutter: the caret is off the row.
    pub(crate) fn gutter_depth(&self) -> Option<u8> {
        if self.caret.is_none() {
            self.parsed.blockquote_depth()
        } else {
            None
        }
    }

    /// The wrap mask: per char of the row, whether it draws.
    pub(crate) fn visible(&self) -> Vec<bool> {
        let total = self.line.chars().count();
        if self.kind != RowKind::Markdown || self.reveals_whole {
            return vec![true; total];
        }
        // A local copy of the rule keeps the loop tight: it runs for every
        // row on each keystroke.
        let (rule, parsed) = (self.draws, self.parsed);
        (0..total).map(|pos| rule.char_draws(parsed, pos)).collect()
    }

    /// Every cluster and placeholder from `start_col` to the end of the row, in order.
    /// The tests read the plan through it. The renderer uses
    /// [`Self::for_each_placed`], which is faster per item.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn placed(&self, start_col: usize) -> impl Iterator<Item = Placed<'a>> + '_ {
        self.steps(start_col).map(|step| self.place(step))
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
        for step in self.steps(start_col) {
            if step.pos >= end {
                break;
            }
            f(&self.place(step));
        }
    }

    /// The cell of logical column `col`, counted from `start_col`.
    pub(crate) fn cell_of(&self, start_col: usize, col: usize) -> usize {
        if self.one_cell_per_char(start_col) {
            return col;
        }
        self.steps(start_col)
            .take_while(|step| step.pos < col)
            .map(|step| step.width)
            .sum()
    }

    /// The logical column for `cell`, counted from `start_col`. An undrawn
    /// column belongs to the drawn column that follows it, so the cell
    /// resolves past a concealed run rather than to its head.
    pub(crate) fn col_at(&self, start_col: usize, cell: usize) -> usize {
        if self.one_cell_per_char(start_col) {
            return cell;
        }
        for step in self.steps(start_col) {
            let hit = match step.kind {
                StepKind::Hidden => false,
                StepKind::Placeholder(_) => step.cell + step.width > cell,
                StepKind::Raw | StepKind::Drawn { .. } => step.cell >= cell,
            };
            if hit {
                return self.snap(&step);
            }
        }
        self.line.chars().count()
    }

    /// The walk of the slice from `start_col`: whether each item draws, and
    /// its cells. [`Self::place`] adds what it draws and how it looks.
    fn steps(&self, start_col: usize) -> Steps<'_, 'a> {
        let start_byte = self
            .line
            .char_indices()
            .nth(start_col)
            .map_or(self.line.len(), |(b, _)| b);
        Steps {
            plan: self,
            conceals: self.conceals(start_col),
            clusters: self.line[start_byte..].graphemes(true),
            pos: start_col,
            cell: 0,
            pending: None,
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
            RowKind::Markdown => true,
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
            .parsed
            .image_placeholders
            .iter()
            .find(|p| p.start_char == pos)?;
        let source_draws = self.reveals_whole
            || (img.start_char..img.end_char).any(|p| self.draws.char_draws(self.parsed, p));
        (!source_draws).then_some(img)
    }

    /// Decide one cluster of a slice: whether it draws, and its cells.
    #[inline]
    fn step(&self, conceals: bool, pos: usize, text: &'a str, cell: usize) -> Step<'a> {
        let kind = if !conceals {
            StepKind::Raw
        } else if self.reveals_whole || self.draws.char_draws(self.parsed, pos) {
            StepKind::Drawn {
                revealed: self.reveals_whole || self.draws.in_expanded(pos),
            }
        } else {
            StepKind::Hidden
        };
        let width = match kind {
            StepKind::Hidden => 0,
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
            StepKind::Drawn { revealed: false } if self.stamped => self
                .parsed
                .stamp_start_at_slot(step.pos)
                .unwrap_or(step.pos),
            _ => step.pos,
        }
    }

    /// What `step` draws and how it looks.
    #[inline]
    fn place(&self, step: Step<'a>) -> Placed<'a> {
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
            StepKind::Drawn { revealed } => revealed,
        };
        let parsed = self.parsed;
        let look = Look {
            elem: parsed.elem_at(pos),
            sigil: !revealed && self.draws.in_sigil(pos) && !parsed.shows_content(pos),
            revealed,
            mods: parsed.modifiers_at(pos),
        };
        let bullet = look.sigil
            && self.list_sigil_end.is_some_and(|end| pos < end)
            && self.caret.is_none()
            && matches!(step.text, "-" | "*" | "+");
        let draw = if bullet {
            Draw::Glyph(LIST_BULLET)
        } else if let Some(glyph) = (self.stamped && !revealed)
            .then(|| parsed.glyph_at(pos))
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
    fn char_draws(self, parsed: &ParsedLine, pos: usize) -> bool {
        parsed.shows_content(pos)
            || self.in_sigil(pos)
            || self.in_expanded(pos)
            || !parsed.in_any_element(pos)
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
}

/// The walk behind [`RowPlan::steps`].
struct Steps<'p, 'a> {
    plan: &'p RowPlan<'a>,
    /// The result of [`RowPlan::conceals`] for the slice.
    conceals: bool,
    clusters: Graphemes<'a>,
    /// The logical position of the next cluster.
    pos: usize,
    cell: usize,
    /// A cluster held back while its image placeholder goes first.
    pending: Option<(usize, &'a str)>,
}

impl<'a> Iterator for Steps<'_, 'a> {
    type Item = Step<'a>;

    #[inline]
    fn next(&mut self) -> Option<Step<'a>> {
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
        let step = self.plan.step(self.conceals, pos, text, self.cell);
        self.cell += step.width;
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::editor::markdown::runs::{Role, render_runs};
    use crate::logic::editor::markdown::{
        ElementKind, VisualSlice, string_display_width, tab_width_at,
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
            }
        }
        out
    }

    fn stamped(line: &str, numbers: &[(usize, usize)]) -> ParsedLine {
        let mut parsed = ParsedLine::parse(line);
        parsed.set_footnote_numbers(line, numbers);
        parsed
    }

    #[test]
    fn a_heading_hides_nothing_and_marks_its_sigil() {
        let line = "# Title";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, &parsed, None, false);
        assert_eq!(drawn(&plan, 0), "# Title");
        let sigils: Vec<bool> = plan.placed(0).map(|p| p.look.sigil).collect();
        assert_eq!(sigils, [true, true, false, false, false, false, false]);
        assert!(plan.visible().iter().all(|v| *v));
    }

    #[test]
    fn bold_hides_its_stars_off_the_caret() {
        let line = "a **b** c";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, &parsed, None, false);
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
        let plan = RowPlan::new(line, &parsed, Some(4), false);
        assert_eq!(drawn(&plan, 0), "a **b** c");
        assert!(plan.visible().iter().all(|v| *v));
    }

    #[test]
    fn a_list_marker_draws_a_bullet_off_the_caret() {
        let line = "- item";
        let parsed = ParsedLine::parse(line);
        assert_eq!(
            drawn(&RowPlan::new(line, &parsed, None, false), 0),
            "• item"
        );
        assert_eq!(
            drawn(&RowPlan::new(line, &parsed, Some(0), false), 0),
            "- item"
        );
    }

    #[test]
    fn a_blockquote_marker_hides_off_the_caret() {
        let line = "> q";
        let parsed = ParsedLine::parse(line);
        let off = RowPlan::new(line, &parsed, None, false);
        assert_eq!(drawn(&off, 0), "q");
        assert_eq!(off.gutter_depth(), Some(1));
        let on = RowPlan::new(line, &parsed, Some(2), false);
        assert_eq!(drawn(&on, 0), "> q");
        assert_eq!(on.gutter_depth(), None);
    }

    #[test]
    fn an_image_draws_its_placeholder() {
        let line = "![a](u) x";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, &parsed, None, false);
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
        let plan = RowPlan::new(line, &parsed, None, false);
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
        let plan = RowPlan::new(line, &parsed, Some(5), false);
        assert!(plan.reveals_whole_row());
        assert_eq!(drawn(&plan, 0), "[](u)");
        assert!(plan.visible().iter().all(|v| *v));
    }

    #[test]
    fn a_rule_row_draws_every_char() {
        let line = "---";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, &parsed, None, false);
        assert_eq!(plan.kind(), RowKind::Rule);
        assert_eq!(drawn(&plan, 0), "---");
    }

    #[test]
    fn a_raw_row_draws_every_char_and_expands_tabs() {
        let line = "a\tb";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, &parsed, None, true);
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
        let plan = RowPlan::new(line, &parsed, Some(3), false);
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
        let plan = RowPlan::new(line, &parsed, Some(0), false);
        assert_eq!(drawn(&plan, 0), "> word![a](u)");
        assert_eq!(plan.cell_of(0, 6), 6);
        assert_eq!(plan.col_at(0, 6), 6);
    }

    #[test]
    fn an_image_in_a_revealed_heading_draws_its_source_only() {
        let line = "# ![a](u) x";
        let parsed = ParsedLine::parse(line);
        let plan = RowPlan::new(line, &parsed, Some(0), false);
        assert_eq!(drawn(&plan, 0), "# ![a](u) x");
        let off = RowPlan::new(line, &parsed, None, false);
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
        parsed: ParsedLine,
        caret: Option<usize>,
        force_raw: bool,
        len: usize,
    }

    impl Row {
        fn of(case: &RowCase) -> Row {
            let line = case.line.clone();
            let mut parsed = ParsedLine::parse(&line);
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
            parsed.set_footnote_numbers(&line, &numbers);
            let len = line.chars().count();
            let caret = case.caret.map(|i| i.index(len + 1));
            Row {
                line,
                parsed,
                caret,
                force_raw: case.force_raw,
                len,
            }
        }

        fn plan(&self) -> RowPlan<'_> {
            RowPlan::new(&self.line, &self.parsed, self.caret, self.force_raw)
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
            let runs = render_runs(content, line, &row.parsed, slice, row.caret, 80);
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
        fn the_drawn_cells_add_up(case in row_case()) {
            let row = Row::of(&case);
            let plan = row.plan();
            for start in row.starts() {
                let sum: usize = plan.placed(start).map(|p| p.width).sum();
                prop_assert_eq!(sum, string_display_width(&drawn(&plan, start)));
            }
        }
    }
}
