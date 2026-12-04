// tui/src/cli/commands/wiki.rs
//
// `kimun wiki`: set up, check, list, stamp and clip into a wiki. The work is core's.
// This file parses the folder flags and prints the reports.

use clap::Subcommand;
use color_eyre::eyre::Result;
use kimun_core::nfs::VaultPath;
use kimun_core::{
    CATALOGUE_CAP, CATALOGUE_DESCRIPTION_CHARS, CatalogueGroup, CatalogueView, NoteVault, Severity,
    StampReport, WikiIndexReport, WikiInitOptions, WikiInitReport, WikiReport,
};

use crate::agent::text::plural;
use crate::cli::output::OutputFormat;
use crate::cli::{CheckFailed, UserError};
use crate::clip::{ClipFailure, ClipOutcome, FetchPolicy, clip_url, thin_page_warning};

/// The widest a description gets in the text listing, in characters. Core cuts
/// descriptions at the same width, so this only flattens them onto one line.
const DESCRIPTION_WIDTH: usize = CATALOGUE_DESCRIPTION_CHARS;

#[derive(Subcommand)]
pub enum WikiSubcommand {
    /// Set up a wiki: the declaration, the two folders, the schema and log notes, and the first index.md
    Init {
        /// Folder for the raw source notes (default: /wiki/sources)
        #[arg(long)]
        sources: Option<String>,
        /// Folder for the wiki pages (default: /wiki)
        #[arg(long)]
        wiki: Option<String>,
    },
    /// Check the vault against the wiki rules. Exits 1 when it finds a problem
    Check {
        #[arg(long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// List the wiki pages with their title, type and description. A wiki with
    /// more pages than the limit gives an overview of its groups instead
    Catalogue {
        /// Most pages to list
        #[arg(long, default_value_t = CATALOGUE_CAP)]
        limit: usize,
        /// List the pages of one group, a folder under the wiki folder
        #[arg(long, value_name = "FOLDER")]
        group: Option<String>,
        #[arg(long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Give every source without a content hash its hash and ingest date.
    /// If a source cannot be stamped, the command skips it, prints it, and
    /// exits with code 1.
    Stamp,
    /// Rewrite the index.md files of the wiki from its pages.
    Index {
        #[arg(long, value_enum, default_value = "text")]
        format: OutputFormat,
    },
    /// Save a web page as a source. Needs an https address.
    Clip {
        /// The address of the page
        url: String,
    },
}

pub async fn run(subcommand: WikiSubcommand, vault: &NoteVault) -> Result<()> {
    match subcommand {
        WikiSubcommand::Init { sources, wiki } => {
            let options = WikiInitOptions {
                sources: sources.as_deref().map(VaultPath::new),
                wiki: wiki.as_deref().map(VaultPath::new),
            };
            let report = vault.wiki_init(options).await?;
            print!("{}", init_text(&report));
            Ok(())
        }
        WikiSubcommand::Check { format } => {
            let report = vault.wiki_check().await?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
                OutputFormat::Text => print!("{}", check_text(&report)),
                OutputFormat::Paths => print!("{}", check_paths(&report)),
            }
            if report.problems() > 0 {
                return Err(CheckFailed.into());
            }
            Ok(())
        }
        WikiSubcommand::Catalogue {
            limit,
            group,
            format,
        } => {
            let group = group.as_deref().map(VaultPath::new);
            let view = vault.wiki_catalogue(group.as_ref(), limit).await?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&view)?),
                OutputFormat::Text => print!("{}", group_catalogue_text(&view, group.as_ref())),
                OutputFormat::Paths => print!("{}", catalogue_paths(&view)),
            }
            Ok(())
        }
        WikiSubcommand::Clip { url } => {
            let outcome = match clip_url(vault, &url, &FetchPolicy::strict()).await {
                Ok(outcome) => outcome,
                // A vault error keeps its type, so a missing wiki declaration
                // gets the same message and exit code as in the other commands.
                Err(ClipFailure::Vault(e)) => return Err(e.into()),
                Err(ClipFailure::Clip(e)) => return Err(UserError(e.to_string()).into()),
            };
            print!("{}", clip_text(&outcome));
            Ok(())
        }
        WikiSubcommand::Index { format } => {
            let report = vault.wiki_index().await?;
            match format {
                OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
                OutputFormat::Text | OutputFormat::Paths => print!("{}", index_text(&report)),
            }
            Ok(())
        }
        WikiSubcommand::Stamp => {
            let report = vault.wiki_stamp().await?;
            print!("{}", stamp_text(&report));
            // A skipped source needs a person to fix it, so it fails the run.
            if !report.skipped.is_empty() {
                return Err(CheckFailed.into());
            }
            Ok(())
        }
    }
}

