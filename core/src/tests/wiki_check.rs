// Gated with the inner attribute: TempDir fixtures call `std::fs` directly.
#![cfg(test)]

use crate::nfs::wiki_declaration::write_wiki_declaration;
use crate::nfs::VaultPath;
use crate::note::{PropertyDateTime, PropertyValue};
use crate::wiki_okf::{is_stale, GeneratedAt};
use crate::{
    NoteVault, Severity, VaultConfig, WikiDeclaration, WikiFinding, WikiInitOptions, WikiReport,
    WikiRule,
};
use tempfile::TempDir;

/// A vault with the default wiki layout (`/wiki`, sources in
/// `/wiki/sources`), or with no declaration.
async fn vault_with(declared: bool) -> (TempDir, NoteVault) {
    vault_declaring(declared.then(WikiDeclaration::defaults)).await
}

async fn vault_declaring(declaration: Option<WikiDeclaration>) -> (TempDir, NoteVault) {
    let dir = TempDir::new().unwrap();
    let ws = crate::system::sys(dir.path());
    if let Some(declaration) = declaration {
        write_wiki_declaration(&ws, &declaration).await.unwrap();
    }
    let vault = NoteVault::new(VaultConfig::for_test(ws)).await.unwrap();
    vault.validate_and_init().await.unwrap();
    (dir, vault)
}

async fn add(vault: &NoteVault, path: &str, text: &str) {
    vault
        .create_note(&VaultPath::new(path), text)
        .await
        .unwrap();
}

/// The `sources` text of a page that cites nothing.
const NO_SOURCES: &str = " []";

/// The `sources` text of a page that cites `resource`.
fn cites(resource: &str) -> String {
    format!("\n  - resource: {resource}")
}

/// A wiki page with every default required property set. `sources` follows
/// `sources:` as written, such as [`NO_SOURCES`] or [`cites`].
fn page(sources: &str, at: &str, body: &str) -> String {
    format!(
        "---\ntype: Concept\ndescription: A page.\ngenerated: {{ by: \"test/1\", at: \"{at}\" }}\nsources:{sources}\n---\n{body}\n"
    )
}

/// A group page or parent page: no `sources`.
fn group_page(description: &str) -> String {
    format!(
        "---\ntype: Topic\ndescription: {description}\ngenerated: {{ by: \"test/1\", at: \"2026-01-01\" }}\n---\nBody.\n"
    )
}

fn of_rule(report: &WikiReport, rule: WikiRule) -> Vec<&WikiFinding> {
    report.findings.iter().filter(|f| f.rule == rule).collect()
}

fn paths(findings: &[&WikiFinding]) -> Vec<VaultPath> {
    findings.iter().map(|f| f.path.clone()).collect()
}

fn on<'a>(report: &'a WikiReport, rule: WikiRule, path: &str) -> Vec<&'a WikiFinding> {
    of_rule(report, rule)
        .into_iter()
        .filter(|f| f.path == VaultPath::new(path))
        .collect()
}

#[tokio::test]
async fn orphan_page_is_reported_and_linked_page_is_not() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(NO_SOURCES, "2026-01-01", "See [b](b.md)."),
    )
    .await;
    add(
        &vault,
        "/wiki/b.md",
        &page(NO_SOURCES, "2026-01-01", "Plain."),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let orphans = of_rule(&report, WikiRule::Orphan);
    assert_eq!(paths(&orphans), vec![VaultPath::new("/wiki/a.md")]);
    assert_eq!(orphans[0].severity, Severity::Problem);
}

#[tokio::test]
async fn page_linked_with_an_encoded_link_is_no_orphan() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(NO_SOURCES, "2026-01-01", "See [b](my%20page.md)."),
    )
    .await;
    add(
        &vault,
        "/wiki/my page.md",
        &page(NO_SOURCES, "2026-01-01", "Plain."),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let orphans = of_rule(&report, WikiRule::Orphan);
    assert_eq!(paths(&orphans), vec![VaultPath::new("/wiki/a.md")]);
}

#[tokio::test]
async fn self_link_does_not_save_an_orphan() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(NO_SOURCES, "2026-01-01", "Me: [a](a.md)."),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let orphans = of_rule(&report, WikiRule::Orphan);
    assert_eq!(paths(&orphans), vec![VaultPath::new("/wiki/a.md")]);
}

