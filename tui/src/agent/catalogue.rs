//! The wiki catalogue the `wiki_catalogue` tool lists: the wiki pages with
//! their titles and descriptions, or an overview of the wiki's groups. The
//! caller builds it from the vault and hands it to the tool runner; this
//! module only renders it. Ported from the catalogue part of
//! `server/src/vault_context.rs` and its rendering in `server/src/tools.rs`.

use kimun_core::nfs::VaultPath;
use serde::{Deserialize, Serialize};

/// The name of the tool that lists the catalogue.
pub const CATALOGUE_TOOL: &str = "wiki_catalogue";

/// Room kept in a catalogue result for the closing line, in characters.
const CATALOGUE_CLOSING_ROOM: usize = 200;

/// The wiki pages as the app lists them.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct Catalogue {
    #[serde(default)]
    pub entries: Vec<CatalogueEntry>,
    #[serde(default)]
    pub groups: Vec<CatalogueGroup>,
    /// How many pages the wiki has, as the app counted them.
    #[serde(default)]
    pub total: usize,
}

/// One wiki page.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct CatalogueEntry {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    /// The group folder the page sits in.
    #[serde(default)]
    pub group: String,
}

/// One group folder of the wiki, for the overview.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct CatalogueGroup {
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub pages: usize,
    #[serde(default)]
    pub sample_titles: Vec<String>,
}

/// Two folder names name the same folder: compared by component, ignoring
/// case and leading or trailing separators.
fn same_folder(a: &str, b: &str) -> bool {
    VaultPath::new(a.trim()).is_like(&VaultPath::new(b.trim()))
}

