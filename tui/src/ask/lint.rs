//! The lint run of an Ask question.
//!
//! A lint turn runs `wiki check` in the app and sends its report with a
//! fixed question. `capped()` on the report applies the limits. This module
//! has no GUI or terminal code. Core reads every file.

use std::fmt;
use std::time::Duration;

use kimun_core::nfs::VaultPath;
use kimun_core::{NoteVault, WikiReport};

use super::wiki_check::{CheckError, check_within, is_explain_only, rule_counts};

pub use crate::agent::context::{LintReport, RuleCount};

/// How long the wiki check may run before the lint turn fails.
pub const LINT_LIMIT: Duration = Duration::from_secs(30);
/// How a lint run relates to the wiki lint report.
///
/// - `Typed`: the user typed the word `lint`. In a wiki vault the job runs
///   the check and sends the report. In any other vault it is a normal
///   question with the typed text.
/// - `Command`: the user chose the lint command. The job runs the check, and
///   a vault without a wiki fails the turn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LintMode {
    Typed,
    Command,
}

/// The question the user sees for a lint turn started from the leader menu.
pub const LINT_TITLE: &str = "Lint wiki";
/// The question text the in-app agent gets for a lint turn, with the lint
/// report.
pub const LINT_QUESTION: &str = "Lint this wiki using the lint report that came with this request. Say what it found, grouped by rule.";

/// How many notes one lint turn links for review.
const MAX_REVIEW: usize = 10;

/// Whether the text is the word `lint` alone, in any case.
pub fn is_lint_word(text: &str) -> bool {
    text.trim().eq_ignore_ascii_case("lint")
}

/// Why a lint run did not produce a report.
#[derive(Debug, Clone, PartialEq)]
pub enum LintError {
    NoWiki,
    TimedOut,
    Failed(String),
}

impl fmt::Display for LintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LintError::NoWiki => write!(f, "This vault has no wiki. Lint needs a wiki."),
            LintError::TimedOut => write!(
                f,
                "The wiki check took longer than 30 seconds, so Kimün stopped it. Try again."
            ),
            LintError::Failed(reason) => write!(f, "The wiki check failed: {reason}"),
        }
    }
}

/// The report of a check: every finding, in report order. Nothing is cut
/// here: `capped()` on the report applies the limits and counts what it
/// leaves out.
pub fn summarize(report: &WikiReport) -> LintReport {
    LintReport {
        notes_checked: report.notes_checked,
        counts: rule_counts(report),
        findings: report.findings.clone(),
        left_out: 0,
    }
}

/// The distinct paths of the findings of the explain-only rules, in report
/// order, at most 10.
pub fn review_paths(report: &WikiReport) -> Vec<VaultPath> {
    let mut paths: Vec<VaultPath> = Vec::new();
    for f in &report.findings {
        if paths.len() == MAX_REVIEW {
            break;
        }
        if is_explain_only(f.rule) && !paths.contains(&f.path) {
            paths.push(f.path.clone());
        }
    }
    paths
}

/// One lint run: the report, and the notes to link.
#[derive(Debug, Clone, PartialEq)]
pub struct LintRun {
    pub report: LintReport,
    pub review: Vec<VaultPath>,
}