#[tokio::test]
async fn unresolved_link_is_reported_with_the_missing_name() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(
            NO_SOURCES,
            "2026-01-01",
            "[x](missing-page.md) and [y](missing-page.md).",
        ),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let unresolved = of_rule(&report, WikiRule::UnresolvedLink);
    assert_eq!(unresolved.len(), 1, "{:?}", report.findings);
    assert_eq!(unresolved[0].path, VaultPath::new("/wiki/a.md"));
    assert!(unresolved[0].message.contains("missing-page"));
}

#[tokio::test]
async fn ambiguous_wikilink_is_reported() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/x/dup.md",
        &page(NO_SOURCES, "2026-01-01", "X."),
    )
    .await;
    add(
        &vault,
        "/wiki/y/dup.md",
        &page(NO_SOURCES, "2026-01-01", "Y."),
    )
    .await;
    add(
        &vault,
        "/wiki/a.md",
        &page(NO_SOURCES, "2026-01-01", "See [[dup]]."),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let ambiguous = of_rule(&report, WikiRule::AmbiguousLink);
    assert_eq!(paths(&ambiguous), vec![VaultPath::new("/wiki/a.md")]);
    assert!(ambiguous[0].message.contains("dup"));
}

#[tokio::test]
async fn missing_required_property_is_reported_once_for_each_name() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        "---\ntype: Concept\ndescription: Only this.\n---\nBody\n",
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingProperty);
    assert_eq!(missing.len(), 2, "{:?}", report.findings);
    assert!(missing.iter().any(|f| f.message.contains("sources")));
    assert!(missing.iter().any(|f| f.message.contains("generated")));
}

#[tokio::test]
async fn missing_type_is_reported_even_when_not_declared() {
    let mut declaration = WikiDeclaration::defaults();
    declaration.required_properties = vec!["description".to_string()];
    let (_d, vault) = vault_declaring(Some(declaration)).await;
    add(
        &vault,
        "/wiki/a.md",
        "---\ndescription: A page.\n---\nBody\n",
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingProperty);
    assert_eq!(missing.len(), 1, "{:?}", report.findings);
    assert_eq!(missing[0].message, "The page has no \"type\" property.");
}

#[tokio::test]
async fn empty_type_is_an_invalid_property() {
    let (_d, vault) = vault_with(true).await;
    let text = page(NO_SOURCES, "2026-01-01", "Body").replace("type: Concept", "type: \"\"");
    add(&vault, "/wiki/a.md", &text).await;
    let blank = page(NO_SOURCES, "2026-01-01", "Body").replace("type: Concept", "type:");
    add(&vault, "/wiki/b.md", &blank).await;
    let report = vault.wiki_check().await.unwrap();
    assert!(
        of_rule(&report, WikiRule::MissingProperty).is_empty(),
        "{:?}",
        report.findings
    );
    let invalid = of_rule(&report, WikiRule::InvalidProperty);
    assert_eq!(
        paths(&invalid),
        vec![VaultPath::new("/wiki/a.md"), VaultPath::new("/wiki/b.md")]
    );
    assert!(invalid.iter().all(|f| f.message.contains("type")));
    assert_eq!(invalid[0].severity, Severity::Problem);
}

#[tokio::test]
async fn generated_without_by_is_an_invalid_property() {
    let (_d, vault) = vault_with(true).await;
    let text = page(NO_SOURCES, "2026-01-01", "Body").replace("by: \"test/1\", ", "");
    add(&vault, "/wiki/a.md", &text).await;
    let report = vault.wiki_check().await.unwrap();
    let invalid = of_rule(&report, WikiRule::InvalidProperty);
    assert_eq!(invalid.len(), 1, "{:?}", report.findings);
    assert!(invalid[0].message.contains("generated.by"));
    assert!(of_rule(&report, WikiRule::MissingProperty).is_empty());
}

#[tokio::test]
async fn generated_at_that_does_not_parse_is_an_invalid_property() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/a.md", &page(NO_SOURCES, "soon", "Body")).await;
    let report = vault.wiki_check().await.unwrap();
    let invalid = of_rule(&report, WikiRule::InvalidProperty);
    assert_eq!(invalid.len(), 1, "{:?}", report.findings);
    assert_eq!(
        invalid[0].message,
        "generated.at \"soon\" is not a date or a time with an offset, such as 2026-12-03T10:00:00Z."
    );
}

