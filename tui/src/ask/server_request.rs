//! The server's request types, made from the agent's. The Ask job builds the
//! agent types (vault context, lint report, ingest source) and only the server
//! arm of `jobs::answer` converts them here. Each conversion applies the
//! agent's `capped()` first, so the server gets the same limited content the
//! agent sees. The two sides have the same fields; the agent types are kept
//! apart so the agent module stays extractable.

use crate::agent::catalogue::Catalogue;
use crate::agent::context as agent;
use crate::server_client::dto;

/// The server's vault context: the capped wiki facts of `ctx`. The server
/// has no field for the folder tree, so the tree is left out.
pub fn vault_context(ctx: &agent::VaultContext) -> dto::VaultContext {
    let c = ctx.clone().capped();
    let d = c.declaration;
    dto::VaultContext {
        declaration: dto::Declaration {
            sources: d.sources,
            wiki: d.wiki,
            log: d.log,
            schema: d.schema,
            required_properties: d.required_properties,
        },
        schema: c.schema,
        check: c.check.map(|check| dto::CheckSummary {
            counts: check.counts.into_iter().map(rule_count).collect(),
            findings: check
                .findings
                .into_iter()
                .map(|f| dto::Finding {
                    rule: f.rule,
                    severity: f.severity,
                    path: f.path,
                })
                .collect(),
        }),
        catalogue: c.catalogue.map(catalogue),
    }
}

fn catalogue(cat: Catalogue) -> dto::ContextCatalogue {
    dto::ContextCatalogue {
        entries: cat
            .entries
            .into_iter()
            .map(|e| dto::ContextEntry {
                path: e.path,
                title: e.title,
                summary: e.description,
                group: e.group,
            })
            .collect(),
        groups: cat
            .groups
            .into_iter()
            .map(|g| dto::ContextGroup {
                folder: g.folder,
                summary: g.description,
                pages: g.pages,
                sample_titles: g.sample_titles,
            })
            .collect(),
        total: cat.total,
    }
}

fn rule_count(c: agent::RuleCount) -> dto::RuleCount {
    dto::RuleCount {
        rule: c.rule,
        count: c.count,
    }
}

/// The server's lint report: the capped report `r`.
pub fn lint_report(r: &agent::LintReport) -> dto::LintReport {
    let r = r.clone().capped();
    dto::LintReport {
        notes_checked: r.notes_checked,
        counts: r.counts.into_iter().map(rule_count).collect(),
        findings: r
            .findings
            .into_iter()
            .map(|f| dto::LintFinding {
                rule: f.rule,
                severity: f.severity,
                path: f.path,
                message: f.message,
            })
            .collect(),
        left_out: r.left_out,
    }
}

