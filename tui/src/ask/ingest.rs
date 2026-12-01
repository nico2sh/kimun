//! The pieces of an ingest that the TUI builds: reading the argument of the
//! `ingest` command, the text of a source note for the server, and the
//! question used to retrieve related wiki pages.

use kimun_core::nfs::VaultPath;
use kimun_core::{NoteVault, WikiDeclaration};

use super::actions::{ActionGroup, ClientStep};
use crate::server_client::IngestSource;

/// The most characters of a source the TUI sends. It must equal
/// `MAX_SOURCE_CHARS` in `server/src/ingest.rs`: the server's prompt prints
/// that number when `truncated` is set, so both sides cut at the same size.
pub const SOURCE_CHARS: usize = 30_000;

/// How many characters of the source start the retrieval question.
pub const EXCERPT_CHARS: usize = 300;

/// What the user named after `ingest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestArg {
    Url(String),
    Note(VaultPath),
}

/// Reads `ingest <url>` or `ingest <note path>`. The first word is `ingest`
/// in any case, and exactly one argument follows. A note name of several
/// words is written in double quotes: `ingest "Bee health"`. Anything else is
/// `None`, so a long question that starts with the word stays a normal
/// question.
pub fn parse_ingest(text: &str) -> Option<IngestArg> {
    let text = text.trim_start();
    let (first, rest) = text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()));
    if !first.eq_ignore_ascii_case("ingest") {
        return None;
    }
    let rest = rest.trim();
    if let Some(quoted) = rest.strip_prefix('"') {
        let name = quoted.strip_suffix('"')?.trim();
        if name.is_empty() || name.contains('"') {
            return None;
        }
        return Some(IngestArg::Note(VaultPath::note_path_from(name)));
    }
    let mut words = rest.split_whitespace();
    let arg = words.next()?;
    if words.next().is_some() {
        return None;
    }
    let lower = arg.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(IngestArg::Url(arg.to_string()))
    } else {
        Some(IngestArg::Note(VaultPath::note_path_from(arg)))
    }
}

/// The title of a note text: its first heading, or `fallback`.
pub(crate) fn heading_or(text: &str, fallback: String) -> String {
    kimun_core::note::text_below_frontmatter(text)
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with('#'))
        .map(|l| l.trim_start_matches('#').trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or(fallback)
}

/// Loads the note at `path` as the source of an ingest. The title is the first
/// heading or the clean name of the note. The text is cut to [`SOURCE_CHARS`]
/// characters, and `truncated` says whether it was cut.
pub async fn read_source(vault: &NoteVault, path: &VaultPath) -> Result<IngestSource, String> {
    let full = vault
        .get_note_text(path)
        .await
        .map_err(|e| format!("Could not read {}: {e}", path.to_bare_string()))?;
    let title = heading_or(&full, path.get_clean_name());
    let (text, truncated) = match full.char_indices().nth(SOURCE_CHARS) {
        Some((end, _)) => (full[..end].to_string(), true),
        None => (full, false),
    };
    Ok(IngestSource {
        title,
        path: path.to_string(),
        text,
        truncated,
    })
}

/// The question that retrieves the wiki pages near the source. Its last
/// sentence covers a server too old to read the `ingest` field: the model then
/// sees only this question and says so instead of making up a summary.
pub fn retrieval_question(source: &IngestSource) -> String {
    let excerpt: String = source
        .text
        .chars()
        .take(EXCERPT_CHARS)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    format!(
        "Ingest the source \"{}\": {} If you received no ingest source, say that the server cannot ingest.",
        source.title,
        excerpt.trim()
    )
}

/// Whether `path` is a note inside the sources folder of the wiki.
pub fn in_sources(declaration: &WikiDeclaration, path: &VaultPath) -> bool {
    declaration.sources_path().is_ancestor_of(path)
}

/// What the start of an ingest decided. `wiki` says whether the vault is a
/// wiki, which sets the follow-up title.
#[derive(Debug)]
pub enum IngestStart {
    /// A first card must be confirmed before the follow-up.
    Card { group: ActionGroup, wiki: bool },
    /// The note is a source already: the follow-up starts at once.
    Now { path: VaultPath, wiki: bool },
}

/// The title the user sees for the turn that starts an ingest.
pub fn start_title(arg: &IngestArg) -> String {
    match arg {
        IngestArg::Url(url) => format!("Ingest {url}"),
        IngestArg::Note(path) => format!("Ingest {}", path.get_clean_name()),
    }
}

