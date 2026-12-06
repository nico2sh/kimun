//! The diff an action card shows under each item, built from the current text
//! of the note. Pure data with no drawing code, so the TUI and the GUI draw
//! the same lines.

use kimun_core::{NoteVault, VaultAction, Zone, with_source_properties};

use super::actions::{ActionGroup, ItemAction};

/// Lines of unchanged text a revise diff keeps on each side of a change.
const CONTEXT_LINES: usize = 2;

/// One line of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLine {
    Same(String),
    Added(String),
    Removed(String),
}

/// Most diff lines a card draws for one item. A longer diff ends with a note
/// on how many lines are left out, so a large overwrite cannot flood the Thread.
pub const MAX_DIFF_LINES: usize = 40;

impl DiffLine {
    /// The line as the card draws it: `+ `, `- ` or two spaces, then the text.
    pub fn marked(&self) -> String {
        match self {
            DiffLine::Same(t) => format!("  {t}"),
            DiffLine::Added(t) => format!("+ {t}"),
            DiffLine::Removed(t) => format!("- {t}"),
        }
    }
}

/// The lines of `diff` a card draws (at most [`MAX_DIFF_LINES`]) and, when
/// some are left out, the note that says how many.
pub fn card_lines(diff: &[DiffLine]) -> (&[DiffLine], Option<String>) {
    let shown = diff.len().min(MAX_DIFF_LINES);
    let more = diff.len() - shown;
    (
        &diff[..shown],
        (more > 0).then(|| format!("... {more} more lines")),
    )
}

/// The most cells the table of [`line_diff`] may hold (about 32 MB). A
/// changed middle larger than that is shown as removed, then added.
const MAX_TABLE_CELLS: usize = 4_000_000;

/// The line diff from `old` to `new`, found with a longest common subsequence
/// of lines. The lines both texts start and end with are trimmed first, so a
/// small edit of a long note builds a small table. When the changed middle
/// is still over `MAX_TABLE_CELLS`, it shows as all removed, then all
/// added.
pub fn line_diff(old: &str, new: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (mid_a, mid_b) = (&a[prefix..a.len() - suffix], &b[prefix..b.len() - suffix]);
    let mut out: Vec<DiffLine> = a[..prefix]
        .iter()
        .map(|l| DiffLine::Same(l.to_string()))
        .collect();
    let cells = (mid_a.len() + 1).saturating_mul(mid_b.len() + 1);
    if cells > MAX_TABLE_CELLS {
        out.extend(mid_a.iter().map(|l| DiffLine::Removed(l.to_string())));
        out.extend(mid_b.iter().map(|l| DiffLine::Added(l.to_string())));
    } else {
        out.extend(lcs_diff(mid_a, mid_b));
    }
    out.extend(
        a[a.len() - suffix..]
            .iter()
            .map(|l| DiffLine::Same(l.to_string())),
    );
    out
}

/// The diff of `a` to `b` from the full table of their longest common
/// subsequence.
fn lcs_diff(a: &[&str], b: &[&str]) -> Vec<DiffLine> {
    // `table[i][j]`: length of the common subsequence of a[i..] and b[j..].
    let mut table = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push(DiffLine::Same(a[i].to_string()));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            out.push(DiffLine::Removed(a[i].to_string()));
            i += 1;
        } else {
            out.push(DiffLine::Added(b[j].to_string()));
            j += 1;
        }
    }
    out.extend(a[i..].iter().map(|l| DiffLine::Removed(l.to_string())));
    out.extend(b[j..].iter().map(|l| DiffLine::Added(l.to_string())));
    out
}

/// `diff` cut to the changed lines with [`CONTEXT_LINES`] of context on each
/// side.
fn changed_span(diff: Vec<DiffLine>) -> Vec<DiffLine> {
    let changed: Vec<usize> = diff
        .iter()
        .enumerate()
        .filter(|(_, l)| !matches!(l, DiffLine::Same(_)))
        .map(|(i, _)| i)
        .collect();
    let (Some(&first), Some(&last)) = (changed.first(), changed.last()) else {
        return diff;
    };
    let from = first.saturating_sub(CONTEXT_LINES);
    let to = (last + 1 + CONTEXT_LINES).min(diff.len());
    diff[from..to].to_vec()
}

fn added(text: &str) -> Vec<DiffLine> {
    text.lines()
        .map(|l| DiffLine::Added(l.to_string()))
        .collect()
}