/// What `wiki clip` prints after a page is saved.
pub(crate) fn clip_text(outcome: &ClipOutcome) -> String {
    let words = plural(outcome.words, "word", "words");
    let mut out = format!(
        "Saved {} ({words})\nTitle: {}\n",
        outcome.path.to_bare_string(),
        outcome.title
    );
    if outcome.is_thin() {
        out.push_str(&thin_page_warning(outcome.words));
        out.push('\n');
    }
    out
}

pub(crate) fn init_text(report: &WikiInitReport) -> String {
    report
        .entries
        .iter()
        .map(|e| {
            format!(
                "{}  {}\n",
                if e.created { "created" } else { "kept" },
                e.what
            )
        })
        .collect()
}

pub(crate) fn check_text(report: &WikiReport) -> String {
    if report.findings.is_empty() {
        return format!(
            "The wiki is clean. {} checked.\n",
            plural(report.notes_checked, "note", "notes")
        );
    }
    let mut out = String::new();
    let mut problems = 0;
    let mut infos = 0;
    for f in &report.findings {
        match f.severity {
            Severity::Problem => problems += 1,
            Severity::Info => infos += 1,
        }
        let (label, rule) = (f.severity.as_str(), f.rule.as_str());
        out.push_str(&format!(
            "{label}  {rule}  {}  {}\n",
            f.path.to_bare_string(),
            f.message
        ));
    }
    out.push_str(&format!(
        "{}, {infos} info, {} checked.\n",
        plural(problems, "problem", "problems"),
        plural(report.notes_checked, "note", "notes")
    ));
    out
}

/// The notes that have a finding, one path per line, each once, in the order
/// of their first finding. A clean wiki gives an empty string.
pub(crate) fn check_paths(report: &WikiReport) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out = String::new();
    for f in &report.findings {
        let path = f.path.to_bare_string();
        if seen.insert(path.clone()) {
            out.push_str(&path);
            out.push('\n');
        }
    }
    out
}

/// A description on one line: whitespace runs, newlines included, become single
/// spaces. A long one is cut at `DESCRIPTION_WIDTH` characters with `...`.
fn one_line(description: &str) -> String {
    let flat = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= DESCRIPTION_WIDTH {
        return flat;
    }
    let cut: String = flat.chars().take(DESCRIPTION_WIDTH - 3).collect();
    format!("{}...", cut.trim_end())
}

/// [`catalogue_text`] of a call for `group`. A group call that finds no
/// page says so, because a wrong or missing folder lists nothing.
pub(crate) fn group_catalogue_text(view: &CatalogueView, group: Option<&VaultPath>) -> String {
    match (view, group) {
        (CatalogueView::Pages(c), Some(group)) if c.total == 0 => {
            format!("No pages in group {group}.\n")
        }
        _ => catalogue_text(view),
    }
}

