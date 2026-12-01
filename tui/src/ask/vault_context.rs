//! The vault context of an Ask question.
//!
//! When the vault is a wiki, the app sends the wiki facts with the question.
//! The facts are the declaration, the schema note and a short summary of
//! `wiki check`. The server reads them as its own `VaultContext`, so the field
//! names here must match the server type. This module has no GUI or terminal
//! code. Core reads every file.

use std::time::Duration;

use kimun_core::{CatalogueView, NoteVault, Severity, WikiDeclaration, WikiReport, WikiRule};

use super::wiki_check::{check_within, is_explain_only, rule_counts};

// The wire types live with the other request types of the server client.
pub use crate::server_client::dto::{CheckSummary, Declaration, Finding, RuleCount, VaultContext};
use crate::server_client::dto::{ContextCatalogue, ContextEntry, ContextGroup};

/// How long the wiki check may run before the summary is left out.
pub const CHECK_LIMIT: Duration = Duration::from_secs(2);
/// The most characters of schema text.
pub const MAX_SCHEMA_CHARS: usize = 8000;
/// The text that ends a cut schema. It is the mark of the server.
const CUT_MARK: &str = "\n[The schema text was cut here.]";
/// The most findings in the summary.
pub const MAX_FINDINGS: usize = 20;
/// The most catalogue entries sent. It equals the cap of the server.
pub const MAX_CATALOGUE_ENTRIES: usize = 1000;

/// The context and the declaration it came from.
#[derive(Clone, Debug)]
pub struct BuiltContext {
    pub context: VaultContext,
    pub declaration: WikiDeclaration,
}

/// Cut `text` to at most `max` characters, the cut mark included. It prefers
/// the last line break that leaves room for the mark. A text with no such line
/// break is cut on a character boundary.
fn cut_schema(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let budget = max.saturating_sub(CUT_MARK.chars().count());
    let limit = text
        .char_indices()
        .nth(budget)
        .map_or(text.len(), |(index, _)| index);
    // A cut right before a line break keeps the whole last line.
    let end = if text.as_bytes()[limit] == b'\n' {
        limit
    } else {
        match text[..limit].rfind('\n') {
            Some(line_end) if line_end > 0 => line_end,
            _ => limit,
        }
    };
    let mut cut = text[..end].to_string();
    cut.push_str(CUT_MARK);
    cut
}

/// How early a finding goes in the summary. Findings that tell the model a
/// page may be wrong come first, then the other problems, then notes.
fn trust_rank(rule: WikiRule, severity: Severity) -> u8 {
    if is_explain_only(rule) {
        0
    } else if severity == Severity::Problem {
        1
    } else {
        2
    }
}

fn summarize(report: &WikiReport) -> CheckSummary {
    let mut findings: Vec<&kimun_core::WikiFinding> = report.findings.iter().collect();
    // The sort is stable, so the order of the report stays inside a group.
    findings.sort_by_key(|f| trust_rank(f.rule, f.severity));
    let findings = findings
        .into_iter()
        .take(MAX_FINDINGS)
        .map(|f| Finding {
            rule: f.rule.as_str().to_string(),
            severity: f.severity.as_str().to_string(),
            path: f.path.to_string(),
        })
        .collect();
    CheckSummary {
        counts: rule_counts(report),
        findings,
    }
}

fn entry(e: kimun_core::CatalogueEntry) -> ContextEntry {
    ContextEntry {
        path: e.path.to_string(),
        title: e.title,
        summary: e.summary,
        group: e.group.to_string(),
    }
}

/// The wiki catalogue for the server. A wiki of up to
/// [`kimun_core::CATALOGUE_CAP`] pages sends every page. A larger wiki in
/// one group (the top of the wiki counts as one) sends its first
/// `MAX_CATALOGUE_ENTRIES` pages. A larger wiki in two or more groups sends
/// its groups, and the pages of each group until `MAX_CATALOGUE_ENTRIES`
/// entries are in all. The `wiki_catalogue` tool shows the overview only
/// when the groups are sent. `total` is always the number of pages. An error
/// leaves the catalogue out.
async fn catalogue(vault: &NoteVault) -> Option<ContextCatalogue> {
    let mut view = vault
        .wiki_catalogue(None, kimun_core::CATALOGUE_CAP)
        .await
        .ok()?;
    // One group over the cap: core cut it to the cap, but the context
    // carries up to `MAX_CATALOGUE_ENTRIES` entries.
    if let CatalogueView::Pages(c) = &view
        && c.total > c.entries.len()
        && let Ok(more) = vault.wiki_catalogue(None, MAX_CATALOGUE_ENTRIES).await
    {
        view = more;
    }
    match view {
        CatalogueView::Pages(c) => Some(ContextCatalogue {
            entries: c.entries.into_iter().map(entry).collect(),
            groups: Vec::new(),
            total: c.total,
        }),
        CatalogueView::Overview { groups, total } => {
            let mut entries: Vec<ContextEntry> = Vec::new();
            for group in &groups {
                let room = MAX_CATALOGUE_ENTRIES - entries.len();
                if room == 0 {
                    break;
                }
                let Ok(CatalogueView::Pages(c)) =
                    vault.wiki_catalogue(Some(&group.folder), room).await
                else {
                    continue;
                };
                entries.extend(c.entries.into_iter().take(room).map(entry));
            }
            let groups = groups
                .into_iter()
                .map(|g| ContextGroup {
                    folder: g.folder.to_string(),
                    summary: g.summary,
                    pages: g.pages,
                    sample_titles: g.sample_titles,
                })
                .collect();
            Some(ContextCatalogue {
                entries,
                groups,
                total,
            })
        }
    }
}

