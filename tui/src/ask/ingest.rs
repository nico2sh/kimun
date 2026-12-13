//! The pieces of an ingest that the TUI builds: reading the argument of the
//! `ingest` command, the text of a source note for the answer, and the
//! question used to retrieve related wiki pages.

use kimun_core::nfs::VaultPath;
use kimun_core::system::{self, SystemPath};
use kimun_core::{NoteVault, WikiDeclaration, Zone};

use super::actions::{ActionGroup, ClientStep};
use crate::agent::context::{IngestSource, MAX_SOURCE_CHARS, MAX_SOURCE_PARTS, SourcePart};

/// How many characters of the source start the retrieval question.
pub const EXCERPT_CHARS: usize = 300;

/// What the user named after `ingest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestArg {
    Url(String),
    Note(VaultPath),
    /// A text or Markdown file outside the vault (a typed path that names
    /// no note, or a file dropped on the GUI's Ask view).
    File(SystemPath),
    /// A typed name, as written: a note of the vault when one has that
    /// path, else a file on this computer. [`plan_start`] decides.
    Typed(String),
}

/// Reads `ingest <url>` or `ingest <note or file path>`. The first word is
/// `ingest` in any case, and one argument follows. A name of several words
/// is written in double or single quotes: `ingest "Bee health"`, or
/// `'/home/u/My notes.txt'` as VTE terminals paste a path. A backslash
/// escapes the next character (`My\ file.txt`, as macOS terminals paste),
/// except in a Windows path, where it is the separator. Several words that
/// start with a path are that path, so a pasted path never goes to the model
/// as a question. Any other text is `None`, so a long question that starts
/// with the word stays a normal question.
pub fn parse_ingest(text: &str) -> Option<IngestArg> {
    let text = text.trim_start();
    let (first, rest) = text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()));
    if !first.eq_ignore_ascii_case("ingest") {
        return None;
    }
    let rest = rest.trim();
    for quote in ['"', '\''] {
        if let Some(quoted) = rest.strip_prefix(quote) {
            let name = quoted.strip_suffix(quote)?.trim();
            if name.is_empty() || name.contains(quote) {
                return None;
            }
            return Some(IngestArg::Typed(name.to_string()));
        }
    }
    let (words, whole) = unescaped_words(rest);
    match words.as_slice() {
        [] => None,
        [arg] => {
            let lower = arg.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                Some(IngestArg::Url(arg.clone()))
            } else {
                Some(IngestArg::Typed(arg.clone()))
            }
        }
        [first, ..] if system::looks_like_host_path(first) => Some(IngestArg::Typed(whole)),
        _ => None,
    }
}