#[tokio::test]
async fn generated_hash_that_is_malformed_is_an_invalid_property() {
    let (_d, vault) = vault_with(true).await;
    let text = page(NO_SOURCES, "2026-01-01", "Body").replace(
        "at: \"2026-01-01\" }",
        "at: \"2026-01-01\", hash: \"nope\" }",
    );
    add(&vault, "/wiki/a.md", &text).await;
    let good = page(NO_SOURCES, "2026-01-01", "Body").replace(
        "at: \"2026-01-01\" }",
        "at: \"2026-01-01\", hash: \"0123456789abcdef\" }",
    );
    add(&vault, "/wiki/b.md", &good).await;
    let report = vault.wiki_check().await.unwrap();
    let invalid = of_rule(&report, WikiRule::InvalidProperty);
    assert_eq!(invalid.len(), 1, "{:?}", report.findings);
    assert_eq!(invalid[0].path, VaultPath::new("/wiki/a.md"));
    assert!(invalid[0].message.contains("generated.hash"));
}

#[tokio::test]
async fn generated_that_is_not_a_map_is_an_invalid_property() {
    let (_d, vault) = vault_with(true).await;
    let text = page(NO_SOURCES, "2026-01-01", "Body").replace(
        "generated: { by: \"test/1\", at: \"2026-01-01\" }",
        "generated: 2026-01-01",
    );
    add(&vault, "/wiki/a.md", &text).await;
    let report = vault.wiki_check().await.unwrap();
    let invalid = of_rule(&report, WikiRule::InvalidProperty);
    assert_eq!(invalid.len(), 1, "{:?}", report.findings);
    assert!(invalid[0].message.contains("map"));
}

#[tokio::test]
async fn generated_as_a_map_counts_as_present() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(NO_SOURCES, "2026-12-03T10:00:00Z", "Body"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::MissingProperty).is_empty());
    assert!(of_rule(&report, WikiRule::InvalidProperty).is_empty());
}

#[tokio::test]
async fn empty_generated_counts_as_missing() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        "---\ntype: Concept\ndescription: A page.\nsources: []\ngenerated:\n---\nBody\n",
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingProperty);
    assert_eq!(missing.len(), 1, "{:?}", report.findings);
    assert!(missing[0].message.contains("generated"));
    assert!(of_rule(&report, WikiRule::InvalidProperty).is_empty());
}

#[tokio::test]
async fn source_resource_that_names_no_note_is_reported() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(&cites("sources/nope.md"), "2026-01-01", "Body"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingSource);
    assert_eq!(paths(&missing), vec![VaultPath::new("/wiki/a.md")]);
    assert!(missing[0].message.contains("\"sources/nope.md\""));
    // The frontmatter path is not also an unresolved body link.
    assert!(of_rule(&report, WikiRule::UnresolvedLink).is_empty());
}

#[tokio::test]
async fn source_entry_without_resource_is_reported() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page("\n  - id: wozniak", "2026-01-01", "Body"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingSource);
    assert_eq!(paths(&missing), vec![VaultPath::new("/wiki/a.md")]);
    assert!(missing[0].message.contains("resource"));
}

#[tokio::test]
async fn wikilink_source_item_is_reported() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/s.md", "Text\n").await;
    add(
        &vault,
        "/wiki/a.md",
        &page("\n  - \"[[s]]\"", "2026-01-01", "Body"),
    )
    .await;
    // Unquoted, YAML reads it as a list in a list.
    add(&vault, "/wiki/b.md", &page(" [[s]]", "2026-01-01", "Body")).await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingSource);
    assert_eq!(
        paths(&missing),
        vec![VaultPath::new("/wiki/a.md"), VaultPath::new("/wiki/b.md")],
        "{:?}",
        report.findings
    );
    assert_eq!(missing[0].severity, Severity::Problem);
}

#[tokio::test]
async fn sources_that_is_not_a_list_is_reported_once() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(" sources/s.md", "2026-01-01", "Body"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingSource);
    assert_eq!(missing.len(), 1, "{:?}", report.findings);
    assert!(missing[0].message.contains("list"));
}

#[tokio::test]
async fn url_source_is_not_a_finding() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(&cites("https://example.com/a"), "2026-01-01", "Body"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    assert!(
        of_rule(&report, WikiRule::MissingSource).is_empty(),
        "{:?}",
        report.findings
    );
}

