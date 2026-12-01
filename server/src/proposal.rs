//! A note action the model proposes during an agentic ask. The server never
//! runs it: the proposals travel to the frontend, which asks the user and
//! applies them through core.

use serde::{Deserialize, Serialize};

use crate::tools::path_key;

/// Most proposals one answer carries. The rest are dropped.
pub const MAX_PROPOSALS: usize = 15;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Proposal {
    CreateNote {
        path: String,
        text: String,
    },
    AppendNote {
        path: String,
        text: String,
    },
    RenameNote {
        from: String,
        to: String,
    },
    SetProperty {
        path: String,
        key: String,
        value: String,
    },
    RemoveProperty {
        path: String,
        key: String,
    },
    /// Replaces `old` with `new` once in a page.
    ReviseNote {
        path: String,
        old: String,
        #[serde(default)]
        new: String,
    },
    /// Stamps every source in the sources folder that has no content hash
    /// yet.
    StampSources,
    /// Adds one item to a list property; the list is not replaced.
    AddToList {
        path: String,
        key: String,
        item: String,
    },
    /// Splits the wiki into groups: each folder gets its pages and a summary,
    /// and the optional parent gets a group page.
    Regroup {
        folders: Vec<RegroupFolderWire>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<RegroupParentWire>,
    },
}

/// One folder of a regroup: its summary and the pages that move into it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RegroupFolderWire {
    pub folder: String,
    pub summary: String,
    pub pages: Vec<String>,
}

/// The group page of the folder that holds the new folders.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RegroupParentWire {
    pub group_page: String,
    pub summary: String,
}

impl Proposal {
    /// The `kind` names, in the order the tool schema offers them. A test
    /// checks that serde knows each one.
    pub const KINDS: [&'static str; 9] = [
        "create_note",
        "append_note",
        "rename_note",
        "set_property",
        "remove_property",
        "revise_note",
        "stamp_sources",
        "add_to_list",
        "regroup",
    ];

    /// Every note path the action touches.
    fn paths(&self) -> Vec<&str> {
        match self {
            Proposal::CreateNote { path, .. }
            | Proposal::AppendNote { path, .. }
            | Proposal::SetProperty { path, .. }
            | Proposal::RemoveProperty { path, .. }
            | Proposal::ReviseNote { path, .. }
            | Proposal::AddToList { path, .. } => vec![path],
            Proposal::StampSources => vec![],
            Proposal::RenameNote { from, to } => vec![from, to],
            Proposal::Regroup { folders, parent } => {
                let mut all: Vec<&str> = Vec::new();
                for f in folders {
                    all.push(&f.folder);
                    all.extend(f.pages.iter().map(String::as_str));
                }
                if let Some(p) = parent {
                    all.push(&p.group_page);
                }
                all
            }
        }
    }
}