/// One page per line, or one group per line for the overview.
pub(crate) fn catalogue_text(view: &CatalogueView) -> String {
    match view {
        CatalogueView::Pages(catalogue) => {
            let mut out = String::new();
            for e in &catalogue.entries {
                let description = e.description.as_deref().map(one_line).unwrap_or_default();
                let page_type = e.page_type.as_deref().map(one_line).unwrap_or_default();
                // An empty type keeps its column so descriptions line up. The line
                // itself never ends in spaces.
                let line = format!(
                    "{}  {}  {}  {}",
                    e.path.to_bare_string(),
                    one_line(&e.title),
                    page_type,
                    description
                );
                out.push_str(line.trim_end());
                out.push('\n');
            }
            let shown = catalogue.entries.len();
            if catalogue.total > shown {
                out.push_str(&format!("{shown} of {} pages shown\n", catalogue.total));
            }
            out
        }
        CatalogueView::Overview { groups, total } => {
            let mut out = String::new();
            for g in groups {
                out.push_str(&group_line(g));
                out.push('\n');
            }
            out.push_str(&format!(
                "{} in {}. List one group with the group argument.\n",
                plural(*total, "page", "pages"),
                plural(groups.len(), "group", "groups"),
            ));
            out
        }
    }
}

/// `group <folder>  <n> pages  <description or sample titles>`
fn group_line(g: &CatalogueGroup) -> String {
    let detail = match &g.description {
        Some(description) => one_line(description),
        None if g.sample_titles.is_empty() => String::new(),
        None => {
            let titles: Vec<String> = g.sample_titles.iter().map(|t| one_line(t)).collect();
            format!("titles: {}", titles.join(", "))
        }
    };
    let line = format!(
        "group {}  {}  {}",
        g.folder.to_bare_string(),
        plural(g.pages, "page", "pages"),
        detail
    );
    line.trim_end().to_string()
}

/// The page paths, or the group folders for the overview.
fn catalogue_paths(view: &CatalogueView) -> String {
    match view {
        CatalogueView::Pages(c) => c
            .entries
            .iter()
            .map(|e| format!("{}\n", e.path.to_bare_string()))
            .collect(),
        CatalogueView::Overview { groups, .. } => groups
            .iter()
            .map(|g| format!("{}\n", g.folder.to_bare_string()))
            .collect(),
    }
}

pub(crate) fn index_text(report: &WikiIndexReport) -> String {
    if report.written.is_empty() && report.removed.is_empty() {
        return "The index notes are up to date.\n".to_string();
    }
    let written = report
        .written
        .iter()
        .map(|p| format!("written  {}\n", p.to_bare_string()));
    let removed = report
        .removed
        .iter()
        .map(|p| format!("removed  {}\n", p.to_bare_string()));
    written.chain(removed).collect()
}

