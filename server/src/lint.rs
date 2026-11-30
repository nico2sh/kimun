//! The lint report of an Ask question.
//!
//! The app runs `wiki check` and sends a capped report with the question.
//! The server does not trust the sizes. `capped` applies every limit again,
//! and `render` turns the report into prompt text.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::vault_context::RuleCount;

/// The most findings for one rule.
pub const MAX_PER_RULE: usize = 10;
/// The most findings in all.
pub const MAX_TOTAL: usize = 50;
/// The most characters of one message.
pub const MAX_MESSAGE_CHARS: usize = 300;
/// The most characters of one path.
pub const MAX_PATH_CHARS: usize = 500;
const MAX_RULE_CHARS: usize = 40;
const MAX_COUNTS: usize = 50;

/// One finding of `wiki check`.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct LintFinding {
    pub rule: String,
    pub severity: String,
    pub path: String,
    pub message: String,
}

/// The result of one `wiki check` run, capped.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct LintReport {
    #[serde(default)]
    pub notes_checked: usize,
    #[serde(default)]
    pub counts: Vec<RuleCount>,
    #[serde(default)]
    pub findings: Vec<LintFinding>,
    /// The findings that the report does not list.
    #[serde(default)]
    pub left_out: usize,
}

pub(crate) fn cut_chars(text: &mut String, max: usize) {
    if let Some((index, _)) = text.char_indices().nth(max) {
        text.truncate(index);
    }
}

/// Put a field on one line. A line break would start a new line of prompt
/// text above the server rules.
pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

impl LintReport {
    /// Apply every limit again. The order of the findings stays.
    pub fn capped(mut self) -> LintReport {
        let input = self.findings.len();
        let mut per_rule: HashMap<String, usize> = HashMap::new();
        let mut kept = Vec::new();
        for mut f in std::mem::take(&mut self.findings) {
            if kept.len() >= MAX_TOTAL {
                break;
            }
            cut_chars(&mut f.rule, MAX_RULE_CHARS);
            let seen = per_rule.entry(f.rule.clone()).or_insert(0);
            if *seen >= MAX_PER_RULE {
                continue;
            }
            *seen += 1;
            cut_chars(&mut f.severity, MAX_RULE_CHARS);
            cut_chars(&mut f.path, MAX_PATH_CHARS);
            cut_chars(&mut f.message, MAX_MESSAGE_CHARS);
            kept.push(f);
        }
        self.left_out = self.left_out.saturating_add(input - kept.len());
        self.findings = kept;
        self.counts.truncate(MAX_COUNTS);
        for c in &mut self.counts {
            cut_chars(&mut c.rule, MAX_RULE_CHARS);
        }
        self
    }