/// The text a create writes. A create that names its source, outside the
/// wiki (`zone`), gets the source and today's date in its properties, as
/// core adds them when it runs.
fn created_text(text: &str, source: Option<&str>, zone: Option<Zone>) -> String {
    match source {
        Some(source) if zone != Some(Zone::Wiki) => {
            let today = chrono::Local::now().date_naive();
            with_source_properties(text, source, today).unwrap_or_else(|_| text.to_string())
        }
        _ => text.to_string(),
    }
}

/// The diff of an action that needs no note text from the vault: a create,
/// an append, a journal append, or a property change. `None` for any other
/// kind. `zone` is the zone of the item's note.
fn vault_free_diff(action: &VaultAction, zone: Option<Zone>) -> Option<Vec<DiffLine>> {
    Some(match action {
        VaultAction::CreateNote { text, source, .. } => {
            added(&created_text(text, source.as_deref(), zone))
        }
        VaultAction::AppendNote { text, .. } | VaultAction::JournalAppend { text, .. } => {
            added(text)
        }
        VaultAction::SetProperty { key, value, .. } => {
            vec![DiffLine::Added(format!("{key}: {value}"))]
        }
        VaultAction::AddToList { key, item, .. } => {
            vec![DiffLine::Added(format!("{key}: + {item}"))]
        }
        VaultAction::RemoveProperty { key, .. } => vec![DiffLine::Removed(key.clone())],
        VaultAction::RenameNote { .. }
        | VaultAction::ReviseNote { .. }
        | VaultAction::OverwriteNote { .. }
        | VaultAction::DeleteNote { .. }
        | VaultAction::StampSources
        | VaultAction::Regroup(_)
        | VaultAction::CiteSource { .. }
        | VaultAction::AddLogEntry { .. } => return None,
    })
}

/// The diff of an item whose note moved to a new path before the confirm
/// (the Switch control, `w`, or a model hint). A create, an append and a
/// property change are built again. A rename gets its new destination line
/// and keeps the lines of the notes whose links change (they follow from
/// where it starts). A revise, an overwrite and a delete keep the diff of
/// the old path. When the group creates the note, neither path holds text
/// and the diff is the same. When the user moved an append to a note on
/// disk, the kept diff shows the old note, and core refuses that revise at
/// the new path at run time.
pub fn moved_diff(
    action: &VaultAction,
    zone: Option<Zone>,
    old: Option<Vec<DiffLine>>,
) -> Option<Vec<DiffLine>> {
    match action {
        VaultAction::CreateNote { .. }
        | VaultAction::AppendNote { .. }
        | VaultAction::JournalAppend { .. }
        | VaultAction::SetProperty { .. }
        | VaultAction::AddToList { .. }
        | VaultAction::RemoveProperty { .. } => vault_free_diff(action, zone),
        VaultAction::RenameNote { from, to } => old.map(|old| {
            let mut lines = vec![
                DiffLine::Removed(from.to_bare_string()),
                DiffLine::Added(to.to_bare_string()),
            ];
            lines.extend(old.into_iter().skip(2));
            lines
        }),
        VaultAction::ReviseNote { .. }
        | VaultAction::OverwriteNote { .. }
        | VaultAction::DeleteNote { .. }
        | VaultAction::StampSources
        | VaultAction::Regroup(_)
        | VaultAction::CiteSource { .. }
        | VaultAction::AddLogEntry { .. } => old,
    }
}

/// The diff of one vault action. `None` for an action that changes no note
/// text, such as a regroup.
async fn action_diff(
    action: &VaultAction,
    zone: Option<Zone>,
    vault: &NoteVault,
) -> Option<Vec<DiffLine>> {
    Some(match action {
        VaultAction::CreateNote { .. }
        | VaultAction::AppendNote { .. }
        | VaultAction::JournalAppend { .. }
        | VaultAction::SetProperty { .. }
        | VaultAction::AddToList { .. }
        | VaultAction::RemoveProperty { .. } => return vault_free_diff(action, zone),
        VaultAction::OverwriteNote { path, text, .. } => match vault.get_note_text(path).await {
            Ok(old) => changed_span(line_diff(&old, text)),
            // Core refuses an overwrite of a missing note; show the new text.
            Err(_) => added(text),
        },
        // Every line the delete removes. The card caps a long note.
        VaultAction::DeleteNote { path, .. } => {
            let old = vault.get_note_text(path).await.ok()?;
            old.lines()
                .map(|l| DiffLine::Removed(l.to_string()))
                .collect()
        }
        VaultAction::ReviseNote { path, old, new } => {
            match vault.get_note_text(path).await {
                // The same replacement core makes: the one exact span.
                Ok(text) if text.contains(old.as_str()) => {
                    changed_span(line_diff(&text, &text.replacen(old.as_str(), new, 1)))
                }
                // The note is missing, or core finds the span by its
                // indexed form: show the two spans alone.
                _ => line_diff(old, new),
            }
        }
        VaultAction::RenameNote { from, to } => {
            let mut lines = vec![
                DiffLine::Removed(from.to_bare_string()),
                DiffLine::Added(to.to_bare_string()),
            ];
            if let Ok(links) = vault.get_backlinks(from).await {
                lines.extend(links.iter().map(|(entry, _)| {
                    DiffLine::Same(format!("Links change in {}", entry.path.to_bare_string()))
                }));
            }
            lines
        }
        // These cards show no diff: a stamp, a regroup (its card lists the
        // moves), a cite and a log entry.
        VaultAction::StampSources
        | VaultAction::Regroup(_)
        | VaultAction::CiteSource { .. }
        | VaultAction::AddLogEntry { .. } => return None,
    })
}

