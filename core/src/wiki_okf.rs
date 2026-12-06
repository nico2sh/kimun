//! The OKF page model: pure helpers, no file access. The wiki rules, the
//! catalogue, the index writer and the actions read and write every page
//! through this module. The format is the Open Knowledge Format v0.3.
//!
//! Every path here is relative to the page that holds it. A leading `/` is
//! only ever read, never written.

use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone, Utc};

use crate::nfs::wiki_declaration::{PROP_SOURCES, PROP_TITLE};
use crate::nfs::{VaultPath, PATH_SEPARATOR};
use crate::note::link_target::{percent_decode, percent_encode};
use crate::note::properties::{NoteProperties, YamlNode};
use crate::note::{FrontmatterFormat, PropertyEntry, PropertyValue};

/// The OKF version a root index declares.
pub(crate) const OKF_VERSION: &str = "0.3";
/// When a page was generated: a day, or an instant with an offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GeneratedAt {
    Date(NaiveDate),
    DateTime(DateTime<FixedOffset>),
}

/// Reads `YYYY-MM-DD` or RFC 3339 with an offset. A time with no offset, and
/// any other text, gives `None`.
pub(crate) fn parse_generated_at(text: &str) -> Option<GeneratedAt> {
    let text = text.trim();
    if text.len() == 10 {
        return NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .ok()
            .map(GeneratedAt::Date);
    }
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(GeneratedAt::DateTime)
}

/// The `generated` property: who made the page and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Generated {
    pub by: Option<String>,
    pub at: Option<GeneratedAt>,
    /// The `at` text as written, kept for messages when it does not parse.
    pub at_text: Option<String>,
    /// The body hash written with the stamp, as written. `None` for a page
    /// stamped before the hash existed.
    pub hash: Option<String>,
}

/// True when `text` is a body hash: 16 lower-case hex digits.
pub(crate) fn is_body_hash(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn scalar_of(node: &YamlNode) -> Option<String> {
    match node {
        YamlNode::Scalar(s) if !s.trim().is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn field<'a>(entries: &'a [(String, YamlNode)], key: &str) -> Option<&'a YamlNode> {
    entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Reads the `generated` map. A node that is not a map gives the text that
/// `wiki check` shows.
pub(crate) fn read_generated(node: &YamlNode) -> Result<Generated, String> {
    let YamlNode::Map(entries) = node else {
        return Err("The generated property must be a map with by and at.".to_string());
    };
    let at_text = field(entries, "at").and_then(scalar_of);
    Ok(Generated {
        by: field(entries, "by").and_then(scalar_of),
        at: at_text.as_deref().and_then(parse_generated_at),
        at_text,
        hash: field(entries, "hash").and_then(scalar_of),
    })
}

/// The value of property `key`, matched case-insensitively. A key with no
/// value counts as absent.
pub(crate) fn value_of<'a>(
    properties: &'a [PropertyEntry],
    key: &str,
) -> Option<&'a PropertyValue> {
    properties
        .iter()
        .find(|(k, _)| crate::note::property_keys_match(k, key))
        .and_then(|(_, v)| v.as_ref())
}

/// A source entry: one item of the `sources` list of a wiki page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceEntry {
    pub resource: Option<String>,
    pub id: Option<String>,
}

/// Reads the `sources` list. A node that is not a list gives `Err`. An item
/// that is not a map keeps its place with no resource.
pub(crate) fn read_sources(node: &YamlNode) -> Result<Vec<SourceEntry>, String> {
    let YamlNode::List(items) = node else {
        return Err("The sources property must be a list.".to_string());
    };
    Ok(items
        .iter()
        .map(|item| match item {
            YamlNode::Map(entries) => SourceEntry {
                resource: field(entries, "resource").and_then(scalar_of),
                id: field(entries, "id").and_then(scalar_of),
            },
            _ => SourceEntry {
                resource: None,
                id: None,
            },
        })
        .collect())
}

