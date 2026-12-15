//! The **footnote follow**: what a follow on a footnote marker or definition
//! does, decided once for both apps. A follow on a marker opens the peek. A
//! follow on a definition jumps back to a marker. The trail remembers the
//! marker that the last jump to a definition came from, so the jump back
//! returns there (spec rule 22). Each app maps the outcome to its own
//! surfaces.

use kimun_core::toolkit::scan::{Footnotes, footnote_label_key};

use super::PeekContent;
use crate::logic::editor::claim::FollowTarget;

/// The marker a jump to a definition came from: the label key and the
/// marker start. Empty until the first such jump, and after a link follow.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FootnoteTrail(Option<(String, (usize, usize))>);

/// What a footnote follow asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FootnoteFollow {
    /// Open the peek with `content`, hung from the marker that starts at
    /// `marker`.
    Peek {
        content: PeekContent,
        marker: (usize, usize),
    },
    /// Go to `to`, a (row, col) of the note: a definition text start or a
    /// marker start.
    Jump { to: (usize, usize) },
    /// A footnote with nothing to do: a definition that no marker uses, or
    /// a broken marker's jump.
    Nothing,
    /// Not a footnote: a link or a label. The trail is forgotten, and the
    /// app follows the target as it does today.
    NotFootnote,
}

impl FootnoteTrail {
    /// The follow on `target`. `positions` gives the marker and definition
    /// places, `facts` gives what a peek shows. Both are the same model,
    /// except in an editor that shows part of a note with a source set.
    pub fn follow(
        &mut self,
        positions: &Footnotes,
        facts: &Footnotes,
        target: &FollowTarget,
    ) -> FootnoteFollow {
        match target {
            // A follow on another marker ends the trail (rule 22). A jump
            // to the definition from the peek sets it again, from this
            // marker.
            FollowTarget::FootnoteMarker {
                label, row, col, ..
            } => {
                self.forget();
                FootnoteFollow::Peek {
                    content: PeekContent::of(facts, label),
                    marker: (*row, *col),
                }
            }
            FollowTarget::FootnoteDefinition { label, .. } => self.jump_back(positions, label),
            FollowTarget::Link { .. } | FollowTarget::Label(_) => {
                self.forget();
                FootnoteFollow::NotFootnote
            }
        }
    }

    /// The jump to the definition of `label`, from the marker at `from`:
    /// the peek's "Go to definition", the follow shortcut in the peek, and
    /// the Link menu item.
    pub fn jump_to_definition(
        &mut self,
        positions: &Footnotes,
        label: &str,
        from: (usize, usize),
    ) -> FootnoteFollow {
        let Some(def) = positions.definition(label) else {
            return FootnoteFollow::Nothing;
        };
        self.0 = Some((footnote_label_key(label), from));
        FootnoteFollow::Jump { to: def.text_start }
    }

    /// The jump back from the definition of `label` to a marker: the one
    /// the trail holds while it is still a marker with that label, else the
    /// first marker with that label. `Nothing` when no marker uses it. A
    /// jump back keeps the remembered marker, so a second jump back from
    /// the same definition goes to the same marker.
    pub fn jump_back(&self, positions: &Footnotes, label: &str) -> FootnoteFollow {
        let key = footnote_label_key(label);
        let from_trail = self
            .0
            .as_ref()
            .filter(|(k, _)| *k == key)
            .and_then(|(_, (row, col))| positions.marker_at(*row, *col))
            .filter(|m| m.span.key == key);
        match from_trail.or_else(|| positions.first_marker(&key)) {
            Some(marker) => FootnoteFollow::Jump {
                to: (marker.line, marker.span.start),
            },
            None => FootnoteFollow::Nothing,
        }
    }

