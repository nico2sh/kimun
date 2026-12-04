//! What the in-app agent answers (sources, proposals, usage) as the Ask
//! views show it. The agent types are kept apart from the views' types so
//! the agent module stays extractable.

use crate::agent::llm::Usage;
use crate::agent::proposal::{self, Proposal};
use crate::agent::sources::AgentSource;
use crate::ask::proposed_action::{ProposedAction, RegroupFolderWire, RegroupParentWire};

use super::AskSource;
use super::actions::CardProposal;

/// One source row of the answer: the passage the model saw as `[n]`. The
/// heading is the section path, or the note title for a whole note or a
/// search hit (the note name when it has no title: an empty heading would
/// read as a lint review row). The agent ranks no passage by similarity, so
/// the score is 0 and the views show none.
pub fn ask_source(s: AgentSource) -> AskSource {
    let heading = match s.section {
        Some(section) if !section.trim().is_empty() => section,
        _ if !s.title.trim().is_empty() => s.title,
        _ => s.path.get_clean_name(),
    };
    AskSource {
        path: s.path,
        heading,
        date: None,
        score: 0.0,
        text: s.excerpt,
        ordinal: s.n,
        role: None,
    }
}

/// A proposal of the agent as the action cards read it. Most kinds go into a
/// [`ProposedAction`], with the regroup `description` in its `summary`
/// field. A cite and a log entry have card kinds of their own.
pub fn proposed_action(p: Proposal) -> CardProposal {
    let wire = match p {
        Proposal::CreateNote { path, text } => ProposedAction::CreateNote { path, text },
        Proposal::AppendNote { path, text } => ProposedAction::AppendNote { path, text },
        Proposal::RenameNote { from, to } => ProposedAction::RenameNote { from, to },
        Proposal::SetProperty { path, key, value } => {
            ProposedAction::SetProperty { path, key, value }
        }
        Proposal::RemoveProperty { path, key } => ProposedAction::RemoveProperty { path, key },
        Proposal::ReviseNote { path, old, new } => ProposedAction::ReviseNote { path, old, new },
        Proposal::StampSources => ProposedAction::StampSources,
        Proposal::AddToList { path, key, item } => ProposedAction::AddToList { path, key, item },
        Proposal::Regroup { folders, parent } => ProposedAction::Regroup {
            folders: folders
                .into_iter()
                .map(|f: proposal::RegroupFolderWire| RegroupFolderWire {
                    folder: f.folder,
                    summary: f.description,
                    pages: f.pages,
                })
                .collect(),
            parent: parent.map(|p: proposal::RegroupParentWire| RegroupParentWire {
                group_page: p.group_page,
                summary: p.description,
            }),
        },
        Proposal::CiteSource { path, source } => {
            return CardProposal::CiteSource { path, source };
        }
        Proposal::AddLogEntry { text } => return CardProposal::AddLogEntry { text },
    };
    CardProposal::Wire(wire)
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
        assert!(!row.shows_score(), "the agent ranks by no similarity");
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
    fn every_shared_kind_maps_to_the_same_card_form() {
        let pairs = vec![
            (
                Proposal::CreateNote {
                    path: "n".into(),
                    text: "t".into(),
                },
                ProposedAction::CreateNote {
                    path: "n".into(),
                    text: "t".into(),
                },
            ),
            (
                Proposal::AppendNote {
                    path: "n".into(),
                    text: "t".into(),
                },
                ProposedAction::AppendNote {
                    path: "n".into(),
                    text: "t".into(),
                },
            ),
            (
                Proposal::RenameNote {
                    from: "a".into(),
                    to: "b".into(),
                },
                ProposedAction::RenameNote {
                    from: "a".into(),
                    to: "b".into(),
                },
            ),
            (
                Proposal::SetProperty {
                    path: "n".into(),
                    key: "k".into(),
                    value: "v".into(),
                },
                ProposedAction::SetProperty {
                    path: "n".into(),
                    key: "k".into(),
                    value: "v".into(),
                },
            ),
            (
                Proposal::RemoveProperty {
                    path: "n".into(),
                    key: "k".into(),
                },
                ProposedAction::RemoveProperty {
                    path: "n".into(),
                    key: "k".into(),
                },
            ),
            (
                Proposal::ReviseNote {
                    path: "n".into(),
                    old: "o".into(),
                    new: "w".into(),
                },
                ProposedAction::ReviseNote {
                    path: "n".into(),
                    old: "o".into(),
                    new: "w".into(),
                },
            ),
            (Proposal::StampSources, ProposedAction::StampSources),
            (
                Proposal::AddToList {
                    path: "n".into(),
                    key: "k".into(),
                    item: "i".into(),
                },
                ProposedAction::AddToList {
                    path: "n".into(),
                    key: "k".into(),
                    item: "i".into(),
                },
            ),
        ];
        for (p, expected) in pairs {
            assert_eq!(proposed_action(p), CardProposal::Wire(expected));
        }
    }

    #[test]
    fn a_regroup_description_becomes_the_card_summary() {
        let p = Proposal::Regroup {
            folders: vec![proposal::RegroupFolderWire {
                folder: "wiki/g".into(),
                description: "s".into(),
                pages: vec!["wiki/a".into()],
            }],
            parent: Some(proposal::RegroupParentWire {
                group_page: "wiki/index".into(),
                description: "p".into(),
            }),
        };
        assert_eq!(
            proposed_action(p),
            CardProposal::Wire(ProposedAction::Regroup {
                folders: vec![RegroupFolderWire {
                    folder: "wiki/g".into(),
                    summary: "s".into(),
                    pages: vec!["wiki/a".into()],
                }],
                parent: Some(RegroupParentWire {
                    group_page: "wiki/index".into(),
                    summary: "p".into(),
                }),
            })
        );
    }

    #[test]
    fn the_agent_only_kinds_map_to_their_card_proposals() {
        assert_eq!(
            proposed_action(Proposal::CiteSource {
                path: "wiki/a".into(),
                source: "wiki/sources/s".into(),
            }),
            CardProposal::CiteSource {
                path: "wiki/a".into(),
                source: "wiki/sources/s".into(),
            }
        );
        assert_eq!(
            proposed_action(Proposal::AddLogEntry { text: "t".into() }),
            CardProposal::AddLogEntry { text: "t".into() }
        );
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
