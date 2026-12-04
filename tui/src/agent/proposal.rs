//! A note action the model proposes during an agentic ask. The agent never
//! runs it: the proposals go to the Ask view, which asks the user and applies
//! them through core. The views read them as `crate::ask`'s
//! `ProposedAction`, where the regroup `description` is named `summary`;
//! `cite_source` and `add_log_entry` have card kinds of their own there.

use kimun_core::nfs::VaultPath;
use serde::{Deserialize, Serialize};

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
    /// Splits the wiki into groups: each folder gets its pages and a
    /// description, and the optional parent gets a group page.
    Regroup {
        folders: Vec<RegroupFolderWire>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<RegroupParentWire>,
    },
    /// Adds the source note `source` to the `sources` list of the wiki page
    /// `path`.
    CiteSource {
        path: String,
        source: String,
    },
    /// Adds one entry to the wiki log under today's heading.
    AddLogEntry {
        text: String,
    },
}

/// One folder of a regroup: its description and the pages that move into it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RegroupFolderWire {
    pub folder: String,
    pub description: String,
    pub pages: Vec<String>,
}

/// The group page of the folder that holds the new folders.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct RegroupParentWire {
    pub group_page: String,
    pub description: String,
}

impl Proposal {
    /// The `kind` names, in the order the tool schema offers them. A test
    /// checks that serde knows each one.
    pub const KINDS: [&'static str; 11] = [
        "create_note",
        "append_note",
        "rename_note",
        "set_property",
        "remove_property",
        "revise_note",
        "stamp_sources",
        "add_to_list",
        "regroup",
        "cite_source",
        "add_log_entry",
    ];

    /// Every note path the action changes. A cite changes only its page: the
    /// source it names lives in the sources folder. A log entry names no
    /// path.
    fn paths(&self) -> Vec<&str> {
        match self {
            Proposal::CiteSource { path, .. } => vec![path],
            Proposal::AddLogEntry { .. } => vec![],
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

/// True when `path` is inside `folder`. Both are vault paths, flattened
/// (`.` and `..` resolved) and then compared by component, ignoring case and
/// a leading separator. An empty folder holds nothing.
fn inside(path: &str, folder: &str) -> bool {
    let folder = VaultPath::new(folder.trim()).flatten();
    if folder.is_root_or_empty() {
        return false;
    }
    folder.is_ancestor_of(&VaultPath::new(path.trim()).flatten())
}

impl Proposal {
    /// Where the action sorts in a stretch: creates first, then revises, then
    /// log entries. A revise comes late because a failed revise stops the
    /// group. A log entry comes last, so the log records only work that ran.
    /// A rename or a regroup is a barrier and never sorts, so its rank is not
    /// used.
    fn rank(&self) -> u8 {
        match self {
            Proposal::CreateNote { .. } => 0,
            Proposal::AppendNote { .. }
            | Proposal::AddToList { .. }
            | Proposal::CiteSource { .. }
            | Proposal::SetProperty { .. }
            | Proposal::RemoveProperty { .. }
            | Proposal::StampSources => 1,
            Proposal::ReviseNote { .. } => 2,
            Proposal::AddLogEntry { .. } => 3,
            Proposal::RenameNote { .. } | Proposal::Regroup { .. } => 1,
        }
    }

    /// A barrier keeps its place and nothing sorts across it: it changes
    /// which path the later actions mean.
    fn is_barrier(&self) -> bool {
        matches!(self, Proposal::RenameNote { .. } | Proposal::Regroup { .. })
    }
}

/// Sorts the actions by kind (create, then append, add, cite, set, remove and
/// stamp, then revise, then log entries), keeping the model's order inside one rank. A rename or a regroup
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
/// cuts the log entries and the revises first. Returns the kept list and how many were dropped.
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

    /// The wire form of the shared kinds, as the model sends them in a
    /// `propose_action` call.
    const FIXTURE: &str = r#"[
  {"kind": "create_note", "path": "notes/idea.md", "text": "First line"},
  {"kind": "append_note", "path": "notes/log.md", "text": "More text"},
  {"kind": "rename_note", "from": "notes/old.md", "to": "notes/new.md"},
  {"kind": "set_property", "path": "notes/idea.md", "key": "status", "value": "draft"},
  {"kind": "remove_property", "path": "notes/idea.md", "key": "status"},
  {"kind": "revise_note", "path": "notes/idea.md", "old": "First line", "new": "Second line"},
  {"kind": "stamp_sources"},
  {"kind": "add_to_list", "path": "notes/idea.md", "key": "sources", "item": "[[source]]"},
  {"kind": "regroup", "folders": [{"folder": "wiki/bee-biology", "description": "Bee biology", "pages": ["wiki/drones.md", "wiki/queens.md"]}], "parent": {"group_page": "/wiki/bees/bees", "description": "All about bees"}}
]"#;

    #[test]
    fn the_fixture_holds_every_shared_kind_in_the_wire_form() {
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let parsed: Vec<Proposal> = serde_json::from_value(fixture.clone()).unwrap();
        let mut kinds = [false; 11];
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
                // Only the in-app agent proposes these two.
                Proposal::CiteSource { .. } => 9,
                Proposal::AddLogEntry { .. } => 10,
            };
            kinds[n] = true;
        }
        assert_eq!(kinds[..9], [true; 9], "the fixture holds every shared kind");
        // What the agent sends is exactly the fixture, field names included.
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