/// Build the context of a vault. It gives `None` when the vault is no wiki
/// or the declaration cannot be read. A missing schema note leaves the schema
/// out. A check that takes longer than `check_limit` leaves the summary out.
pub async fn build(vault: &NoteVault, check_limit: Duration) -> Option<BuiltContext> {
    let declaration = vault.wiki_declaration().await.ok()??;
    let schema = vault
        .get_note_text(&declaration.schema_path())
        .await
        .ok()
        .map(|text| cut_schema(text, MAX_SCHEMA_CHARS));
    let check = check_within(vault, check_limit)
        .await
        .ok()
        .map(|report| summarize(&report));
    let catalogue = catalogue(vault).await;
    let context = VaultContext {
        declaration: Declaration {
            sources: declaration.sources_path().to_string(),
            wiki: declaration.wiki_path().to_string(),
            log: declaration.log_path().to_string(),
            schema: declaration.schema_path().to_string(),
            required_properties: declaration.required_properties.clone(),
        },
        schema,
        check,
        catalogue,
    };
    Some(BuiltContext {
        context,
        declaration,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_vault;
    use kimun_core::WikiInitOptions;
    use kimun_core::nfs::VaultPath;

    async fn wiki_vault() -> std::sync::Arc<NoteVault> {
        let vault = temp_vault("vault_context").await;
        vault.wiki_init(WikiInitOptions::default()).await.unwrap();
        vault
    }

    fn write_declaration(vault: &NoteVault, text: &str) {
        let file = vault
            .workspace_path()
            .clone()
            .into_path_buf()
            .join(".kimun/wiki.toml");
        std::fs::write(file, text).unwrap();
    }

    async fn write_schema(vault: &NoteVault, text: &str) {
        vault
            .save_note(&VaultPath::new("/wiki/schema.md"), text)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn no_declaration_gives_none() {
        let vault = temp_vault("vault_context").await;
        assert!(build(&vault, CHECK_LIMIT).await.is_none());
    }

    #[tokio::test]
    async fn a_broken_declaration_gives_none() {
        let vault = wiki_vault().await;
        write_declaration(&vault, "this is = not [valid");
        assert!(build(&vault, CHECK_LIMIT).await.is_none());
    }

    #[tokio::test]
    async fn a_wiki_gives_the_declaration_the_schema_and_the_summary() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Pages are short.").await;
        vault
            .create_note(&VaultPath::note_path_from("/wiki/bees"), "no properties")
            .await
            .unwrap();
        let built = build(&vault, CHECK_LIMIT).await.unwrap();
        let ctx = built.context;
        assert_eq!(ctx.declaration.wiki, "/wiki");
        assert_eq!(ctx.declaration.sources, "/sources");
        assert_eq!(ctx.declaration.schema, "/wiki/schema.md");
        assert_eq!(built.declaration.wiki, "/wiki");
        assert_eq!(ctx.schema.as_deref(), Some("Pages are short."));
        let check = ctx.check.unwrap();
        assert!(
            check
                .findings
                .iter()
                .any(|f| f.rule == "missing_property" && f.severity == "problem")
        );
        assert!(check.counts.iter().any(|c| c.rule == "missing_property"));
    }

    #[tokio::test]
    async fn a_hand_edited_declaration_is_sent_normalized() {
        let vault = wiki_vault().await;
        write_declaration(
            &vault,
            "sources = \"Src\"\nwiki = \"KB\"\nlog = \"KB/log.md\"\nschema = \"KB/schema.md\"\nrequired_properties = []\n",
        );
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap().context;
        assert_eq!(ctx.declaration.wiki, "/kb");
        assert_eq!(ctx.declaration.sources, "/src");
        assert_eq!(ctx.declaration.log, "/kb/log.md");
        assert_eq!(ctx.declaration.schema, "/kb/schema.md");
    }

    #[tokio::test]
    async fn a_missing_schema_note_leaves_the_schema_out() {
        let vault = wiki_vault().await;
        vault
            .delete_note(&VaultPath::new("/wiki/schema.md"))
            .await
            .unwrap();
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap().context;
        assert!(ctx.schema.is_none());
        assert_eq!(ctx.declaration.wiki, "/wiki");
        assert!(ctx.check.is_some());
    }

    #[tokio::test]
    async fn the_schema_is_cut_at_eight_thousand_on_a_line_boundary() {
        let vault = wiki_vault().await;
        let line = "a".repeat(99);
        write_schema(&vault, &vec![line.as_str(); 200].join("\n")).await;
        let schema = build(&vault, CHECK_LIMIT)
            .await
            .unwrap()
            .context
            .schema
            .unwrap();
        assert!(schema.chars().count() <= MAX_SCHEMA_CHARS);
        assert!(schema.chars().count() > MAX_SCHEMA_CHARS - 200);
        assert_eq!(schema.matches(CUT_MARK).count(), 1);
        let body = schema.strip_suffix(CUT_MARK).expect("mark at the end");
        assert!(body.split('\n').all(|l| l.len() == 99));
    }

    #[tokio::test]
    async fn one_very_long_line_is_cut_on_a_character_boundary() {
        let vault = wiki_vault().await;
        write_schema(&vault, &"é".repeat(20_000)).await;
        let schema = build(&vault, CHECK_LIMIT)
            .await
            .unwrap()
            .context
            .schema
            .unwrap();
        assert_eq!(schema.chars().count(), MAX_SCHEMA_CHARS);
        let body = schema.strip_suffix(CUT_MARK).expect("mark at the end");
        assert!(body.chars().all(|c| c == 'é'));
    }

    #[tokio::test]
    async fn a_schema_under_the_cap_gets_no_mark() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Pages are short.").await;
        let schema = build(&vault, CHECK_LIMIT)
            .await
            .unwrap()
            .context
            .schema
            .unwrap();
        assert_eq!(schema, "Pages are short.");
    }

    #[tokio::test]
    async fn findings_are_capped_at_twenty_problems_first() {
        let vault = wiki_vault().await;
        for i in 0..15 {
            vault
                .create_note(&VaultPath::note_path_from(format!("/sources/s{i}")), "x")
                .await
                .unwrap();
        }
        for i in 0..15 {
            vault
                .create_note(&VaultPath::note_path_from(format!("/wiki/p{i}")), "x")
                .await
                .unwrap();
        }
        let check = build(&vault, CHECK_LIMIT)
            .await
            .unwrap()
            .context
            .check
            .unwrap();
        assert_eq!(check.findings.len(), MAX_FINDINGS);
        let problems = check
            .findings
            .iter()
            .take_while(|f| f.severity == "problem")
            .count();
        assert!(problems >= 15);
        assert!(
            check.findings[problems..]
                .iter()
                .all(|f| f.severity == "info")
        );
        let total: usize = check.counts.iter().map(|c| c.count).sum();
        assert!(total > MAX_FINDINGS, "counts cover all findings: {total}");
        let unstamped = check.counts.iter().find(|c| c.rule == "unstamped").unwrap();
        assert_eq!(unstamped.count, 15);
    }

    #[test]
    fn a_stale_page_survives_the_cap_among_many_orphans() {
        use kimun_core::WikiFinding;
        let finding = |rule: WikiRule, name: &str| WikiFinding {
            rule,
            severity: Severity::Problem,
            path: VaultPath::new(format!("/wiki/{name}.md")),
            message: String::new(),
        };
        let mut findings: Vec<WikiFinding> = (0..25)
            .map(|i| finding(WikiRule::Orphan, &format!("o{i}")))
            .collect();
        findings.push(finding(WikiRule::StalePage, "old"));
        let report = WikiReport {
            declared: true,
            notes_checked: 26,
            findings,
        };
        let summary = summarize(&report);
        assert_eq!(summary.findings.len(), MAX_FINDINGS);
        assert_eq!(summary.findings[0].rule, "stale_page");
        assert_eq!(summary.findings[0].path, "/wiki/old.md");
        assert_eq!(summary.findings[1].rule, "orphan");
    }

    #[tokio::test]
    async fn findings_carry_no_message_text() {
        let vault = wiki_vault().await;
        vault
            .create_note(&VaultPath::note_path_from("/wiki/bees"), "x")
            .await
            .unwrap();
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap().context;
        let json = serde_json::to_value(&ctx).unwrap();
        let findings = json["check"]["findings"].as_array().unwrap();
        assert!(!findings.is_empty());
        for f in findings {
            let mut keys: Vec<_> = f.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            assert_eq!(keys, ["path", "rule", "severity"]);
        }
        assert!(!json.to_string().contains("\"message\""));
    }

    #[tokio::test]
    async fn a_slow_check_leaves_the_summary_out() {
        let vault = wiki_vault().await;
        write_schema(&vault, "Pages are short.").await;
        let ctx = build(&vault, Duration::ZERO).await.unwrap().context;
        assert!(ctx.check.is_none());
        assert_eq!(ctx.schema.as_deref(), Some("Pages are short."));
        assert_eq!(ctx.declaration.wiki, "/wiki");
    }

    #[tokio::test]
    async fn the_context_carries_the_catalogue_of_a_wiki() {
        let vault = wiki_vault().await;
        vault
            .create_note(
                &VaultPath::note_path_from("/wiki/bees"),
                "---\nsummary: All about bees\n---\n# Bees\n",
            )
            .await
            .unwrap();
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap().context;
        let catalogue = ctx.catalogue.as_ref().expect("a wiki sends its catalogue");
        assert!(catalogue.total >= 1);
        let bees = catalogue
            .entries
            .iter()
            .find(|e| e.path == "/wiki/bees.md")
            .expect("the page is listed");
        assert_eq!(bees.summary.as_deref(), Some("All about bees"));
        assert_eq!(bees.group, "/wiki");
        assert!(catalogue.groups.is_empty());
        let json = serde_json::to_value(&ctx).unwrap();
        assert!(json["catalogue"]["entries"].is_array());
    }

    #[tokio::test]
    async fn a_flat_wiki_over_the_cap_sends_up_to_the_entry_limit() {
        let vault = wiki_vault().await;
        let pages = kimun_core::CATALOGUE_CAP + 50;
        for n in 0..pages {
            vault
                .create_note(
                    &VaultPath::note_path_from(format!("/wiki/p{n}")),
                    "# Page\n",
                )
                .await
                .unwrap();
        }
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap().context;
        let catalogue = ctx.catalogue.expect("a wiki sends its catalogue");
        // One group: no overview, so the pages go up to the entry limit.
        assert!(catalogue.groups.is_empty());
        assert!(catalogue.total >= pages, "{}", catalogue.total);
        assert_eq!(catalogue.entries.len(), catalogue.total);
    }

    #[tokio::test]
    async fn a_wiki_over_the_cap_sends_the_groups_and_the_pages_of_each() {
        let vault = wiki_vault().await;
        let per_group = kimun_core::CATALOGUE_CAP / 2 + 1;
        for group in ["bees", "wasps"] {
            for n in 0..per_group {
                vault
                    .create_note(
                        &VaultPath::note_path_from(format!("/wiki/{group}/p{n}")),
                        "# Page\n",
                    )
                    .await
                    .unwrap();
            }
        }
        let ctx = build(&vault, CHECK_LIMIT).await.unwrap().context;
        let catalogue = ctx.catalogue.expect("a wiki sends its catalogue");
        assert!(catalogue.total > kimun_core::CATALOGUE_CAP);
        let folders: Vec<&str> = catalogue.groups.iter().map(|g| g.folder.as_str()).collect();
        assert!(folders.contains(&"/wiki/bees"), "{folders:?}");
        assert!(folders.contains(&"/wiki/wasps"), "{folders:?}");
        for group in ["/wiki/bees", "/wiki/wasps"] {
            let count = catalogue
                .entries
                .iter()
                .filter(|e| e.group == group)
                .count();
            assert_eq!(count, per_group, "{group}");
        }
    }

    #[tokio::test]
    async fn a_plain_vault_sends_no_catalogue() {
        let vault = temp_vault("vault_context").await;
        assert!(build(&vault, CHECK_LIMIT).await.is_none());
        // With no catalogue the field is not in the JSON at all.
        let vault = wiki_vault().await;
        let mut ctx = build(&vault, CHECK_LIMIT).await.unwrap().context;
        ctx.catalogue = None;
        assert!(
            serde_json::to_value(&ctx)
                .unwrap()
                .get("catalogue")
                .is_none()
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
            serde_json::from_str(&serde_json::to_string(&ctx).unwrap()).unwrap();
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
        assert_eq!(keys(&serde_json::to_value(&none).unwrap()), ["declaration"]);
    }
}