/// The title of the follow-up turn that proposes the changes.
pub fn follow_up_title(source: &VaultPath, wiki: bool, already: bool) -> String {
    let what = if wiki { "wiki changes" } else { "summary note" };
    let saved = if already { " (already saved)" } else { "" };
    format!("Ingest {}: {what}{saved}", source.get_clean_name())
}

/// The short answer of a turn that waits for its first card.
pub fn card_answer(wiki: bool) -> &'static str {
    if wiki {
        "Confirm the card to save the source. Then I will propose the wiki changes."
    } else {
        "Confirm the card to save the page. Then I will propose a summary note."
    }
}

/// Decides how an ingest of `arg` starts. A broken wiki declaration, or a note
/// that does not exist, is an error with a plain message.
pub async fn plan_start(vault: &NoteVault, arg: IngestArg) -> Result<IngestStart, String> {
    let declaration = vault.wiki_declaration().await.map_err(|e| e.to_string())?;
    let wiki = declaration.is_some();
    match arg {
        IngestArg::Url(url) => {
            let (step, label) = if wiki {
                (
                    ClientStep::ClipSource { url: url.clone() },
                    format!("Save {url} as a source"),
                )
            } else {
                let folder = vault.inbox_path().clone();
                let label = format!("Save {url} as a note in {}", folder.to_bare_string());
                (ClientStep::ClipNote { url, folder }, label)
            };
            Ok(IngestStart::Card {
                group: ActionGroup::client(step, label),
                wiki,
            })
        }
        IngestArg::Note(path) => {
            if !vault.exists(&path).await {
                return Err(format!(
                    "I cannot find that note: {}",
                    path.to_bare_string()
                ));
            }
            match declaration {
                Some(d) if !in_sources(&d, &path) => {
                    let label = format!(
                        "Copy {} into the sources folder as a source",
                        path.to_bare_string()
                    );
                    let step = ClientStep::CopyToSources { from: path };
                    Ok(IngestStart::Card {
                        group: ActionGroup::client(step, label),
                        wiki,
                    })
                }
                _ => Ok(IngestStart::Now { path, wiki }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimun_core::VaultConfig;

    async fn vault() -> (tempfile::TempDir, NoteVault) {
        let dir = tempfile::TempDir::new().unwrap();
        let vault = NoteVault::new(VaultConfig::new(crate::test_support::sys(dir.path())))
            .await
            .unwrap();
        vault.validate_and_init().await.unwrap();
        (dir, vault)
    }

    #[test]
    fn parse_ingest_reads_a_url_a_path_and_rejects_the_rest() {
        assert_eq!(
            parse_ingest("ingest https://a.example/x"),
            Some(IngestArg::Url("https://a.example/x".into()))
        );
        assert_eq!(
            parse_ingest("  INGEST   http://a.example "),
            Some(IngestArg::Url("http://a.example".into()))
        );
        assert_eq!(
            parse_ingest("Ingest notes/idea"),
            Some(IngestArg::Note(VaultPath::note_path_from("notes/idea")))
        );
        assert_eq!(
            parse_ingest("ingest \"Bee health\""),
            Some(IngestArg::Note(VaultPath::note_path_from("Bee health")))
        );
        assert_eq!(
            parse_ingest("ingest  \" notes/Bee health \" "),
            Some(IngestArg::Note(VaultPath::note_path_from(
                "notes/Bee health"
            )))
        );
        assert_eq!(
            parse_ingest("ingest \"Bee health"),
            None,
            "no closing quote"
        );
        assert_eq!(parse_ingest("ingest \"a\" b"), None, "text after the quote");
        assert_eq!(parse_ingest("ingest \"  \""), None, "a blank name");
        assert_eq!(parse_ingest("ingest"), None);
        assert_eq!(parse_ingest("ingest a b"), None);
        assert_eq!(parse_ingest("ingest the news from today please"), None);
        assert_eq!(parse_ingest("what is ingest"), None);
        assert_eq!(parse_ingest("ingestion x"), None);
        assert_eq!(parse_ingest(""), None);
    }

    #[tokio::test]
    async fn read_source_cuts_a_long_source_and_sets_truncated() {
        let (_d, v) = vault().await;
        let p = VaultPath::note_path_from("long");
        v.create_note(&p, &"é".repeat(SOURCE_CHARS + 5))
            .await
            .unwrap();
        let s = read_source(&v, &p).await.unwrap();
        assert!(s.truncated);
        assert_eq!(s.text.chars().count(), SOURCE_CHARS);
        let q = VaultPath::note_path_from("short");
        v.create_note(&q, "tiny").await.unwrap();
        let s = read_source(&v, &q).await.unwrap();
        assert!(!s.truncated);
        assert_eq!(s.text, "tiny");
        assert_eq!(s.path, q.to_string());
        let exact = VaultPath::note_path_from("exact");
        v.create_note(&exact, &"a".repeat(SOURCE_CHARS))
            .await
            .unwrap();
        assert!(!read_source(&v, &exact).await.unwrap().truncated);
    }

    #[tokio::test]
    async fn read_source_takes_the_title_from_the_first_heading() {
        let (_d, v) = vault().await;
        let p = VaultPath::note_path_from("notes/with-heading");
        v.create_note(&p, "---\ntags: x\n---\nintro\n## Bees and wasps\nbody")
            .await
            .unwrap();
        assert_eq!(read_source(&v, &p).await.unwrap().title, "Bees and wasps");
        let q = VaultPath::note_path_from("notes/plain-name");
        v.create_note(&q, "no heading here").await.unwrap();
        assert_eq!(read_source(&v, &q).await.unwrap().title, "plain-name");
        let missing = VaultPath::note_path_from("nope");
        assert!(read_source(&v, &missing).await.is_err());
    }

    #[test]
    fn heading_or_skips_toml_frontmatter_and_a_byte_order_mark() {
        let toml = "+++\n# not a title\ntags = \"x\"\n+++\n## Real title\nbody";
        assert_eq!(heading_or(toml, "fb".into()), "Real title");
        let bom = "\u{feff}# Marked\nbody";
        assert_eq!(heading_or(bom, "fb".into()), "Marked");
        let bom_yaml = "\u{feff}---\n# no\n---\n# Yes\n";
        assert_eq!(heading_or(bom_yaml, "fb".into()), "Yes");
    }

    #[test]
    fn retrieval_question_is_one_line_and_cut() {
        let source = IngestSource {
            title: "Bees".into(),
            path: "/bees.md".into(),
            text: format!("line one\nline two\n{}", "x".repeat(500)),
            truncated: false,
        };
        let q = retrieval_question(&source);
        assert!(q.starts_with("Ingest the source \"Bees\": line one line two xxx"));
        assert!(!q.contains('\n'));
        let excerpt = q
            .strip_prefix("Ingest the source \"Bees\": ")
            .unwrap()
            .strip_suffix(" If you received no ingest source, say that the server cannot ingest.")
            .expect("the old-server sentence ends the question");
        assert_eq!(excerpt.chars().count(), EXCERPT_CHARS);
    }

    #[test]
    fn in_sources_checks_the_declared_folder() {
        let d = WikiDeclaration::defaults();
        assert!(in_sources(&d, &VaultPath::note_path_from("sources/a")));
        assert!(in_sources(&d, &VaultPath::note_path_from("/sources/x/a")));
        assert!(!in_sources(&d, &VaultPath::note_path_from("wiki/a")));
        assert!(!in_sources(&d, &VaultPath::note_path_from("sourcesx/a")));
    }

    /// A hand-written declaration can name the folder as `./sources/` or
    /// `sources/`. It resolves the way core resolves it.
    #[test]
    fn in_sources_resolves_a_relative_declared_folder() {
        for written in ["./sources/", "sources/", "./raw/../sources"] {
            let d = WikiDeclaration {
                sources: written.to_string(),
                ..WikiDeclaration::defaults()
            };
            assert!(
                in_sources(&d, &VaultPath::note_path_from("sources/a")),
                "{written}"
            );
            assert!(
                !in_sources(&d, &VaultPath::note_path_from("wiki/a")),
                "{written}"
            );
        }
    }

    use crate::ask::actions::ItemAction;
    use crate::test_support::temp_vault;
    use kimun_core::WikiInitOptions;

    fn first_step(start: IngestStart) -> (ClientStep, String, bool) {
        let IngestStart::Card { group, wiki } = start else {
            panic!("expected a card, got {start:?}");
        };
        let item = group.items.into_iter().next().unwrap();
        let ItemAction::Client(step) = item.action else {
            panic!()
        };
        (step, item.label, wiki)
    }

    #[tokio::test]
    async fn a_url_in_a_wiki_vault_starts_with_a_clip_source_card() {
        let v = temp_vault("ing").await;
        v.wiki_init(WikiInitOptions::default()).await.unwrap();
        let start = plan_start(&v, IngestArg::Url("https://a.example/x".into()))
            .await
            .unwrap();
        let (step, label, wiki) = first_step(start);
        assert_eq!(
            step,
            ClientStep::ClipSource {
                url: "https://a.example/x".into()
            }
        );
        assert_eq!(label, "Save https://a.example/x as a source");
        assert!(wiki);
    }

    #[tokio::test]
    async fn a_url_in_a_plain_vault_starts_with_a_note_card_for_the_inbox() {
        let v = temp_vault("ing").await;
        let start = plan_start(&v, IngestArg::Url("https://a.example/x".into()))
            .await
            .unwrap();
        let (step, label, wiki) = first_step(start);
        let inbox = v.inbox_path().clone();
        assert_eq!(
            step,
            ClientStep::ClipNote {
                url: "https://a.example/x".into(),
                folder: inbox.clone()
            }
        );
        assert_eq!(
            label,
            format!(
                "Save https://a.example/x as a note in {}",
                inbox.to_bare_string()
            )
        );
        assert!(!wiki);
    }

    #[tokio::test]
    async fn a_note_in_the_sources_folder_starts_the_follow_up_at_once() {
        let v = temp_vault("ing").await;
        v.wiki_init(WikiInitOptions::default()).await.unwrap();
        let p = VaultPath::note_path_from("sources/a");
        v.create_note(&p, "text").await.unwrap();
        match plan_start(&v, IngestArg::Note(p.clone())).await.unwrap() {
            IngestStart::Now { path, wiki } => assert_eq!((path, wiki), (p, true)),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_note_outside_the_sources_folder_makes_a_copy_card_in_a_wiki_vault() {
        let v = temp_vault("ing").await;
        v.wiki_init(WikiInitOptions::default()).await.unwrap();
        let p = VaultPath::note_path_from("notes/a");
        v.create_note(&p, "text").await.unwrap();
        let (step, label, wiki) =
            first_step(plan_start(&v, IngestArg::Note(p.clone())).await.unwrap());
        assert_eq!(step, ClientStep::CopyToSources { from: p.clone() });
        assert_eq!(
            label,
            format!(
                "Copy {} into the sources folder as a source",
                p.to_bare_string()
            )
        );
        assert!(wiki);
    }

    #[tokio::test]
    async fn a_note_in_a_plain_vault_starts_the_follow_up_at_once() {
        let v = temp_vault("ing").await;
        let p = VaultPath::note_path_from("notes/a");
        v.create_note(&p, "text").await.unwrap();
        match plan_start(&v, IngestArg::Note(p.clone())).await.unwrap() {
            IngestStart::Now { path, wiki } => assert_eq!((path, wiki), (p, false)),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_missing_note_fails_with_a_plain_message() {
        let v = temp_vault("ing").await;
        let p = VaultPath::note_path_from("nope");
        let e = plan_start(&v, IngestArg::Note(p.clone()))
            .await
            .unwrap_err();
        assert_eq!(
            e,
            format!("I cannot find that note: {}", p.to_bare_string())
        );
    }

    #[tokio::test]
    async fn a_broken_declaration_fails_the_start_with_its_error() {
        let v = temp_vault("ing").await;
        v.wiki_init(WikiInitOptions::default()).await.unwrap();
        let file = v
            .workspace_path()
            .clone()
            .into_path_buf()
            .join(".kimun/wiki.toml");
        std::fs::write(file, "not [valid").unwrap();
        let e = plan_start(&v, IngestArg::Url("https://a.example".into()))
            .await
            .unwrap_err();
        assert!(!e.is_empty());
    }

    #[test]
    fn the_titles_name_the_source() {
        let p = VaultPath::note_path_from("sources/bees");
        assert_eq!(
            follow_up_title(&p, true, false),
            "Ingest bees: wiki changes"
        );
        assert_eq!(
            follow_up_title(&p, false, false),
            "Ingest bees: summary note"
        );
        assert_eq!(
            follow_up_title(&p, true, true),
            "Ingest bees: wiki changes (already saved)"
        );
        assert_eq!(start_title(&IngestArg::Note(p)), "Ingest bees");
        assert_eq!(
            start_title(&IngestArg::Url("https://a.example".into())),
            "Ingest https://a.example"
        );
    }
}