#[tokio::test]
async fn a_source_that_resolves_from_the_page_folder_is_not_reported() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/s.md", "Text\n").await;
    add(
        &vault,
        "/wiki/a.md",
        &page(&cites("sources/s.md"), "2026-01-01", "Body"),
    )
    .await;
    add(
        &vault,
        "/wiki/bees/hive.md",
        &page(&cites("../sources/s.md"), "2026-01-01", "Body"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    assert!(
        of_rule(&report, WikiRule::MissingSource).is_empty(),
        "{:?}",
        report.findings
    );
}

#[tokio::test]
async fn stale_page_is_reported_when_a_cited_source_is_newer() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/sources/s.md",
        "---\ningested_at: 2026-02-01\n---\nText\n",
    )
    .await;
    // Two entries that name the same note give one check.
    let sources = format!("{}{}", cites("sources/s.md"), cites("./sources/s.md"));
    add(&vault, "/wiki/a.md", &page(&sources, "2026-01-15", "Body")).await;
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::MissingSource).is_empty());
    let stale = of_rule(&report, WikiRule::StalePage);
    assert_eq!(paths(&stale), vec![VaultPath::new("/wiki/a.md")]);
    assert!(stale[0].message.contains("/wiki/sources/s.md"));
    assert!(stale[0].message.contains("generated"));
}

#[tokio::test]
async fn same_day_is_not_stale() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/sources/s.md",
        "---\ningested_at: 2026-02-01T23:00:00\n---\nText\n",
    )
    .await;
    add(
        &vault,
        "/wiki/a.md",
        &page(&cites("sources/s.md"), "2026-02-01", "Body"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::StalePage).is_empty());
}

fn date(y: i32, m: u32, d: u32) -> PropertyValue {
    PropertyValue::Date(chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

fn date_time(y: i32, m: u32, d: u32, h: u32) -> PropertyValue {
    let naive = chrono::NaiveDate::from_ymd_opt(y, m, d)
        .unwrap()
        .and_hms_opt(h, 0, 0)
        .unwrap();
    PropertyValue::DateTime(PropertyDateTime::local(naive))
}

fn at(v: &PropertyValue) -> GeneratedAt {
    match v {
        PropertyValue::Date(d) => GeneratedAt::Date(*d),
        PropertyValue::DateTime(dt) => GeneratedAt::Date(dt.naive_local().date()),
        _ => unreachable!(),
    }
}

#[test]
fn is_stale_compares_dates() {
    let stale = |a: &PropertyValue, b: &PropertyValue| is_stale(&at(a), b, &chrono::Utc);
    assert!(stale(&date(2026, 1, 1), &date(2026, 1, 2)));
    assert!(!stale(&date(2026, 1, 2), &date(2026, 1, 2)));
    assert!(!stale(&date(2026, 1, 3), &date(2026, 1, 2)));
}

#[test]
fn is_stale_compares_the_date_part_of_date_times() {
    let stale = |a: &PropertyValue, b: &PropertyValue| is_stale(&at(a), b, &chrono::Utc);
    assert!(!stale(
        &date_time(2026, 1, 2, 1),
        &date_time(2026, 1, 2, 23)
    ));
    assert!(stale(&date_time(2026, 1, 1, 23), &date(2026, 1, 2)));
    assert!(!stale(&date(2026, 1, 2), &date_time(2026, 1, 2, 23)));
}

#[test]
fn is_stale_is_false_for_other_value_types() {
    assert!(!is_stale(
        &at(&date(2020, 1, 1)),
        &PropertyValue::Number(1.0),
        &chrono::Utc
    ));
}

#[tokio::test]
async fn edited_source_is_reported_as_modified() {
    let (dir, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/s.md", "Original text\n").await;
    vault.wiki_stamp().await.unwrap();
    let file = dir.path().join("wiki").join("sources").join("s.md");
    let stamped = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, stamped.replace("Original", "Edited")).unwrap();
    let report = vault.wiki_check().await.unwrap();
    let modified = of_rule(&report, WikiRule::SourceModified);
    assert_eq!(paths(&modified), vec![VaultPath::new("/wiki/sources/s.md")]);
    assert_eq!(modified[0].severity, Severity::Problem);
}

#[tokio::test]
async fn unstamped_source_is_info() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/s.md", "Text\n").await;
    // The wiki folder exists, so it needs its root index.
    vault.wiki_index().await.unwrap();
    let report = vault.wiki_check().await.unwrap();
    let unstamped = of_rule(&report, WikiRule::Unstamped);
    assert_eq!(
        paths(&unstamped),
        vec![VaultPath::new("/wiki/sources/s.md")]
    );
    assert_eq!(unstamped[0].severity, Severity::Info);
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert_eq!(report.problems(), 0);
}

#[tokio::test]
async fn crlf_source_is_not_modified_after_stamp() {
    let (dir, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/s.md", "line one\nline two\n").await;
    // The wiki folder exists, so it needs its root index. A stamp makes none.
    vault.wiki_index().await.unwrap();
    vault.wiki_stamp().await.unwrap();
    let file = dir.path().join("wiki").join("sources").join("s.md");
    let stamped = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, stamped.replace('\n', "\r\n")).unwrap();
    let report = vault.wiki_check().await.unwrap();
    assert!(report.findings.is_empty(), "{:?}", report.findings);
}

#[tokio::test]
async fn links_inside_sources_are_not_checked_when_declared() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/s.md", "See [[missing]].\n").await;
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::UnresolvedLink).is_empty());
    assert!(of_rule(&report, WikiRule::Orphan).is_empty());
    assert!(of_rule(&report, WikiRule::WikilinkInWiki).is_empty());
    assert_eq!(report.notes_checked, 1);
}