/// Fills the diff of each vault item from the current note text. Client steps
/// and regroups keep `None`. Like `prepare_regroups`, it runs before the card
/// shows.
pub async fn prepare_diffs(group: &mut ActionGroup, vault: &NoteVault) {
    for item in &mut group.items {
        if let ItemAction::Vault(action) = &item.action {
            item.diff = action_diff(action, item.zone, vault).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::proposal::Proposal;
    use kimun_core::nfs::VaultPath;

    #[test]
    fn a_revise_of_a_large_note_diffs_only_the_changed_lines() {
        let old: String = (0..20_000).map(|n| format!("line {n}\n")).collect();
        let new = old.replacen("line 10000\n", "changed\n", 1);
        let started = std::time::Instant::now();
        let d = line_diff(&old, &new);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(d.len(), 20_001);
        assert_eq!(d[10_000], DiffLine::Removed("line 10000".into()));
        assert_eq!(d[10_001], DiffLine::Added("changed".into()));
        assert!(d[..10_000].iter().all(|l| matches!(l, DiffLine::Same(_))));
    }

    #[test]
    fn a_diff_over_the_table_cap_shows_removed_then_added() {
        // The shared `same` lines would match in a full diff. Over the cap,
        // the middle is shown as removed, then added, with no table.
        let old: String = (0..3_000).map(|n| format!("old {n}\nsame\n")).collect();
        let new: String = (0..3_000).map(|n| format!("new {n}\nsame\n")).collect();
        let d = line_diff(&format!("top\n{old}end\n"), &format!("top\n{new}end\n"));
        assert_eq!(d.len(), 12_001, "the common last `same` line is kept");
        assert_eq!(d[0], DiffLine::Same("top".into()));
        let middle = &d[1..d.len() - 2];
        let removed = middle
            .iter()
            .take_while(|l| matches!(l, DiffLine::Removed(_)))
            .count();
        assert_eq!(removed, 5_999);
        assert!(
            middle[removed..]
                .iter()
                .all(|l| matches!(l, DiffLine::Added(_)))
        );
        assert_eq!(d[d.len() - 1], DiffLine::Same("end".into()));
    }

    fn s(l: &DiffLine) -> String {
        match l {
            DiffLine::Same(t) => format!(" {t}"),
            DiffLine::Added(t) => format!("+{t}"),
            DiffLine::Removed(t) => format!("-{t}"),
        }
    }

    fn lines(d: &Option<Vec<DiffLine>>) -> Vec<String> {
        d.as_ref().unwrap().iter().map(s).collect()
    }

    #[test]
    fn card_lines_cap_a_long_diff_with_a_note() {
        let long: Vec<DiffLine> = (0..MAX_DIFF_LINES + 7)
            .map(|i| DiffLine::Added(format!("l{i}")))
            .collect();
        let (shown, note) = card_lines(&long);
        assert_eq!(shown.len(), MAX_DIFF_LINES);
        assert_eq!(note.as_deref(), Some("... 7 more lines"));
        let (shown, note) = card_lines(&long[..MAX_DIFF_LINES]);
        assert_eq!((shown.len(), note), (MAX_DIFF_LINES, None));
    }

    #[test]
    fn marked_lines_carry_a_plus_a_minus_or_two_spaces() {
        assert_eq!(DiffLine::Added("a".into()).marked(), "+ a");
        assert_eq!(DiffLine::Removed("a".into()).marked(), "- a");
        assert_eq!(DiffLine::Same("a".into()).marked(), "  a");
    }

    #[test]
    fn line_diff_marks_added_and_removed_lines() {
        let d: Vec<String> = line_diff("a\nb\nc", "a\nx\nc\nd").iter().map(s).collect();
        assert_eq!(d, [" a", "-b", "+x", " c", "+d"]);
    }

    #[test]
    fn line_diff_of_equal_text_is_all_same() {
        let d = line_diff("a\nb", "a\nb");
        assert_eq!(d, [DiffLine::Same("a".into()), DiffLine::Same("b".into())]);
    }

    #[tokio::test]
    async fn revise_item_gets_a_diff_of_the_changed_span() {
        let vault = crate::test_support::temp_vault("ask_diff").await;
        let text = "l1\nl2\nl3\nl4\nbees fly\nl6\nl7\nl8\nl9\n";
        vault
            .create_note(&VaultPath::note_path_from("/n"), text)
            .await
            .unwrap();
        let mut g = ActionGroup::from_proposals(
            vec![
                Proposal::ReviseNote {
                    path: "n".into(),
                    old: "bees fly".into(),
                    new: "bees swim".into(),
                },
                Proposal::CreateNote {
                    path: "m".into(),
                    text: "x\ny".into(),
                    zone: None,
                    source: None,
                    checked_for_duplicates: false,
                },
                Proposal::AppendNote {
                    path: "n".into(),
                    text: "tail".into(),
                    zone: None,
                },
            ],
            0,
        )
        .unwrap();
        assert!(g.items[0].diff.is_none(), "before the prepare step");
        prepare_diffs(&mut g, &vault).await;
        assert_eq!(
            lines(&g.items[0].diff),
            [" l3", " l4", "-bees fly", "+bees swim", " l6", " l7"]
        );
        assert_eq!(lines(&g.items[1].diff), ["+x", "+y"], "create: all added");
        assert_eq!(lines(&g.items[2].diff), ["+tail"], "append: added only");
    }

    /// The card shows the properties core adds to a note made from a
    /// source, and none on a wiki page.
    #[test]
    fn a_create_from_a_source_shows_the_source_lines_outside_the_wiki() {
        let action = VaultAction::CreateNote {
            path: VaultPath::note_path_from("n"),
            text: "# N\n".into(),
            source: Some("pasted".into()),
        };
        let today = chrono::Local::now().date_naive().format("%Y-%m-%d");
        let shown = lines(&vault_free_diff(&action, Some(Zone::General)));
        assert!(
            shown.contains(&"+source = \"pasted\"".to_string()),
            "{shown:?}"
        );
        assert!(
            shown.contains(&format!("+source_date = {today}")),
            "{shown:?}"
        );
        assert_eq!(shown.last().map(String::as_str), Some("+# N"));
        assert_eq!(lines(&vault_free_diff(&action, Some(Zone::Wiki))), ["+# N"]);
    }

    #[tokio::test]
    async fn overwrite_diffs_the_old_text_and_delete_lists_the_removed_lines() {
        let vault = crate::test_support::temp_vault("ask_diff").await;
        vault
            .create_note(&VaultPath::note_path_from("/n"), "a\nb\nc\n")
            .await
            .unwrap();
        let hash = kimun_core::note_text_hash("a\nb\nc\n");
        let mut g = ActionGroup::from_proposals(
            vec![
                Proposal::OverwriteNote {
                    path: "n".into(),
                    text: "a\nx\nc\n".into(),
                    expected_hash: hash.clone(),
                },
                Proposal::DeleteNote {
                    path: "n".into(),
                    expected_hash: hash,
                },
                Proposal::JournalAppend {
                    date: None,
                    text: "met Ana".into(),
                },
            ],
            0,
        )
        .unwrap();
        prepare_diffs(&mut g, &vault).await;
        assert_eq!(lines(&g.items[0].diff), [" a", "-b", "+x", " c"]);
        assert_eq!(lines(&g.items[1].diff), ["-a", "-b", "-c"]);
        assert_eq!(lines(&g.items[2].diff), ["+met Ana"]);
    }

    #[tokio::test]
    async fn rename_item_lists_the_notes_with_fixed_links() {
        let vault = crate::test_support::temp_vault("ask_diff").await;
        for (p, t) in [("/old", "# Old\n"), ("/diary", "see [[/old]]\n")] {
            vault
                .create_note(&VaultPath::note_path_from(p), t)
                .await
                .unwrap();
        }
        let mut g = ActionGroup::from_proposals(
            vec![Proposal::RenameNote {
                from: "old".into(),
                to: "new".into(),
            }],
            0,
        )
        .unwrap();
        prepare_diffs(&mut g, &vault).await;
        assert_eq!(
            lines(&g.items[0].diff),
            ["-old", "+new", " Links change in /diary"]
        );
    }
}