    /// The prompt block.
    pub fn render(&self) -> String {
        let mut out = format!("Notes checked: {}\n", self.notes_checked);
        if self.counts.is_empty() && self.findings.is_empty() && self.left_out == 0 {
            out.push_str("No findings. The wiki check found nothing.\n");
            return out;
        }
        for c in &self.counts {
            out.push_str(&format!("{}: {}\n", one_line(&c.rule), c.count));
        }
        for f in &self.findings {
            out.push_str(&format!(
                "{} {} ({}): {}\n",
                one_line(&f.rule),
                one_line(&f.path),
                one_line(&f.severity),
                one_line(&f.message)
            ));
        }
        if self.left_out > 0 {
            out.push_str(&format!("left out: {} findings\n", self.left_out));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(rule: &str, i: usize) -> LintFinding {
        LintFinding {
            rule: rule.into(),
            severity: "problem".into(),
            path: format!("/wiki/{rule}{i}.md"),
            message: format!("message {i}"),
        }
    }

    #[test]
    fn capped_keeps_at_most_ten_findings_for_each_rule_and_fifty_in_total() {
        let findings: Vec<_> = (0..60)
            .map(|i| finding(["a", "b", "c"][i % 3], i))
            .collect();
        let out = LintReport {
            findings,
            left_out: 5,
            ..Default::default()
        }
        .capped();
        assert_eq!(out.findings.len(), 30);
        for r in ["a", "b", "c"] {
            assert_eq!(out.findings.iter().filter(|f| f.rule == r).count(), 10);
        }
        assert_eq!(out.left_out, 5 + 30);

        let many: Vec<_> = (0..60).map(|i| finding(&format!("r{i}"), i)).collect();
        let out = LintReport {
            findings: many,
            ..Default::default()
        }
        .capped();
        assert_eq!(out.findings.len(), MAX_TOTAL);
        assert_eq!(out.left_out, 10);
    }

    #[test]
    fn capped_keeps_the_order_of_the_findings() {
        let findings: Vec<_> = (0..8).map(|i| finding(["b", "a"][i % 2], i)).collect();
        let out = LintReport {
            findings: findings.clone(),
            ..Default::default()
        }
        .capped();
        assert_eq!(out.findings, findings);
        assert_eq!(out.left_out, 0);
    }

    #[test]
    fn capped_cuts_a_long_message_on_a_character_boundary() {
        let mut f = finding("a", 0);
        f.message = "é".repeat(400);
        f.path = "é".repeat(600);
        let out = LintReport {
            findings: vec![f],
            ..Default::default()
        }
        .capped();
        assert_eq!(out.findings[0].message.chars().count(), MAX_MESSAGE_CHARS);
        assert_eq!(out.findings[0].path.chars().count(), MAX_PATH_CHARS);
    }

    #[test]
    fn render_lists_counts_findings_and_what_was_left_out() {
        let report = LintReport {
            notes_checked: 12,
            counts: vec![RuleCount {
                rule: "stale_page".into(),
                count: 3,
            }],
            findings: vec![LintFinding {
                rule: "stale_page".into(),
                severity: "problem".into(),
                path: "/wiki/bees.md".into(),
                message: "the source changed".into(),
            }],
            left_out: 2,
        };
        let text = report.render();
        assert!(text.contains("12"), "{text}");
        assert!(text.contains("stale_page: 3\n"), "{text}");
        assert!(
            text.contains("stale_page /wiki/bees.md (problem): the source changed\n"),
            "{text}"
        );
        assert!(text.contains("left out: 2 findings"), "{text}");
        let none = LintReport {
            left_out: 0,
            ..report
        };
        assert!(!none.render().contains("left out"));
    }

    #[test]
    fn render_of_an_empty_report_says_there_are_no_findings() {
        let text = LintReport {
            notes_checked: 7,
            ..Default::default()
        }
        .render();
        assert!(
            text.contains("notes_checked") || text.contains("Notes checked"),
            "{text}"
        );
        assert!(text.contains("7"), "{text}");
        assert!(text.to_lowercase().contains("no findings"), "{text}");
    }

    #[test]
    fn render_of_a_report_with_only_left_out_findings_does_not_say_none_were_found() {
        let text = LintReport {
            left_out: 4,
            ..Default::default()
        }
        .render();
        assert!(text.contains("left out: 4 findings"), "{text}");
        assert!(!text.to_lowercase().contains("no findings"), "{text}");
    }

    #[test]
    fn render_keeps_a_message_with_line_breaks_on_one_line() {
        let mut f = finding("a", 0);
        f.message = "one\ntwo\rthree\tfour\u{2028}five\u{2029}six".into();
        let text = LintReport {
            findings: vec![f],
            ..Default::default()
        }
        .render();
        let line = text.lines().find(|l| l.starts_with("a ")).expect("line");
        assert!(line.ends_with("one two three four five six"), "{text}");
        assert_eq!(text.lines().count(), 2, "{text}");
        for c in ['\r', '\t', '\u{2028}', '\u{2029}'] {
            assert!(!text.contains(c), "{text:?}");
        }
    }

    /// The wire form of a report. The TUI test
    /// `the_lint_fixture_parses_on_both_sides` (tui/src/server_client/dto.rs)
    /// reads the same file, so a field renamed on one side only fails a test.
    const FIXTURE: &str = include_str!("lint_fixture.json");

    #[test]
    fn the_shared_fixture_parses_and_keeps_every_field() {
        let report: LintReport = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(report.notes_checked, 12);
        assert_eq!(report.counts.len(), 2);
        assert_eq!(report.findings.len(), 2);
        assert_eq!(report.findings[0].message, "no page links to this page");
        assert_eq!(report.left_out, 3);
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        assert_eq!(serde_json::to_value(&report).unwrap(), fixture);
    }

    #[test]
    fn a_report_parses_when_fields_are_missing() {
        let report: LintReport = serde_json::from_str("{}").unwrap();
        assert_eq!(report, LintReport::default());
    }
}
