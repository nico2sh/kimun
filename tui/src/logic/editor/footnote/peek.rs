//! The rules of an open **footnote peek**, decided once for both apps: which
//! input closes, scrolls, jumps or passes on, when the peek goes stale, its
//! size in cells. Each app translates its own input into a [`PeekInput`],
//! and draws and places the box itself: the terminal with `anchored_rect`,
//! the desktop with gpui's `Anchored::attach`.

use std::num::NonZeroU64;

use super::{GO_TO_DEFINITION, PEEK_MAX_COLS, PEEK_MAX_ROWS, PeekContent, missing_message};
use crate::logic::editor::claim::FollowTarget;
use crate::logic::editor::markdown::raw_display_width;

/// The border of a terminal peek, or the padding of a desktop one, in
/// cells: one on each side, across and down.
pub const PEEK_BORDERS: u16 = 2;

/// What a peek opened from, which decides when it goes stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekOrigin {
    /// An editor: the marker start, the text revision and the caret when
    /// it opened.
    Editor {
        marker: (usize, usize),
        revision: NonZeroU64,
        caret: (usize, usize),
    },
    /// A facet view: its plan revision when it opened.
    Facet { plan: u64 },
}

/// The state of the host now, to compare with the origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekNow {
    Editor {
        revision: NonZeroU64,
        caret: (usize, usize),
    },
    Facet {
        plan: u64,
    },
}

/// An input while the peek is open, already translated by the app.
#[derive(Debug, Clone, PartialEq)]
pub enum PeekInput {
    /// Esc, Page Up, Page Down, the follow shortcut, or any other key.
    Key(PeekKey),
    /// A press, and what it hit.
    Press(PeekHit),
    /// A wheel step, over the peek or not.
    Wheel { over_peek: bool },
}

/// A key while the peek is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeekKey {
    Esc,
    PageUp,
    PageDown,
    Follow,
    Other,
}

/// What a press hit.
#[derive(Debug, Clone, PartialEq)]
pub enum PeekHit {
    /// Outside the peek.
    Outside,
    /// Inside the peek, on nothing that acts.
    Body,
    /// The "Go to definition" row.
    GoToDefinition,
    /// A link or a label in the definition.
    Link(FollowTarget),
}

/// What the app does with the input.
#[derive(Debug, Clone, PartialEq)]
pub enum PeekOutcome {
    /// Close the peek. The input is spent.
    Close,
    /// Close the peek. The input goes on to the editor or the view, as usual.
    CloseAndPass,
    /// Scroll the definition one page. The input is spent.
    Page { down: bool },
    /// Let the peek's body scroll by the wheel step. The input is spent.
    ScrollBody,
    /// Close the peek and jump to the definition. The input is spent.
    Jump,
    /// Close the peek and follow this link or label from the peek's note.
    /// The input is spent.
    Follow(FollowTarget),
    /// Nothing to do. The input is spent.
    Consume,
}

/// The peek's size in cells. `cols` counts the border, or the padding on
/// the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeekSize {
    pub cols: u16,
    /// The most rows inside the border: the heading, the definition and
    /// the "Go to definition" row together.
    pub inner_rows: u16,
    /// Whether the heading row shows.
    pub heading: bool,
    /// The most rows the definition gets. It scrolls past them.
    pub body_rows: u16,
    /// Whether the "Go to definition" row shows.
    pub action: bool,
}

/// An open peek, without drawing or toolkit.
#[derive(Debug, Clone, PartialEq)]
pub struct PeekRules {
    content: PeekContent,
    origin: PeekOrigin,
}

impl PeekRules {
    pub fn new(content: PeekContent, origin: PeekOrigin) -> Self {
        Self { content, origin }
    }

    pub fn content(&self) -> &PeekContent {
        &self.content
    }

    pub fn origin(&self) -> &PeekOrigin {
        &self.origin
    }