    /// Forget the marker of the last jump to a definition.
    pub fn forget(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::editor::footnote::note_footnotes;
    use kimun_core::toolkit::scan::LinkSpanKind;

    fn marker(label: &str, row: usize, col: usize, defined: bool) -> FollowTarget {
        FollowTarget::FootnoteMarker {
            label: label.to_string(),
            row,
            col,
            defined,
        }
    }

    fn definition(label: &str, row: usize) -> FollowTarget {
        FollowTarget::FootnoteDefinition {
            label: label.to_string(),
            row,
            col: 0,
        }
    }

    fn follow(trail: &mut FootnoteTrail, text: &str, target: &FollowTarget) -> FootnoteFollow {
        let model = note_footnotes(text);
        trail.follow(&model, &model, target)
    }

    const ONE: &str = "a [^w] b\n\n[^w]: Woz";
    const TWO: &str = "a [^w] b\n[^w] c\n\n[^w]: Woz";

    #[test]
    fn a_marker_gives_the_peek_at_its_start() {
        let mut trail = FootnoteTrail::default();
        let got = follow(&mut trail, ONE, &marker("w", 0, 2, true));
        let FootnoteFollow::Peek { content, marker } = got else {
            panic!("{got:?}");
        };
        assert_eq!(marker, (0, 2));
        assert!(
            matches!(&content, PeekContent::Definition { text, .. } if text == "Woz"),
            "{content:?}"
        );
        assert_eq!(trail, FootnoteTrail::default());
    }

    #[test]
    fn a_broken_marker_gives_the_missing_peek() {
        let mut trail = FootnoteTrail::default();
        let got = follow(&mut trail, "a [^w] b", &marker("w", 0, 2, false));
        assert!(
            matches!(
                got,
                FootnoteFollow::Peek {
                    content: PeekContent::Missing { .. },
                    marker: (0, 2)
                }
            ),
            "{got:?}"
        );
    }

    #[test]
    fn a_jump_to_the_definition_sets_the_trail() {
        let model = note_footnotes(ONE);
        let mut trail = FootnoteTrail::default();
        assert_eq!(
            trail.jump_to_definition(&model, "w", (0, 2)),
            FootnoteFollow::Jump { to: (2, 6) }
        );
        assert_eq!(
            trail.follow(&model, &model, &definition("w", 2)),
            FootnoteFollow::Jump { to: (0, 2) }
        );
    }

    #[test]
    fn a_jump_back_goes_to_the_marker_of_the_trail() {
        let model = note_footnotes(TWO);
        let mut trail = FootnoteTrail::default();
        trail.jump_to_definition(&model, "w", (1, 0));
        assert_eq!(
            trail.follow(&model, &model, &definition("w", 3)),
            FootnoteFollow::Jump { to: (1, 0) }
        );
    }

    #[test]
    fn a_jump_back_without_a_trail_goes_to_the_first_marker() {
        let mut trail = FootnoteTrail::default();
        assert_eq!(
            follow(&mut trail, TWO, &definition("w", 3)),
            FootnoteFollow::Jump { to: (0, 2) }
        );
    }

    #[test]
    fn a_gone_trail_marker_falls_back_to_the_first_marker() {
        let mut trail = FootnoteTrail::default();
        trail.jump_to_definition(&note_footnotes(TWO), "w", (1, 0));
        // The second marker is gone from the rebuilt model.
        let rebuilt = "a [^w] b\nx c\n\n[^w]: Woz";
        assert_eq!(
            follow(&mut trail, rebuilt, &definition("w", 3)),
            FootnoteFollow::Jump { to: (0, 2) }
        );
    }

    #[test]
    fn an_unused_definition_does_nothing() {
        let mut trail = FootnoteTrail::default();
        assert_eq!(
            follow(&mut trail, "[^w]: Woz", &definition("w", 0)),
            FootnoteFollow::Nothing
        );
    }

    #[test]
    fn a_jump_to_a_missing_definition_does_nothing_and_keeps_the_trail() {
        let model = note_footnotes(TWO);
        let mut trail = FootnoteTrail::default();
        trail.jump_to_definition(&model, "w", (1, 0));
        let kept = trail.clone();
        assert_eq!(
            trail.jump_to_definition(&model, "x", (0, 0)),
            FootnoteFollow::Nothing
        );
        assert_eq!(trail, kept);
    }

    #[test]
    fn a_marker_follow_forgets_the_trail() {
        // Rule 22: the trail lasts until the next follow in the group. The
        // jump back keeps it, a peek on another marker ends it.
        let three = "a [^w] b\n[^w] c\n[^w] d\n\n[^w]: Woz";
        let model = note_footnotes(three);
        let mut trail = FootnoteTrail::default();
        trail.jump_to_definition(&model, "w", (1, 0));
        assert_eq!(
            trail.follow(&model, &model, &definition("w", 4)),
            FootnoteFollow::Jump { to: (1, 0) }
        );
        let peek = trail.follow(&model, &model, &marker("w", 2, 0, true));
        assert!(matches!(peek, FootnoteFollow::Peek { .. }), "{peek:?}");
        assert_eq!(
            trail.follow(&model, &model, &definition("w", 4)),
            FootnoteFollow::Jump { to: (0, 2) }
        );
    }

    #[test]
    fn a_link_follow_forgets_the_trail() {
        let model = note_footnotes(TWO);
        let mut trail = FootnoteTrail::default();
        trail.jump_to_definition(&model, "w", (1, 0));
        let link = FollowTarget::Link {
            target: "other".to_string(),
            kind: LinkSpanKind::WikiLink,
        };
        assert_eq!(
            trail.follow(&model, &model, &link),
            FootnoteFollow::NotFootnote
        );
        assert_eq!(
            trail.follow(&model, &model, &FollowTarget::Label("tag".to_string())),
            FootnoteFollow::NotFootnote
        );
        assert_eq!(
            trail.follow(&model, &model, &definition("w", 3)),
            FootnoteFollow::Jump { to: (0, 2) }
        );
    }

    #[test]
    fn the_peek_reads_the_facts_and_the_jump_reads_the_positions() {
        // An editor that shows part of a note: its own text has the marker
        // but not the definition, and the whole note has both.
        let positions = note_footnotes("a [^w] b");
        let facts = note_footnotes(ONE);
        let mut trail = FootnoteTrail::default();
        let got = trail.follow(&positions, &facts, &marker("w", 0, 2, true));
        assert!(
            matches!(&got, FootnoteFollow::Peek { content: PeekContent::Definition { text, .. }, .. } if text == "Woz"),
            "{got:?}"
        );
        assert_eq!(
            trail.jump_to_definition(&positions, "w", (0, 2)),
            FootnoteFollow::Nothing
        );
    }

    #[test]
    fn the_label_matches_without_case() {
        let model = note_footnotes("a [^W] b\n\n[^w]: Woz");
        let mut trail = FootnoteTrail::default();
        assert_eq!(
            trail.jump_to_definition(&model, "W", (0, 2)),
            FootnoteFollow::Jump { to: (2, 6) }
        );
        assert_eq!(
            trail.follow(&model, &model, &definition("w", 2)),
            FootnoteFollow::Jump { to: (0, 2) }
        );
    }
}