/// True when `path` is inside `folder` (compared in normalized lowercase form).
fn inside(path: &str, folder: &str) -> bool {
    let folder = path_key(folder);
    let folder = folder.trim_end_matches('/');
    if folder.is_empty() {
        return false;
    }
    path_key(path)
        .strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

impl Proposal {
    /// Where the action sorts in a stretch: creates first, revises last. A
    /// revise comes last because a failed revise stops the group. A rename or a regroup is
    /// a barrier and never sorts, so its rank is not used.
    fn rank(&self) -> u8 {
        match self {
            Proposal::CreateNote { .. } => 0,
            Proposal::AppendNote { .. }
            | Proposal::AddToList { .. }
            | Proposal::SetProperty { .. }
            | Proposal::RemoveProperty { .. }
            | Proposal::StampSources => 1,
            Proposal::ReviseNote { .. } => 2,
            Proposal::RenameNote { .. } | Proposal::Regroup { .. } => 1,
        }
    }

    /// A barrier keeps its place and nothing sorts across it: it changes
    /// which path the later actions mean.
    fn is_barrier(&self) -> bool {
        matches!(self, Proposal::RenameNote { .. } | Proposal::Regroup { .. })
    }
}

/// Sorts the actions by kind (create, then append, add, set, remove and stamp,
/// then revise), keeping the model's order inside one rank. A rename or a regroup
/// keeps its place and nothing moves across it, because it changes which path the
/// later actions mean: each stretch between two barriers is sorted on its own.
fn by_kind(proposals: Vec<Proposal>) -> Vec<Proposal> {
    let mut sorted: Vec<Proposal> = Vec::with_capacity(proposals.len());
    let mut stretch: Vec<Proposal> = Vec::new();
    for p in proposals {
        if p.is_barrier() {
            stretch.sort_by_key(Proposal::rank);
            sorted.append(&mut stretch);
            sorted.push(p);
        } else {
            stretch.push(p);
        }
    }
    stretch.sort_by_key(Proposal::rank);
    sorted.append(&mut stretch);
    sorted
}

/// Sorts the actions by kind (`by_kind`), drops the proposals that touch the
/// sources folder, then keeps at most [`MAX_PROPOSALS`], in order, so the cap
/// cuts the revises first. Returns the kept list and how many were dropped.
pub fn filter(proposals: Vec<Proposal>, sources_folder: Option<&str>) -> (Vec<Proposal>, usize) {
    let total = proposals.len();
    let kept: Vec<Proposal> = by_kind(proposals)
        .into_iter()
        .filter(|p| match sources_folder {
            Some(folder) => !p.paths().into_iter().any(|path| inside(path, folder)),
            None => true,
        })
        .take(MAX_PROPOSALS)
        .collect();
    let dropped = total - kept.len();
    (kept, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create(path: &str) -> Proposal {
        Proposal::CreateNote {
            path: path.into(),
            text: "t".into(),
        }
    }

    /// The wire form of every kind. The TUI test
    /// `the_shared_fixture_parses_every_kind` (tui/src/server_client/dto.rs)
    /// reads the same file, so a field renamed on one side only fails a test.
    const FIXTURE: &str = include_str!("proposal_fixture.json");

    #[test]
    fn the_shared_fixture_holds_every_kind_in_the_wire_form() {
        let parsed: Vec<Proposal> = serde_json::from_str(FIXTURE).unwrap();
        let mut kinds = [false; 9];
        for p in &parsed {
            let n = match p {
                Proposal::CreateNote { .. } => 0,
                Proposal::AppendNote { .. } => 1,
                Proposal::RenameNote { .. } => 2,
                Proposal::SetProperty { .. } => 3,
                Proposal::RemoveProperty { .. } => 4,
                Proposal::ReviseNote { .. } => 5,
                Proposal::StampSources => 6,
                Proposal::AddToList { .. } => 7,
                Proposal::Regroup { .. } => 8,
            };
            kinds[n] = true;
        }
        assert_eq!(kinds, [true; 9], "the fixture holds every kind");
        // What the server sends is exactly the fixture, field names included.
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), fixture);
    }

    fn append(path: &str) -> Proposal {
        Proposal::AppendNote {
            path: path.into(),
            text: "t".into(),
        }
    }

    fn set(path: &str) -> Proposal {
        Proposal::SetProperty {
            path: path.into(),
            key: "k".into(),
            value: "v".into(),
        }
    }

    #[test]
    fn a_create_moves_before_an_earlier_append_to_the_same_note() {
        // The model's first create call can be rejected, so its retry arrives
        // after the append. The append would fail on a note that does not exist.
        let (kept, dropped) = filter(vec![append("test.md"), create("test.md")], None);
        assert_eq!(kept, vec![create("test.md"), append("test.md")]);
        assert_eq!(dropped, 0);
    }

    #[test]
    fn a_create_moves_before_the_first_earlier_action_on_its_note() {
        let (kept, _) = filter(vec![set("a.md"), append("a.md"), create("a.md")], None);
        assert_eq!(kept, vec![create("a.md"), set("a.md"), append("a.md")]);
    }

    #[test]
    fn the_match_ignores_case_a_leading_slash_and_the_extension() {
        let (kept, _) = filter(vec![append("/Notes/A.md"), create("notes/a")], None);
        assert_eq!(kept, vec![create("notes/a"), append("/Notes/A.md")]);
    }

    #[test]
    fn a_create_moves_before_actions_on_other_notes() {
        let (kept, _) = filter(vec![append("b.md"), create("a.md"), append("a.md")], None);
        assert_eq!(kept, vec![create("a.md"), append("b.md"), append("a.md")]);
    }

    #[test]
    fn a_create_stays_after_a_rename_from_the_same_path() {
        // Rename away, then create a new note at the old path: a valid order.
        let rename = Proposal::RenameNote {
            from: "a.md".into(),
            to: "b.md".into(),
        };
        let (kept, _) = filter(vec![rename.clone(), create("a.md")], None);
        assert_eq!(kept, vec![rename, create("a.md")]);
    }

    #[test]
    fn the_order_is_fixed_before_the_cap_cuts_the_list() {
        let mut list: Vec<Proposal> = (0..MAX_PROPOSALS).map(|_| append("x.md")).collect();
        list.push(create("x.md"));
        let (kept, dropped) = filter(list, None);
        assert_eq!(kept.len(), MAX_PROPOSALS);
        assert_eq!(kept[0], create("x.md"), "the create survives the cap");
        assert_eq!(dropped, 1);
        // A revise sorts last, so the cap cuts it and keeps the safe actions.
        let mut list = vec![revise("x.md")];
        list.extend((0..MAX_PROPOSALS).map(|_| append("x.md")));
        let (kept, dropped) = filter(list, None);
        assert_eq!(kept.len(), MAX_PROPOSALS);
        assert!(!kept.contains(&revise("x.md")), "the revise is cut");
        assert_eq!(dropped, 1);
    }

    #[test]
    fn filter_drops_a_path_inside_the_sources_folder() {
        let inside_all = vec![
            create("Sources/a.md"),
            Proposal::AppendNote {
                path: "/sources/b.md".into(),
                text: "t".into(),
            },
            Proposal::RenameNote {
                from: "sources/c.md".into(),
                to: "wiki/c.md".into(),
            },
            Proposal::RenameNote {
                from: "wiki/d.md".into(),
                to: "sources/d.md".into(),
            },
            Proposal::SetProperty {
                path: "sources/e.md".into(),
                key: "k".into(),
                value: "v".into(),
            },
            Proposal::RemoveProperty {
                path: "sources/f.md".into(),
                key: "k".into(),
            },
        ];
        for p in inside_all {
            let (kept, dropped) = filter(vec![p.clone()], Some("sources/"));
            assert!(kept.is_empty(), "{p:?}");
            assert_eq!(dropped, 1, "{p:?}");
        }
    }

    #[test]
    fn filter_keeps_a_sibling_folder_and_no_folder() {
        let p = vec![create("sources-old/a.md"), create("sources.md")];
        let (kept, dropped) = filter(p.clone(), Some("sources"));
        assert_eq!((kept.len(), dropped), (2, 0));
        let (kept, dropped) = filter(vec![create("sources/a.md")], None);
        assert_eq!((kept.len(), dropped), (1, 0));
    }

    #[test]
    fn filter_keeps_at_most_fifteen() {
        let p: Vec<Proposal> = (0..20).map(|i| create(&format!("n{i}.md"))).collect();
        let (kept, dropped) = filter(p, None);
        assert_eq!((kept.len(), dropped), (15, 5));
    }

    #[test]
    fn filter_keeps_the_order() {
        let p = vec![
            create("c.md"),
            create("sources/x.md"),
            create("a.md"),
            create("b.md"),
        ];
        let (kept, dropped) = filter(p, Some("sources"));
        assert_eq!(dropped, 1);
        assert_eq!(kept, vec![create("c.md"), create("a.md"), create("b.md")]);
    }

    fn revise(path: &str) -> Proposal {
        Proposal::ReviseNote {
            path: path.into(),
            old: "a".into(),
            new: "b".into(),
        }
    }

    #[test]
    fn filter_drops_a_revise_inside_the_sources_folder() {
        let (kept, dropped) = filter(vec![revise("sources/a.md")], Some("sources/"));
        assert!(kept.is_empty());
        assert_eq!(dropped, 1);
    }

    #[test]
    fn a_create_moves_before_an_earlier_revise_of_the_same_page() {
        let (kept, _) = filter(vec![revise("a.md"), create("a.md")], None);
        assert_eq!(kept, vec![create("a.md"), revise("a.md")]);
    }

    fn add_to_list(path: &str) -> Proposal {
        Proposal::AddToList {
            path: path.into(),
            key: "sources".into(),
            item: "[[a]]".into(),
        }
    }

    #[test]
    fn a_create_moves_before_an_earlier_add_to_list_of_the_same_page() {
        let (kept, _) = filter(vec![add_to_list("a.md"), create("a.md")], None);
        assert_eq!(kept, vec![create("a.md"), add_to_list("a.md")]);
    }

    #[test]
    fn filter_drops_an_add_to_list_inside_the_sources_folder() {
        let (kept, dropped) = filter(vec![add_to_list("sources/a.md")], Some("sources/"));
        assert!(kept.is_empty());
        assert_eq!(dropped, 1);
    }

    #[test]
    fn stamp_sources_has_no_paths_so_the_sources_filter_keeps_it() {
        let (kept, dropped) = filter(vec![Proposal::StampSources], Some("sources/"));
        assert_eq!(kept, vec![Proposal::StampSources]);
        assert_eq!(dropped, 0);
    }

    #[test]
    fn a_revise_moves_behind_an_append_an_add_and_a_set() {
        let (kept, _) = filter(
            vec![
                revise("a.md"),
                append("b.md"),
                revise("c.md"),
                add_to_list("d.md"),
                set("e.md"),
            ],
            None,
        );
        assert_eq!(
            kept,
            vec![
                append("b.md"),
                add_to_list("d.md"),
                set("e.md"),
                revise("a.md"),
                revise("c.md"),
            ]
        );
    }

    #[test]
    fn actions_of_the_same_rank_keep_their_order() {
        let (kept, _) = filter(
            vec![
                set("c.md"),
                append("a.md"),
                add_to_list("b.md"),
                set("a.md"),
            ],
            None,
        );
        assert_eq!(
            kept,
            vec![
                set("c.md"),
                append("a.md"),
                add_to_list("b.md"),
                set("a.md")
            ]
        );
    }

    #[test]
    fn nothing_moves_across_a_rename() {
        let rename = Proposal::RenameNote {
            from: "a.md".into(),
            to: "b.md".into(),
        };
        let (kept, _) = filter(
            vec![
                revise("x.md"),
                create("y.md"),
                rename.clone(),
                revise("p.md"),
                create("q.md"),
            ],
            None,
        );
        assert_eq!(
            kept,
            vec![
                create("y.md"),
                revise("x.md"),
                rename,
                create("q.md"),
                revise("p.md"),
            ]
        );
    }

    #[test]
    fn stamp_sources_sorts_with_the_middle_rank() {
        let (kept, _) = filter(
            vec![revise("a.md"), Proposal::StampSources, create("b.md")],
            None,
        );
        assert_eq!(
            kept,
            vec![create("b.md"), Proposal::StampSources, revise("a.md")]
        );
    }

    fn regroup(folder: &str, pages: &[&str], group_page: Option<&str>) -> Proposal {
        Proposal::Regroup {
            folders: vec![RegroupFolderWire {
                folder: folder.into(),
                summary: "s".into(),
                pages: pages.iter().map(|p| p.to_string()).collect(),
            }],
            parent: group_page.map(|g| RegroupParentWire {
                group_page: g.into(),
                summary: "s".into(),
            }),
        }
    }

    #[test]
    fn a_regroup_counts_as_one_item() {
        let mut list: Vec<Proposal> = (0..14).map(|i| create(&format!("n{i}.md"))).collect();
        list.push(regroup(
            "wiki/a",
            &["wiki/x.md", "wiki/y.md"],
            Some("wiki/a.md"),
        ));
        let (kept, dropped) = filter(list, None);
        assert_eq!((kept.len(), dropped), (15, 0));
    }

    #[test]
    fn a_regroup_into_the_sources_folder_is_dropped() {
        for p in [
            regroup("sources/a", &["wiki/x.md"], None),
            regroup("wiki/a", &["sources/x.md"], None),
            regroup("wiki/a", &["wiki/x.md"], Some("sources/a.md")),
        ] {
            let (kept, dropped) = filter(vec![p.clone()], Some("sources"));
            assert!(kept.is_empty(), "{p:?}");
            assert_eq!(dropped, 1);
        }
        let (kept, _) = filter(
            vec![regroup("wiki/a", &["wiki/x.md"], None)],
            Some("sources"),
        );
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn a_regroup_is_a_barrier_like_a_rename() {
        let r = regroup("wiki/a", &["wiki/x.md"], None);
        let (kept, _) = filter(
            vec![revise("a.md"), r.clone(), create("b.md"), append("c.md")],
            None,
        );
        assert_eq!(
            kept,
            vec![revise("a.md"), r, create("b.md"), append("c.md")]
        );
    }
}