    /// What the app does with `input` (spec rules 15 to 19).
    pub fn input(&self, input: PeekInput) -> PeekOutcome {
        match input {
            PeekInput::Key(PeekKey::Esc) => PeekOutcome::Close,
            PeekInput::Key(PeekKey::PageUp) => PeekOutcome::Page { down: false },
            PeekInput::Key(PeekKey::PageDown) => PeekOutcome::Page { down: true },
            PeekInput::Key(PeekKey::Follow) => PeekOutcome::Jump,
            PeekInput::Key(PeekKey::Other) => PeekOutcome::CloseAndPass,
            PeekInput::Press(PeekHit::Outside) => PeekOutcome::CloseAndPass,
            PeekInput::Press(PeekHit::Body) => PeekOutcome::Consume,
            PeekInput::Press(PeekHit::GoToDefinition) => PeekOutcome::Jump,
            PeekInput::Press(PeekHit::Link(target)) => PeekOutcome::Follow(target),
            PeekInput::Wheel { over_peek: true } => PeekOutcome::ScrollBody,
            PeekInput::Wheel { over_peek: false } => PeekOutcome::CloseAndPass,
        }
    }

    /// Whether the peek still shows what is there.
    pub fn is_fresh(&self, now: &PeekNow) -> bool {
        match (&self.origin, now) {
            (
                PeekOrigin::Editor {
                    revision, caret, ..
                },
                PeekNow::Editor {
                    revision: now_revision,
                    caret: now_caret,
                },
            ) => revision == now_revision && caret == now_caret,
            (PeekOrigin::Facet { plan }, PeekNow::Facet { plan: now_plan }) => plan == now_plan,
            _ => false,
        }
    }

    /// The size with room for the largest peek: the desktop's, whose
    /// window does not limit it. The room counts the border rows, so the
    /// definition keeps its full height.
    pub fn largest_size(&self) -> PeekSize {
        self.size(PEEK_MAX_COLS, PEEK_MAX_ROWS + PEEK_BORDERS)
    }