#[tokio::test]
async fn a_source_inside_the_wiki_is_not_a_page() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/a.md", "No frontmatter.\n").await;
    let report = vault.wiki_check().await.unwrap();
    let page_rules = [
        WikiRule::Orphan,
        WikiRule::MissingProperty,
        WikiRule::MissingGroupPage,
        WikiRule::CatalogueTooLarge,
    ];
    assert!(
        report
            .findings
            .iter()
            .all(|f| !page_rules.contains(&f.rule)),
        "{:?}",
        report.findings
    );
}

#[tokio::test]
async fn log_and_schema_are_not_orphans() {
    let (_d, vault) = vault_with(true).await;
    vault.wiki_init(WikiInitOptions::default()).await.unwrap();
    let report = vault.wiki_check().await.unwrap();
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    assert_eq!(report.notes_checked, 0);
}

#[tokio::test]
async fn index_and_log_files_are_not_pages() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/index.md", "# Pages\n").await;
    add(&vault, "/wiki/bees/log.md", "# Log\n").await;
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::MissingProperty).is_empty());
    assert!(of_rule(&report, WikiRule::Orphan).is_empty());
    assert_eq!(report.notes_checked, 0);
}

#[tokio::test]
async fn without_a_declaration_only_the_generic_rules_run_and_journal_is_skipped() {
    let (_d, vault) = vault_with(false).await;
    add(&vault, "/a.md", "See [[missing]].\n").await;
    add(&vault, "/sources/s.md", "No hash.\n").await;
    let journal = vault
        .journal_path()
        .append(&VaultPath::new("2026-01-01.md"));
    let inbox = vault.inbox_path().append(&VaultPath::new("idea.md"));
    add(&vault, &journal.to_string(), "Also [[gone]].\n").await;
    add(&vault, &inbox.to_string(), "And [[lost]].\n").await;
    let report = vault.wiki_check().await.unwrap();
    assert!(!report.declared);
    assert_eq!(report.notes_checked, 2);
    let generic = [
        WikiRule::Orphan,
        WikiRule::UnresolvedLink,
        WikiRule::AmbiguousLink,
    ];
    assert!(
        report.findings.iter().all(|f| generic.contains(&f.rule)),
        "{:?}",
        report.findings
    );
    assert!(report
        .findings
        .iter()
        .all(|f| f.path != journal && f.path != inbox));
    let unresolved = of_rule(&report, WikiRule::UnresolvedLink);
    assert_eq!(paths(&unresolved), vec![VaultPath::new("/a.md")]);
    // Sorted by rule first: the orphans come before the unresolved link.
    assert_eq!(report.findings[0].rule, WikiRule::Orphan);
    assert_eq!(report.findings[0].path, VaultPath::new("/a.md"));
    assert_eq!(report.findings[1].path, VaultPath::new("/sources/s.md"));
}

#[tokio::test]
async fn empty_wiki_gives_no_findings() {
    let (_d, vault) = vault_with(true).await;
    let report = vault.wiki_check().await.unwrap();
    assert!(report.declared);
    assert_eq!(report.notes_checked, 0);
    assert!(report.findings.is_empty());
}