fn entry_line(e: &CatalogueEntry) -> String {
    let mut line = format!("{}  {}", e.path, e.title);
    if let Some(description) = e.description.as_deref().filter(|s| !s.is_empty()) {
        line.push_str("  ");
        line.push_str(description);
    }
    line
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Joins `lines` from `offset` while the text stays under `cap`, and never
/// cuts a line. When the lines run out, `footer` ends the text. Otherwise the
/// text ends with the offset for the next call.
fn page_lines(
    lines: &[String],
    offset: usize,
    footer: Option<&str>,
    middle_note: Option<&str>,
    cap: usize,
) -> String {
    let n = lines.len();
    if offset >= n {
        return format!("No more entries. There are {n}.");
    }
    let budget = cap.saturating_sub(CATALOGUE_CLOSING_ROOM);
    let mut text = String::new();
    let mut used = 0;
    let mut end = offset;
    for line in &lines[offset..] {
        let len = line.chars().count() + 1;
        if used + len > budget && end > offset {
            break;
        }
        text.push_str(line);
        text.push('\n');
        used += len;
        end += 1;
    }
    if end == n {
        if let Some(footer) = footer {
            text.push_str(footer);
        } else {
            text.pop();
        }
    } else {
        text.push_str(&format!(
            "Shown {}-{end} of {n}. Call {CATALOGUE_TOOL} again with offset {end}.",
            offset + 1
        ));
        if let Some(note) = middle_note {
            text.push(' ');
            text.push_str(note);
        }
    }
    text
}

/// The closing line of a list that holds `sent` of `total` pages. `place`
/// says where to search, as in `inside wiki/bees`.
fn cut_footer(sent: usize, total: usize, place: &str) -> String {
    format!("{sent} of {total} pages listed. Search {place} for the rest.")
}

/// The `wiki_catalogue` result: the flat list of a small wiki, the overview
/// of a large one, or the pages of one group, at most `cap` characters. An
/// `Err` is the message for an unknown group.
pub fn render(
    c: &Catalogue,
    group: Option<&str>,
    offset: usize,
    cap: usize,
) -> Result<String, String> {
    Ok(match group {
        Some(g) => {
            let wanted = g.trim();
            let lines: Vec<String> = c
                .entries
                .iter()
                .filter(|e| same_folder(&e.group, wanted))
                .map(entry_line)
                .collect();
            let known = c.groups.iter().find(|x| same_folder(&x.folder, wanted));
            if lines.is_empty() {
                return match known {
                    Some(x) if x.pages == 0 => {
                        Ok(format!("{wanted} holds no pages besides its group page."))
                    }
                    Some(_) => Ok(format!(
                        "The pages of {wanted} were not sent. Search inside {wanted} to find them."
                    )),
                    None => Err(format!("no group `{g}` in the wiki catalogue")),
                };
            }
            // The app stops sending entries at a cap, so a group can be cut.
            let footer = known
                .filter(|x| x.pages > lines.len())
                .map(|x| cut_footer(lines.len(), x.pages, &format!("inside {wanted}")));
            page_lines(&lines, offset, footer.as_deref(), footer.as_deref(), cap)
        }
        None if !c.groups.is_empty() => {
            let lines: Vec<String> = c
                .groups
                .iter()
                .map(|g| {
                    let pages = plural(g.pages, "page", "pages");
                    match g.description.as_deref().filter(|s| !s.is_empty()) {
                        Some(s) => format!("group {}  {pages}  {s}", g.folder),
                        None if g.sample_titles.is_empty() => {
                            format!("group {}  {pages}", g.folder)
                        }
                        None => format!(
                            "group {}  {pages}  titles: {}",
                            g.folder,
                            g.sample_titles.join(", ")
                        ),
                    }
                })
                .collect();
            let footer = format!(
                "{} in {}. Call {CATALOGUE_TOOL} with group set to a folder to list its pages.",
                plural(c.total, "page", "pages"),
                plural(c.groups.len(), "group", "groups"),
            );
            page_lines(&lines, offset, Some(&footer), None, cap)
        }
        None => {
            let lines: Vec<String> = c.entries.iter().map(entry_line).collect();
            if lines.is_empty() {
                "The wiki has no pages.".to_string()
            } else {
                // The app can send fewer entries than the wiki has pages.
                let cut = (c.total > lines.len())
                    .then(|| cut_footer(lines.len(), c.total, "the wiki folder"));
                page_lines(&lines, offset, cut.as_deref(), cut.as_deref(), cap)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize, group: &str) -> CatalogueEntry {
        CatalogueEntry {
            path: format!("{group}/p{n}"),
            title: format!("Page {n}"),
            description: Some(format!("about {n}")),
            group: group.to_string(),
        }
    }

    #[test]
    fn a_small_wiki_is_one_list() {
        let c = Catalogue {
            entries: vec![entry(1, "wiki"), entry(2, "wiki")],
            groups: vec![],
            total: 2,
        };
        let text = render(&c, None, 0, 12_000).unwrap();
        assert_eq!(text, "wiki/p1  Page 1  about 1\nwiki/p2  Page 2  about 2");
    }

    #[test]
    fn a_group_lists_its_pages_ignoring_case_and_slashes() {
        let c = Catalogue {
            entries: vec![entry(1, "wiki/bees"), entry(2, "wiki/ants")],
            groups: vec![CatalogueGroup {
                folder: "wiki/bees".into(),
                pages: 1,
                ..Default::default()
            }],
            total: 2,
        };
        let text = render(&c, Some("/Wiki/Bees/"), 0, 12_000).unwrap();
        assert_eq!(text, "wiki/bees/p1  Page 1  about 1");
        assert!(render(&c, Some("wiki/wasps"), 0, 12_000).is_err());
    }

    #[test]
    fn a_long_list_ends_with_the_next_offset() {
        let c = Catalogue {
            entries: (0..50).map(|n| entry(n, "wiki")).collect(),
            groups: vec![],
            total: 50,
        };
        let text = render(&c, None, 0, 600).unwrap();
        assert!(
            text.contains("Call wiki_catalogue again with offset"),
            "{text}"
        );
        assert!(text.chars().count() <= 600, "{text}");
    }

    #[test]
    fn the_overview_lists_groups_with_their_counts() {
        let c = Catalogue {
            entries: vec![],
            groups: vec![CatalogueGroup {
                folder: "wiki/bees".into(),
                description: None,
                pages: 3,
                sample_titles: vec!["Hives".into()],
            }],
            total: 3,
        };
        let text = render(&c, None, 0, 12_000).unwrap();
        assert!(
            text.starts_with("group wiki/bees  3 pages  titles: Hives"),
            "{text}"
        );
        assert!(text.ends_with(
            "3 pages in 1 group. Call wiki_catalogue with group set to a folder to list its pages."
        ));
    }
}