/// The words of `text` and the whole text, with each backslash escape
/// replaced by the character it escapes. An escaped space does not split
/// a word. A backslash stays as written on a host where it is a path
/// separator, and in a text with a Windows drive or share prefix.
fn unescaped_words(text: &str) -> (Vec<String>, String) {
    if std::path::is_separator('\\') || system::has_windows_prefix(text) {
        let words = text.split_whitespace().map(str::to_string).collect();
        return (words, text.to_string());
    }
    let mut words = Vec::new();
    let mut word = String::new();
    let mut whole = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let (c, escaped) = match c {
            '\\' => chars.next().map_or(('\\', true), |next| (next, true)),
            c => (c, false),
        };
        whole.push(c);
        if c.is_whitespace() && !escaped {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    (words, whole)
}

/// Where a typed path on this computer is resolved from: the directory the
/// app started in and the home folder (for `~`).
#[derive(Debug, Clone)]
pub struct HostDirs {
    pub cwd: Option<SystemPath>,
    pub home: Option<SystemPath>,
}

impl HostDirs {
    /// The directories of this run of the app.
    pub fn current() -> Self {
        Self {
            cwd: system::working_dir().ok(),
            home: system::home().ok(),
        }
    }
}

/// What a typed name turned out to be.
#[derive(Debug, PartialEq)]
enum Named {
    Note(VaultPath),
    File(SystemPath),
}

/// A typed name is a note when the vault has a note at that path, so a
/// path that worked before still names the same note. Only then is it a
/// file: when it is written as a path on this computer (`~/`, `./`, `../`,
/// absolute, a drive), or when a file of that name is in the start
/// directory. `~` and relative paths resolve through core's system rules.
async fn resolve_typed(vault: &NoteVault, raw: &str, dirs: &HostDirs) -> Result<Named, String> {
    let note = VaultPath::note_path_from(raw);
    if vault.exists(&note).await {
        return Ok(Named::Note(note));
    }
    let base = dirs.cwd.as_ref().or(dirs.home.as_ref());
    let file = base.map(|base| SystemPath::resolve_with_home(raw, base, dirs.home.as_ref()));
    match file {
        // A path that names nothing: no read, so no read error for a
        // mistyped note path such as `/notes/ideaa`.
        Some(file) if system::looks_like_host_path(raw) && !file.exists() => {
            Err(format!("I cannot find that note or file: {raw}"))
        }
        Some(file) if system::looks_like_host_path(raw) => Ok(Named::File(file)),
        Some(file) if file.exists() && !file.is_dir() => Ok(Named::File(file)),
        _ => Err(format!(
            "I cannot find that note: {}. For a file on your computer, give its full path.",
            note.to_bare_string()
        )),
    }
}

/// The name of `file` without its folder. The prompt, the card and the
/// saved note name a file this way, never by its full path.
pub fn file_name(file: &SystemPath) -> String {
    file.as_path()
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The last part of a typed name, for the title of its turn: the clean
/// name of a note, or the file name of a path on this computer.
fn typed_title(raw: &str) -> String {
    if system::looks_like_host_path(raw) {
        std::path::Path::new(raw)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.to_string())
    } else {
        VaultPath::note_path_from(raw).get_clean_name()
    }
}

/// The title of a note text: its first heading, or `fallback`.
pub(crate) fn heading_or(text: &str, fallback: String) -> String {
    kimun_core::note::note_headings(text)
        .into_iter()
        .next()
        .map(|h| h.text)
        .unwrap_or(fallback)
}

/// The parts the ingest follow-up reads of `source`, one follow-up turn each
/// (spec Q10). A source of at most [`MAX_SOURCE_CHARS`] characters is one
/// part, the source itself. A longer one is cut into parts of at most
/// [`MAX_SOURCE_CHARS`] characters: at the last paragraph end (a blank line)
/// that fits, else at the last sentence end (`. `, `? `, `! ` or a line
/// break), else at a character. A paragraph or sentence end in the first
/// half of a part does not count, so no part is tiny. Each part keeps
/// the title and the path and carries its [`SourcePart`]. The whitespace at
/// a cut belongs to no part; nothing else is lost. Only the first
/// [`MAX_SOURCE_PARTS`] parts come back, and their marker counts what is
/// skipped after them.
pub fn split_source(source: &IngestSource) -> Vec<IngestSource> {
    let text = source.text.as_str();
    if text.chars().nth(MAX_SOURCE_CHARS).is_none() {
        return vec![source.clone()];
    }
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let rest = &text[start..];
        let Some((limit, _)) = rest.char_indices().nth(MAX_SOURCE_CHARS) else {
            ranges.push((start, text.len()));
            break;
        };
        let end = start + cut_at(rest, limit);
        ranges.push((start, start + text[start..end].trim_end().len()));
        start = end + (text[end..].len() - text[end..].trim_start().len());
    }
    let total = text.chars().count();
    let original_chars = source.original_chars.max(total);
    let parts = ranges.len();
    let read = parts.min(MAX_SOURCE_PARTS);
    let skipped_chars = match ranges.get(read) {
        Some(_) => text[ranges[read - 1].1..].chars().count(),
        None => 0,
    };
    ranges
        .into_iter()
        .take(read)
        .enumerate()
        .map(|(i, (from, to))| IngestSource {
            text: text[from..to].to_string(),
            original_chars,
            truncated: false,
            part: Some(SourcePart {
                number: i + 1,
                parts,
                skipped_chars,
            }),
            ..source.clone()
        })
        .collect()
}