#[test]
fn problems_ignores_info_findings() {
    let finding = |rule, severity| WikiFinding {
        rule,
        severity,
        path: VaultPath::new("/x.md"),
        message: String::new(),
    };
    let report = WikiReport {
        declared: true,
        notes_checked: 2,
        findings: vec![
            finding(WikiRule::UnresolvedLink, Severity::Problem),
            finding(WikiRule::Unstamped, Severity::Info),
        ],
    };
    assert_eq!(report.problems(), 1);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["findings"][0]["rule"], "unresolved_link");
    assert_eq!(json["findings"][0]["severity"], "problem");
    assert_eq!(json["findings"][1]["rule"], "unstamped");
    assert_eq!(json["findings"][0]["path"], "/x.md");
}

#[tokio::test]
async fn source_with_broken_frontmatter_is_a_problem() {
    let (dir, vault) = vault_with(true).await;
    add(&vault, "/wiki/sources/s.md", "Text\n").await;
    // The wiki folder exists, so it needs its root index. A stamp makes none.
    vault.wiki_index().await.unwrap();
    vault.wiki_stamp().await.unwrap();
    let file = dir.path().join("wiki").join("sources").join("s.md");
    let stamped = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, stamped.replacen("---\n", "---\nkey: [unclosed\n", 1)).unwrap();
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::Unstamped).is_empty());
    let modified = of_rule(&report, WikiRule::SourceModified);
    assert_eq!(paths(&modified), vec![VaultPath::new("/wiki/sources/s.md")]);
    assert_eq!(modified[0].severity, Severity::Problem);
    assert!(modified[0].message.contains("frontmatter does not parse"));
    assert_eq!(report.problems(), 1);
}

#[tokio::test]
async fn a_page_whose_frontmatter_does_not_parse_gets_one_clear_finding() {
    // A colon followed by a space in an unquoted YAML value breaks the whole
    // block. Core then reads no property, and a "has no property" finding
    // for each name would send the author looking for a property that is
    // there.
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/p.md",
        "---\ntype: Concept\ndescription: Mites: how to count them.\nsources: []\ngenerated: { by: a/1, at: 2026-11-30 }\n---\nBody\n",
    )
    .await;
    add(&vault, "/wiki/index.md", "See [p](p.md).\n").await;
    let report = vault.wiki_check().await.unwrap();
    let missing = on(&report, WikiRule::MissingProperty, "/wiki/p.md");
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(
        missing[0].message.contains("frontmatter does not parse"),
        "{}",
        missing[0].message
    );
    assert!(
        missing[0].message.contains("quotes"),
        "{}",
        missing[0].message
    );
    assert_eq!(missing[0].severity, Severity::Problem);
    assert!(on(&report, WikiRule::InvalidProperty, "/wiki/p.md").is_empty());
}

#[tokio::test]
async fn a_page_with_no_frontmatter_still_gets_one_finding_for_each_missing_property() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/p.md", "Body only\n").await;
    add(&vault, "/wiki/index.md", "See [p](p.md).\n").await;
    let report = vault.wiki_check().await.unwrap();
    let missing = on(&report, WikiRule::MissingProperty, "/wiki/p.md");
    assert_eq!(missing.len(), 4, "{missing:?}");
    assert!(
        missing.iter().all(|f| f.message.contains("has no")),
        "{missing:?}"
    );
}

#[tokio::test]
async fn a_flat_wiki_over_the_cap_has_one_catalogue_too_large_finding() {
    let (_d, vault) = vault_with(true).await;
    for i in 0..201 {
        add(
            &vault,
            &format!("/wiki/p{i}.md"),
            &page(NO_SOURCES, "2026-01-01", "x"),
        )
        .await;
    }
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::CatalogueTooLarge);
    assert_eq!(paths(&found), vec![VaultPath::new("/wiki")]);
    assert_eq!(found[0].severity, Severity::Info);
    assert!(found[0].message.contains("201") && found[0].message.contains("200"));
}

#[tokio::test]
async fn a_large_group_has_a_catalogue_too_large_finding_on_its_folder() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/bees/bees.md", &group_page("Bees.")).await;
    for i in 0..201 {
        add(
            &vault,
            &format!("/wiki/bees/p{i}.md"),
            &page(NO_SOURCES, "2026-01-01", "x"),
        )
        .await;
    }
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::CatalogueTooLarge);
    assert_eq!(paths(&found), vec![VaultPath::new("/wiki/bees")]);
}

