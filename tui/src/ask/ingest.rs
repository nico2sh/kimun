//! The pieces of an ingest that the TUI builds: reading the argument of the
//! `ingest` command, the text of a source note for the server, and the
//! question used to retrieve related wiki pages.

use kimun_core::nfs::VaultPath;
use kimun_core::{NoteVault, WikiDeclaration};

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
/// in any case, and exactly one argument follows. Anything else is `None`, so
/// a long question that starts with the word stays a normal question.
pub fn parse_ingest(text: &str) -> Option<IngestArg> {
    let mut words = text.split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("ingest") {
        return None;
    }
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
    let mut lines = text.lines().peekable();
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        for l in lines.by_ref() {
            if l.trim() == "---" {
                break;
            }
        }
    }
    lines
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

/// The question that retrieves the wiki pages near the source.
pub fn retrieval_question(source: &IngestSource) -> String {
    let excerpt: String = source
        .text
        .chars()
        .take(EXCERPT_CHARS)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    format!("Ingest the source \"{}\": {}", source.title, excerpt.trim())
}

/// Whether `path` is a note inside the sources folder of the wiki.
pub fn in_sources(declaration: &WikiDeclaration, path: &VaultPath) -> bool {
    VaultPath::new(&declaration.sources).is_ancestor_of(path)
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
        let excerpt = q.strip_prefix("Ingest the source \"Bees\": ").unwrap();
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
}