/// Where the first part of `rest` ends, a byte offset of at most `limit`
/// (the byte offset of the character after the first [`MAX_SOURCE_CHARS`]).
/// A paragraph end or a sentence end counts only past half the window, so an
/// early break (the blank line after a saved source's heading) never makes a
/// tiny part. A line break is `\n` or `\r\n`. See [`split_source`] for the
/// order of the cuts.
fn cut_at(rest: &str, limit: usize) -> usize {
    let window = &rest[..limit];
    let after = &rest[limit..];
    let floor = limit / 2;
    let past_floor = |at: &usize| *at >= floor;
    let line_break_after = after.starts_with('\n') || after.starts_with("\r\n");
    // A paragraph end: the blank line right after the window, or the last
    // one inside it.
    if after.starts_with("\n\n")
        || after.starts_with("\r\n\r\n")
        || (window.ends_with('\n') && line_break_after)
    {
        return limit;
    }
    let paragraph = ["\n\n", "\n\r\n"]
        .iter()
        .filter_map(|end| window.rfind(end))
        .filter(past_floor)
        .max();
    if let Some(at) = paragraph {
        return at;
    }
    // A sentence end or a line end.
    if (after.starts_with(' ') && window.ends_with(['.', '?', '!'])) || line_break_after {
        return limit;
    }
    let sentence = [". ", "? ", "! "]
        .iter()
        .filter_map(|end| window.rfind(end).map(|at| at + 1))
        .chain(window.rfind('\n'))
        .filter(past_floor)
        .max();
    // The last resort: the character boundary at the limit.
    sentence.unwrap_or(limit)
}

/// Loads the note at `path` as the source of an ingest. The title is the first
/// heading or the clean name of the note. The text is the whole note:
/// [`split_source`] reads it in parts.
pub async fn read_source(vault: &NoteVault, path: &VaultPath) -> Result<IngestSource, String> {
    let full = vault
        .get_note_text(path)
        .await
        .map_err(|e| format!("Could not read {}: {e}", path.to_bare_string()))?;
    let title = heading_or(&full, path.get_clean_name());
    let original_chars = full.chars().count();
    Ok(IngestSource {
        title,
        path: path.to_string(),
        text: full,
        truncated: false,
        original_chars,
        part: None,
    })
}

/// The question that retrieves the wiki pages near the source. The in-app
/// agent gets it with the source.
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
        // The history sends the title to the model: the file name only.
        IngestArg::File(file) => format!("Ingest {}", file_name(file)),
        IngestArg::Typed(raw) => format!("Ingest {}", typed_title(raw)),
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

/// Decides how an ingest of `arg` starts. A broken wiki declaration, a note
/// that does not exist, or a file that cannot be read as text is an error
/// with a plain message. The typed `ingest <path>` and a file dropped on the
/// GUI both come here.
pub async fn plan_start(vault: &NoteVault, arg: IngestArg) -> Result<IngestStart, String> {
    plan_start_from(vault, arg, &HostDirs::current()).await
}

/// [`plan_start`] with `dirs` for a typed path on this computer.
pub async fn plan_start_from(
    vault: &NoteVault,
    arg: IngestArg,
    dirs: &HostDirs,
) -> Result<IngestStart, String> {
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
        IngestArg::Note(path) => start_note(vault, path, declaration).await,
        IngestArg::File(file) => start_file(vault, &file, wiki).await,
        IngestArg::Typed(raw) => match resolve_typed(vault, &raw, dirs).await? {
            Named::Note(path) => start_note(vault, path, declaration).await,
            Named::File(file) => start_file(vault, &file, wiki).await,
        },
    }
}