    /// The size for `room_cols` by `room_rows` cells of room.
    pub fn size(&self, room_cols: u16, room_rows: u16) -> PeekSize {
        let inner_max = PEEK_MAX_COLS.min(room_cols).saturating_sub(PEEK_BORDERS);
        let (content_width, action) = match &self.content {
            PeekContent::Definition { text, .. } => {
                let widest = text.lines().map(raw_display_width).max().unwrap_or(0);
                (widest.max(raw_display_width(GO_TO_DEFINITION)), true)
            }
            PeekContent::Missing { label, .. } => {
                (raw_display_width(&missing_message(label)), false)
            }
        };
        let content_width = content_width.max(raw_display_width(&self.content.heading()));
        let inner_width = (content_width.min(inner_max as usize) as u16).max(1);
        let inner_rows = PEEK_MAX_ROWS.min(room_rows.saturating_sub(PEEK_BORDERS));
        // The heading row above the body, when there is room for it.
        let heading = inner_rows >= 3;
        // The definition's rows: capped so the heading and the action row
        // fit around it.
        let body_rows = if action {
            inner_rows.saturating_sub(1 + u16::from(heading)).max(1)
        } else {
            1
        };
        PeekSize {
            cols: inner_width + PEEK_BORDERS,
            inner_rows,
            heading,
            body_rows,
            action,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::toolkit::scan::LinkSpanKind;

    fn revision(n: u64) -> NonZeroU64 {
        NonZeroU64::new(n).unwrap()
    }

    fn editor_origin() -> PeekOrigin {
        PeekOrigin::Editor {
            marker: (0, 2),
            revision: revision(3),
            caret: (0, 3),
        }
    }

    fn definition(text: &str) -> PeekContent {
        PeekContent::Definition {
            label: "w".into(),
            number: Some(1),
            text: text.into(),
            line: 2,
            col: 6,
        }
    }

    fn rules(text: &str) -> PeekRules {
        PeekRules::new(definition(text), editor_origin())
    }

    fn key(k: PeekKey) -> PeekOutcome {
        rules("Woz").input(PeekInput::Key(k))
    }

    fn press(hit: PeekHit) -> PeekOutcome {
        rules("Woz").input(PeekInput::Press(hit))
    }

    #[test]
    fn esc_closes_and_spends_the_key() {
        assert_eq!(key(PeekKey::Esc), PeekOutcome::Close);
    }

    #[test]
    fn page_keys_scroll() {
        assert_eq!(key(PeekKey::PageDown), PeekOutcome::Page { down: true });
        assert_eq!(key(PeekKey::PageUp), PeekOutcome::Page { down: false });
    }

    #[test]
    fn the_follow_shortcut_jumps() {
        assert_eq!(key(PeekKey::Follow), PeekOutcome::Jump);
    }

    #[test]
    fn any_other_key_closes_and_passes() {
        assert_eq!(key(PeekKey::Other), PeekOutcome::CloseAndPass);
    }

    #[test]
    fn a_press_outside_closes_and_passes() {
        assert_eq!(press(PeekHit::Outside), PeekOutcome::CloseAndPass);
    }

    #[test]
    fn a_press_on_the_action_row_jumps_and_on_a_link_follows() {
        assert_eq!(press(PeekHit::GoToDefinition), PeekOutcome::Jump);
        let link = FollowTarget::Link {
            target: "other".into(),
            kind: LinkSpanKind::WikiLink,
        };
        assert_eq!(
            press(PeekHit::Link(link.clone())),
            PeekOutcome::Follow(link)
        );
    }

    #[test]
    fn a_press_in_the_body_is_consumed() {
        assert_eq!(press(PeekHit::Body), PeekOutcome::Consume);
    }

    #[test]
    fn a_wheel_over_the_peek_scrolls_it_and_elsewhere_closes() {
        // D5: the desktop rule, in both apps.
        let peek = rules("Woz");
        assert_eq!(
            peek.input(PeekInput::Wheel { over_peek: true }),
            PeekOutcome::ScrollBody
        );
        assert_eq!(
            peek.input(PeekInput::Wheel { over_peek: false }),
            PeekOutcome::CloseAndPass
        );
    }

    #[test]
    fn an_editor_peek_goes_stale_on_an_edit_or_a_caret_move() {
        // D1: the revision changed or the caret moved since the open.
        let peek = rules("Woz");
        let now = |rev: u64, caret: (usize, usize)| PeekNow::Editor {
            revision: revision(rev),
            caret,
        };
        assert!(peek.is_fresh(&now(3, (0, 3))));
        assert!(!peek.is_fresh(&now(4, (0, 3))), "an edit");
        assert!(!peek.is_fresh(&now(3, (0, 4))), "a caret move");
        assert!(!peek.is_fresh(&PeekNow::Facet { plan: 3 }), "another host");
    }

    #[test]
    fn a_facet_peek_goes_stale_on_a_new_plan() {
        let peek = PeekRules::new(definition("Woz"), PeekOrigin::Facet { plan: 7 });
        assert!(peek.is_fresh(&PeekNow::Facet { plan: 7 }));
        assert!(!peek.is_fresh(&PeekNow::Facet { plan: 8 }));
        assert!(!peek.is_fresh(&PeekNow::Editor {
            revision: revision(7),
            caret: (0, 0),
        }));
    }

    #[test]
    fn the_size_fits_the_content_up_to_sixty_cells() {
        // D3: the action row is the widest text of a short definition.
        assert_eq!(
            rules("Woz").size(80, 40).cols as usize,
            raw_display_width(GO_TO_DEFINITION) + 2
        );
        let long = "x".repeat(100);
        assert_eq!(rules(&long).size(80, 40).cols, PEEK_MAX_COLS);
        assert_eq!(rules(&long).size(30, 40).cols, 30, "at most the room");
    }

    #[test]
    fn the_size_keeps_ten_rows_with_the_heading_and_the_action_row() {
        assert_eq!(
            rules("Woz").size(80, 40),
            PeekSize {
                cols: raw_display_width(GO_TO_DEFINITION) as u16 + 2,
                inner_rows: 10,
                heading: true,
                body_rows: 8,
                action: true,
            }
        );
    }

    #[test]
    fn the_largest_size_keeps_the_definition_at_eight_rows() {
        // The desktop room counts the border rows it does not draw (D2).
        let size = rules("Woz").largest_size();
        assert_eq!((size.inner_rows, size.body_rows), (PEEK_MAX_ROWS, 8));
    }

    #[test]
    fn a_short_room_drops_the_heading() {
        // Four rows of room: two inner rows, no room for the heading.
        let size = rules("Woz").size(80, 4);
        assert!(!size.heading);
        assert_eq!(size.body_rows, 1);
        assert!(rules("Woz").size(80, 5).heading, "three inner rows");
    }

    #[test]
    fn a_broken_marker_has_one_row_and_no_action() {
        let missing = PeekContent::Missing {
            label: "w".into(),
            number: None,
        };
        let size = PeekRules::new(missing, editor_origin()).size(80, 40);
        assert_eq!(size.body_rows, 1);
        assert!(!size.action);
        assert_eq!(
            size.cols as usize,
            raw_display_width(&missing_message("w")) + 2
        );
    }
}
