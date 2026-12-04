//! What the in-app agent answers as the Ask views show it: the agent's
//! sources become source rows, and its token usage becomes the line under
//! the answer. Proposals need no conversion, the views hold them as they are.

use crate::agent::llm::Usage;
use crate::agent::sources::AgentSource;

use super::AskSource;

/// One source row of the answer: the passage the model saw as `[n]`. The
/// heading is the section path, or the note title for a whole note or a
/// search hit (the note name when it has no title, so a row never has an empty
/// heading).
pub fn ask_source(s: AgentSource) -> AskSource {
    let heading = match s.section {
        Some(section) if !section.trim().is_empty() => section,
        _ if !s.title.trim().is_empty() => s.title,
        _ => s.path.get_clean_name(),
    };
    AskSource {
        path: s.path,
        heading,
        text: s.excerpt,
        ordinal: s.n,
        role: None,
        review: false,
    }
}

/// The usage line under an agent answer: `<input> in · <output> out tokens`.
/// The input counts the cached part too.
pub fn usage_line(usage: &Usage) -> String {
    format!(
        "{} in · {} out tokens",
        usage.input + usage.cached_input,
        usage.output
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::nfs::VaultPath;

    #[test]
    fn an_agent_source_becomes_a_row_with_its_number() {
        let row = ask_source(AgentSource {
            n: 3,
            path: VaultPath::new("/notes/a.md"),
            title: "A".into(),
            section: Some("Intro › Part".into()),
            excerpt: "text".into(),
        });
        assert_eq!(row.ordinal, 3);
        assert_eq!(row.heading, "Intro › Part");
        assert_eq!(row.match_heading(), "Part");
        assert_eq!(row.text, "text");
        assert!(!row.is_review());
        let whole = ask_source(AgentSource {
            n: 1,
            path: VaultPath::new("/notes/b.md"),
            title: "B".into(),
            section: None,
            excerpt: "x".into(),
        });
        assert_eq!(whole.heading, "B");
        let untitled = ask_source(AgentSource {
            n: 2,
            path: VaultPath::new("/notes/plain.md"),
            title: String::new(),
            section: None,
            excerpt: String::new(),
        });
        assert_eq!(untitled.heading, "plain");
        assert!(!untitled.is_review());
    }

    #[test]
    fn the_usage_line_counts_cached_input() {
        let usage = Usage {
            input: 1000,
            cached_input: 200,
            output: 50,
        };
        assert_eq!(usage_line(&usage), "1200 in · 50 out tokens");
    }
}
