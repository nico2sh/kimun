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
}

impl Proposal {
    /// Every note path the action touches.
    fn paths(&self) -> Vec<&str> {
        match self {
            Proposal::CreateNote { path, .. }
            | Proposal::AppendNote { path, .. }
            | Proposal::SetProperty { path, .. }
            | Proposal::RemoveProperty { path, .. } => vec![path],
            Proposal::RenameNote { from, to } => vec![from, to],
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

/// Drops the proposals that touch the sources folder, then keeps at most
/// [`MAX_PROPOSALS`], in order. Returns the kept list and how many were dropped.
pub fn filter(proposals: Vec<Proposal>, sources_folder: Option<&str>) -> (Vec<Proposal>, usize) {
    let total = proposals.len();
    let kept: Vec<Proposal> = proposals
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
        let mut kinds = [false; 5];
        for p in &parsed {
            let n = match p {
                Proposal::CreateNote { .. } => 0,
                Proposal::AppendNote { .. } => 1,
                Proposal::RenameNote { .. } => 2,
                Proposal::SetProperty { .. } => 3,
                Proposal::RemoveProperty { .. } => 4,
            };
            kinds[n] = true;
        }
        assert_eq!(kinds, [true; 5], "the fixture holds every kind");
        // What the server sends is exactly the fixture, field names included.
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), fixture);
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
}