/// Run `wiki check` fresh and summarize its report. The check runs in its own
/// task and stops when `limit` passes.
pub async fn build_report(vault: &NoteVault, limit: Duration) -> Result<LintRun, LintError> {
    match vault.wiki_declaration().await {
        Ok(Some(_)) => {}
        Ok(None) => return Err(LintError::NoWiki),
        Err(e) => return Err(LintError::Failed(e.to_string())),
    }
    match check_within(vault, limit).await {
        Ok(report) => Ok(LintRun {
            review: review_paths(&report),
            report: summarize(&report),
        }),
        Err(CheckError::Failed(reason)) => Err(LintError::Failed(reason)),
        Err(CheckError::TimedOut) => Err(LintError::TimedOut),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_vault;
    use kimun_core::nfs::VaultPath;
    use kimun_core::{Severity, WikiFinding, WikiInitOptions, WikiRule};

    fn finding(rule: WikiRule, name: &str, message: &str) -> WikiFinding {
        WikiFinding {
            rule,
            severity: Severity::Problem,
            path: VaultPath::new(format!("/wiki/{name}.md")),
            message: message.into(),
        }
    }

    #[test]
    fn summarize_caps_per_rule_and_in_total_and_counts_left_out() {
        let mut findings: Vec<WikiFinding> = (0..15)
            .map(|i| finding(WikiRule::Orphan, &format!("o{i}"), "orphan"))
            .collect();
        findings.push(finding(WikiRule::StalePage, "old", "stale"));
        let report = WikiReport {
            declared: true,
            notes_checked: 40,
            findings,
        };
        let out = summarize(&report).capped();
        assert_eq!(out.notes_checked, 40);
        assert_eq!(out.findings.len(), 11);
        assert_eq!(out.left_out, 5);
        assert_eq!(out.counts[0].rule, WikiRule::Orphan);
        assert_eq!(out.counts[0].count, 15);
        assert_eq!(out.counts[1].rule, WikiRule::StalePage);
        assert_eq!(out.findings[10].rule, WikiRule::StalePage);
        assert_eq!(out.findings[0].path, VaultPath::new("/wiki/o0.md"));
        assert_eq!(out.findings[0].severity, Severity::Problem);

        let many: Vec<WikiFinding> = (0..60)
            .map(|i| {
                let rule = [
                    WikiRule::Orphan,
                    WikiRule::UnresolvedLink,
                    WikiRule::MissingProperty,
                    WikiRule::StalePage,
                    WikiRule::Unstamped,
                    WikiRule::MissingSource,
                ][i % 6];
                finding(rule, &format!("n{i}"), "m")
            })
            .collect();
        let out = summarize(&WikiReport {
            declared: true,
            notes_checked: 60,
            findings: many,
        })
        .capped();
        assert_eq!(out.findings.len(), 50);
        assert_eq!(out.left_out, 10);
        assert_eq!(out.counts.iter().map(|c| c.count).sum::<usize>(), 60);
    }

    #[test]
    fn summarize_keeps_every_finding_whole() {
        let findings: Vec<WikiFinding> = (0..60)
            .map(|i| finding(WikiRule::Orphan, &format!("o{i}"), &"é".repeat(400)))
            .collect();
        let out = summarize(&report_of(findings));
        assert_eq!(out.findings.len(), 60);
        assert_eq!(out.left_out, 0);
        assert_eq!(out.findings[0].message.chars().count(), 400);
    }

    fn report_of(findings: Vec<WikiFinding>) -> WikiReport {
        WikiReport {
            declared: true,
            notes_checked: 1,
            findings,
        }
    }

    #[test]
    fn review_paths_keeps_only_the_explain_only_rules_in_report_order() {
        let report = report_of(vec![
            finding(WikiRule::Orphan, "o", "m"),
            finding(WikiRule::MissingSource, "b", "m"),
            finding(WikiRule::Unstamped, "u", "m"),
            finding(WikiRule::StalePage, "a", "m"),
            finding(WikiRule::SourceModified, "c", "m"),
        ]);
        assert_eq!(
            review_paths(&report),
            vec![
                VaultPath::new("/wiki/b.md"),
                VaultPath::new("/wiki/a.md"),
                VaultPath::new("/wiki/c.md"),
            ]
        );
    }

    #[test]
    fn review_paths_has_no_duplicates_and_at_most_ten() {
        let mut findings = vec![
            finding(WikiRule::StalePage, "a", "m"),
            finding(WikiRule::MissingSource, "a", "m"),
        ];
        findings.extend((0..20).map(|i| finding(WikiRule::StalePage, &format!("n{i}"), "m")));
        let out = review_paths(&report_of(findings));
        assert_eq!(out.len(), 10);
        assert_eq!(out[0], VaultPath::new("/wiki/a.md"));
        assert_eq!(out[1], VaultPath::new("/wiki/n0.md"));
        let mut distinct = out.clone();
        distinct.dedup();
        assert_eq!(distinct.len(), 10);
    }

    #[test]
    fn summarize_cuts_a_long_message_on_a_character_boundary() {
        let report = WikiReport {
            declared: true,
            notes_checked: 1,
            findings: vec![finding(WikiRule::Orphan, "a", &"é".repeat(400))],
        };
        let out = summarize(&report).capped();
        assert_eq!(out.findings[0].message.chars().count(), 300);
    }

    #[test]
    fn summarize_cuts_a_long_path_on_a_character_boundary() {
        let name = "é".repeat(600);
        let report = WikiReport {
            declared: true,
            notes_checked: 1,
            findings: vec![finding(WikiRule::Orphan, &name, "m")],
        };
        // A `VaultPath` holds no string to cut, so the render cuts it.
        let text = summarize(&report).capped().render();
        let line = text.lines().find(|l| l.starts_with("orphan ")).unwrap();
        let path = line.split(' ').nth(1).unwrap();
        assert_eq!(path.chars().count(), 500);
    }

    #[test]
    fn the_lint_question_is_pinned_and_offers_no_fixes() {
        assert_eq!(
            LINT_QUESTION,
            "Lint this wiki using the lint report that came with this request. Say what it found, grouped by rule."
        );
        assert!(!LINT_QUESTION.contains("propose"));
        assert!(!LINT_QUESTION.contains("fix"));
    }

    #[test]
    fn summarize_of_a_clean_report_is_empty_with_notes_checked() {
        let out = summarize(&WikiReport {
            declared: true,
            notes_checked: 9,
            findings: vec![],
        });
        assert_eq!(
            out,
            LintReport {
                notes_checked: 9,
                ..Default::default()
            }
        );
    }

    #[test]
    fn is_lint_word_accepts_any_case_and_surrounding_spaces_and_nothing_else() {
        for yes in ["lint", " Lint ", "LINT"] {
            assert!(is_lint_word(yes), "{yes}");
        }
        for no in ["lint the wiki", "linting", "", "  "] {
            assert!(!is_lint_word(no), "{no}");
        }
    }

    #[test]
    fn the_errors_say_what_happened() {
        assert_eq!(
            LintError::NoWiki.to_string(),
            "This vault has no wiki. Lint needs a wiki."
        );
        assert_eq!(
            LintError::TimedOut.to_string(),
            "The wiki check took longer than 30 seconds, so Kimün stopped it. Try again."
        );
        assert_eq!(
            LintError::Failed("boom".into()).to_string(),
            "The wiki check failed: boom"
        );
    }

    #[tokio::test]
    async fn build_report_without_a_wiki_is_no_wiki() {
        let vault = temp_vault("lint").await;
        assert_eq!(
            build_report(&vault, LINT_LIMIT).await,
            Err(LintError::NoWiki)
        );
    }

    #[tokio::test]
    async fn build_report_finds_an_orphan_in_a_wiki_vault() {
        let vault = temp_vault("lint").await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        vault
            .save_note(&VaultPath::new("/wiki/lonely.md"), "Nobody links here.")
            .await
            .unwrap();
        let report = build_report(&vault, LINT_LIMIT).await.unwrap().report;
        let orphan = report
            .findings
            .iter()
            .find(|f| f.rule == WikiRule::Orphan && f.path == VaultPath::new("/wiki/lonely.md"))
            .unwrap_or_else(|| panic!("no orphan finding: {report:?}"));
        assert!(!orphan.message.is_empty());
        assert!(report.counts.iter().any(|c| c.rule == WikiRule::Orphan));
        assert!(report.notes_checked > 0);
    }

    #[tokio::test]
    async fn build_report_times_out() {
        let vault = temp_vault("lint").await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        assert_eq!(
            build_report(&vault, Duration::ZERO).await,
            Err(LintError::TimedOut)
        );
    }
}
