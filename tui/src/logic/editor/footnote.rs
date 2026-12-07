//! The **footnote peek**'s content, sizes and copy, shared by both apps (see
//! `CONTEXT.md`, **Footnote peek**). Each app draws its own peek from these.

use kimun_core::note::scan::Footnotes;

/// The widest a peek gets, in terminal columns, border included. The desktop
/// app takes the same number of editor cells.
pub const PEEK_MAX_COLS: u16 = 60;

/// The most inner rows a peek shows, the "Go to definition" row included. A
/// longer definition scrolls inside the peek.
pub const PEEK_MAX_ROWS: u16 = 10;

/// The peek's action row.
pub const GO_TO_DEFINITION: &str = "Go to definition";

/// What a peek on a broken marker says, with the label as written.
pub fn missing_message(label: &str) -> String {
    format!("No definition for `[^{label}]`")
}

/// What a peek shows for one marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeekContent {
    /// The marker has a definition. `line` and `col` give where the
    /// definition text starts in the note, the target of the jump.
    Definition {
        label: String,
        text: String,
        line: usize,
        col: usize,
    },
    /// The marker is broken: the note has no definition for it.
    Missing { label: String },
}

impl PeekContent {
    /// The peek for the marker labelled `label` (as written) in `note_text`.
    /// The definition comes from the whole note.
    pub fn for_label(note_text: &str, label: &str) -> Self {
        Self::of(&Footnotes::of(note_text), label)
    }

    /// The peek for the marker labelled `label` (as written), from a note's
    /// footnote model already read.
    pub fn of(footnotes: &Footnotes, label: &str) -> Self {
        match footnotes.definition(label) {
            Some(def) => Self::Definition {
                label: label.to_string(),
                text: def.text.clone(),
                line: def.text_start.0,
                col: def.text_start.1,
            },
            None => Self::Missing {
                label: label.to_string(),
            },
        }
    }

    /// The marker's label as written.
    pub fn label(&self) -> &str {
        match self {
            Self::Definition { label, .. } | Self::Missing { label } => label,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peek_content_for_a_broken_label_is_missing() {
        assert_eq!(missing_message("x"), "No definition for `[^x]`");
        assert_eq!(
            PeekContent::for_label("a [^x] b", "x"),
            PeekContent::Missing { label: "x".into() }
        );
    }

    #[test]
    fn peek_content_holds_the_whole_definition_text() {
        let text = "a [^Woz] b\n\n[^woz]: Wozniak\n    and more\n\n    last";
        let peek = PeekContent::for_label(text, "Woz");
        assert_eq!(
            peek,
            PeekContent::Definition {
                label: "Woz".into(),
                text: "Wozniak\nand more\n\nlast".into(),
                line: 2,
                col: 8,
            }
        );
        assert_eq!(peek.label(), "Woz");
    }
}
