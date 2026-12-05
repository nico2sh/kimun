//! A note action the model proposes during an agentic ask. The agent never
//! runs it: the proposals go to the Ask view, which asks the user and applies
//! them through core. The action cards hold these proposals as they are.

use kimun_core::Zone;
use kimun_core::nfs::VaultPath;
use serde::{Deserialize, Serialize};

/// Most proposals one answer carries. The rest are dropped.
pub const MAX_PROPOSALS: usize = 15;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Proposal {
    /// `zone` is the model's hint, `wiki` or `general`: see [`zone_hint`].
    /// `source` names where the text came from (a URL, the path of a note,
    /// or `pasted`); core records it on a note outside the wiki, with the
    /// day (spec Q7).
    ///
    /// `checked_for_duplicates` is never sent by the model (serde skips it):
    /// the runner sets it when it queues the create: a search for the source
    /// ran earlier in the turn, or the check does not apply (no source, a
    /// wiki page, an ingest or a lint run). `filter` drops a create with a
    /// source that is not marked (spec Q9).
    CreateNote {
        path: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        #[serde(skip)]
        checked_for_duplicates: bool,
    },
    AppendNote {
        path: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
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
    /// Replaces the whole text of a note the model read. `expected_hash` is
    /// the `hash:` line of that read; without one, `filter` drops the
    /// proposal.
    OverwriteNote {
        path: String,
        text: String,
        #[serde(default)]
        expected_hash: String,
    },
    /// Deletes a note the model read. `expected_hash` as for an overwrite.
    DeleteNote {
        path: String,
        #[serde(default)]
        expected_hash: String,
    },
    /// Appends text to the journal entry of `date` (`YYYY-MM-DD`), or of
    /// today when it is absent.
    JournalAppend {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        date: Option<String>,
        text: String,
    },
    /// Adds the note at `path` to the wiki: the app turns it into the first
    /// card of an ingest run (a copy into the sources folder), then starts
    /// the follow-up turn. The note itself never changes. Offered only for a
    /// question in a vault with a wiki.
    IngestNote {
        path: String,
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
    pub const KINDS: [&'static str; 15] = [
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
        "overwrite_note",
        "delete_note",
        "journal_append",
        "ingest_note",
    ];

    /// The kinds that need a wiki declaration: core refuses them, or they
    /// mean nothing, in a vault without one. Every other kind of
    /// [`Self::KINDS`] works in any vault (spec Q13). The tool list, the
    /// prompt and the runner all follow this one list.
    pub const WIKI_ONLY_KINDS: [&'static str; 5] = [
        "stamp_sources",
        "regroup",
        "cite_source",
        "add_log_entry",
        "ingest_note",
    ];

    /// Whether the kind named `kind` needs a wiki; see
    /// [`Self::WIKI_ONLY_KINDS`].
    pub fn kind_needs_wiki(kind: &str) -> bool {
        Self::WIKI_ONLY_KINDS.contains(&kind)
    }

    /// The `kind` name of this proposal, as the wire form tags it.
    pub fn kind(&self) -> &'static str {
        match self {
            Proposal::CreateNote { .. } => "create_note",
            Proposal::AppendNote { .. } => "append_note",
            Proposal::RenameNote { .. } => "rename_note",
            Proposal::SetProperty { .. } => "set_property",
            Proposal::RemoveProperty { .. } => "remove_property",
            Proposal::ReviseNote { .. } => "revise_note",
            Proposal::StampSources => "stamp_sources",
            Proposal::AddToList { .. } => "add_to_list",
            Proposal::Regroup { .. } => "regroup",
            Proposal::CiteSource { .. } => "cite_source",
            Proposal::AddLogEntry { .. } => "add_log_entry",
            Proposal::OverwriteNote { .. } => "overwrite_note",
            Proposal::DeleteNote { .. } => "delete_note",
            Proposal::JournalAppend { .. } => "journal_append",
            Proposal::IngestNote { .. } => "ingest_note",
        }
    }

    /// Whether this proposal needs a wiki; see [`Self::WIKI_ONLY_KINDS`].
    pub fn needs_wiki(&self) -> bool {
        Self::kind_needs_wiki(self.kind())
    }

    /// Every note path the action changes. A cite changes only its page: the
    /// source it names lives in the sources folder. A log entry and a
    /// journal append name no path. An ingest only reads its note (the copy
    /// lands in the sources folder through the app's own step), so it
    /// changes no path either.
    fn paths(&self) -> Vec<&str> {
        match self {
            Proposal::CiteSource { path, .. } => vec![path],
            Proposal::AddLogEntry { .. }
            | Proposal::JournalAppend { .. }
            | Proposal::IngestNote { .. } => vec![],
            Proposal::CreateNote { path, .. }
            | Proposal::AppendNote { path, .. }
            | Proposal::SetProperty { path, .. }
            | Proposal::RemoveProperty { path, .. }
            | Proposal::ReviseNote { path, .. }
            | Proposal::OverwriteNote { path, .. }
            | Proposal::DeleteNote { path, .. }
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

    /// True for an overwrite or a delete whose `expected_hash` is not the 16
    /// hex digits the `read` tool shows: core could only refuse it after the
    /// user confirmed it.
    pub(crate) fn lacks_hash(&self) -> bool {
        match self {
            Proposal::OverwriteNote { expected_hash, .. }
            | Proposal::DeleteNote { expected_hash, .. } => {
                let hash = expected_hash.trim();
                hash.len() != 16 || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            }
            Proposal::CreateNote { .. }
            | Proposal::AppendNote { .. }
            | Proposal::RenameNote { .. }
            | Proposal::SetProperty { .. }
            | Proposal::RemoveProperty { .. }
            | Proposal::ReviseNote { .. }
            | Proposal::StampSources
            | Proposal::AddToList { .. }
            | Proposal::Regroup { .. }
            | Proposal::CiteSource { .. }
            | Proposal::AddLogEntry { .. }
            | Proposal::JournalAppend { .. }
            | Proposal::IngestNote { .. } => false,
        }
    }

    /// True for a create from a source (`source` set) that the runner did
    /// not mark as checked for duplicates.
    pub(crate) fn lacks_duplicate_check(&self) -> bool {
        matches!(
            self,
            Proposal::CreateNote {
                source: Some(source),
                checked_for_duplicates: false,
                ..
            } if !source.trim().is_empty()
        )
    }
}

/// The zone a `zone` hint of a create or an append names: `wiki` or
/// `general`, ignoring case and spaces. Any other value is no hint.
pub fn zone_hint(hint: Option<&str>) -> Option<Zone> {
    match hint?.trim().to_ascii_lowercase().as_str() {
        "wiki" => Some(Zone::Wiki),
        "general" => Some(Zone::General),
        _ => None,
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
            Proposal::CreateNote { .. } | Proposal::IngestNote { .. } => 0,
            Proposal::AppendNote { .. }
            | Proposal::JournalAppend { .. }
            | Proposal::AddToList { .. }
            | Proposal::CiteSource { .. }
            | Proposal::SetProperty { .. }
            | Proposal::RemoveProperty { .. }
            | Proposal::StampSources => 1,
            // An overwrite replaces the whole note, like a revise of all of it.
            Proposal::ReviseNote { .. } | Proposal::OverwriteNote { .. } => 2,
            Proposal::AddLogEntry { .. } => 3,
            Proposal::RenameNote { .. }
            | Proposal::Regroup { .. }
            | Proposal::DeleteNote { .. } => 1,
        }
    }

    /// A barrier keeps its place and nothing sorts across it: it changes
    /// which path the later actions mean. A delete is one too: a create at
    /// the deleted path must stay after it.
    fn is_barrier(&self) -> bool {
        match self {
            Proposal::RenameNote { .. }
            | Proposal::Regroup { .. }
            | Proposal::DeleteNote { .. } => true,
            Proposal::CreateNote { .. }
            | Proposal::AppendNote { .. }
            | Proposal::SetProperty { .. }
            | Proposal::RemoveProperty { .. }
            | Proposal::ReviseNote { .. }
            | Proposal::StampSources
            | Proposal::AddToList { .. }
            | Proposal::CiteSource { .. }
            | Proposal::AddLogEntry { .. }
            | Proposal::OverwriteNote { .. }
            | Proposal::JournalAppend { .. }
            | Proposal::IngestNote { .. } => false,
        }
    }
}

/// Sorts the actions by kind (create, then append, add, cite, set, remove and
/// stamp, then revise, then log entries), keeping the model's order inside one rank. A rename, a regroup or a delete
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
/// sources folder, the overwrites and deletes with no hash of the text the
/// model read, and the creates from a source with no duplicate check, then keeps at most [`MAX_PROPOSALS`], in order, so the cap
/// cuts the log entries and the revises first. Returns the kept list and how many were dropped.
///
/// An ingest stands alone. An ingest run takes one source at a time, so only
/// the first `ingest_note` of an answer stays. Its card is the first step of
/// a run whose follow-up turn proposes the wiki changes, so a group never
/// mixes it with other changes: when the answer holds one, every other
/// proposal is dropped. All of these count in the dropped total.
pub fn filter(proposals: Vec<Proposal>, sources_folder: Option<&str>) -> (Vec<Proposal>, usize) {
    let total = proposals.len();
    let mut kept: Vec<Proposal> = by_kind(proposals)
        .into_iter()
        .filter(|p| !p.lacks_hash() && !p.lacks_duplicate_check())
        .filter(|p| match sources_folder {
            Some(folder) => !p.paths().into_iter().any(|path| inside(path, folder)),
            None => true,
        })
        .collect();
    // `by_kind` keeps the model's order inside a rank, so this is the first
    // ingest the model proposed.
    if let Some(first) = kept
        .iter()
        .position(|p| matches!(p, Proposal::IngestNote { .. }))
    {
        kept = vec![kept.swap_remove(first)];
    }
    kept.truncate(MAX_PROPOSALS);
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
            zone: None,
            source: None,
            checked_for_duplicates: false,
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
  {"kind": "regroup", "folders": [{"folder": "wiki/bee-biology", "description": "Bee biology", "pages": ["wiki/drones.md", "wiki/queens.md"]}], "parent": {"group_page": "/wiki/bees/bees", "description": "All about bees"}},
  {"kind": "overwrite_note", "path": "notes/idea.md", "text": "All new", "expected_hash": "0123456789abcdef"},
  {"kind": "delete_note", "path": "notes/old.md", "expected_hash": "0123456789abcdef"},
  {"kind": "journal_append", "date": "2026-12-05", "text": "Met Ana."}
]"#;

    /// The kinds only the in-app agent proposes, which the fixture leaves out.
    const IN_APP_ONLY: [&str; 3] = ["cite_source", "add_log_entry", "ingest_note"];

    #[test]
    fn the_fixture_holds_every_shared_kind_in_the_wire_form() {
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        let parsed: Vec<Proposal> = serde_json::from_value(fixture.clone()).unwrap();
        let seen: Vec<&str> = fixture
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["kind"].as_str().unwrap())
            .collect();
        for kind in Proposal::KINDS {
            if !IN_APP_ONLY.contains(&kind) {
                assert!(seen.contains(&kind), "the fixture lacks {kind}");
            }
        }
        assert_eq!(parsed.len(), seen.len());
        // What the agent sends is exactly the fixture, field names included.
        assert_eq!(serde_json::to_value(&parsed).unwrap(), fixture);
    }

    #[test]
    fn serde_knows_every_kind() {
        for kind in Proposal::KINDS {
            let tagged = serde_json::to_value(sample(kind)).unwrap();
            assert_eq!(tagged["kind"], kind);
            assert_eq!(sample(kind).kind(), kind);
        }
    }

    #[test]
    fn every_wiki_only_kind_is_a_kind_and_the_rest_are_universal() {
        for kind in Proposal::WIKI_ONLY_KINDS {
            assert!(Proposal::KINDS.contains(&kind), "{kind}");
            assert!(sample(kind).needs_wiki(), "{kind}");
        }
        for kind in [
            "create_note",
            "append_note",
            "rename_note",
            "set_property",
            "remove_property",
            "revise_note",
            "add_to_list",
            "overwrite_note",
            "delete_note",
            "journal_append",
        ] {
            assert!(!sample(kind).needs_wiki(), "{kind}");
        }
    }

    #[test]
    fn a_create_carries_its_source_and_the_wire_form_omits_none() {
        let p: Proposal = serde_json::from_str(
            r#"{"kind": "create_note", "path": "a", "text": "t", "source": "pasted"}"#,
        )
        .unwrap();
        assert!(matches!(&p, Proposal::CreateNote { source: Some(s), .. } if s == "pasted"));
        let without = serde_json::to_value(create("a")).unwrap();
        assert!(without.get("source").is_none(), "{without}");
    }

    /// The model cannot mark a create as checked for duplicates: serde
    /// skips the field both ways. Without the runner's mark, the filter
    /// drops a create from a source and counts it; a create with no source
    /// stays.
    #[test]
    fn the_filter_drops_a_create_from_a_source_that_the_runner_did_not_mark() {
        let p: Proposal = serde_json::from_str(
            r#"{"kind": "create_note", "path": "a", "text": "t", "source": "pasted", "checked_for_duplicates": true}"#,
        )
        .unwrap();
        assert!(p.lacks_duplicate_check());
        let wire = serde_json::to_value(&p).unwrap();
        assert!(wire.get("checked_for_duplicates").is_none(), "{wire}");
        let mut marked = p.clone();
        if let Proposal::CreateNote {
            checked_for_duplicates,
            ..
        } = &mut marked
        {
            *checked_for_duplicates = true;
        }
        let (kept, dropped) = filter(vec![p, marked.clone(), create("b")], None);
        assert_eq!(dropped, 1);
        assert_eq!(kept, vec![marked, create("b")]);
    }

    /// One proposal of `kind`, parsed from its wire form.
    fn sample(kind: &str) -> Proposal {
        let json = match kind {
            "stamp_sources" => r#"{"kind": "stamp_sources"}"#.into(),
            "create_note" | "append_note" | "overwrite_note" => {
                format!(r#"{{"kind": "{kind}", "path": "a", "text": "t"}}"#)
            }
            "rename_note" => r#"{"kind": "rename_note", "from": "a", "to": "b"}"#.into(),
            "set_property" => {
                r#"{"kind": "set_property", "path": "a", "key": "k", "value": "v"}"#.into()
            }
            "remove_property" => r#"{"kind": "remove_property", "path": "a", "key": "k"}"#.into(),
            "revise_note" => r#"{"kind": "revise_note", "path": "a", "old": "x"}"#.into(),
            "add_to_list" => {
                r#"{"kind": "add_to_list", "path": "a", "key": "k", "item": "i"}"#.into()
            }
            "regroup" => r#"{"kind": "regroup", "folders": []}"#.into(),
            "cite_source" => r#"{"kind": "cite_source", "path": "a", "source": "s"}"#.into(),
            "add_log_entry" | "journal_append" => format!(r#"{{"kind": "{kind}", "text": "t"}}"#),
            "delete_note" => r#"{"kind": "delete_note", "path": "a"}"#.into(),
            "ingest_note" => r#"{"kind": "ingest_note", "path": "a"}"#.into(),
            other => panic!("no sample for {other}"),
        };
        serde_json::from_str(&json).unwrap()
    }

    fn overwrite(path: &str, hash: &str) -> Proposal {
        Proposal::OverwriteNote {
            path: path.into(),
            text: "t".into(),
            expected_hash: hash.into(),
        }
    }

    fn delete(path: &str, hash: &str) -> Proposal {
        Proposal::DeleteNote {
            path: path.into(),
            expected_hash: hash.into(),
        }
    }

    const HASH: &str = "0123456789abcdef";

    #[test]
    fn an_overwrite_or_a_delete_without_a_hash_is_dropped_and_counted() {
        let missing: Vec<Proposal> = serde_json::from_str(
            r#"[{"kind": "overwrite_note", "path": "a.md", "text": "t"},
                {"kind": "delete_note", "path": "b.md"}]"#,
        )
        .unwrap();
        let (kept, dropped) = filter(missing, None);
        assert!(kept.is_empty(), "{kept:?}");
        assert_eq!(dropped, 2);
        // A hash that is not the 16 hex digits of a read is dropped too.
        let (kept, dropped) = filter(
            vec![
                overwrite("a.md", "abc"),
                delete("b.md", "not a hash at all"),
            ],
            None,
        );
        assert!(kept.is_empty());
        assert_eq!(dropped, 2);
        let (kept, dropped) = filter(vec![overwrite("a.md", HASH), delete("b.md", HASH)], None);
        assert_eq!((kept.len(), dropped), (2, 0));
    }

    #[test]
    fn a_delete_or_an_overwrite_in_the_sources_folder_is_dropped() {
        for p in [
            overwrite("sources/a.md", HASH),
            delete("sources/a.md", HASH),
        ] {
            let (kept, dropped) = filter(vec![p.clone()], Some("sources"));
            assert!(kept.is_empty(), "{p:?}");
            assert_eq!(dropped, 1);
        }
    }

    #[test]
    fn a_create_stays_after_a_delete_of_the_same_path() {
        let d = delete("a.md", HASH);
        let (kept, _) = filter(vec![d.clone(), create("a.md")], None);
        assert_eq!(kept, vec![d, create("a.md")]);
    }

    fn ingest(path: &str) -> Proposal {
        Proposal::IngestNote { path: path.into() }
    }

    #[test]
    fn an_ingest_stands_alone_and_the_rest_is_dropped_and_counted() {
        let (kept, dropped) = filter(
            vec![
                append("b.md"),
                ingest("notes/a.md"),
                ingest("notes/c.md"),
                create("wiki/a.md"),
            ],
            Some("wiki/sources"),
        );
        assert_eq!(kept, vec![ingest("notes/a.md")]);
        assert_eq!(dropped, 3);
    }

    /// An ingest reads its note: a note inside the sources folder is no
    /// write there, so the sources filter keeps it.
    #[test]
    fn the_sources_filter_keeps_an_ingest_of_a_source() {
        let (kept, dropped) = filter(vec![ingest("wiki/sources/a.md")], Some("wiki/sources"));
        assert_eq!((kept, dropped), (vec![ingest("wiki/sources/a.md")], 0));
    }

    #[test]
    fn a_journal_append_parses_with_and_without_a_date() {
        let parsed: Vec<Proposal> = serde_json::from_str(
            r#"[{"kind": "journal_append", "text": "a"},
                {"kind": "journal_append", "date": "2026-12-01", "text": "b"}]"#,
        )
        .unwrap();
        assert_eq!(
            parsed,
            vec![
                Proposal::JournalAppend {
                    date: None,
                    text: "a".into()
                },
                Proposal::JournalAppend {
                    date: Some("2026-12-01".into()),
                    text: "b".into()
                },
            ]
        );
        let (_, dropped) = filter(parsed, Some("sources"));
        assert_eq!(dropped, 0);
    }

    #[test]
    fn a_zone_hint_names_wiki_or_general_and_anything_else_is_none() {
        let parsed: Proposal = serde_json::from_str(
            r#"{"kind": "append_note", "path": "a", "text": "t", "zone": "wiki"}"#,
        )
        .unwrap();
        let Proposal::AppendNote { zone, .. } = parsed else {
            panic!()
        };
        assert_eq!(zone_hint(zone.as_deref()), Some(Zone::Wiki));
        assert_eq!(zone_hint(Some(" General ")), Some(Zone::General));
        for other in [None, Some(""), Some("your notes"), Some("sources")] {
            assert_eq!(zone_hint(other), None, "{other:?}");
        }
    }

    fn append(path: &str) -> Proposal {
        Proposal::AppendNote {
            path: path.into(),
            text: "t".into(),
            zone: None,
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
                zone: None,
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
