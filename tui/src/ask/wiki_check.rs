//! The wiki check code that the vault context and the lint turn share.
//!
//! Both run `wiki check` under a time limit and count its findings per rule.
//! Both also treat the same three rules as explain-only. This module has no
//! GUI or terminal code.

use std::time::Duration;

use kimun_core::{NoteVault, WikiReport, WikiRule};

use crate::server_client::dto::RuleCount;

/// The rules whose findings have no fix card: they say a page may be wrong.
/// The lint answer explains them and the turn links the notes. The vault
/// context also lists them before the other findings.
pub const EXPLAIN_ONLY: [WikiRule; 3] = [
    WikiRule::StalePage,
    WikiRule::SourceModified,
    WikiRule::MissingSource,
];

/// Whether `rule` is one of the [`EXPLAIN_ONLY`] rules.
pub fn is_explain_only(rule: WikiRule) -> bool {
    EXPLAIN_ONLY.contains(&rule)
}

/// Why a bounded wiki check gave no report.
#[derive(Debug, Clone, PartialEq)]
pub enum CheckError {
    /// The check did not finish before the limit. The check was stopped.
    TimedOut,
    /// The check, or the task that ran it, failed. It holds the reason.
    Failed(String),
}

/// Run `wiki check` in its own task and stop it when `limit` passes.
pub async fn check_within(vault: &NoteVault, limit: Duration) -> Result<WikiReport, CheckError> {
    let checker = vault.clone();
    let task = tokio::spawn(async move { checker.wiki_check().await });
    // Dropping a JoinHandle does not stop its task, so keep a way to abort it.
    let abort = task.abort_handle();
    match tokio::time::timeout(limit, task).await {
        Ok(Ok(Ok(report))) => Ok(report),
        Ok(Ok(Err(e))) => Err(CheckError::Failed(e.to_string())),
        Ok(Err(e)) => Err(CheckError::Failed(e.to_string())),
        Err(_) => {
            abort.abort();
            Err(CheckError::TimedOut)
        }
    }
}

/// The findings per rule, in the order the rules first appear in the report.
pub fn rule_counts(report: &WikiReport) -> Vec<RuleCount> {
    let mut counts: Vec<RuleCount> = Vec::new();
    for finding in &report.findings {
        let rule = finding.rule.as_str();
        match counts.iter_mut().find(|c| c.rule == rule) {
            Some(count) => count.count += 1,
            None => counts.push(RuleCount {
                rule: rule.to_string(),
                count: 1,
            }),
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_vault;
    use kimun_core::nfs::VaultPath;
    use kimun_core::{Severity, WikiFinding};

    fn finding(rule: WikiRule, name: &str) -> WikiFinding {
        WikiFinding {
            rule,
            severity: Severity::Problem,
            path: VaultPath::new(format!("/wiki/{name}.md")),
            message: String::new(),
        }
    }

    #[test]
    fn the_explain_only_rules_are_the_core_rule_names() {
        let names: Vec<&str> = EXPLAIN_ONLY.iter().map(|r| r.as_str()).collect();
        assert_eq!(names, ["stale_page", "source_modified", "missing_source"]);
        assert!(is_explain_only(WikiRule::StalePage));
        assert!(!is_explain_only(WikiRule::Orphan));
    }

    #[test]
    fn rule_counts_keep_first_seen_order() {
        let report = WikiReport {
            declared: true,
            notes_checked: 4,
            findings: vec![
                finding(WikiRule::StalePage, "a"),
                finding(WikiRule::Orphan, "b"),
                finding(WikiRule::StalePage, "c"),
            ],
        };
        let counts = rule_counts(&report);
        assert_eq!(counts.len(), 2);
        assert_eq!(
            (counts[0].rule.as_str(), counts[0].count),
            ("stale_page", 2)
        );
        assert_eq!((counts[1].rule.as_str(), counts[1].count), ("orphan", 1));
    }

    #[tokio::test]
    async fn a_zero_limit_times_out() {
        let vault = temp_vault("wiki_check").await;
        assert_eq!(
            check_within(&vault, Duration::ZERO).await.unwrap_err(),
            CheckError::TimedOut
        );
    }
}