/// The `generated` map to write, with the time as `%Y-%m-%dT%H:%M:%SZ`.
pub(crate) fn generated_node(by: &str, at: DateTime<Utc>) -> YamlNode {
    YamlNode::Map(vec![
        ("by".to_string(), YamlNode::Scalar(by.to_string())),
        (
            "at".to_string(),
            YamlNode::Scalar(at.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
        ),
    ])
}

/// [`generated_node`] plus `hash`, the hash of the page body.
pub(crate) fn generated_node_with_hash(by: &str, at: DateTime<Utc>, hash: &str) -> YamlNode {
    let YamlNode::Map(mut entries) = generated_node(by, at) else {
        unreachable!("generated_node returns a map");
    };
    entries.push(("hash".to_string(), YamlNode::Scalar(hash.to_string())));
    YamlNode::Map(entries)
}

/// True when `resource` starts with an RFC 3986 scheme: a letter, then
/// letters, digits, `+`, `-` or `.`, then `:` before any `/`.
pub(crate) fn has_uri_scheme(resource: &str) -> bool {
    let mut chars = resource.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for c in chars {
        match c {
            ':' => return true,
            c if c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.') => {}
            _ => return false,
        }
    }
    false
}

/// The note or file a `resource` names, counted from the folder of `page`.
/// `None` for a URI. A bare `a.md` is the note beside the page. It is never
/// a name lookup (OKF section 6). A leading `/` counts from the vault root.
pub(crate) fn resolve_resource(page: &VaultPath, resource: &str) -> Option<VaultPath> {
    if has_uri_scheme(resource) {
        return None;
    }
    let decoded = percent_decode(resource);
    let (folder, _) = page.flatten().get_parent_path();
    Some(folder.append(&VaultPath::new(decoded)).flatten().absolute())
}

/// `text`, the text of a note that moved from `from` to `to`, with each
/// relative `resource` of its `sources` list rewritten so that it names the
/// same note or file from the new folder. A resource that named the note
/// itself names it at `to`. See [`retarget_sources`] for what stays and when
/// the result is `None`.
///
/// A note rename calls it in every vault, with or without a wiki
/// declaration. A folder move rewrites the `resource` paths of the notes it
/// holds only when the vault has a valid declaration (see
/// `NoteVault::folder_source_candidates`).
pub(crate) fn move_sources(text: &str, from: &VaultPath, to: &VaultPath) -> Option<String> {
    let (from, to) = (from.flatten().absolute(), to.flatten().absolute());
    retarget_sources(text, &from, &to, |t| t.is_like(&from).then(|| to.clone()))
}

/// `text`, the text of a note that moved from `holder_from` to `holder_to`
/// (the same path when it stays), with each relative `resource` of its
/// `sources` list rewritten to the path from the note's new place to the
/// target's new place. `moved` gives the new place of a target that moved,
/// and `None` for a target that stays. A relative resource has no URI
/// scheme and no leading `/`. A resource with a leading `/` follows a target
/// that moved, in absolute form. A resource that already names the right place
/// keeps its text. Only the changed resource texts are rewritten: other
/// entry keys, their values, the comments between items and every other
/// frontmatter key stay as written. `None` when nothing changes: no YAML block, a
/// `sources` value that is not a list of maps, or no resource that needs a
/// new text.
pub(crate) fn retarget_sources(
    text: &str,
    holder_from: &VaultPath,
    holder_to: &VaultPath,
    moved: impl Fn(&VaultPath) -> Option<VaultPath>,
) -> Option<String> {
    let properties = NoteProperties::new(text, FrontmatterFormat::Yaml);
    let YamlNode::List(items) = properties.node(PROP_SOURCES)? else {
        return None;
    };
    if !items.iter().all(|item| matches!(item, YamlNode::Map(_))) {
        return None;
    }
    let mut edits: Vec<(usize, String)> = Vec::new();
    let items: Vec<YamlNode> = items
        .into_iter()
        .enumerate()
        .map(|(index, item)| {
            let YamlNode::Map(entries) = item else {
                return item;
            };
            let entries = entries
                .into_iter()
                .map(|(key, value)| match &value {
                    YamlNode::Scalar(resource) if key == "resource" => {
                        match retargeted_resource(resource, holder_from, holder_to, &moved) {
                            Some(new) => {
                                edits.push((index, new.clone()));
                                (key, YamlNode::Scalar(new))
                            }
                            None => (key, value),
                        }
                    }
                    _ => (key, value),
                })
                .collect();
            YamlNode::Map(entries)
        })
        .collect();
    if edits.is_empty() {
        return None;
    }
    // In place, so every byte the move does not change stays. A list this
    // edit cannot read in place is written again whole.
    properties
        .set_list_field_scalars(PROP_SOURCES, "resource", &edits)
        .or_else(|_| properties.set_node(PROP_SOURCES, &YamlNode::List(items)))
        .ok()
}

/// The new text of `resource`, held by a note that moved from `from` to
/// `to`, after its target moved as `moved` says. `None` when it stays: a URI,
/// an empty text, or a text that already names the target's new place from
/// `to`. A leading `/` counts from the vault root, so the note's own move
/// never changes it: it changes only when its target moves, and keeps its
/// absolute form.
fn retargeted_resource(
    resource: &str,
    from: &VaultPath,
    to: &VaultPath,
    moved: &impl Fn(&VaultPath) -> Option<VaultPath>,
) -> Option<String> {
    let resource = resource.trim();
    if resource.is_empty() || has_uri_scheme(resource) {
        return None;
    }
    if resource.starts_with(PATH_SEPARATOR) {
        let target = resolve_resource(from, resource)?;
        let new = moved(&target)?.flatten().absolute();
        if new.is_like(&target) {
            return None;
        }
        return Some(percent_encode(&new.to_string()));
    }
    let target = resolve_resource(from, resource)?;
    let target = moved(&target).map_or(target, |t| t.flatten().absolute());
    if resolve_resource(to, resource).is_some_and(|now| now.is_like(&target)) {
        return None;
    }
    Some(okf_link_path(&target, to))
}

/// The link text for a note or file, relative to the note that holds it.
/// A space, a parenthesis and a percent sign are encoded.
pub(crate) fn okf_link_path(target: &VaultPath, from_note: &VaultPath) -> String {
    percent_encode(&target.relative_link_from_note(from_note).to_string())
}

/// The link text for a folder, with a trailing `/` (OKF section 8.1).
pub(crate) fn okf_folder_link(folder: &VaultPath, from_note: &VaultPath) -> String {
    let text = okf_link_path(folder, from_note);
    if text.is_empty() {
        return format!(".{PATH_SEPARATOR}");
    }
    let text = text.trim_end_matches(PATH_SEPARATOR);
    format!("{text}{PATH_SEPARATOR}")
}

/// The `title` property when it is text. Otherwise the file name without its
/// extension (design decision 27).
pub(crate) fn page_title(text: &str, path: &VaultPath) -> String {
    if let Some(YamlNode::Scalar(title)) =
        NoteProperties::new(text, FrontmatterFormat::Yaml).node(PROP_TITLE)
    {
        let title = title.trim();
        if !title.is_empty() {
            return title.to_string();
        }
    }
    path.get_clean_name()
}

/// The id of a source note: its file name without extension.
pub(crate) fn source_id(source: &VaultPath) -> String {
    source.get_clean_name()
}

/// True when the page was generated on a day before the source was ingested.
/// A `DateTime` is moved to `local` before its date is taken. A `Date` is
/// used as written. The same day is not stale. Other value types give false.
pub(crate) fn is_stale<Tz: TimeZone>(
    generated_at: &GeneratedAt,
    ingested_at: &PropertyValue,
    local: &Tz,
) -> bool {
    let generated = match generated_at {
        GeneratedAt::Date(d) => *d,
        GeneratedAt::DateTime(dt) => dt.with_timezone(local).date_naive(),
    };
    let ingested = match ingested_at {
        PropertyValue::Date(d) => *d,
        PropertyValue::DateTime(dt) => dt.naive_local().date(),
        _ => return false,
    };
    generated < ingested
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nfs::wiki_declaration::is_reserved_note;

    fn vp(s: &str) -> VaultPath {
        VaultPath::new(s)
    }

    #[test]
    fn reserved_notes_are_index_and_log() {
        assert!(is_reserved_note(&vp("/wiki/index.md")));
        assert!(is_reserved_note(&vp("/wiki/bees/log.md")));
        assert!(is_reserved_note(&vp("/wiki/Index.md")));
        assert!(!is_reserved_note(&vp("/wiki/logbook.md")));
    }

    #[test]
    fn generated_at_takes_a_date_or_an_offset_time() {
        assert!(matches!(
            parse_generated_at("2026-12-03"),
            Some(GeneratedAt::Date(_))
        ));
        assert!(matches!(
            parse_generated_at("2026-12-03T10:00:00Z"),
            Some(GeneratedAt::DateTime(_))
        ));
        assert!(matches!(
            parse_generated_at("2026-12-03T10:00:00+09:00"),
            Some(GeneratedAt::DateTime(_))
        ));
        assert_eq!(parse_generated_at("2026-12-03T10:00:00"), None);
        assert_eq!(parse_generated_at("soon"), None);
    }

    #[test]
    fn read_generated_refuses_a_scalar() {
        assert!(read_generated(&YamlNode::Scalar("x".into())).is_err());
        let node = YamlNode::Map(vec![
            ("by".into(), YamlNode::Scalar("kimun".into())),
            ("at".into(), YamlNode::Scalar("2026-12-03".into())),
        ]);
        let g = read_generated(&node).unwrap();
        assert_eq!(g.by.as_deref(), Some("kimun"));
        assert!(g.at.is_some());
        assert_eq!(g.at_text.as_deref(), Some("2026-12-03"));
    }

    #[test]
    fn read_sources_keeps_an_item_with_no_resource() {
        assert!(read_sources(&YamlNode::Scalar("x".into())).is_err());
        let node = YamlNode::List(vec![
            YamlNode::Map(vec![(
                "resource".into(),
                YamlNode::Scalar("../sources/a.md".into()),
            )]),
            YamlNode::Scalar("loose".into()),
        ]);
        let sources = read_sources(&node).unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].resource.as_deref(), Some("../sources/a.md"));
        assert_eq!(sources[1].resource, None);
    }

    #[test]
    fn generated_node_round_trips_through_the_reader() {
        let at = Utc.with_ymd_and_hms(2026, 12, 3, 10, 0, 0).unwrap();
        let g = read_generated(&generated_node("kimun", at)).unwrap();
        assert_eq!(g.at_text.as_deref(), Some("2026-12-03T10:00:00Z"));
        assert!(g.at.is_some());
    }

    #[test]
    fn uri_schemes_are_told_from_paths() {
        assert!(has_uri_scheme("https://e.com/x"));
        assert!(has_uri_scheme("mailto:a@b.c"));
        assert!(!has_uri_scheme("a/b:c.md"));
        assert!(!has_uri_scheme("../x.md"));
        assert!(!has_uri_scheme("1a:b"));
        assert!(!has_uri_scheme("x.md"));
    }

    #[test]
    fn resolve_resource_counts_from_the_page_folder() {
        let page = vp("/wiki/bees/a.md");
        assert_eq!(
            resolve_resource(&page, "../sources/x.md"),
            Some(vp("/wiki/sources/x.md"))
        );
        assert_eq!(resolve_resource(&page, "x.md"), Some(vp("/wiki/bees/x.md")));
        assert_eq!(resolve_resource(&page, "https://e.com/x"), None);
    }

    #[test]
    fn okf_path_round_trips_a_space_and_parentheses() {
        let target = vp("/wiki/my page (2).md");
        let from = vp("/wiki/index.md");
        let text = okf_link_path(&target, &from);
        assert_eq!(text, "my%20page%20%282%29.md");
        assert_eq!(resolve_resource(&from, &text), Some(target));
    }

    #[test]
    fn move_sources_rewrites_only_relative_resources_that_change() {
        let text = "---\nsources:\n  - id: x\n    resource: x.md\n  - resource: a.md\n---\nbody";
        let from = vp("/wiki/a.md");
        let out = move_sources(text, &from, &vp("/wiki/bees/a.md")).unwrap();
        assert_eq!(
            out,
            "---\nsources:\n  - id: x\n    resource: ../x.md\n  - resource: a.md\n---\nbody"
        );
        // A rename in the same folder changes nothing but a resource that
        // names the page itself.
        assert_eq!(
            move_sources(text, &from, &vp("/wiki/b.md")).unwrap(),
            "---\nsources:\n  - id: x\n    resource: x.md\n  - resource: b.md\n---\nbody"
        );
        let plain = "---\nsources:\n  - resource: x.md\n---\nbody";
        assert_eq!(move_sources(plain, &from, &vp("/wiki/b.md")), None);
    }

    /// A `moved` mapping for one note that moves from `from` to `to`.
    fn one_move(from: &str, to: &str) -> impl Fn(&VaultPath) -> Option<VaultPath> {
        let (from, to) = (vp(from), vp(to));
        move |t: &VaultPath| t.is_like(&from).then(|| to.clone())
    }

    #[test]
    fn retarget_follows_a_moved_target() {
        let text = "---\nsources:\n  - resource: sources/a.md\n---\nbody";
        let page = vp("/wiki/p.md");
        let out = retarget_sources(
            text,
            &page,
            &page,
            one_move("/wiki/sources/a.md", "/wiki/sources/old/a.md"),
        )
        .unwrap();
        assert_eq!(
            out,
            "---\nsources:\n  - resource: sources/old/a.md\n---\nbody"
        );
    }

    #[test]
    fn retarget_follows_both_moves() {
        let text = "---\nsources:\n  - resource: sources/a.md\n---\nbody";
        let out = retarget_sources(
            text,
            &vp("/wiki/p.md"),
            &vp("/wiki/bees/p.md"),
            one_move("/wiki/sources/a.md", "/wiki/sources/old/a.md"),
        )
        .unwrap();
        assert_eq!(
            out,
            "---\nsources:\n  - resource: ../sources/old/a.md\n---\nbody"
        );
    }

    /// A URL and an unrelated entry stay. A resource with a leading `/`
    /// counts from the vault root: it follows its target in the same
    /// absolute form.
    #[test]
    fn retarget_leaves_urls_and_follows_an_absolute_target() {
        let text = "---\nsources:\n  - resource: https://e.com/a.md\n  - resource: /wiki/sources/a.md\n  - resource: sources/b.md\n  - resource: sources/a.md\n---\nbody";
        let page = vp("/wiki/p.md");
        let out = retarget_sources(
            text,
            &page,
            &page,
            one_move("/wiki/sources/a.md", "/wiki/sources/old/a.md"),
        )
        .unwrap();
        assert_eq!(
            out,
            "---\nsources:\n  - resource: https://e.com/a.md\n  - resource: /wiki/sources/old/a.md\n  - resource: sources/b.md\n  - resource: sources/old/a.md\n---\nbody"
        );
    }

    /// When only the citing page moves, an absolute resource still names
    /// its target, so it stays.
    #[test]
    fn retarget_keeps_an_absolute_resource_when_only_the_page_moves() {
        let text = "---\nsources:\n  - resource: /wiki/sources/a.md\n---\nbody";
        let out = retarget_sources(
            text,
            &vp("/wiki/p.md"),
            &vp("/wiki/bees/p.md"),
            one_move("/wiki/sources/zzz.md", "/wiki/sources/old/zzz.md"),
        );
        assert_eq!(out, None);
    }

    /// A retarget changes the bytes of the one resource that moved. A
    /// number, a boolean, an alias, quoting and the comments between items
    /// stay exactly as written.
    #[test]
    fn retarget_rewrites_one_resource_in_place() {
        let text = "---\nsources:\n  - resource: sources/a.md # first\n    id: 12\n    primary: true\n    tag: &t ñandú\n  # the second one\n  - resource: 'sources/b.md'\n    id: b\n    tag: *t\n  - resource: \"sources/a.md\"\n---\nbody";
        let page = vp("/wiki/p.md");
        let out = retarget_sources(
            text,
            &page,
            &page,
            one_move("/wiki/sources/a.md", "/wiki/sources/old/a.md"),
        )
        .unwrap();
        assert_eq!(
            out,
            text.replacen("resource: sources/a.md", "resource: sources/old/a.md", 1)
                .replacen("\"sources/a.md\"", "\"sources/old/a.md\"", 1)
        );
    }

    #[test]
    fn retarget_returns_none_when_nothing_changes() {
        let page = vp("/wiki/p.md");
        let moved = || one_move("/wiki/sources/a.md", "/wiki/sources/old/a.md");
        let other = "---\nsources:\n  - resource: sources/b.md\n---\nbody";
        assert_eq!(retarget_sources(other, &page, &page, moved()), None);
        // Already right: the entry names the new place.
        let right = "---\nsources:\n  - resource: sources/old/a.md\n---\nbody";
        assert_eq!(retarget_sources(right, &page, &page, moved()), None);
        // Refused shapes.
        let scalar = "---\nsources: sources/a.md\n---\nbody";
        assert_eq!(retarget_sources(scalar, &page, &page, moved()), None);
        let loose = "---\nsources:\n  - sources/a.md\n  - resource: sources/a.md\n---\nbody";
        assert_eq!(retarget_sources(loose, &page, &page, moved()), None);
        let toml = "+++\nsources = [{ resource = \"sources/a.md\" }]\n+++\nbody";
        assert_eq!(retarget_sources(toml, &page, &page, moved()), None);
        assert_eq!(retarget_sources("body", &page, &page, moved()), None);
    }

    #[test]
    fn folder_link_ends_with_a_slash() {
        assert_eq!(
            okf_folder_link(&vp("/wiki/bees"), &vp("/wiki/index.md")),
            "bees/"
        );
    }

    #[test]
    fn page_title_falls_back_to_the_file_name() {
        let path = vp("/wiki/bee-keeping.md");
        assert_eq!(
            page_title("---\ntitle: Bee Keeping\n---\nbody", &path),
            "Bee Keeping"
        );
        assert_eq!(page_title("---\ntitle: \n---\nbody", &path), "bee-keeping");
        assert_eq!(page_title("no frontmatter", &path), "bee-keeping");
        assert_eq!(source_id(&vp("/sources/a-note.md")), "a-note");
    }

    #[test]
    fn generated_at_is_compared_as_a_local_day() {
        let ingested = PropertyValue::Date(NaiveDate::from_ymd_opt(2026, 12, 3).unwrap());
        let at =
            GeneratedAt::DateTime(DateTime::parse_from_rfc3339("2026-12-02T23:30:00Z").unwrap());
        let east = FixedOffset::east_opt(9 * 3600).unwrap();
        assert!(!is_stale(&at, &ingested, &east));
        let at =
            GeneratedAt::DateTime(DateTime::parse_from_rfc3339("2026-12-03T02:00:00Z").unwrap());
        let west = FixedOffset::west_opt(5 * 3600).unwrap();
        assert!(is_stale(&at, &ingested, &west));
    }

    #[test]
    fn is_stale_compares_dates_and_ignores_other_types() {
        let day = |d| NaiveDate::from_ymd_opt(2026, 1, d).unwrap();
        let ingested = PropertyValue::Date(day(2));
        assert!(is_stale(&GeneratedAt::Date(day(1)), &ingested, &Utc));
        assert!(!is_stale(&GeneratedAt::Date(day(2)), &ingested, &Utc));
        assert!(!is_stale(&GeneratedAt::Date(day(3)), &ingested, &Utc));
        assert!(!is_stale(
            &GeneratedAt::Date(day(1)),
            &PropertyValue::Number(1.0),
            &Utc
        ));
    }
}