pub(crate) fn stamp_text(report: &StampReport) -> String {
    if report.stamped.is_empty() && report.skipped.is_empty() {
        return "Nothing to stamp.\n".to_string();
    }
    let stamped = report
        .stamped
        .iter()
        .map(|p| format!("{}\n", p.to_bare_string()));
    let skipped = report
        .skipped
        .iter()
        .map(|s| format!("skipped  {}  {}\n", s.path.to_bare_string(), s.reason));
    stamped.chain(skipped).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::{Catalogue, CatalogueEntry, WikiFinding, WikiRule};

    fn finding(severity: Severity) -> WikiFinding {
        WikiFinding {
            rule: WikiRule::Orphan,
            severity,
            path: VaultPath::new("/wiki/a.md"),
            message: "m".into(),
        }
    }

    fn report(findings: Vec<WikiFinding>, notes_checked: usize) -> WikiReport {
        WikiReport {
            declared: true,
            notes_checked,
            findings,
        }
    }

    fn outcome(words: usize) -> ClipOutcome {
        ClipOutcome {
            path: VaultPath::new("/sources/2026-11-28-a-page.md"),
            title: "A page".to_string(),
            words,
        }
    }

    #[test]
    fn clip_text_shows_the_word_count() {
        assert_eq!(
            clip_text(&outcome(250)),
            "Saved /sources/2026-11-28-a-page (250 words)\nTitle: A page\n"
        );
        assert_eq!(
            clip_text(&outcome(1)),
            "Saved /sources/2026-11-28-a-page (1 word)\nTitle: A page\n\
             Warning: the page has only 1 word. It may be a login page or a block page. \
             Open the note and make sure that it has the text you wanted.\n"
        );
    }

    #[test]
    fn clip_text_warns_about_a_very_short_page() {
        let text = clip_text(&outcome(8));
        assert!(
            text.contains(
                "Warning: the page has only 8 words. It may be a login page or a block page."
            ),
            "{text}"
        );
        assert!(!clip_text(&outcome(crate::clip::THIN_PAGE_WORDS + 1)).contains("Warning"),);
    }

    #[test]
    fn check_summary_uses_the_singular_for_one() {
        let one = check_text(&report(vec![finding(Severity::Problem)], 1));
        assert!(
            one.ends_with("1 problem, 0 info, 1 note checked.\n"),
            "{one}"
        );
        let two = check_text(&report(
            vec![finding(Severity::Problem), finding(Severity::Problem)],
            2,
        ));
        assert!(
            two.ends_with("2 problems, 0 info, 2 notes checked.\n"),
            "{two}"
        );
        assert_eq!(
            check_text(&report(vec![], 1)),
            "The wiki is clean. 1 note checked.\n"
        );
    }

    #[test]
    fn check_paths_lists_each_note_once_in_finding_order() {
        let at = |rule: WikiRule, path: &str, severity: Severity| WikiFinding {
            rule,
            severity,
            path: VaultPath::new(path),
            message: "m".into(),
        };
        let r = report(
            vec![
                at(WikiRule::Orphan, "/wiki/b.md", Severity::Problem),
                at(WikiRule::Orphan, "/wiki/a.md", Severity::Problem),
                at(WikiRule::MissingProperty, "/wiki/b.md", Severity::Problem),
                at(WikiRule::Unstamped, "/sources/s.md", Severity::Info),
            ],
            5,
        );
        assert_eq!(check_paths(&r), "/wiki/b\n/wiki/a\n/sources/s\n");
        assert_eq!(check_paths(&report(vec![], 5)), "");
    }

    #[test]
    fn a_cut_list_says_how_many_pages_it_shows() {
        let c = pages(vec![entry(None, None), entry(None, None)], 340);
        let text = catalogue_text(&c);
        assert_eq!(text.lines().last(), Some("2 of 340 pages shown"));
        // A whole list has no such line.
        let whole = pages(vec![entry(None, None)], 1);
        assert!(!catalogue_text(&whole).contains("shown"));
    }

    fn group(
        folder: &str,
        description: Option<&str>,
        pages: usize,
        titles: &[&str],
    ) -> CatalogueGroup {
        CatalogueGroup {
            folder: VaultPath::new(folder),
            group_page: None,
            description: description.map(str::to_string),
            pages,
            sample_titles: titles.iter().map(|t| t.to_string()).collect(),
        }
    }

    #[test]
    fn the_overview_shows_the_description_or_the_titles_of_each_group() {
        let view = CatalogueView::Overview {
            groups: vec![
                group("/wiki", None, 2, &["A", "B"]),
                group("/wiki/bees", Some("All about bees"), 2, &[]),
            ],
            total: 5,
        };
        assert_eq!(
            catalogue_text(&view),
            "group /wiki  2 pages  titles: A, B\n\
             group /wiki/bees  2 pages  All about bees\n\
             5 pages in 2 groups. List one group with the group argument.\n"
        );
        assert_eq!(catalogue_paths(&view), "/wiki\n/wiki/bees\n");
    }

    #[test]
    fn the_overview_uses_the_singular_and_has_no_trailing_spaces() {
        let view = CatalogueView::Overview {
            groups: vec![group("/wiki", None, 1, &[])],
            total: 1,
        };
        assert_eq!(
            catalogue_text(&view),
            "group /wiki  1 page\n1 page in 1 group. List one group with the group argument.\n"
        );
    }

    fn pages(entries: Vec<CatalogueEntry>, total: usize) -> CatalogueView {
        CatalogueView::Pages(Catalogue { entries, total })
    }

    #[test]
    fn an_empty_group_call_says_that_the_group_has_no_pages() {
        let empty = pages(vec![], 0);
        let group = VaultPath::new("/wiki/nope");
        assert_eq!(
            group_catalogue_text(&empty, Some(&group)),
            "No pages in group /wiki/nope.\n"
        );
        // A wiki call with no pages still prints nothing.
        assert_eq!(group_catalogue_text(&empty, None), "");
    }

    #[test]
    fn catalogue_text_shows_the_type_column() {
        let c = Catalogue {
            entries: vec![
                CatalogueEntry {
                    path: VaultPath::new("/wiki/a.md"),
                    group: VaultPath::new("/wiki"),
                    title: "A".into(),
                    description: Some("first".into()),
                    page_type: Some("concept".into()),
                },
                CatalogueEntry {
                    path: VaultPath::new("/wiki/b.md"),
                    group: VaultPath::new("/wiki"),
                    title: "B".into(),
                    description: Some("second".into()),
                    page_type: None,
                },
            ],
            total: 2,
        };
        assert_eq!(
            catalogue_text(&CatalogueView::Pages(c)),
            "/wiki/a  A  concept  first\n/wiki/b  B    second\n"
        );
    }

    #[test]
    fn one_line_collapses_newlines_and_runs_of_spaces() {
        assert_eq!(one_line("a  b\n\n  c\td\n"), "a b c d");
    }

    #[test]
    fn one_line_truncates_a_long_description_with_a_marker() {
        let long = "word ".repeat(60);
        let out = one_line(&long);
        assert!(out.chars().count() <= DESCRIPTION_WIDTH);
        assert!(out.ends_with("..."));
        assert_eq!(one_line("short"), "short");
    }

    #[test]
    fn catalogue_text_keeps_each_page_on_one_line() {
        let c = Catalogue {
            entries: vec![CatalogueEntry {
                path: VaultPath::new("/wiki/a.md"),
                group: VaultPath::new("/wiki"),
                title: "A".into(),
                description: Some("first\nsecond".into()),
                page_type: None,
            }],
            total: 1,
        };
        assert_eq!(
            catalogue_text(&CatalogueView::Pages(c)),
            "/wiki/a  A    first second\n"
        );
    }

    fn entry(description: Option<&str>, page_type: Option<&str>) -> CatalogueEntry {
        CatalogueEntry {
            path: VaultPath::new("/wiki/a.md"),
            group: VaultPath::new("/wiki"),
            title: "A".into(),
            description: description.map(str::to_string),
            page_type: page_type.map(str::to_string),
        }
    }

    #[test]
    fn catalogue_text_has_no_trailing_whitespace() {
        for (description, page_type) in [
            (None, None),
            (None, Some("concept")),
            (Some("s"), None),
            (Some("  "), None),
        ] {
            let c = Catalogue {
                entries: vec![entry(description, page_type)],
                total: 1,
            };
            let text = catalogue_text(&CatalogueView::Pages(c));
            for line in text.lines() {
                assert_eq!(line, line.trim_end(), "{description:?} {page_type:?}");
            }
        }
        let c = Catalogue {
            entries: vec![entry(None, Some("concept"))],
            total: 1,
        };
        assert_eq!(
            catalogue_text(&CatalogueView::Pages(c)),
            "/wiki/a  A  concept\n"
        );
    }

    #[test]
    fn one_line_truncates_at_a_multi_byte_character_without_panicking() {
        // Three bytes per character.
        let three = "\u{20ac}".repeat(300);
        let out = one_line(&three);
        assert_eq!(out.chars().count(), DESCRIPTION_WIDTH);
        assert!(out.ends_with("..."));
        // A 4-byte emoji sits exactly at the cut.
        let cut = DESCRIPTION_WIDTH - 3;
        let emoji = format!("{}\u{1F600}{}", "a".repeat(cut - 1), "b".repeat(50));
        let out = one_line(&emoji);
        assert!(out.contains('\u{1F600}'));
        assert!(out.ends_with("..."));
        // An emoji just past the cut is dropped whole.
        let past = format!("{}\u{1F600}{}", "a".repeat(cut), "b".repeat(50));
        let out = one_line(&past);
        assert!(!out.contains('\u{1F600}'));
        assert!(out.ends_with("..."));
    }
}