#[tokio::test]
async fn a_group_at_the_cap_is_not_too_large() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/bees/bees.md", &group_page("Bees.")).await;
    for i in 0..200 {
        add(
            &vault,
            &format!("/wiki/bees/p{i}.md"),
            &page(NO_SOURCES, "2026-01-01", "x"),
        )
        .await;
    }
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::CatalogueTooLarge).is_empty());
}

#[tokio::test]
async fn long_description_is_reported() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/long.md", &group_page(&"é".repeat(201))).await;
    add(&vault, "/wiki/exact.md", &group_page(&"é".repeat(200))).await;
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::LongDescription);
    assert_eq!(paths(&found), vec![VaultPath::new("/wiki/long.md")]);
    assert_eq!(found[0].severity, Severity::Info);
    assert!(found[0].message.contains("description"));
}

#[tokio::test]
async fn a_subfolder_without_a_group_page_is_missing_group_page() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/bees/hive.md",
        &page(NO_SOURCES, "2026-01-01", "x"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::MissingGroupPage);
    assert_eq!(paths(&found), vec![VaultPath::new("/wiki/bees")]);
    assert_eq!(found[0].severity, Severity::Info);
    assert!(found[0].message.contains("description"));
}

#[tokio::test]
async fn a_group_page_without_description_is_missing_group_page() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\ntype: Topic\ngenerated: { by: a/1, at: 2026-01-01 }\n---\nBody.\n",
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::MissingGroupPage);
    assert_eq!(paths(&found), vec![VaultPath::new("/wiki/bees/bees.md")]);
    assert_eq!(
        found[0].message,
        "The group page has no \"description\" property."
    );
    assert!(of_rule(&report, WikiRule::MissingProperty).is_empty());
}

#[tokio::test]
async fn a_group_page_without_generated_is_missing_property() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        "---\ntype: Topic\ndescription: Bees.\n---\nBody.\n",
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingProperty);
    assert_eq!(missing.len(), 1, "{:?}", report.findings);
    assert!(missing[0].message.contains("generated"));
}

#[tokio::test]
async fn group_page_needs_type_description_and_generated() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/ants/ants.md", &group_page("Ants.")).await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        &group_page("Bees.").replace("type: Topic\n", ""),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let missing = of_rule(&report, WikiRule::MissingProperty);
    assert_eq!(
        paths(&missing),
        vec![VaultPath::new("/wiki/bees/bees.md")],
        "{:?}",
        report.findings
    );
    assert!(missing[0].message.contains("type"));
    assert!(of_rule(&report, WikiRule::MissingGroupPage).is_empty());
}