    /// The folder and the paths are flattened before they are compared:
    /// `./sources/` is the sources folder, and `wiki/../sources/x.md` is
    /// inside it.
    #[test]
    fn filter_flattens_the_folder_and_the_paths() {
        let (kept, dropped) = filter(vec![create("wiki/../sources/x.md")], Some("sources"));
        assert!(kept.is_empty());
        assert_eq!(dropped, 1);
        let (kept, dropped) = filter(vec![create("sources/x.md")], Some("./sources/"));
        assert!(kept.is_empty());
        assert_eq!(dropped, 1);
        let (kept, _) = filter(vec![create("sources/../wiki/x.md")], Some("sources"));
        assert_eq!(kept.len(), 1, "a path that leaves the folder stays");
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
                description: "s".into(),
                pages: pages.iter().map(|p| p.to_string()).collect(),
            }],
            parent: group_page.map(|g| RegroupParentWire {
                group_page: g.into(),
                description: "s".into(),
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

    fn cite(path: &str, source: &str) -> Proposal {
        Proposal::CiteSource {
            path: path.into(),
            source: source.into(),
        }
    }

    fn log_entry(text: &str) -> Proposal {
        Proposal::AddLogEntry { text: text.into() }
    }

    #[test]
    fn cite_source_parses_and_runs_after_the_create_of_its_page() {
        let json = r#"[
            {"kind": "add_log_entry", "text": "Ingested wozniak."},
            {"kind": "cite_source", "path": "wiki/memory.md", "source": "wiki/sources/wozniak.md"},
            {"kind": "create_note", "path": "wiki/memory.md", "text": "t"}
        ]"#;
        let parsed: Vec<Proposal> = serde_json::from_str(json).unwrap();
        let c = cite("wiki/memory.md", "wiki/sources/wozniak.md");
        let l = log_entry("Ingested wozniak.");
        assert_eq!(parsed, vec![l.clone(), c.clone(), create("wiki/memory.md")]);
        for kind in ["cite_source", "add_log_entry"] {
            assert!(Proposal::KINDS.contains(&kind), "{kind}");
        }
        // The source sits in the sources folder: only the page counts.
        let (kept, dropped) = filter(parsed, Some("wiki/sources"));
        assert_eq!(dropped, 0);
        assert_eq!(kept, vec![create("wiki/memory.md"), c, l]);
    }

    #[test]
    fn a_log_entry_runs_after_the_revises() {
        let (kept, _) = filter(vec![log_entry("x"), revise("a.md"), append("b.md")], None);
        assert_eq!(kept, vec![append("b.md"), revise("a.md"), log_entry("x")]);
    }

    #[test]
    fn filter_drops_a_cite_source_whose_page_is_in_the_sources() {
        let (kept, dropped) = filter(
            vec![
                cite("sources/a.md", "sources/b.md"),
                cite("wiki/a.md", "sources/b.md"),
            ],
            Some("sources"),
        );
        assert_eq!(dropped, 1);
        assert_eq!(kept, vec![cite("wiki/a.md", "sources/b.md")]);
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