/// The server's ingest source: the capped source `s`.
pub fn ingest_source(s: &agent::IngestSource) -> dto::IngestSource {
    let s = s.clone().capped();
    dto::IngestSource {
        title: s.title,
        path: s.path,
        text: s.text,
        truncated: s.truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::context::{CheckSummary, Declaration, Finding, RuleCount, VaultContext};

    fn agent_finding(rule: &str, severity: &str, path: &str) -> Finding {
        Finding {
            rule: rule.into(),
            severity: severity.into(),
            path: path.into(),
        }
    }

    fn dto_finding(rule: &str, severity: &str, path: &str) -> dto::Finding {
        dto::Finding {
            rule: rule.into(),
            severity: severity.into(),
            path: path.into(),
        }
    }

    fn lint_finding(i: usize) -> agent::LintFinding {
        agent::LintFinding {
            rule: "orphan".into(),
            severity: "problem".into(),
            path: format!("/wiki/o{i}.md"),
            message: "m".into(),
        }
    }

    /// Each conversion keeps every field and applies the limits the old
    /// builders applied: 20 check findings with the problems first, 10 lint
    /// findings for one rule, 30000 characters of source text. The old
    /// builders gave the same dto for a vault over the same limits before
    /// they were removed.
    #[test]
    fn server_request_converts_every_field_within_the_limits() {
        let mut findings: Vec<Finding> = (0..20)
            .map(|i| agent_finding("orphan", "info", &format!("/wiki/o{i}.md")))
            .collect();
        findings.push(agent_finding("stale_page", "problem", "/wiki/old.md"));
        let ctx = VaultContext {
            declaration: Declaration {
                sources: "/sources".into(),
                wiki: "/wiki".into(),
                log: "/wiki/log.md".into(),
                schema: "/wiki/schema.md".into(),
                required_properties: vec!["summary".into()],
            },
            schema: Some("Pages are short.".into()),
            check: Some(CheckSummary {
                counts: vec![RuleCount {
                    rule: "orphan".into(),
                    count: 20,
                }],
                findings,
            }),
            catalogue: Some(Catalogue {
                entries: vec![crate::agent::catalogue::CatalogueEntry {
                    path: "/wiki/a.md".into(),
                    title: "A".into(),
                    description: Some("about a".into()),
                    group: "/wiki".into(),
                }],
                groups: vec![crate::agent::catalogue::CatalogueGroup {
                    folder: "/wiki/g".into(),
                    description: None,
                    pages: 3,
                    sample_titles: vec!["B".into()],
                }],
                total: 4,
            }),
            folder_tree: Some("/wiki (4)".into()),
        };
        let mut expected_findings = vec![dto_finding("stale_page", "problem", "/wiki/old.md")];
        expected_findings
            .extend((0..19).map(|i| dto_finding("orphan", "info", &format!("/wiki/o{i}.md"))));
        assert_eq!(
            vault_context(&ctx),
            dto::VaultContext {
                declaration: dto::Declaration {
                    sources: "/sources".into(),
                    wiki: "/wiki".into(),
                    log: "/wiki/log.md".into(),
                    schema: "/wiki/schema.md".into(),
                    required_properties: vec!["summary".into()],
                },
                schema: Some("Pages are short.".into()),
                check: Some(dto::CheckSummary {
                    counts: vec![dto::RuleCount {
                        rule: "orphan".into(),
                        count: 20,
                    }],
                    findings: expected_findings,
                }),
                catalogue: Some(dto::ContextCatalogue {
                    entries: vec![dto::ContextEntry {
                        path: "/wiki/a.md".into(),
                        title: "A".into(),
                        summary: Some("about a".into()),
                        group: "/wiki".into(),
                    }],
                    groups: vec![dto::ContextGroup {
                        folder: "/wiki/g".into(),
                        summary: None,
                        pages: 3,
                        sample_titles: vec!["B".into()],
                    }],
                    total: 4,
                }),
            }
        );

        let report = agent::LintReport {
            notes_checked: 12,
            counts: vec![RuleCount {
                rule: "orphan".into(),
                count: 11,
            }],
            findings: (0..11).map(lint_finding).collect(),
            left_out: 0,
        };
        assert_eq!(
            lint_report(&report),
            dto::LintReport {
                notes_checked: 12,
                counts: vec![dto::RuleCount {
                    rule: "orphan".into(),
                    count: 11,
                }],
                findings: (0..10)
                    .map(|i| dto::LintFinding {
                        rule: "orphan".into(),
                        severity: "problem".into(),
                        path: format!("/wiki/o{i}.md"),
                        message: "m".into(),
                    })
                    .collect(),
                left_out: 1,
            }
        );

        let source = agent::IngestSource {
            title: "Long".into(),
            path: "/notes/long.md".into(),
            text: "é".repeat(30_001),
            truncated: false,
        };
        assert_eq!(
            ingest_source(&source),
            dto::IngestSource {
                title: "Long".into(),
                path: "/notes/long.md".into(),
                text: "é".repeat(30_000),
                truncated: true,
            }
        );
    }

    #[test]
    fn the_json_has_the_field_names_of_the_server() {
        let ctx = VaultContext {
            declaration: Declaration {
                sources: "/sources".into(),
                wiki: "/wiki".into(),
                log: "/wiki/log.md".into(),
                schema: "/wiki/schema.md".into(),
                required_properties: vec!["summary".into()],
            },
            schema: Some("Notes.".into()),
            catalogue: None,
            folder_tree: None,
            check: Some(CheckSummary {
                counts: vec![RuleCount {
                    rule: "stale_page".into(),
                    count: 2,
                }],
                findings: vec![Finding {
                    rule: "stale_page".into(),
                    severity: "problem".into(),
                    path: "/wiki/bees.md".into(),
                }],
            }),
        };
        let json: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&vault_context(&ctx)).unwrap()).unwrap();
        let keys = |v: &serde_json::Value| {
            let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        assert_eq!(keys(&json), ["check", "declaration", "schema"]);
        assert_eq!(
            keys(&json["declaration"]),
            ["log", "required_properties", "schema", "sources", "wiki"]
        );
        assert_eq!(keys(&json["check"]), ["counts", "findings"]);
        assert_eq!(keys(&json["check"]["counts"][0]), ["count", "rule"]);
        assert_eq!(
            keys(&json["check"]["findings"][0]),
            ["path", "rule", "severity"]
        );
        assert_eq!(json["check"]["findings"][0]["severity"], "problem");
        let none = VaultContext {
            schema: None,
            check: None,
            ..ctx
        };
        assert_eq!(
            keys(&serde_json::to_value(vault_context(&none)).unwrap()),
            ["declaration"]
        );
    }
}