#[tokio::test]
async fn a_group_page_is_never_an_orphan() {
    let (_d, vault) = vault_with(true).await;
    add(
        &vault,
        "/wiki/bees/bees.md",
        &group_page("Bees.").replace("Body.", "See [hive](hive.md)."),
    )
    .await;
    add(
        &vault,
        "/wiki/bees/hive.md",
        &page(NO_SOURCES, "2026-01-01", "x"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let orphans = of_rule(&report, WikiRule::Orphan);
    assert!(orphans.is_empty(), "{:?}", paths(&orphans));
}

#[tokio::test]
async fn the_info_rules_do_not_count_as_problems() {
    let (_d, vault) = vault_declaring(Some(WikiDeclaration::with_folders(
        &VaultPath::new("/sources"),
        &VaultPath::new("/wiki"),
    )))
    .await;
    add(&vault, "/wiki/bees/bees.md", &group_page(&"x".repeat(201))).await;
    add(
        &vault,
        "/wiki/wasps/hive.md",
        &page(NO_SOURCES, "2026-01-01", "[[bees]]"),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let info_rules = [
        WikiRule::LongDescription,
        WikiRule::MissingGroupPage,
        WikiRule::WikilinkInWiki,
        WikiRule::SourcesOutsideWiki,
    ];
    for rule in info_rules {
        let found = of_rule(&report, rule);
        assert!(!found.is_empty(), "{rule:?}: {:?}", report.findings);
        assert!(found.iter().all(|f| f.severity == Severity::Info));
    }
    let non_info = report
        .findings
        .iter()
        .filter(|f| f.severity != Severity::Info)
        .count();
    assert_eq!(report.problems(), non_info);
}

#[tokio::test]
async fn a_top_level_page_that_links_a_group_page_needs_no_sources_and_is_no_orphan() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/bees/bees.md", &group_page("Bees")).await;
    let parent = group_page("All bees").replace("Body.", "[Bees](bees/bees.md)");
    add(&vault, "/wiki/parent.md", &parent).await;
    // At the top, but it links no group page: an ordinary page.
    let plain = group_page("Plain").replace("Body.", "[Parent](parent.md)");
    add(&vault, "/wiki/plain.md", &plain).await;
    // Links a group page, but not at the top: an ordinary page.
    let deep = group_page("Deep").replace("Body.", "[Bees](bees.md)");
    add(&vault, "/wiki/bees/deep.md", &deep).await;
    let report = vault.wiki_check().await.unwrap();
    let missing = paths(&of_rule(&report, WikiRule::MissingProperty));
    assert_eq!(
        missing,
        vec![
            VaultPath::new("/wiki/bees/deep.md"),
            VaultPath::new("/wiki/plain.md")
        ],
        "{:?}",
        report.findings
    );
    let orphans = paths(&of_rule(&report, WikiRule::Orphan));
    assert!(
        !orphans.contains(&VaultPath::new("/wiki/parent.md")),
        "{orphans:?}"
    );
    assert!(
        orphans.contains(&VaultPath::new("/wiki/plain.md")),
        "{orphans:?}"
    );
}

#[tokio::test]
async fn wikilink_in_a_wiki_page_is_info() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/b.md", &page(NO_SOURCES, "2026-01-01", "B.")).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(
            NO_SOURCES,
            "2026-01-01",
            "See [[b]], [[b]] again, [[c|C]] and ![[pic.png]].",
        ),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::WikilinkInWiki);
    assert_eq!(found.len(), 2, "{:?}", report.findings);
    assert!(found.iter().all(|f| f.path == VaultPath::new("/wiki/a.md")));
    assert!(found.iter().all(|f| f.severity == Severity::Info));
    assert!(found.iter().any(|f| f.message
        == "The link \"[[b]]\" is a wikilink. Other OKF tools cannot follow it. Write it as a Markdown link with a relative path."));
    assert!(found.iter().any(|f| f.message.contains("\"[[c]]\"")));
}

#[tokio::test]
async fn markdown_link_in_a_wiki_page_is_not_reported() {
    let (_d, vault) = vault_with(true).await;
    add(&vault, "/wiki/b.md", &page(NO_SOURCES, "2026-01-01", "B.")).await;
    add(
        &vault,
        "/wiki/a.md",
        &page(
            NO_SOURCES,
            "2026-01-01",
            "See [b](b.md) and ![pic](pic.png).",
        ),
    )
    .await;
    let report = vault.wiki_check().await.unwrap();
    assert!(of_rule(&report, WikiRule::WikilinkInWiki).is_empty());
}

#[tokio::test]
async fn sources_outside_the_wiki_is_info() {
    let (_d, vault) = vault_declaring(Some(WikiDeclaration::with_folders(
        &VaultPath::new("/sources"),
        &VaultPath::new("/wiki"),
    )))
    .await;
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::SourcesOutsideWiki);
    assert_eq!(paths(&found), vec![VaultPath::new("/sources")]);
    assert_eq!(found[0].severity, Severity::Info);
    assert_eq!(
        found[0].message,
        "The sources folder is outside the wiki folder /wiki, so a copy of the wiki folder does not hold its sources. Move the sources folder into /wiki in Kimün, and Kimün updates .kimun/wiki.toml. If you move the files outside Kimün, change \"sources\" in .kimun/wiki.toml by hand."
    );
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
}

#[tokio::test]
async fn log_with_another_name_is_reported() {
    let mut declaration = WikiDeclaration::defaults();
    declaration.log = "/wiki/journal.md".to_string();
    let (_d, vault) = vault_declaring(Some(declaration)).await;
    let report = vault.wiki_check().await.unwrap();
    let found = of_rule(&report, WikiRule::LogName);
    assert_eq!(paths(&found), vec![VaultPath::new("/wiki/journal.md")]);
    assert_eq!(found[0].severity, Severity::Problem);
    assert_eq!(
        found[0].message,
        "OKF reserves the name log.md for the log. Rename the log note to log.md in Kimün, and Kimün updates .kimun/wiki.toml. If you rename the file outside Kimün, change \"log\" in .kimun/wiki.toml by hand."
    );
}