/// The start of an ingest of the note at `path`.
async fn start_note(
    vault: &NoteVault,
    path: VaultPath,
    declaration: Option<WikiDeclaration>,
) -> Result<IngestStart, String> {
    let wiki = declaration.is_some();
    if !vault.exists(&path).await {
        return Err(format!(
            "I cannot find that note: {}",
            path.to_bare_string()
        ));
    }
    match declaration {
        Some(d) if !in_sources(&d, &path) => {
            let label = format!("Add {} to the wiki as a source", path.to_bare_string());
            let step = ClientStep::CopyToSources { from: path };
            let mut group = ActionGroup::client(step, label);
            // The copy lands in the sources folder; the note stays.
            group.items[0].zone = Some(Zone::Sources);
            Ok(IngestStart::Card { group, wiki })
        }
        _ => Ok(IngestStart::Now { path, wiki }),
    }
}

/// The start of an ingest of `file`, outside the vault. Core reads it as
/// text now, so a PDF or a missing file fails the start with core's own
/// message and no card. The card saves the text: as a source in a wiki,
/// as a note in the inbox otherwise. Only the file name goes on.
async fn start_file(
    vault: &NoteVault,
    file: &SystemPath,
    wiki: bool,
) -> Result<IngestStart, String> {
    let text = vault
        .read_source_file(file)
        .await
        .map_err(|e| e.to_string())?;
    if text.trim().is_empty() {
        return Err("This file has no text to read.".to_string());
    }
    let name = file_name(file);
    let (step, label) = if wiki {
        let label = format!("Save {name} as a source");
        (ClientStep::SaveFileSource { name, text }, label)
    } else {
        let folder = vault.inbox_path().clone();
        let label = format!("Save {name} as a note in {}", folder.to_bare_string());
        (ClientStep::SaveFileNote { name, text, folder }, label)
    };
    Ok(IngestStart::Card {
        group: ActionGroup::client(step, label),
        wiki,
    })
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
            Some(IngestArg::Typed("notes/idea".into()))
        );
        assert_eq!(
            parse_ingest("ingest \"Bee health\""),
            Some(IngestArg::Typed("Bee health".into()))
        );
        assert_eq!(
            parse_ingest("ingest  \" notes/Bee health \" "),
            Some(IngestArg::Typed("notes/Bee health".into()))
        );
        assert_eq!(
            parse_ingest("ingest \"~/My notes/a.txt\""),
            Some(IngestArg::Typed("~/My notes/a.txt".into()))
        );
        assert_eq!(
            parse_ingest("ingest ./a.md"),
            Some(IngestArg::Typed("./a.md".into()))
        );
    }

    /// Paths as terminals paste them: in single quotes (GNOME Terminal and
    /// other VTE terminals), or with a backslash before each space (macOS
    /// Terminal, iTerm2). A Windows path keeps its backslashes, and a path
    /// with spaces and no quotes is still a path, never a question.
    #[test]
    fn parse_ingest_reads_paths_as_terminals_paste_them() {
        let typed = |s: &str| Some(IngestArg::Typed(s.to_string()));
        assert_eq!(
            parse_ingest("ingest '/home/u/My notes/a.txt' "),
            typed("/home/u/My notes/a.txt")
        );
        assert_eq!(parse_ingest("ingest 'Bee health'"), typed("Bee health"));
        assert_eq!(parse_ingest("ingest 'a"), None, "no closing quote");
        assert_eq!(
            parse_ingest(r#"ingest "C:\Users\me\a b.txt""#),
            typed(r"C:\Users\me\a b.txt")
        );
        assert_eq!(
            parse_ingest(r"ingest C:\Users\me\a.txt"),
            typed(r"C:\Users\me\a.txt")
        );
        assert_eq!(
            parse_ingest(r"ingest C:\Users\me\a b.txt"),
            typed(r"C:\Users\me\a b.txt")
        );
        assert_eq!(
            parse_ingest(r"ingest \\server\share\a.txt"),
            typed(r"\\server\share\a.txt")
        );
        assert_eq!(
            parse_ingest("ingest /home/u/My file.txt"),
            typed("/home/u/My file.txt")
        );
        assert_eq!(parse_ingest("ingest ~/a b"), typed("~/a b"));
        if !std::path::is_separator('\\') {
            assert_eq!(
                parse_ingest(r"ingest /Users/u/My\ file.txt"),
                typed("/Users/u/My file.txt")
            );
            assert_eq!(
                parse_ingest(r"ingest ~/My\ big\ plan.md "),
                typed("~/My big plan.md")
            );
            assert_eq!(
                parse_ingest(r"ingest /Users/u/My\ big file.txt"),
                typed("/Users/u/My big file.txt")
            );
        }
        // Words that are not a path stay a question.
        assert_eq!(parse_ingest("ingest the news from today"), None);
        assert_eq!(parse_ingest("ingest a b"), None);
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
    async fn read_source_reads_the_whole_note() {
        let (_d, v) = vault().await;
        let p = VaultPath::note_path_from("long");
        v.create_note(&p, &"é".repeat(40_000)).await.unwrap();
        let s = read_source(&v, &p).await.unwrap();
        // `capped()` on the source cuts it, not the reader.
        assert!(!s.truncated);
        assert_eq!(s.text.chars().count(), 40_000);
        assert_eq!(s.original_chars, 40_000);
        let q = VaultPath::note_path_from("short");
        v.create_note(&q, "tiny").await.unwrap();
        let s = read_source(&v, &q).await.unwrap();
        assert!(!s.truncated);
        assert_eq!(s.text, "tiny");
        assert_eq!(s.path, q.to_string());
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
    fn heading_or_uses_the_first_heading_core_finds() {
        let cases = [
            ("#tag line\n# Real\n", "Real"),
            ("```\n# code\n```\n# Real\n", "Real"),
            ("    # indented\n\n# Real\n", "Real"),
            ("####### seven\n# Real\n", "Real"),
            ("# Title ##\n", "Title"),
            ("# **Bold** [[t|Alias]]\n", "Bold Alias"),
            ("Setext\n=====\n", "Setext"),
            ("- # in list\n# Real\n", "in list"),
            ("no heading at all\n", "fb"),
            ("> # Quoted\n# Real\n", "Quoted"),
            ("<div>\n# in html\n</div>\n\n# Real\n", "Real"),
        ];
        for (text, want) in cases {
            assert_eq!(heading_or(text, "fb".into()), want, "text: {text:?}");
        }
    }

    fn source_of(text: String) -> IngestSource {
        IngestSource {
            title: "Bees".into(),
            path: "/sources/bees.md".into(),
            original_chars: text.chars().count(),
            text,
            ..IngestSource::default()
        }
    }

    /// `count` paragraphs of `len` characters each, joined by blank lines.
    fn paragraphs(count: usize, len: usize) -> String {
        (0..count)
            .map(|i| {
                let c = char::from(b'a' + (i % 26) as u8);
                c.to_string().repeat(len)
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// Every part is a slice of `text`, in order, and what lies between two
    /// parts (and before the first, after the last) is whitespace only.
    fn assert_parts_rebuild(text: &str, parts: &[IngestSource]) {
        let mut rest = text;
        for (i, part) in parts.iter().enumerate() {
            assert!(!part.text.is_empty(), "part {i} is empty");
            let at = rest
                .find(part.text.as_str())
                .unwrap_or_else(|| panic!("part {i} is not in the rest of the text"));
            assert!(
                rest[..at].chars().all(char::is_whitespace),
                "part {i}: text between parts was lost: {:?}",
                &rest[..at.min(40)]
            );
            rest = &rest[at + part.text.len()..];
        }
        let skipped = parts
            .last()
            .and_then(|p| p.part)
            .map_or(0, |m| m.skipped_chars);
        if skipped == 0 {
            assert!(rest.chars().all(char::is_whitespace), "the end was lost");
        } else {
            assert_eq!(rest.chars().count(), skipped, "the skipped count");
        }
    }

    #[test]
    fn a_short_source_is_one_part_and_unchanged() {
        let source = source_of("# Hive\n\nWax.".into());
        assert_eq!(split_source(&source), vec![source.clone()]);
        let exact = source_of("x".repeat(MAX_SOURCE_CHARS));
        let parts = split_source(&exact);
        assert_eq!(parts, vec![exact.clone()]);
        assert_eq!(parts[0].coverage_line(), None);
        assert_eq!(parts[0].render(true), exact.render(true));
        assert!(!parts[0].render(false).contains("part 1"));
    }

    #[test]
    fn a_source_of_82000_characters_gives_three_parts() {
        // 82 paragraphs of 998 characters, the last with 2 more: 82,000.
        let text = format!("{}ok", paragraphs(82, 998));
        assert_eq!(text.chars().count(), 82_000);
        let parts = split_source(&source_of(text.clone()));
        assert_eq!(parts.len(), 3);
        for (i, part) in parts.iter().enumerate() {
            assert!(part.text.chars().count() <= MAX_SOURCE_CHARS);
            assert_eq!(part.title, "Bees");
            assert_eq!(part.path, "/sources/bees.md");
            assert!(!part.truncated);
            assert_eq!(part.original_chars, 82_000);
            let marker = part.part.expect("a part marker");
            assert_eq!((marker.number, marker.parts), (i + 1, 3));
            assert_eq!(marker.skipped_chars, 0);
        }
        assert_eq!(parts[1].coverage_line().as_deref(), Some("Part 2 of 3"));
        let prompt = parts[1].render(true);
        assert!(
            prompt.contains("This is part 2 of 3 of the source."),
            "{prompt}"
        );
        assert!(!prompt.contains("Only the first"), "{prompt}");
        assert_parts_rebuild(&text, &parts);
    }

    #[test]
    fn parts_cut_at_paragraph_ends() {
        let text = paragraphs(82, 998);
        let parts = split_source(&source_of(text.clone()));
        let mut offset = 0;
        for part in &parts[..parts.len() - 1] {
            let at = offset + text[offset..].find(part.text.as_str()).unwrap();
            let end = at + part.text.len();
            assert!(text[end..].starts_with("\n\n"), "a part ends mid-paragraph");
            // 30 paragraphs fit (29,998 characters), a 31st does not.
            assert_eq!(part.text.chars().count(), 30 * 998 + 29 * 2);
            offset = end;
        }
    }

    #[test]
    fn more_than_five_parts_report_the_skipped_characters() {
        // Seven paragraphs that each fill one part.
        let text = paragraphs(7, MAX_SOURCE_CHARS);
        let parts = split_source(&source_of(text.clone()));
        assert_eq!(parts.len(), MAX_SOURCE_PARTS);
        // Part 5 ends after the fifth paragraph; the rest is skipped.
        let read = 5 * MAX_SOURCE_CHARS + 4 * 2;
        let skipped = text.chars().count() - read;
        assert_eq!(skipped, 60_004);
        let marker = parts[4].part.unwrap();
        assert_eq!((marker.number, marker.parts), (5, 7));
        assert_eq!(marker.skipped_chars, skipped);
        assert_eq!(
            parts[1].coverage_line().as_deref(),
            Some("Part 2 of 7. Read parts 1 to 5 of 7. Skipped 60,004 characters.")
        );
        assert_parts_rebuild(&text, &parts);
    }

    #[test]
    fn no_character_is_lost_between_parts() {
        let mut text = String::new();
        for i in 0..400 {
            text.push_str(&format!("Line {i} of the bee notes. "));
            if i % 7 == 0 {
                text.push('\n');
            }
            if i % 13 == 0 {
                text.push_str("\n\n");
            }
            text.push_str(&"word ".repeat(40));
        }
        assert!(text.chars().count() > 2 * MAX_SOURCE_CHARS);
        let parts = split_source(&source_of(text.clone()));
        assert!(parts.len() >= 3);
        assert_parts_rebuild(&text, &parts);
        let squeeze = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let joined: String = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(squeeze(&joined), squeeze(&text));
    }

    #[test]
    fn a_paragraph_longer_than_the_limit_is_cut_at_a_sentence_end() {
        // One paragraph of sentences, no blank line.
        let text = "Bees dance at noon. ".repeat(2_000);
        let parts = split_source(&source_of(text.clone()));
        assert_eq!(parts.len(), 2);
        assert!(
            parts[0].text.ends_with("noon."),
            "{:?}",
            &parts[0].text[..20]
        );
        assert!(parts[1].text.starts_with("Bees"));
        assert!(parts[0].text.chars().count() <= MAX_SOURCE_CHARS);
        assert_parts_rebuild(&text, &parts);
        // A question mark or a line break ends a sentence too.
        let text = "Who dances?\nThe bee ".repeat(2_000);
        let parts = split_source(&source_of(text.clone()));
        let first = &parts[0].text;
        assert!(first.ends_with('?') || first.ends_with("bee"), "{first:?}");
        assert_parts_rebuild(&text, &parts);
    }

    /// A saved source starts with its frontmatter, a heading and a blank
    /// line. A hard-wrapped body (single line breaks) is not cut right
    /// after the heading: every part but the last fills at least half.
    #[test]
    fn an_early_paragraph_end_does_not_make_a_tiny_part() {
        let mut text =
            String::from("---\nsource_url: bees.txt\ncontent_hash: abc\n---\n\n# Bees\n\n");
        let body_start = text.len();
        while text.len() - body_start < 105_000 {
            text.push_str("Bees fly from flower to flower all day long and\n");
        }
        let parts = split_source(&source_of(text.clone()));
        assert_eq!(
            parts.len(),
            4,
            "{:?}",
            parts.iter().map(|p| p.text.len()).collect::<Vec<_>>()
        );
        for part in &parts[..parts.len() - 1] {
            assert!(part.text.chars().count() >= MAX_SOURCE_CHARS / 2);
        }
        assert_parts_rebuild(&text, &parts);
    }

    #[test]
    fn a_crlf_blank_line_is_a_paragraph_end() {
        // 40 paragraphs of sentences, 999 characters each, with Windows
        // line endings. The cut is at the paragraph end, not at the last
        // sentence end inside the 30th paragraph.
        let paragraph = vec!["Bees dance."; 83].join(" ");
        let text = (0..40)
            .map(|i| format!("{i:03} {paragraph}"))
            .collect::<Vec<_>>()
            .join("\r\n\r\n");
        let parts = split_source(&source_of(text.clone()));
        assert_eq!(parts.len(), 2);
        // 29 paragraphs (29 * 999 + 28 * 4 characters) fit, a 30th does not.
        assert_eq!(parts[0].text.chars().count(), 29 * 999 + 28 * 4);
        assert!(
            parts[1].text.starts_with("029"),
            "{:?}",
            &parts[1].text[..10]
        );
        assert_parts_rebuild(&text, &parts);
    }

    #[test]
    fn a_multibyte_source_never_splits_inside_a_character() {
        // No whitespace at all: the last resort cut at a character.
        let text = "aé🐝".repeat(25_000);
        let parts = split_source(&source_of(text.clone()));
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].text.chars().count(), MAX_SOURCE_CHARS);
        let joined: String = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(joined, text);
    }

    #[test]
    fn retrieval_question_is_one_line_and_cut() {
        let source = IngestSource {
            title: "Bees".into(),
            path: "/bees.md".into(),
            text: format!("line one\nline two\n{}", "x".repeat(500)),
            truncated: false,
            original_chars: 0,
            part: None,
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
        assert!(in_sources(&d, &VaultPath::note_path_from("wiki/sources/a")));
        assert!(in_sources(
            &d,
            &VaultPath::note_path_from("/wiki/sources/x/a")
        ));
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
        let p = VaultPath::note_path_from("wiki/sources/a");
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
            format!("Add {} to the wiki as a source", p.to_bare_string())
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

    /// A folder outside the vault holding `name`.
    fn outside(name: &str, text: &str) -> (tempfile::TempDir, SystemPath) {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join(name), text).unwrap();
        let root = crate::test_support::sys(dir.path());
        (dir, root)
    }

    /// `~/` resolves against the home folder through core's rules. The
    /// test names a fake home, so it never reads the real one.
    #[tokio::test]
    async fn a_home_relative_path_resolves() {
        let v = temp_vault("ing").await;
        let (_home_dir, home) = outside("bees.txt", "Bees.\n");
        let dirs = HostDirs {
            cwd: None,
            home: Some(home.clone()),
        };
        let named = resolve_typed(&v, "~/bees.txt", &dirs).await.unwrap();
        // Resolving canonicalizes: `/private/var` on macOS, the long name
        // and `\\?\` on Windows.
        let bees = SystemPath::canonical(home.join("bees.txt").as_path()).unwrap();
        assert_eq!(named, Named::File(bees));
        let start = plan_start_from(&v, IngestArg::Typed("~/bees.txt".into()), &dirs)
            .await
            .unwrap();
        let (step, label, wiki) = first_step(start);
        assert_eq!(
            step,
            ClientStep::SaveFileNote {
                name: "bees.txt".into(),
                text: "Bees.\n".into(),
                folder: v.inbox_path().clone(),
            }
        );
        assert!(label.starts_with("Save bees.txt as a note in "), "{label}");
        assert!(!wiki);
    }

    /// A bare name is a file only when it is in the start directory.
    #[tokio::test]
    async fn a_bare_file_name_in_the_start_directory_is_a_file() {
        let v = temp_vault("ing").await;
        let (_cwd_dir, cwd) = outside("list.txt", "Clover.\n");
        let dirs = HostDirs {
            cwd: Some(cwd.clone()),
            home: None,
        };
        assert_eq!(
            resolve_typed(&v, "list.txt", &dirs).await.unwrap(),
            Named::File(SystemPath::canonical(cwd.join("list.txt").as_path()).unwrap())
        );
        // A typo that is neither a note nor a file says so.
        let e = resolve_typed(&v, "lst.txt", &dirs).await.unwrap_err();
        assert!(e.starts_with("I cannot find that note: "), "{e}");
        assert!(
            e.ends_with("For a file on your computer, give its full path."),
            "{e}"
        );
        // A path that names no note and no file says so, with the text as
        // typed, before any read.
        for typed in ["/notes/ideaa", "/notes/v1.2", "./nope.txt"] {
            assert_eq!(
                resolve_typed(&v, typed, &dirs).await.unwrap_err(),
                format!("I cannot find that note or file: {typed}")
            );
        }
        // A folder is not a file.
        let sub = tempfile::tempdir_in(cwd.as_path()).unwrap();
        let sub_name = sub
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert!(resolve_typed(&v, &sub_name, &dirs).await.is_err());
    }

    /// A typed path that names a note stays that note, also when it reads
    /// like a path on this computer, and when a file of that name sits in
    /// the start directory.
    #[tokio::test]
    async fn a_typed_note_path_is_the_note() {
        let v = temp_vault("ing").await;
        let p = VaultPath::note_path_from("notes/a");
        v.create_note(&p, "text").await.unwrap();
        let (_cwd_dir, cwd) = outside("a.md", "file");
        let dirs = HostDirs {
            cwd: Some(cwd),
            home: None,
        };
        for typed in ["notes/a", "/notes/a", "notes/a.md"] {
            assert_eq!(
                resolve_typed(&v, typed, &dirs).await.unwrap(),
                Named::Note(VaultPath::note_path_from(typed)),
                "{typed}"
            );
        }
    }

    #[tokio::test]
    async fn an_empty_file_fails_the_start() {
        let v = temp_vault("ing").await;
        let (_dir, root) = outside("empty.txt", " \n");
        let e = plan_start(&v, IngestArg::File(root.join("empty.txt")))
            .await
            .unwrap_err();
        assert_eq!(e, "This file has no text to read.");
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
        // A file is named without its folder.
        let (_dir, root) = outside("plan.md", "x");
        assert_eq!(
            start_title(&IngestArg::File(root.join("plan.md"))),
            "Ingest plan.md"
        );
        assert_eq!(
            start_title(&IngestArg::Typed("~/private/plan.md".into())),
            "Ingest plan.md"
        );
        assert_eq!(
            start_title(&IngestArg::Typed("notes/bees".into())),
            "Ingest bees"
        );
    }
}
