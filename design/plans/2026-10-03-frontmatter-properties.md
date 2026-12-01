# Frontmatter Properties Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn note frontmatter into typed, queryable, writable properties (Obsidian-style) — TOML native, YAML read and optionally written — with `prop:`/`%` query and sort support and frontmatter `tags:` unified into labels.

**Architecture:** Composition behind one contract. `core/src/note/properties/` holds the data model (`PropertyValue`, `FrontmatterFormat`), a `PropertyFormatter` trait (parse / set / remove over a block's contents) with two implementations — `TomlFormatter` (`toml_edit` document model) and `YamlFormatter` (`yaml-rust2` + entry-line splicing verified by re-parse) — and `NoteProperties`, the single struct every caller uses: it locates the block, *has a* formatter picked by delimiter (or by requested format for a new block), stays lenient on reads, strict on edits, and splices the result back. One contract test suite runs against every formatter. The index gets a `properties` table populated in the same per-note batch as `links`/`labels`; the search DSL gets `prop:`/`%` filters and `or:prop:` sorting. `NoteVault` exposes `get_tags`/`get_properties`/`get_property`/`set_property`/`remove_property`, writes going through the existing per-note lock + `save_note_unlocked`.

**Tech Stack:** Rust 2021, `sqlx` (SQLite), `chrono`, `toml_edit` (new), `yaml-rust2` (new), `tokio` tests.

**Spec:** `2026-10-02-frontmatter-properties-design.md` (repo root). Read it alongside this plan.

## Global Constraints

- All file and path manipulation in `kimun_core`; TUI touched only for a one-line compile fix (Task 4).
- Never hardcode `.md` or `/`; use `VaultPath` helpers.
- Core public API takes/returns `VaultPath` for vault paths.
- No `std::fs`/`tokio::fs` outside `nfs`/`system` (enforced by `.github/scripts/check-host-fs.py`). This feature needs none — all I/O goes through `NoteVault::get_note_text` / `save_note_unlocked`.
- Keys are lowercased at the API boundary; values keep their casing in the file.
- `FrontmatterFormat::default()` is `Toml`.
- Delimiters: `+++` = TOML, `---` = YAML, chosen by delimiter only.
- No `PropertyValue` variant beyond: `Text(String)`, `Number(f64)`, `Bool(bool)`, `Date(NaiveDate)`, `DateTime(DateTime<Utc>)`, `List(Vec<String>)`.
- Index schema `VERSION` bumps `"0.11"` → `"0.12"`; no migration code.
- `VaultError::user_message` match stays exhaustive — every new variant gets an arm.
- Plans/specs stay out of `docs/`; `docs/` gets end-user docs only.
- **No commit steps.** The user commits himself; each task ends with a "report green" checkpoint instead.
- CI gate set (run in Task 7, and fmt+clippy+tests at every checkpoint):
  `cargo fmt --all -- --check`, `python3 .github/scripts/check-host-fs.py`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `cargo test --workspace`. Touch sources first (`rtk proxy find core server tui -name '*.rs' -exec touch {} +`) so clippy/doc are not cached.

## Decisions beyond the spec (please confirm while reviewing)

1. **Case-insensitive value matching.** Index `value_text` is stored lowercased (query values lowercased too), consistent with labels/paths. Display casing comes from the file, never from the index.
2. **`get_properties`/`get_property` read the note file**, not the index: preserves file order, never stale, and the spec's not-found convention (`get_note_text`) falls out for free. `get_tags` is index-backed as the spec says.
3. **`prop:k!=v` requires `k` to be present** (has `k`, and no value equal to `v`). "Absent or different" is `-prop:k=v`.
4. **YAML `key:` with a null value is skipped** (there is no `Null` variant).
5. **New `VaultError::InvalidProperty { key, message }`** for an empty/multi-line key or a non-finite number passed to `set_property`.
6. **Nested table/mapping under the target key:** `set_property`/`remove_property` refuse with `InvalidFrontmatter` rather than clobbering it.
7. **Removing the last property keeps an empty block** (`+++\n+++\n`), so the note's format never flips silently.
8. **Sort:** notes missing the property sort last in both directions; numbers before text; lists sort by first item.
9. **Values with spaces in queries:** quote the value (`%status="in progress"`) or the whole term (`prop:"due date<2025-01-01"`, needed when the key has spaces). Value quoting was added after the initial implementation; parser and lexer share `quoted_property_value_len`.
10. **YAML strings that are exactly `YYYY-MM-DD`** (10 chars) read as `Date`; RFC3339 or Obsidian's `YYYY-MM-DDTHH:MM[:SS]` read as `DateTime` (offset-less = UTC, same assumption as TOML local date-times).
11. **Properties are one contract, composed:** `NoteProperties` owns everything format-agnostic (block location, formatter choice, leniency, dedupe, splicing, new-block creation); a `PropertyFormatter` owns everything syntax-specific. Adding a format = one new formatter + one `FrontmatterFormat` variant + its contract fixtures.
12. **Out of scope follow-ups:** exposing properties in CLI/MCP/TUI. (The `prop:key` "has property" form was added after the initial implementation as `PropertyOp::Exists`; empty lists are indexed as one value-less row so it sees them.)

## Review Focus

1. **Obsidian's Date & time format `2024-01-15T14:30`** (no seconds, no offset) in a YAML block must read as `DateTime`, not `Text` → test in Task 2.
2. **Renaming, moving or deleting a note/directory with properties** must carry/remove its `properties` rows (spec only mentions save; the index has 4 other row-lifecycle paths) → tests in Task 3.
3. **CRLF note + `set_property`** must keep CRLF endings and update the existing block, not prepend a second one → test in Task 6.
4. **Property values with spaces in a query** (`prop:"status=in progress"`) must match, not split into a bogus filter + free-text term → tests in Tasks 4 and 5.
5. **Obsidian-authored YAML with a capitalized key and block list** (`Tags:\n  - a\n  - b`) — `set_property("tags", …)` must replace that entry in place (keeping `Tags` spelling), not append a duplicate `tags:` → test in Task 2.

---

## File Structure

| File | Change | Responsibility |
|---|---|---|
| `core/Cargo.toml` | modify | add `toml_edit`, `yaml-rust2` |
| `core/src/dates.rs` | create | `parse_iso_date` / `format_iso_date` (no I/O) |
| `core/src/lib.rs` | modify | `mod dates`; journal date sites; new `NoteVault` property API; integration tests |
| `core/src/nfs/backup.rs` | modify | use `dates` helpers |
| `core/src/note_rename.rs` | modify | test uses `dates` helper |
| `core/src/note/properties/mod.rs` | create | model, `PropertyFormatter` contract, `NoteProperties` struct, block location, shared helpers, contract tests |
| `core/src/note/properties/toml_formatter.rs` | create | `TomlFormatter` |
| `core/src/note/properties/yaml_formatter.rs` | create | `YamlFormatter` |
| `core/src/note/content_extractor.rs` | modify | `frontmatter_delimiter` → `pub(super)` |
| `core/src/note/mod.rs` | modify | `pub(crate) mod properties`, re-exports, `NoteDetails::properties_of`/`get_properties` |
| `core/src/error.rs` | modify | `FSError::InvalidFrontmatter`, `VaultError::InvalidProperty`, `user_message` arms |
| `core/src/index/mod.rs` | modify | schema, rows, lifecycle, `labels_of`, prop filter SQL, prop sort |
| `core/src/index/search_terms.rs` | modify | `PropertyFilter`/`PropertyOp`, `prop:`/`%` prefixes, `OrderBy::Property` |
| `core/src/index/tests.rs` | modify | index + query tests |
| `tui/src/components/query_panel.rs` | modify | add `OrderBy::Property` arm (compile fix only) |
| `docs/content/using-kimun/search.md`, `docs/content/using-kimun/cli.md` | modify | user docs |
| `CONTEXT.md`, `design/adr/0048-frontmatter-properties.md` | modify/create | glossary + decision record |

---

### Task 1: Shared ISO date helper

**Files:**
- Create: `core/src/dates.rs`
- Modify: `core/src/lib.rs` (module list ~line 45–58; `get_todays_journal` ~463; `journal_date` ~477)
- Modify: `core/src/nfs/backup.rs:44` and `:111`
- Modify: `core/src/note_rename.rs:388` (test code)

**Interfaces:**
- Produces: `crate::dates::parse_iso_date(&str) -> Option<chrono::NaiveDate>`, `crate::dates::format_iso_date(chrono::NaiveDate) -> String` (both `pub(crate)`).

- [ ] **Step 1: Write the failing test** — create `core/src/dates.rs` with tests only:

```rust
//! ISO-8601 calendar dates (`YYYY-MM-DD`) shared by journal note naming,
//! backup folder dating and the frontmatter `Date` property. Pure string ↔
//! [`NaiveDate`] conversion; no I/O, so it lives outside `nfs`/`system`.

use chrono::NaiveDate;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_an_iso_date() {
        assert_eq!(
            parse_iso_date("2024-01-31"),
            NaiveDate::from_ymd_opt(2024, 1, 31)
        );
    }

    #[test]
    fn rejects_trailing_time_and_garbage() {
        assert_eq!(parse_iso_date("2024-01-31T10:00"), None);
        assert_eq!(parse_iso_date("not a date"), None);
        assert_eq!(parse_iso_date("2024-02-30"), None);
    }

    #[test]
    fn formats_zero_padded() {
        let d = NaiveDate::from_ymd_opt(2024, 3, 5).unwrap();
        assert_eq!(format_iso_date(d), "2024-03-05");
        assert_eq!(parse_iso_date(&format_iso_date(d)), Some(d));
    }
}
```

Add `pub(crate) mod dates;` to `core/src/lib.rs` next to the other `pub(crate) mod` lines (~line 53).

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p kimun_core --lib dates::`
Expected: compile error `cannot find function parse_iso_date`.

- [ ] **Step 3: Implement** — add above the tests module in `core/src/dates.rs`:

```rust
const ISO_DATE_FORMAT: &str = "%Y-%m-%d";

/// Parses a `YYYY-MM-DD` date; `None` for anything else, including a date
/// followed by a time component.
pub(crate) fn parse_iso_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, ISO_DATE_FORMAT).ok()
}

/// Formats `date` as zero-padded `YYYY-MM-DD`.
pub(crate) fn format_iso_date(date: NaiveDate) -> String {
    date.format(ISO_DATE_FORMAT).to_string()
}
```

- [ ] **Step 4: Replace the duplicated call sites**

`core/src/lib.rs`, `get_todays_journal`:
```rust
    fn get_todays_journal(&self) -> (String, VaultPath) {
        let today_string = crate::dates::format_iso_date(Utc::now().date_naive());
```
(delete the old `let today = Utc::now();` and `today.format(...)` lines).

`core/src/lib.rs`, `journal_date`: replace `NaiveDate::parse_from_str(&name, "%Y-%m-%d").ok()` with `crate::dates::parse_iso_date(&name)`.

`core/src/nfs/backup.rs:44`: replace `chrono::NaiveDate::parse_from_str(&name.to_string_lossy(), "%Y-%m-%d")` → `crate::dates::parse_iso_date(&name.to_string_lossy())` and change `if let Ok(date)` to `if let Some(date)`.

`core/src/nfs/backup.rs:111`: `let date = crate::dates::format_iso_date(chrono::Utc::now().date_naive());`

`core/src/note_rename.rs:388` (inside tests): `let date = crate::dates::format_iso_date(chrono::Utc::now().date_naive());`

Leave `lib.rs:422` (`%Y-%m-%dT%H-%M-%S`, a different format) and the test assertions at `lib.rs` ~2576/~3785 alone.

- [ ] **Step 5: Run tests**

Run: `cargo test -p kimun_core --lib` — Expected: PASS (incl. existing journal/backup tests). Then `cargo clippy -p kimun_core --all-targets -- -D warnings` (watch for an unused `NaiveDate` import in `lib.rs` — it is still used by `journal_date`'s return type, so it should stay).

- [ ] **Step 6: Checkpoint** — report green; user commits.

---

### Task 2: Properties contract — `NoteProperties` composed with a `PropertyFormatter` (TOML + YAML)

Composition, one contract: `NoteProperties` is the single struct every caller uses to read and edit a note's properties. It *has a* `&'static dyn PropertyFormatter`, chosen from the note's delimiter (or from the requested format when the note has no block), and delegates all syntax work to it. `TomlFormatter` and `YamlFormatter` are the two implementations; neither knows about delimiters, note text or splicing, and `NoteProperties` knows nothing about TOML or YAML. One contract test suite runs against every formatter.

```
NoteProperties<'t> ──has-a──▶ &'static dyn PropertyFormatter
  locate block                 ├─ TomlFormatter  (toml_edit document model)
  pick formatter               └─ YamlFormatter  (yaml-rust2 + entry-line splicing)
  lenient read / dedupe
  splice block back / new block
```

Both formatters ship in this one task because `FrontmatterFormat::formatter()` must map both variants for the struct to compile; the steps build the TOML half first (steps 1–7), then the YAML half (steps 8–11), each with its own red/green cycle.

**Files:**
- Modify: `core/Cargo.toml`
- Create: `core/src/note/properties/mod.rs` — model, `PropertyFormatter` trait, `NoteProperties`, block location, shared helpers, struct + contract tests
- Create: `core/src/note/properties/toml_formatter.rs` — `TomlFormatter` + TOML-specific tests
- Create: `core/src/note/properties/yaml_formatter.rs` — `YamlFormatter` + YAML-specific tests
- Modify: `core/src/note/content_extractor.rs:1276` (`frontmatter_delimiter` visibility)
- Modify: `core/src/note/mod.rs`

(Submodules are named `*_formatter` so they never shadow the `toml` crate name inside `properties`.)

**Interfaces:**
- Consumes: `crate::dates::{parse_iso_date, format_iso_date}` (Task 1).
- Produces (in `crate::note::properties`):
  - `pub enum PropertyValue { Text(String), Number(f64), Bool(bool), Date(NaiveDate), DateTime(DateTime<Utc>), List(Vec<String>) }` — re-exported as `kimun_core::note::PropertyValue`
  - `pub enum FrontmatterFormat { Toml (default), Yaml }` — re-exported as `kimun_core::note::FrontmatterFormat`; `pub(crate) fn formatter(self) -> &'static dyn PropertyFormatter`, `pub(crate) fn delimiter(self) -> &'static str`
  - `pub(crate) trait PropertyFormatter: Send + Sync { fn parse(&self, block: &str) -> Result<Vec<(String, PropertyValue)>, FrontmatterError>; fn set(&self, block: &str, key: &str, value: &PropertyValue) -> Result<String, FrontmatterError>; fn remove(&self, block: &str, key: &str) -> Result<Option<String>, FrontmatterError>; }`
  - `pub(crate) struct FrontmatterError(pub(crate) String)`
  - `pub(crate) struct NoteProperties<'t>` with `new(text: &'t str, new_block_format: FrontmatterFormat) -> Self`, `format(&self) -> FrontmatterFormat`, `list(&self) -> Vec<(String, PropertyValue)>` (lenient), `set(&self, key: &str, value: &PropertyValue) -> Result<String, FrontmatterError>`, `remove(&self, key: &str) -> Result<Option<String>, FrontmatterError>` (`Ok(None)` = nothing to write)
  - `pub(crate) fn normalize_key(key: &str) -> Option<String>`
  - `pub(crate) fn frontmatter_tags(props: &[(String, PropertyValue)]) -> Vec<String>`
  - `pub(crate) fn format_number(n: f64) -> String`, `pub(crate) fn format_datetime(dt: &DateTime<Utc>) -> String`
  - `NoteDetails::properties_of<S: AsRef<str>>(text: S) -> Vec<(String, PropertyValue)>` and `NoteDetails::get_properties(&self)`
- `set`/`remove` take LF text (callers normalize) and an already-normalized key.

#### Part A — contract, struct, TOML

- [ ] **Step 1: Add dependencies**

Run: `cargo add toml_edit yaml-rust2 -p kimun_core`
Then: `cargo tree -p kimun_core -i toml_datetime`
Expected: `toml_edit` resolves to a `toml_datetime` **1.x** (same major as the workspace `toml 1.1.2`). The code below assumes 1.x, where `Time.second: Option<u8>` and `Time.nanosecond: Option<u32>`. If it resolves to 0.7.x, those fields are plain `u8`/`u32` — drop the `.unwrap_or(0)` calls in `toml_datetime_value`.

- [ ] **Step 2: Make the delimiter helper reachable** — in `core/src/note/content_extractor.rs` change `fn frontmatter_delimiter(` to `pub(in crate::note) fn frontmatter_delimiter(`.

- [ ] **Step 3: Write the module skeleton and the failing struct + contract tests** — create `core/src/note/properties/mod.rs`:

```rust
//! Frontmatter properties: the typed key/value pairs in a note's leading
//! `+++` (TOML) or `---` (YAML) block.
//!
//! Composition, one contract: [`NoteProperties`] is the only entry point. It
//! locates the block, picks the [`PropertyFormatter`] for its syntax, and
//! delegates every read and edit to it; formatters only ever see the block's
//! contents. Reading is lenient (a malformed block yields no properties);
//! editing is strict (a malformed block refuses the edit).

mod toml_formatter;
mod yaml_formatter;

use std::collections::HashSet;
use std::ops::Range;

use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};

use super::content_extractor::frontmatter_delimiter;
use crate::dates::parse_iso_date;
use toml_formatter::TomlFormatter;
use yaml_formatter::YamlFormatter;

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    pub(super) fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn list(text: &str) -> Vec<(String, PropertyValue)> {
        NoteProperties::new(text, FrontmatterFormat::default()).list()
    }

    // ---- NoteProperties: block location, formatter choice, splicing ----

    #[test]
    fn formatter_follows_the_delimiter() {
        assert_eq!(NoteProperties::new("+++\na = 1\n+++\n", FrontmatterFormat::Yaml).format(), FrontmatterFormat::Toml);
        assert_eq!(NoteProperties::new("---\na: 1\n---\n", FrontmatterFormat::Toml).format(), FrontmatterFormat::Yaml);
        assert_eq!(NoteProperties::new("body", FrontmatterFormat::Yaml).format(), FrontmatterFormat::Yaml);
        assert_eq!(NoteProperties::new("body", FrontmatterFormat::default()).format(), FrontmatterFormat::Toml);
    }

    #[test]
    fn locates_blocks_with_crlf_and_rejects_unclosed() {
        let y = "---\r\na: 1\r\n---\r\nbody";
        let span = locate_frontmatter(y).unwrap();
        assert_eq!(span.format, FrontmatterFormat::Yaml);
        assert_eq!(&y[span.inner.clone()], "a: 1\r\n");
        assert!(locate_frontmatter("---\nunclosed: 1\n").is_none());
        assert!(locate_frontmatter("# no block\n").is_none());
        assert!(locate_frontmatter("+++\n+++\n").unwrap().inner.is_empty());
    }

    #[test]
    fn set_without_block_prepends_one_in_the_requested_format() {
        let v = PropertyValue::Text("done".into());
        assert_eq!(
            NoteProperties::new("# T\nbody\n", FrontmatterFormat::Toml).set("status", &v).unwrap(),
            "+++\nstatus = \"done\"\n+++\n# T\nbody\n"
        );
        assert_eq!(
            NoteProperties::new("body", FrontmatterFormat::Yaml).set("status", &v).unwrap(),
            "---\nstatus: done\n---\nbody"
        );
    }

    #[test]
    fn set_with_block_keeps_its_format_and_the_body() {
        let v = PropertyValue::Bool(true);
        assert_eq!(
            NoteProperties::new("---\na: 1\n---\nbody", FrontmatterFormat::Toml).set("b", &v).unwrap(),
            "---\na: 1\nb: true\n---\nbody"
        );
        assert_eq!(
            NoteProperties::new("+++\na = 1\n+++\nbody", FrontmatterFormat::Yaml).set("b", &v).unwrap(),
            "+++\na = 1\nb = true\n+++\nbody"
        );
    }

    #[test]
    fn remove_without_block_or_key_is_a_no_op() {
        assert_eq!(NoteProperties::new("body", FrontmatterFormat::Toml).remove("a").unwrap(), None);
        assert_eq!(NoteProperties::new("+++\nb = 1\n+++\n", FrontmatterFormat::Toml).remove("a").unwrap(), None);
    }

    #[test]
    fn removing_the_last_key_keeps_an_empty_block() {
        assert_eq!(
            NoteProperties::new("+++\na = 1\n+++\nb", FrontmatterFormat::Toml).remove("a").unwrap(),
            Some("+++\n+++\nb".to_string())
        );
    }

    #[test]
    fn list_is_lenient_and_dedupes_case_variants() {
        assert!(list("+++\nnot = = toml\n+++\nbody").is_empty());
        assert!(list("no frontmatter").is_empty());
        assert_eq!(
            list("+++\nStatus = \"a\"\nstatus = \"b\"\n+++\n"),
            vec![("status".to_string(), PropertyValue::Text("a".into()))]
        );
    }

    #[test]
    fn tags_from_list_or_bare_string() {
        let l = list("+++\ntags = [\"Rust\", \"#notes\", \"\"]\n+++\n");
        assert_eq!(frontmatter_tags(&l), vec!["rust", "notes"]);
        let bare = list("+++\ntags = \"Big Project, misc\"\n+++\n");
        assert_eq!(frontmatter_tags(&bare), vec!["big project, misc"]);
        assert!(frontmatter_tags(&list("+++\ntags = 5\n+++\n")).is_empty());
    }

    #[test]
    fn normalize_key_rules() {
        assert_eq!(normalize_key("  Status "), Some("status".into()));
        assert_eq!(normalize_key("due date"), Some("due date".into()));
        assert_eq!(normalize_key("  "), None);
        assert_eq!(normalize_key("a\nb"), None);
    }

    #[test]
    fn number_and_datetime_formatting() {
        assert_eq!(format_number(5.0), "5");
        assert_eq!(format_number(-2.0), "-2");
        assert_eq!(format_number(4.5), "4.5");
        let dt = Utc.with_ymd_and_hms(2024, 1, 31, 10, 0, 0).unwrap();
        assert_eq!(format_datetime(&dt), "2024-01-31T10:00:00Z");
    }

    // ---- The PropertyFormatter contract, run against every formatter ----

    /// Every formatter the contract must hold for. Part B adds `Yaml`.
    const FORMATS: &[FrontmatterFormat] = &[FrontmatterFormat::Toml];

    /// The per-format spelling of the same fixture.
    fn fixture(format: FrontmatterFormat, toml: &'static str, yaml: &'static str) -> &'static str {
        match format {
            FrontmatterFormat::Toml => toml,
            FrontmatterFormat::Yaml => yaml,
        }
    }

    fn sample_values() -> Vec<(String, PropertyValue)> {
        let at = Utc.with_ymd_and_hms(2024, 1, 31, 10, 0, 0).unwrap();
        [
            ("t", PropertyValue::Text("Hello world".into())),
            ("n", PropertyValue::Number(4.5)),
            ("i", PropertyValue::Number(7.0)),
            ("b", PropertyValue::Bool(true)),
            ("d", PropertyValue::Date(d(2024, 1, 31))),
            ("dt", PropertyValue::DateTime(at)),
            ("l", PropertyValue::List(vec!["x".into(), "y z".into()])),
            ("e", PropertyValue::List(vec![])),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    }

    #[test]
    fn contract_empty_block_parses_to_nothing() {
        for &format in FORMATS {
            assert_eq!(format.formatter().parse("").unwrap(), vec![], "{format:?}");
        }
    }

    #[test]
    fn contract_set_then_parse_round_trips_every_type() {
        for &format in FORMATS {
            let f = format.formatter();
            let mut block = String::new();
            for (k, v) in sample_values() {
                block = f.set(&block, &k, &v).unwrap();
                assert!(block.ends_with('\n'), "{format:?}: {block:?}");
            }
            assert_eq!(f.parse(&block).unwrap(), sample_values(), "{format:?}:\n{block}");
        }
    }

    #[test]
    fn contract_set_replaces_in_place_keeping_spelling_and_order() {
        for &format in FORMATS {
            let f = format.formatter();
            let mut block = String::new();
            for k in ["a", "Status", "c"] {
                block = f.set(&block, k, &PropertyValue::Text("old".into())).unwrap();
            }
            block = f.set(&block, "status", &PropertyValue::Text("new".into())).unwrap();
            let keys: Vec<String> = f.parse(&block).unwrap().into_iter().map(|(k, _)| k).collect();
            assert_eq!(keys, ["a", "status", "c"], "{format:?}:\n{block}");
            assert!(block.contains("Status"), "existing spelling kept ({format:?}):\n{block}");
            assert_eq!(block.matches("tatus").count(), 1, "no duplicate ({format:?}):\n{block}");
        }
    }

    #[test]
    fn contract_set_collapses_case_duplicates() {
        for &format in FORMATS {
            let block = fixture(format, "Status = \"a\"\nstatus = \"b\"\n", "Status: a\nstatus: b\n");
            let out = format.formatter().set(block, "status", &PropertyValue::Text("c".into())).unwrap();
            assert_eq!(
                format.formatter().parse(&out).unwrap(),
                vec![("status".to_string(), PropertyValue::Text("c".into()))],
                "{format:?}:\n{out}"
            );
        }
    }

    #[test]
    fn contract_preserves_comments_and_untouched_entries() {
        for &format in FORMATS {
            let block = fixture(format, "# keep\na = 1\nb = 2\n", "# keep\na: 1\nb: 2\n");
            let out = format.formatter().set(block, "b", &PropertyValue::Number(3.0)).unwrap();
            assert_eq!(out, fixture(format, "# keep\na = 1\nb = 3\n", "# keep\na: 1\nb: 3\n"));
        }
    }

    #[test]
    fn contract_remove_drops_only_the_target() {
        for &format in FORMATS {
            let f = format.formatter();
            let block = fixture(format, "a = 1\nb = 2\n", "a: 1\nb: 2\n");
            let out = f.remove(block, "a").unwrap().unwrap();
            assert_eq!(f.parse(&out).unwrap(), vec![("b".to_string(), PropertyValue::Number(2.0))]);
            assert_eq!(f.remove(&out, "a").unwrap(), None, "{format:?}");
            assert_eq!(f.remove(&out, "b").unwrap(), Some(String::new()), "{format:?}");
        }
    }

    #[test]
    fn contract_malformed_block_is_refused() {
        for &format in FORMATS {
            let f = format.formatter();
            let bad = fixture(format, "not = = toml\n", "- a\n- b\n");
            assert!(f.parse(bad).is_err(), "{format:?}");
            assert!(f.set(bad, "a", &PropertyValue::Bool(true)).is_err(), "{format:?}");
            assert!(f.remove(bad, "a").is_err(), "{format:?}");
        }
    }

    #[test]
    fn contract_nested_table_is_skipped_on_read_and_refused_on_write() {
        for &format in FORMATS {
            let f = format.formatter();
            let block = fixture(format, "ok = 1\n[meta]\nx = 1\n", "ok: 1\nmeta:\n  x: 1\n");
            assert_eq!(f.parse(block).unwrap(), vec![("ok".to_string(), PropertyValue::Number(1.0))]);
            assert!(f.set(block, "meta", &PropertyValue::Bool(true)).is_err(), "{format:?}");
            assert!(f.remove(block, "meta").is_err(), "{format:?}");
        }
    }
}
```

Add to `core/src/note/mod.rs`, after `pub(crate) mod content_extractor;`:
```rust
pub(crate) mod properties;

pub use properties::{FrontmatterFormat, PropertyValue};
```

Create `core/src/note/properties/toml_formatter.rs` and `core/src/note/properties/yaml_formatter.rs` each containing only a module doc line for now (`//! TOML (`+++`) frontmatter.` / `//! YAML (`---`) frontmatter.`), so `mod` declarations resolve.

- [ ] **Step 4: Run tests to verify they fail**

Run: `cargo test -p kimun_core --lib note::properties`
Expected: compile errors (`NoteProperties`, `PropertyValue`, `TomlFormatter`, … not found).

- [ ] **Step 5: Implement the model, contract and struct** — in `properties/mod.rs`, between the `use` lines and `#[cfg(test)]`:

```rust
/// A typed frontmatter property value — the neutral model every
/// [`PropertyFormatter`] parses into and writes from. Mirrors Obsidian's
/// property types.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub enum PropertyValue {
    /// Free text.
    Text(String),
    /// Any number. Integers beyond 2^53 lose exactness (as in Obsidian).
    Number(f64),
    /// `true` / `false`.
    Bool(bool),
    /// A calendar date with no time component.
    Date(NaiveDate),
    /// A date and time; offset-less sources are read as UTC.
    DateTime(DateTime<Utc>),
    /// A list of text items (Obsidian's List type); non-text items are
    /// stringified.
    List(Vec<String>),
}

/// The syntax of a frontmatter block, chosen by its delimiter: `+++` is TOML,
/// `---` is YAML.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrontmatterFormat {
    /// `+++`-delimited TOML — the format new blocks use unless asked otherwise.
    #[default]
    Toml,
    /// `---`-delimited YAML, as written by Obsidian.
    Yaml,
}

impl FrontmatterFormat {
    /// The formatter that reads and edits this syntax.
    pub(crate) fn formatter(self) -> &'static dyn PropertyFormatter {
        match self {
            FrontmatterFormat::Toml => &TomlFormatter,
            FrontmatterFormat::Yaml => &YamlFormatter,
        }
    }

    /// The block's opening and closing line.
    pub(crate) fn delimiter(self) -> &'static str {
        match self {
            FrontmatterFormat::Toml => "+++",
            FrontmatterFormat::Yaml => "---",
        }
    }
}

/// Why a frontmatter read or edit was refused; the message is user-facing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrontmatterError(pub(crate) String);

/// The single contract for one frontmatter syntax. A formatter sees only the
/// block's contents (between the delimiter lines, LF endings, empty or ending
/// in `\n`); locating the block, choosing the formatter, leniency and splicing
/// are [`NoteProperties`]'s job. Every implementation is held to the
/// `contract_*` tests in this module:
///
/// - `parse` is strict: a malformed block or a non-mapping root is `Err`; an
///   empty block is `Ok(vec![])`. Keys come back lowercased, in file order; a
///   value that doesn't map onto [`PropertyValue`] (nested table, non-finite
///   number, null) is skipped on its own.
/// - `set` / `remove` match keys case-insensitively, keep the spelling and
///   position of the first match, collapse case-duplicates, and leave every
///   other line of the block (comments, order, untouched entries) as it was.
///   They refuse a malformed block and a key holding a nested table/mapping.
/// - `set` returns a block that is empty or ends in `\n`; whatever it writes,
///   `parse` reads back equal.
/// - `remove` returns `Ok(None)` when the key is absent; removing the last
///   entry yields an empty block.
pub(crate) trait PropertyFormatter: Send + Sync {
    /// Every property in `block`.
    fn parse(&self, block: &str) -> Result<Vec<(String, PropertyValue)>, FrontmatterError>;
    /// `block` with `key` set to `value`.
    fn set(&self, block: &str, key: &str, value: &PropertyValue)
        -> Result<String, FrontmatterError>;
    /// `block` without `key`, or `None` when it had no such key.
    fn remove(&self, block: &str, key: &str) -> Result<Option<String>, FrontmatterError>;
}

/// Where a note's frontmatter block sits in its text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FrontmatterSpan {
    format: FrontmatterFormat,
    /// Byte range of the block's contents, between the delimiter lines.
    inner: Range<usize>,
}

/// Finds the leading frontmatter block, with the same rules as the indexer's
/// `remove_frontmatter`: the first line is exactly `---` or `+++` and a later
/// line is exactly the same delimiter (CRLF tolerated).
fn locate_frontmatter(text: &str) -> Option<FrontmatterSpan> {
    let (delimiter, start) = frontmatter_delimiter(text)?;
    let format = if delimiter == FrontmatterFormat::Toml.delimiter() {
        FrontmatterFormat::Toml
    } else {
        FrontmatterFormat::Yaml
    };
    let mut offset = start;
    for line in text[start..].split_inclusive('\n') {
        if line.trim_end_matches('\n').trim_end_matches('\r') == delimiter {
            return Some(FrontmatterSpan { format, inner: start..offset });
        }
        offset += line.len();
    }
    None
}

/// A note's properties — the one door for reading and editing them, whatever
/// syntax the note uses. Composes the note's text with the
/// [`PropertyFormatter`] for its block: the existing block's (by delimiter),
/// or `new_block_format`'s when the note has none yet. Edits take LF text and
/// return the whole new note text.
pub(crate) struct NoteProperties<'t> {
    text: &'t str,
    span: Option<FrontmatterSpan>,
    format: FrontmatterFormat,
    formatter: &'static dyn PropertyFormatter,
}

impl<'t> NoteProperties<'t> {
    /// Properties of `text`. `new_block_format` only matters if `text` has no
    /// block yet and an edit creates one; an existing block is never
    /// converted.
    pub(crate) fn new(text: &'t str, new_block_format: FrontmatterFormat) -> Self {
        let span = locate_frontmatter(text);
        let format = span.as_ref().map_or(new_block_format, |s| s.format);
        Self {
            text,
            span,
            format,
            formatter: format.formatter(),
        }
    }

    /// The syntax reads and edits go through.
    pub(crate) fn format(&self) -> FrontmatterFormat {
        self.format
    }

    fn block(&self) -> &'t str {
        self.span.as_ref().map_or("", |s| &self.text[s.inner.clone()])
    }

    /// Every property, keys lowercased, in file order, the first of any
    /// case-duplicate keys winning. Lenient: a malformed block yields none.
    pub(crate) fn list(&self) -> Vec<(String, PropertyValue)> {
        if self.span.is_none() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        self.formatter
            .parse(self.block())
            .unwrap_or_default()
            .into_iter()
            .filter(|(k, _)| seen.insert(k.clone()))
            .collect()
    }

    /// The note's text with `key` (already normalized) set to `value`.
    /// Strict: a malformed existing block is an error, never guessed at.
    pub(crate) fn set(&self, key: &str, value: &PropertyValue) -> Result<String, FrontmatterError> {
        let block = self.formatter.set(self.block(), key, value)?;
        Ok(self.with_block(&block))
    }

    /// The note's text without `key`, or `None` when there is nothing to
    /// remove (no block, or no such key).
    pub(crate) fn remove(&self, key: &str) -> Result<Option<String>, FrontmatterError> {
        if self.span.is_none() {
            return Ok(None);
        }
        Ok(self
            .formatter
            .remove(self.block(), key)?
            .map(|block| self.with_block(&block)))
    }

    /// The note's text with its block contents replaced by `block`, or with a
    /// new block prepended when it had none.
    fn with_block(&self, block: &str) -> String {
        match &self.span {
            Some(s) => format!(
                "{}{}{}",
                &self.text[..s.inner.start],
                block,
                &self.text[s.inner.end..]
            ),
            None => {
                let d = self.format.delimiter();
                format!("{d}\n{block}{d}\n{}", self.text)
            }
        }
    }
}

/// A property key as stored: trimmed and lowercased. `None` when empty or
/// containing control characters (a line break would corrupt the block).
pub(crate) fn normalize_key(key: &str) -> Option<String> {
    let key = key.trim();
    (!key.is_empty() && !key.chars().any(char::is_control)).then(|| key.to_lowercase())
}

/// The frontmatter key whose items are unified into the label index.
pub(crate) const TAGS_KEY: &str = "tags";

/// Label names from the `tags` property: a list gives one tag per item, a bare
/// string is one tag (no comma splitting, as in Obsidian). Trimmed, a leading
/// `#` dropped, lowercased, empties removed.
pub(crate) fn frontmatter_tags(props: &[(String, PropertyValue)]) -> Vec<String> {
    let raw: Vec<&str> = match props.iter().find(|(k, _)| k == TAGS_KEY).map(|(_, v)| v) {
        Some(PropertyValue::List(items)) => items.iter().map(String::as_str).collect(),
        Some(PropertyValue::Text(s)) => vec![s.as_str()],
        _ => Vec::new(),
    };
    raw.into_iter()
        .map(|t| t.trim().trim_start_matches('#').to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

// ---- Helpers shared by the formatters ------------------------------------

/// Largest integer an `f64` represents exactly (2^53).
const MAX_EXACT_INT: f64 = 9_007_199_254_740_992.0;

fn is_integral(n: f64) -> bool {
    n.fract() == 0.0 && n.abs() < MAX_EXACT_INT
}

fn finite(n: f64) -> Option<f64> {
    n.is_finite().then_some(n)
}

/// Canonical text of a number: integral values without a fraction (`5`, not
/// `5.0`).
pub(crate) fn format_number(n: f64) -> String {
    if is_integral(n) {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// Canonical RFC3339 text of a date-time, in UTC with a `Z` suffix.
pub(crate) fn format_datetime(dt: &DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

/// Text that is exactly `YYYY-MM-DD` as a date, RFC3339 or an offset-less
/// `YYYY-MM-DDTHH:MM[:SS[.f]]` (read as UTC — Obsidian's Date & time property
/// omits seconds and offset) as a date-time, anything else as text. For
/// syntaxes without native dates.
fn text_or_date(s: &str) -> PropertyValue {
    if s.len() == 10 {
        if let Some(date) = parse_iso_date(s) {
            return PropertyValue::Date(date);
        }
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return PropertyValue::DateTime(dt.with_timezone(&Utc));
    }
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
        .map_or_else(|| PropertyValue::Text(s.to_string()), |n| PropertyValue::DateTime(n.and_utc()))
}

fn nested_key_error(key: &str) -> FrontmatterError {
    FrontmatterError(format!("'{key}' holds a nested table, which properties cannot edit"))
}
```

Child modules see these private helpers through `super::`.

- [ ] **Step 6: Implement `TomlFormatter`** — `core/src/note/properties/toml_formatter.rs`:

```rust
//! TOML (`+++`) frontmatter, read and edited through `toml_edit`'s document
//! model, which keeps comments, key order and formatting of everything an
//! edit does not touch.

use chrono::{FixedOffset, NaiveDate, NaiveTime, TimeZone, Utc};
use toml_edit::{DocumentMut, Item, Value};

use super::{
    finite, format_datetime, format_number, is_integral, nested_key_error, FrontmatterError,
    PropertyFormatter, PropertyValue,
};
use crate::dates::format_iso_date;

/// The [`PropertyFormatter`] for `+++` blocks.
pub(super) struct TomlFormatter;

impl PropertyFormatter for TomlFormatter {
    fn parse(&self, block: &str) -> Result<Vec<(String, PropertyValue)>, FrontmatterError> {
        let doc = document(block)?;
        Ok(doc
            .iter()
            .filter_map(|(k, item)| Some((k.to_lowercase(), read_value(item.as_value()?)?)))
            .collect())
    }

    fn set(
        &self,
        block: &str,
        key: &str,
        value: &PropertyValue,
    ) -> Result<String, FrontmatterError> {
        let mut doc = document(block)?;
        let matches = matching_keys(&doc, key)?;
        let target = matches.first().cloned().unwrap_or_else(|| key.to_string());
        for k in matches.iter().skip(1) {
            doc.remove(k);
        }
        doc[target.as_str()] = Item::Value(write_value(value)?);
        Ok(doc.to_string())
    }

    fn remove(&self, block: &str, key: &str) -> Result<Option<String>, FrontmatterError> {
        let mut doc = document(block)?;
        let matches = matching_keys(&doc, key)?;
        if matches.is_empty() {
            return Ok(None);
        }
        for k in &matches {
            doc.remove(k);
        }
        Ok(Some(doc.to_string()))
    }
}

fn document(block: &str) -> Result<DocumentMut, FrontmatterError> {
    block
        .parse::<DocumentMut>()
        .map_err(|e| FrontmatterError(e.to_string()))
}

/// Root keys equal to `key` case-insensitively, as written. A match holding a
/// table (not a value) refuses the edit.
fn matching_keys(doc: &DocumentMut, key: &str) -> Result<Vec<String>, FrontmatterError> {
    let mut keys = Vec::new();
    for (k, item) in doc.iter() {
        if k.to_lowercase() == key {
            if !item.is_value() {
                return Err(nested_key_error(key));
            }
            keys.push(k.to_string());
        }
    }
    Ok(keys)
}

fn read_value(v: &Value) -> Option<PropertyValue> {
    match v {
        Value::String(s) => Some(PropertyValue::Text(s.value().clone())),
        Value::Integer(i) => Some(PropertyValue::Number(*i.value() as f64)),
        Value::Float(f) => finite(*f.value()).map(PropertyValue::Number),
        Value::Boolean(b) => Some(PropertyValue::Bool(*b.value())),
        Value::Datetime(dt) => read_datetime(dt.value()),
        Value::Array(items) => Some(PropertyValue::List(
            items.iter().filter_map(read_list_item).collect(),
        )),
        Value::InlineTable(_) => None,
    }
}

fn read_list_item(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.value().clone()),
        Value::Integer(i) => Some(i.value().to_string()),
        Value::Float(f) => Some(format_number(*f.value())),
        Value::Boolean(b) => Some(b.value().to_string()),
        Value::Datetime(dt) => Some(dt.value().to_string()),
        Value::Array(_) | Value::InlineTable(_) => None,
    }
}

/// TOML's four datetime kinds: local date → `Date`; offset and local
/// date-time → `DateTime` (local read as UTC); local time → unsupported.
fn read_datetime(dt: &toml_edit::Datetime) -> Option<PropertyValue> {
    let date = dt.date?;
    let day = NaiveDate::from_ymd_opt(date.year.into(), date.month.into(), date.day.into())?;
    let Some(time) = dt.time else {
        return Some(PropertyValue::Date(day));
    };
    let clock = NaiveTime::from_hms_nano_opt(
        time.hour.into(),
        time.minute.into(),
        time.second.unwrap_or(0).into(),
        time.nanosecond.unwrap_or(0),
    )?;
    let naive = day.and_time(clock);
    let utc = match dt.offset {
        None | Some(toml_edit::Offset::Z) => naive.and_utc(),
        Some(toml_edit::Offset::Custom { minutes }) => FixedOffset::east_opt(i32::from(minutes) * 60)?
            .from_local_datetime(&naive)
            .single()?
            .with_timezone(&Utc),
    };
    Some(PropertyValue::DateTime(utc))
}

fn write_value(value: &PropertyValue) -> Result<Value, FrontmatterError> {
    let datetime = |s: String| {
        s.parse::<toml_edit::Datetime>()
            .map(Value::from)
            .map_err(|e| FrontmatterError(e.to_string()))
    };
    Ok(match value {
        PropertyValue::Text(s) => s.as_str().into(),
        PropertyValue::Number(n) if is_integral(*n) => (*n as i64).into(),
        PropertyValue::Number(n) => (*n).into(),
        PropertyValue::Bool(b) => (*b).into(),
        PropertyValue::Date(d) => datetime(format_iso_date(*d))?,
        PropertyValue::DateTime(dt) => datetime(format_datetime(dt))?,
        PropertyValue::List(items) => Value::Array(items.iter().map(String::as_str).collect()),
    })
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::super::tests::d;
    use super::*;

    fn parse(block: &str) -> Vec<(String, PropertyValue)> {
        TomlFormatter.parse(block).unwrap()
    }

    #[test]
    fn toml_types_map_to_property_values() {
        let p = parse(
            "title = \"Hello\"\ncount = 3\nratio = 0.5\ndone = true\ndue = 2024-01-31\n\
             at = 2024-01-31T10:00:00+02:00\nlocal = 2024-01-31T10:00:00\ntags = [\"a\", 2, true]\n",
        );
        assert_eq!(
            p,
            vec![
                ("title".into(), PropertyValue::Text("Hello".into())),
                ("count".into(), PropertyValue::Number(3.0)),
                ("ratio".into(), PropertyValue::Number(0.5)),
                ("done".into(), PropertyValue::Bool(true)),
                ("due".into(), PropertyValue::Date(d(2024, 1, 31))),
                ("at".into(), PropertyValue::DateTime(Utc.with_ymd_and_hms(2024, 1, 31, 8, 0, 0).unwrap())),
                ("local".into(), PropertyValue::DateTime(Utc.with_ymd_and_hms(2024, 1, 31, 10, 0, 0).unwrap())),
                ("tags".into(), PropertyValue::List(vec!["a".into(), "2".into(), "true".into()])),
            ]
        );
    }

    #[test]
    fn unsupported_values_are_skipped_individually() {
        assert_eq!(
            parse("bad = nan\nworse = inf\nt = 10:00:00\nok = 1\n"),
            vec![("ok".to_string(), PropertyValue::Number(1.0))]
        );
    }

    #[test]
    fn dates_are_written_as_native_toml() {
        let out = TomlFormatter.set("", "due", &PropertyValue::Date(d(2024, 1, 31))).unwrap();
        assert_eq!(out, "due = 2024-01-31\n");
    }

    #[test]
    fn new_keys_land_before_sub_tables() {
        let out = TomlFormatter.set("a = 1\n[meta]\nx = 1\n", "b", &PropertyValue::Bool(true)).unwrap();
        assert_eq!(parse(&out).len(), 2, "{out}");
        assert!(out.find("b = true").unwrap() < out.find("[meta]").unwrap(), "{out}");
    }
}
```

The contract tests reach `d` as `super::super::tests::d`, so `d` in `mod.rs`'s tests is `pub(super)` (already written that way in step 3).

Notes for the implementer:
- `DocumentMut` derefs to `Table`; `doc[&str] = Item` inserts-or-replaces in place, `doc.remove(k)` removes. If `IndexMut<&str>` isn't available on the resolved version, use `doc.insert(&target, item)` (keeps the key's position).
- If `toml_edit::Value` is `#[non_exhaustive]` in the resolved version, add a final `_ => None` arm to both matches; if `Offset` isn't re-exported at `toml_edit::Offset`, import it from `toml_edit::Datetime`'s module (see `cargo doc -p toml_edit`).
- If `contract_preserves_comments_and_untouched_entries` differs only by whitespace around `=`, the expectation is wrong, not the code — adjust it to `toml_edit`'s default decor.

- [ ] **Step 7: Wire `NoteDetails`, run Part A tests**

In `core/src/note/mod.rs` `impl NoteDetails`, after `chunks_and_links_of`:
```rust
    /// Frontmatter properties of a note body (see [`PropertyValue`]), without
    /// constructing a `NoteDetails`. Keys lowercased, in file order; a
    /// malformed block yields none.
    pub fn properties_of<S: AsRef<str>>(text: S) -> Vec<(String, PropertyValue)> {
        properties::NoteProperties::new(text.as_ref(), FrontmatterFormat::default()).list()
    }
```
and after `get_chunks_and_links`:
```rust
    /// Frontmatter properties of this note; see [`Self::properties_of`].
    pub fn get_properties(&self) -> Vec<(String, PropertyValue)> {
        Self::properties_of(&self.raw_text)
    }
```

Don't run the tests yet: `FrontmatterFormat::formatter()` names `YamlFormatter`, which Part B adds. Part A is a review checkpoint inside one build, not a separate build.

#### Part B — YAML

- [ ] **Step 8: Add YAML to the contract and write YAML-specific failing tests**

In `mod.rs` tests change:
```rust
    /// Every formatter the contract must hold for.
    const FORMATS: &[FrontmatterFormat] = &[FrontmatterFormat::Toml, FrontmatterFormat::Yaml];
```
and add struct-level YAML cases:
```rust
    #[test]
    fn yaml_list_reads_through_the_struct() {
        let p = list("---\ntags: [Rust, '#notes', '']\n---\n");
        assert_eq!(frontmatter_tags(&p), vec!["rust", "notes"]);
        assert!(list("---\nkey: [unclosed\n---\nbody").is_empty());
    }
```

Fill `core/src/note/properties/yaml_formatter.rs`'s test module (the implementation goes above it in step 10):
```rust
#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::super::tests::d;
    use super::*;

    fn parse(block: &str) -> Vec<(String, PropertyValue)> {
        YamlFormatter.parse(block).unwrap()
    }

    #[test]
    fn yaml_types_map_to_property_values() {
        let p = parse(
            "Title: Hello\ncount: 3\nratio: 0.5\ndone: false\ndue: 2024-01-31\n\
             at: 2024-01-31T10:00:00Z\nobsidian_dt: 2024-01-15T14:30\ntags:\n  - a\n  - 2\nempty:\n",
        );
        assert_eq!(
            p,
            vec![
                ("title".into(), PropertyValue::Text("Hello".into())),
                ("count".into(), PropertyValue::Number(3.0)),
                ("ratio".into(), PropertyValue::Number(0.5)),
                ("done".into(), PropertyValue::Bool(false)),
                ("due".into(), PropertyValue::Date(d(2024, 1, 31))),
                ("at".into(), PropertyValue::DateTime(Utc.with_ymd_and_hms(2024, 1, 31, 10, 0, 0).unwrap())),
                // Review focus 1: Obsidian's Date & time property (no seconds, no offset).
                ("obsidian_dt".into(), PropertyValue::DateTime(Utc.with_ymd_and_hms(2024, 1, 15, 14, 30, 0).unwrap())),
                ("tags".into(), PropertyValue::List(vec!["a".into(), "2".into()])),
                // `empty:` (null) is skipped.
            ]
        );
    }

    #[test]
    fn short_date_like_text_stays_text() {
        assert_eq!(parse("v: 2024-1-1\n"), vec![("v".to_string(), PropertyValue::Text("2024-1-1".into()))]);
    }

    // Review focus 5: capitalized key + block-list continuation, replaced in place.
    #[test]
    fn obsidian_entry_is_replaced_in_place() {
        let out = YamlFormatter
            .set("title: T\nTags:\n  - a\n  - b\ncount: 1\n", "tags", &PropertyValue::List(vec!["c".into()]))
            .unwrap();
        assert_eq!(out, "title: T\nTags:\n  - c\ncount: 1\n");
    }

    #[test]
    fn writes_obsidian_style_lists() {
        let out = YamlFormatter
            .set("", "tags", &PropertyValue::List(vec!["a".into(), "b c".into()]))
            .unwrap();
        assert_eq!(out, "tags:\n  - a\n  - b c\n");
    }

    #[test]
    fn quotes_text_that_would_not_read_back_as_itself() {
        let out = YamlFormatter.set("", "note", &PropertyValue::Text("x: y # z".into())).unwrap();
        assert_eq!(out, "note: \"x: y # z\"\n");
        let out = YamlFormatter.set("", "flag", &PropertyValue::Text("true".into())).unwrap();
        assert_eq!(out, "flag: \"true\"\n");
        assert_eq!(parse(&out), vec![("flag".to_string(), PropertyValue::Text("true".into()))]);
    }

    #[test]
    fn removes_a_multi_line_entry() {
        let out = YamlFormatter.remove("a: 1\nlist:\n  - x\nb: 2\n", "list").unwrap().unwrap();
        assert_eq!(out, "a: 1\nb: 2\n");
    }
}
```

- [ ] **Step 9: Run tests to verify they fail**

Run: `cargo test -p kimun_core --lib note::properties`
Expected: compile error `cannot find type YamlFormatter` (Part A tests compile only once it exists — expected, see step 7).

- [ ] **Step 10: Implement `YamlFormatter`** — top of `core/src/note/properties/yaml_formatter.rs`, above the tests:

```rust
//! YAML (`---`) frontmatter, as Obsidian writes it. Read with `yaml-rust2`.
//! No format-preserving YAML editor exists, so an edit splices one top-level
//! entry as lines (its key line plus indented / `- ` continuation lines) and
//! re-parses the result to prove the edit landed where intended.

use std::ops::Range;

use yaml_rust2::{yaml::Hash, Yaml, YamlLoader};

use super::{
    finite, format_datetime, format_number, nested_key_error, text_or_date, FrontmatterError,
    PropertyFormatter, PropertyValue,
};
use crate::dates::format_iso_date;

/// The [`PropertyFormatter`] for `---` blocks.
pub(super) struct YamlFormatter;

impl PropertyFormatter for YamlFormatter {
    fn parse(&self, block: &str) -> Result<Vec<(String, PropertyValue)>, FrontmatterError> {
        let Some(root) = root(block)? else {
            return Ok(Vec::new());
        };
        Ok(root
            .iter()
            .filter_map(|(k, v)| Some((scalar_text(k)?.to_lowercase(), read_value(v)?)))
            .collect())
    }

    fn set(
        &self,
        block: &str,
        key: &str,
        value: &PropertyValue,
    ) -> Result<String, FrontmatterError> {
        check_root(block, key)?;
        let mut lines: Vec<String> = block.lines().map(str::to_string).collect();
        let entries = entry_ranges(&lines, key);
        let written_key = entries.first().map_or_else(|| key.to_string(), |(_, k)| k.clone());
        let rendered = render_entry(&written_key, value);
        // Drop later duplicates back to front so the first range stays valid.
        for (range, _) in entries.iter().skip(1).rev() {
            lines.drain(range.clone());
        }
        match entries.first() {
            Some((range, _)) => {
                lines.splice(range.clone(), rendered);
            }
            None => lines.extend(rendered),
        }
        let out = join_lines(&lines);
        verify(&out, key, true)?;
        Ok(out)
    }

    fn remove(&self, block: &str, key: &str) -> Result<Option<String>, FrontmatterError> {
        check_root(block, key)?;
        let mut lines: Vec<String> = block.lines().map(str::to_string).collect();
        let entries = entry_ranges(&lines, key);
        if entries.is_empty() {
            return Ok(None);
        }
        for (range, _) in entries.iter().rev() {
            lines.drain(range.clone());
        }
        let out = join_lines(&lines);
        verify(&out, key, false)?;
        Ok(Some(out))
    }
}

/// The block's root mapping; `Ok(None)` for an empty block. Anything that is
/// not a mapping is an error.
fn root(block: &str) -> Result<Option<Hash>, FrontmatterError> {
    let docs = YamlLoader::load_from_str(block).map_err(|e| FrontmatterError(e.to_string()))?;
    match docs.into_iter().next() {
        None | Some(Yaml::Null) => Ok(None),
        Some(Yaml::Hash(h)) => Ok(Some(h)),
        Some(_) => Err(FrontmatterError(
            "frontmatter is not a key/value mapping".to_string(),
        )),
    }
}

fn key_matches(k: &Yaml, key: &str) -> bool {
    scalar_text(k).is_some_and(|k| k.to_lowercase() == key)
}

/// The block must parse, and `key` must not hold a nested mapping.
fn check_root(block: &str, key: &str) -> Result<(), FrontmatterError> {
    let root = root(block)?;
    if root
        .iter()
        .flatten()
        .any(|(k, v)| key_matches(k, key) && matches!(v, Yaml::Hash(_)))
    {
        return Err(nested_key_error(key));
    }
    Ok(())
}

/// The edited block must still parse and hold `key` exactly once (set) or
/// not at all (remove) — otherwise the line splice missed (flow-style root,
/// unusual key quoting) and the edit is refused instead of written.
fn verify(out: &str, key: &str, expect_present: bool) -> Result<(), FrontmatterError> {
    let root = root(out)
        .map_err(|e| FrontmatterError(format!("edit would leave invalid YAML: {}", e.0)))?;
    let count = root.iter().flatten().filter(|(k, _)| key_matches(k, key)).count();
    if count == usize::from(expect_present) {
        Ok(())
    } else {
        Err(FrontmatterError(format!(
            "could not edit '{key}' safely in the YAML block; edit it by hand"
        )))
    }
}

fn read_value(v: &Yaml) -> Option<PropertyValue> {
    match v {
        Yaml::String(s) => Some(text_or_date(s)),
        Yaml::Integer(i) => Some(PropertyValue::Number(*i as f64)),
        Yaml::Real(_) => v.as_f64().and_then(finite).map(PropertyValue::Number),
        Yaml::Boolean(b) => Some(PropertyValue::Bool(*b)),
        Yaml::Array(items) => Some(PropertyValue::List(
            items.iter().filter_map(scalar_text).collect(),
        )),
        _ => None,
    }
}

fn scalar_text(v: &Yaml) -> Option<String> {
    match v {
        Yaml::String(s) | Yaml::Real(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The unquoted key of a top-level `key: value` / `key:` line, or `None` for
/// indented, comment, list-item and non-entry lines.
fn line_key(line: &str) -> Option<String> {
    if line.is_empty() || line.starts_with([' ', '\t', '#', '-']) {
        return None;
    }
    for quote in ['"', '\''] {
        if let Some(rest) = line.strip_prefix(quote) {
            let end = rest.find(quote)?;
            return rest[end + 1..]
                .trim_start()
                .starts_with(':')
                .then(|| rest[..end].to_string());
        }
    }
    let colon = line
        .find(": ")
        .or_else(|| line.strip_suffix(':').map(str::len))?;
    Some(line[..colon].trim_end().to_string())
}

fn is_continuation(line: &str) -> bool {
    line.trim().is_empty() || line.starts_with([' ', '\t']) || line.starts_with("- ") || line == "-"
}

/// Line ranges of every top-level entry whose key matches `key`
/// case-insensitively, with the key as written.
fn entry_ranges(lines: &[String], key: &str) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        match line_key(&lines[i]) {
            Some(k) if k.to_lowercase() == key => {
                let mut end = i + 1;
                while end < lines.len() && is_continuation(&lines[end]) {
                    end += 1;
                }
                while end > i + 1 && lines[end - 1].trim().is_empty() {
                    end -= 1;
                }
                out.push((i..end, k));
                i = end;
            }
            _ => i += 1,
        }
    }
    out
}

fn join_lines(lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

fn render_entry(key: &str, value: &PropertyValue) -> Vec<String> {
    let k = if plain_ok(key) && !key.contains(':') {
        key.to_string()
    } else {
        double_quote(key)
    };
    match value {
        PropertyValue::List(items) if items.is_empty() => vec![format!("{k}: []")],
        PropertyValue::List(items) => std::iter::once(format!("{k}:"))
            .chain(items.iter().map(|i| format!("  - {}", scalar(i))))
            .collect(),
        PropertyValue::Text(s) => vec![format!("{k}: {}", scalar(s))],
        PropertyValue::Number(n) => vec![format!("{k}: {}", format_number(*n))],
        PropertyValue::Bool(b) => vec![format!("{k}: {b}")],
        PropertyValue::Date(d) => vec![format!("{k}: {}", format_iso_date(*d))],
        PropertyValue::DateTime(dt) => vec![format!("{k}: {}", format_datetime(dt))],
    }
}

fn scalar(s: &str) -> String {
    if plain_ok(s) {
        s.to_string()
    } else {
        double_quote(s)
    }
}

/// `s` can be written unquoted: a YAML parser reads `k: s` back as exactly
/// the string `s` (so not `true`, `12`, `null`, `[x]`, `a: b`, `x # y`, …).
fn plain_ok(s: &str) -> bool {
    if s.is_empty() || s.trim() != s || s.chars().any(char::is_control) {
        return false;
    }
    let Ok(docs) = YamlLoader::load_from_str(&format!("k: {s}")) else {
        return false;
    };
    match docs.first() {
        Some(Yaml::Hash(h)) => {
            h.len() == 1 && h.get(&Yaml::String("k".into())) == Some(&Yaml::String(s.to_string()))
        }
        _ => false,
    }
}

fn double_quote(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t");
    format!("\"{escaped}\"")
}
```

Contract note: YAML has no native date type, so `Text` that is exactly an ISO date/date-time reads back as `Date`/`DateTime` (Obsidian behaves the same). `sample_values()` deliberately avoids such text; don't "fix" it by adding one.

- [ ] **Step 11: Run all properties tests**

Run: `cargo test -p kimun_core --lib note::properties` — Expected: all PASS (struct, contract ×2 formats, TOML-specific, YAML-specific).
If `yaml_list_reads_through_the_struct`'s malformed case or `contract_malformed_block_is_refused`'s YAML fixture is accepted by `yaml-rust2`, swap in an input it rejects — the behavior under test is "parse error → refused / empty", not that string.

- [ ] **Step 12: Checkpoint** — `cargo clippy -p kimun_core --all-targets -- -D warnings`; report green. Reviewer focus for this task: is every format-specific decision inside a formatter, and does `NoteProperties` contain no TOML/YAML knowledge?
### Task 3: Index — `properties` table, tag unification, row lifecycle

**Files:**
- Modify: `core/src/index/mod.rs` (VERSION ~118; `create_tables` ~801; `delete_notes` ~1506; `save_note` ~1521; row structs ~1560–1600; `upsert_notes_batched`; `NoteBatch`; `BulkInsertRow` impls; `rename_note` ~1932; `rename_directory` ~1984; `delete_directory` ~2066; new `labels_of` method near `notes_with_label` ~651)
- Test: `core/src/index/tests.rs`

**Interfaces:**
- Consumes: `NoteDetails::properties_of`, `NoteDetails::get_properties`, `crate::note::properties::{frontmatter_tags, format_number, format_datetime}`, `crate::note::PropertyValue`, `crate::dates::format_iso_date`.
- Produces:
  - `properties(path, key, list_index, value_type, value_text, value_num)` table with value_type ∈ `text|number|bool|date|datetime|list`, `value_text` lowercased canonical text.
  - `NoteIndex::labels_of(&self, path: &VaultPath) -> Result<Vec<String>, DBError>` (sorted, distinct).

- [ ] **Step 1: Write the failing tests** — append to `core/src/index/tests.rs`:

```rust
type PropRow = (String, i64, String, String, Option<f64>);

/// Every `properties` row of `path`, ordered by key then list position.
async fn prop_rows(db: &NoteIndex, path: &str) -> Vec<PropRow> {
    sqlx::query_as(
        "SELECT key, list_index, value_type, value_text, value_num FROM properties \
         WHERE path = ? ORDER BY key, list_index",
    )
    .bind(path)
    .fetch_all(db.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn properties_table_and_indexes_exist() {
    let (_tmp, db) = open_temp().await;
    for (kind, name) in [
        ("table", "properties"),
        ("index", "properties_by_key_text"),
        ("index", "properties_by_key_num"),
    ] {
        let row: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM sqlite_master WHERE type = ? AND name = ?")
            .bind(kind)
            .bind(name)
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(row.0, 1, "{kind} {name} should exist");
    }
}

#[tokio::test]
async fn saving_a_note_indexes_its_properties() {
    let (_tmp, db) = open_temp().await;
    let body = "+++\nStatus = \"Done\"\npriority = 2\nflag = true\ndue = 2024-01-31\n\
                at = 2024-01-31T10:00:00Z\naliases = [\"A\", \"b\"]\n+++\n# T\n";
    db.apply(added(vec![note("/n.md", body)])).await.unwrap();
    assert_eq!(
        prop_rows(&db, "/n.md").await,
        vec![
            ("aliases".into(), 0, "list".into(), "a".into(), None),
            ("aliases".into(), 1, "list".into(), "b".into(), None),
            ("at".into(), 0, "datetime".into(), "2024-01-31t10:00:00z".into(), None),
            ("due".into(), 0, "date".into(), "2024-01-31".into(), None),
            ("flag".into(), 0, "bool".into(), "true".into(), None),
            ("priority".into(), 0, "number".into(), "2".into(), Some(2.0)),
            ("status".into(), 0, "text".into(), "done".into(), None),
        ]
    );
}

#[tokio::test]
async fn resaving_without_a_key_removes_its_rows() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/n.md", "+++\na = 1\nb = 2\n+++\n")])).await.unwrap();
    db.apply(modified(vec![note("/n.md", "+++\nb = 2\n+++\n")])).await.unwrap();
    let keys: Vec<String> = prop_rows(&db, "/n.md").await.into_iter().map(|r| r.0).collect();
    assert_eq!(keys, vec!["b".to_string()]);
}

#[tokio::test]
async fn malformed_frontmatter_still_indexes_the_note() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/n.md", "---\nkey: [unclosed\n---\nbody #tag")])).await.unwrap();
    assert!(prop_rows(&db, "/n.md").await.is_empty());
    assert_eq!(sorted_paths(db.notes_with_label("tag").await.unwrap()), vec!["/n.md".to_string()]);
}

#[tokio::test]
async fn frontmatter_tags_unify_with_inline_labels() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "---\ntags: [Rust, shared]\n---\nbody #shared #inline"),
        note("/b.md", "+++\ntags = \"Solo Tag\"\n+++\n"),
        note("/c.md", "nothing here"),
    ]))
    .await
    .unwrap();
    assert_eq!(
        db.labels_of(&VaultPath::note_path_from("/a.md")).await.unwrap(),
        vec!["inline", "rust", "shared"]
    );
    assert_eq!(
        db.labels_of(&VaultPath::note_path_from("/b.md")).await.unwrap(),
        vec!["solo tag"]
    );
    assert!(db.labels_of(&VaultPath::note_path_from("/c.md")).await.unwrap().is_empty());
    assert_eq!(paths(&db.search("#rust").await.unwrap()), vec!["/a.md".to_string()]);
    // `tags` is also an ordinary property row.
    assert_eq!(prop_rows(&db, "/a.md").await.len(), 2);
}

// Review focus 2: every row-lifecycle path carries the properties table.
#[tokio::test]
async fn properties_follow_note_rename_and_delete() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/old.md", "+++\na = 1\n+++\n")])).await.unwrap();
    db.rename_note(&VaultPath::note_path_from("/old.md"), &VaultPath::note_path_from("/new.md"), &[])
        .await
        .unwrap();
    assert!(prop_rows(&db, "/old.md").await.is_empty());
    assert_eq!(prop_rows(&db, "/new.md").await.len(), 1);

    db.delete_notes(&[VaultPath::note_path_from("/new.md")]).await.unwrap();
    assert!(prop_rows(&db, "/new.md").await.is_empty());
}

#[tokio::test]
async fn properties_follow_directory_rename_and_delete() {
    let (_tmp, db) = open_temp().await;
    db.apply(added(vec![note("/old_dir/n.md", "+++\na = 1\n+++\n")])).await.unwrap();
    db.rename_directory(&VaultPath::new("/old_dir"), &VaultPath::new("/new_dir"))
        .await
        .unwrap();
    assert!(prop_rows(&db, "/old_dir/n.md").await.is_empty());
    assert_eq!(prop_rows(&db, "/new_dir/n.md").await.len(), 1);

    db.delete_directories(&[VaultPath::new("/new_dir")]).await.unwrap();
    assert!(prop_rows(&db, "/new_dir/n.md").await.is_empty());
}

#[tokio::test]
async fn stale_schema_version_rebuilds_with_properties_table() {
    let tmp = tempfile::TempDir::new().unwrap();
    let file = file::IndexFile::at(crate::system::sys(&tmp.path().join("kimun.sqlite")));
    let db = NoteIndex::open(&file).await.unwrap();
    sqlx::query("UPDATE appData SET value = '0.11' WHERE name = 'version'")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query("DROP TABLE properties").execute(db.pool()).await.unwrap();
    db.close().await;

    let db = NoteIndex::open(&file).await.unwrap();
    assert!(!db.ready(), "version mismatch must self-heal and await a resync");
    db.apply(added(vec![note("/n.md", "+++\na = 1\n+++\n")])).await.unwrap();
    assert_eq!(prop_rows(&db, "/n.md").await.len(), 1);
    db.close().await;
}
```

(If any existing test asserts the exact `VERSION` value, update it to `"0.12"`.)

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun_core --lib index::tests::prop` and `cargo test -p kimun_core --lib index::tests::frontmatter_tags`
Expected: compile error (`labels_of` missing) / table missing failures.

- [ ] **Step 3: Implement schema** — in `core/src/index/mod.rs`:

Bump version with a history comment, above the `0.11` entry:
```rust
// 0.12: Added the `properties` table (typed frontmatter key/values) and the
//       frontmatter `tags:` → `labels` unification. Bump forces a clean
//       reindex so existing vaults get both populated.
const VERSION: &str = "0.12";
```

In `create_tables`, before `tx.commit()`:
```rust
    // Typed frontmatter properties: one row per scalar (list_index 0) or per
    // list item (0..N). `value_text` is the lowercased canonical text used for
    // equality and lexicographic (ISO date) comparison; `value_num` is set
    // only for numbers. The PK serves per-note lookups.
    sqlx::query(
        "CREATE TABLE properties (
            path TEXT NOT NULL,
            key TEXT NOT NULL,
            list_index INTEGER NOT NULL DEFAULT 0,
            value_type TEXT NOT NULL,
            value_text TEXT,
            value_num REAL,
            PRIMARY KEY (path, key, list_index)
        )",
    )
    .execute(&mut *tx)
    .await?;

    // Back `prop:key<op>value` scans across notes.
    sqlx::query("CREATE INDEX properties_by_key_text ON properties(key, value_text)")
        .execute(&mut *tx)
        .await?;
    sqlx::query("CREATE INDEX properties_by_key_num ON properties(key, value_num)")
        .execute(&mut *tx)
        .await?;
```

- [ ] **Step 4: Implement rows and batch** — add imports at the top of `index/mod.rs`:
```rust
use crate::note::properties::{format_datetime, format_number, frontmatter_tags};
use crate::note::PropertyValue;
```

Add the row type next to `LabelRow`:
```rust
struct PropertyRow {
    path_idx: usize,
    key: String,
    list_index: i64,
    value_type: &'static str,
    /// Lowercased canonical text — matching is case-insensitive.
    value_text: String,
    value_num: Option<f64>,
}

impl PropertyRow {
    /// The rows one property occupies: one for a scalar, one per item for a
    /// list (an empty list occupies none).
    fn rows(path_idx: usize, key: String, value: PropertyValue) -> Vec<Self> {
        let scalar = |value_type, text: String, num| {
            vec![Self {
                path_idx,
                key: key.clone(),
                list_index: 0,
                value_type,
                value_text: text.to_lowercase(),
                value_num: num,
            }]
        };
        match value {
            PropertyValue::Text(s) => scalar("text", s, None),
            PropertyValue::Number(n) => scalar("number", format_number(n), Some(n)),
            PropertyValue::Bool(b) => scalar("bool", b.to_string(), None),
            PropertyValue::Date(d) => scalar("date", crate::dates::format_iso_date(d), None),
            PropertyValue::DateTime(dt) => scalar("datetime", format_datetime(&dt), None),
            PropertyValue::List(items) => items
                .into_iter()
                .enumerate()
                .map(|(i, item)| Self {
                    path_idx,
                    key: key.clone(),
                    list_index: i as i64,
                    value_type: "list",
                    value_text: item.to_lowercase(),
                    value_num: None,
                })
                .collect(),
        }
    }
}

impl BulkInsertRow for PropertyRow {
    const HEADER: &'static str = "INSERT INTO properties \
        (path, key, list_index, value_type, value_text, value_num) VALUES ";
    const FOOTER: &'static str = " ON CONFLICT(path, key, list_index) DO NOTHING";
    const COLS: usize = 6;

    fn bind_to<'q>(
        &'q self,
        q: sqlx::query::Query<'q, Sqlite, sqlx::sqlite::SqliteArguments<'q>>,
        paths: &'q [String],
    ) -> sqlx::query::Query<'q, Sqlite, sqlx::sqlite::SqliteArguments<'q>> {
        q.bind(&paths[self.path_idx])
            .bind(&self.key)
            .bind(self.list_index)
            .bind(self.value_type)
            .bind(&self.value_text)
            .bind(self.value_num)
    }
}
```
(If the `scalar` closure trips the borrow checker because `key` is moved into the `List` arm, change `match value` arms to call a small `fn scalar_row(path_idx, key: &str, …)` helper instead — same rows.)

`NoteBatch`: add field `properties: Vec<PropertyRow>,` (init `Vec::new()` in `with_capacity`). Change `push` to take the parsed properties and emit property rows plus tag labels:
```rust
    fn push(
        &mut self,
        entry_data: &NoteEntryData,
        data: NoteContentData,
        chunks: Vec<ContentChunk>,
        links: Vec<crate::note::NoteLink>,
        properties: Vec<(String, PropertyValue)>,
    ) {
```
At the end of `push` (after the links loop):
```rust
        // Frontmatter `tags:` joins the inline hashtags in `labels`; the PK's
        // ON CONFLICT DO NOTHING dedupes a tag present in both forms.
        for name in frontmatter_tags(&properties) {
            self.labels.push(LabelRow { path_idx: idx, name });
        }
        for (key, value) in properties {
            self.properties.extend(PropertyRow::rows(idx, key, value));
        }
```
`flush`: add `bulk_delete_in(tx, "properties", &["path"], &self.paths).await?;` with the other deletes and `bulk_insert(tx, &self.properties, &self.paths).await?;` with the other inserts.

Callers of `push`:
- `save_note` (fn ~1521): `batch.push(entry_data, data.clone(), chunks, links, note_details.get_properties());`
- `upsert_notes_batched`: `let properties = NoteDetails::properties_of(text);` then `batch.push(entry_data, data, chunks, links, properties);`

- [ ] **Step 5: Implement lifecycle + `labels_of`**

`delete_notes` (free fn): add `bulk_delete_in(tx, "properties", &["path"], &path_strings).await?;`

`rename_note` (free fn), after the labels update:
```rust
    sqlx::query("UPDATE properties SET path = ? WHERE path = ?")
        .bind(to.to_string())
        .bind(from.to_string())
        .execute(&mut **tx)
        .await?;
```
`rename_directory` (free fn), after the labels prefix update, same SQL shape with `properties`:
```rust
    sqlx::query("UPDATE properties SET path = ? || SUBSTR(path, LENGTH(?) + 1) WHERE path LIKE (? || '%') ESCAPE '\\'")
        .bind(&to)
        .bind(&from)
        .bind(&from_escaped)
        .execute(&mut **tx)
        .await?;
```
(use the exact same bound variables the labels statement above it uses).

`delete_directory`, after the labels delete:
```rust
    sqlx::query("DELETE FROM properties WHERE path LIKE (? || '%') ESCAPE '\\'")
        .bind(&pattern)
        .execute(&mut **tx)
        .await?;
```

`NoteIndex` method, next to `notes_with_label`:
```rust
    /// The labels of one note — inline `#hashtags` and frontmatter `tags:`
    /// together — sorted and distinct.
    pub(crate) async fn labels_of(&self, path: &VaultPath) -> Result<Vec<String>, DBError> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT DISTINCT name FROM labels WHERE path = ? ORDER BY name")
                .bind(path.canonical().to_string())
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(n,)| n).collect())
    }
```

- [ ] **Step 6: Run tests**

Run: `cargo test -p kimun_core --lib index::` — Expected: all PASS, including pre-existing index tests.

- [ ] **Step 7: Checkpoint** — clippy clean; report green.

---

### Task 4: Query DSL — `prop:` / `%` filters and `or:prop:` sort (parsing)

**Files:**
- Modify: `core/src/index/search_terms.rs`
- Modify: `core/src/lib.rs:60-64` (re-exports)
- Modify: `tui/src/components/query_panel.rs:~433` (compile fix)

**Interfaces:**
- Produces (in `kimun_core::` via re-export):
  - `pub enum PropertyOp { Eq, Ne, Lt, Le, Gt, Ge }` with `pub fn sql(self) -> &'static str`
  - `pub struct PropertyFilter { pub key: String, pub op: PropertyOp, pub value: String }` (key and value lowercased) with `pub fn parse(term: &str) -> Option<Self>`
  - `SearchTerms.properties: Vec<PropertyFilter>`, `SearchTerms.excluded_properties: Vec<PropertyFilter>`
  - `OrderBy::Property { key: String, asc: bool }`

- [ ] **Step 1: Write the failing tests** — in the `mod tests` at the bottom of `search_terms.rs` (the one with `use super::SearchTerms;`), add `use super::{OrderBy, PropertyFilter, PropertyOp};` and:

```rust
    fn pf(key: &str, op: PropertyOp, value: &str) -> PropertyFilter {
        PropertyFilter { key: key.into(), op, value: value.into() }
    }

    #[test]
    fn property_filter_operators() {
        for (term, op, value) in [
            ("k=v", PropertyOp::Eq, "v"),
            ("k!=v", PropertyOp::Ne, "v"),
            ("k<5", PropertyOp::Lt, "5"),
            ("k<=5", PropertyOp::Le, "5"),
            ("k>2024-01-01", PropertyOp::Gt, "2024-01-01"),
            ("k>=5", PropertyOp::Ge, "5"),
        ] {
            assert_eq!(PropertyFilter::parse(term), Some(pf("k", op, value)), "{term}");
        }
    }

    #[test]
    fn property_filter_normalizes_and_rejects() {
        assert_eq!(PropertyFilter::parse("Status=Done"), Some(pf("status", PropertyOp::Eq, "done")));
        assert_eq!(PropertyFilter::parse("due date=x y"), Some(pf("due date", PropertyOp::Eq, "x y")));
        assert_eq!(PropertyFilter::parse("k=\"v\""), Some(pf("k", PropertyOp::Eq, "v")));
        assert_eq!(PropertyFilter::parse("k"), None);
        assert_eq!(PropertyFilter::parse("=v"), None);
        assert_eq!(PropertyFilter::parse("k="), None);
        assert_eq!(PropertyFilter::parse("k!v"), None);
    }

    #[test]
    fn prop_prefixes_long_short_and_excluded() {
        let st = SearchTerms::from_query_string("prop:status=done %priority>2 -prop:a=b -%c!=d meeting");
        assert_eq!(st.properties, vec![
            pf("status", PropertyOp::Eq, "done"),
            pf("priority", PropertyOp::Gt, "2"),
        ]);
        assert_eq!(st.excluded_properties, vec![
            pf("a", PropertyOp::Eq, "b"),
            pf("c", PropertyOp::Ne, "d"),
        ]);
        assert_eq!(st.terms, vec!["meeting"]);
    }

    // Review focus 4: whole-term quoting carries spaces.
    #[test]
    fn quoted_property_term_keeps_spaces() {
        let st = SearchTerms::from_query_string("prop:\"status=in progress\" %'due date<2025-01-01'");
        assert_eq!(st.properties, vec![
            pf("status", PropertyOp::Eq, "in progress"),
            pf("due date", PropertyOp::Lt, "2025-01-01"),
        ]);
        assert!(st.terms.is_empty());
    }

    #[test]
    fn malformed_property_terms_are_dropped() {
        let st = SearchTerms::from_query_string("prop:nokey %=x");
        assert!(st.properties.is_empty());
        assert!(st.terms.is_empty());
    }

    #[test]
    fn order_by_property() {
        let st = SearchTerms::from_query_string("or:prop:Due -or:%priority ^title");
        assert!(matches!(&st.order_by[0], OrderBy::Property { key, asc: true } if key == "due"));
        assert!(matches!(&st.order_by[1], OrderBy::Property { key, asc: false } if key == "priority"));
        assert!(matches!(st.order_by[2], OrderBy::Title { asc: true }));
    }
```

And in the lexer tests module (the one containing `lexer_agrees_with_parser_on_values`):
```rust
    #[test]
    fn lexes_property_prefixes() {
        assert_eq!(
            classes("prop:status=done -%n>2"),
            vec![
                (C::FieldKey, "prop:".into()),
                (C::Term, "status=done".into()),
                (C::Negation, "-".into()),
                (C::FieldKey, "%".into()),
                (C::Term, "n>2".into()),
            ]
        );
    }
```
(match the `classes`/`C` helper names used by the neighbouring lexer tests).

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun_core --lib search_terms` — Expected: compile errors.

- [ ] **Step 3: Implement** in `search_terms.rs`:

`ElementType`: add `Property, ExcludedProperty,`.

`prefix_table` → 14 entries (excluded first, as the comment requires):
```rust
fn prefix_table() -> [PrefixEntry; 14] {
    [
        ("-name:", "-=", || ElementType::ExcludedAt),
        ("-lk:", "-<", || ElementType::ExcludedLinks),
        ("-fwd:", "->", || ElementType::ExcludedForwardLinks),
        ("-in:", "-@", || ElementType::ExcludedIn),
        ("-pt:", "-/", || ElementType::ExcludedPath),
        ("-lb:", "-#", || ElementType::ExcludedLabel),
        ("-prop:", "-%", || ElementType::ExcludedProperty),
        ("name:", "=", || ElementType::At),
        ("lk:", "<", || ElementType::Links),
        ("fwd:", ">", || ElementType::ForwardLinks),
        ("in:", "@", || ElementType::In),
        ("pt:", "/", || ElementType::Path),
        ("lb:", "#", || ElementType::Label),
        ("prop:", "%", || ElementType::Property),
    ]
}
```

New types (place after `OrderField`):
```rust
/// Comparison operator of a `prop:` filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyOp {
    /// `=` — equal; on a list, "contains this item".
    Eq,
    /// `!=` — has the property but no value equal to this one.
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
}

impl PropertyOp {
    /// The SQL comparison operator.
    pub fn sql(self) -> &'static str {
        match self {
            PropertyOp::Eq => "=",
            PropertyOp::Ne => "!=",
            PropertyOp::Lt => "<",
            PropertyOp::Le => "<=",
            PropertyOp::Gt => ">",
            PropertyOp::Ge => ">=",
        }
    }
}

/// One `prop:key<op>value` / `%key<op>value` filter. Key and value are
/// lowercased: property matching is case-insensitive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyFilter {
    /// The property key.
    pub key: String,
    /// The comparison.
    pub op: PropertyOp,
    /// The value compared against, without surrounding quotes.
    pub value: String,
}

impl PropertyFilter {
    /// Parses `key<op>value`. The key runs up to the first `= ! < >`; `None`
    /// when the key or value is empty or the operator is malformed.
    pub fn parse(term: &str) -> Option<Self> {
        let at = term.find(['=', '!', '<', '>'])?;
        let key = term[..at].trim().to_lowercase();
        let rest = &term[at..];
        let (op, len) = [
            ("!=", PropertyOp::Ne),
            ("<=", PropertyOp::Le),
            (">=", PropertyOp::Ge),
            ("=", PropertyOp::Eq),
            ("<", PropertyOp::Lt),
            (">", PropertyOp::Gt),
        ]
        .into_iter()
        .find_map(|(s, op)| rest.starts_with(s).then_some((op, s.len())))?;
        let raw = rest[len..].trim();
        let value = ['"', '\'']
            .into_iter()
            .find_map(|q| raw.strip_prefix(q).and_then(|r| r.strip_suffix(q)))
            .unwrap_or(raw)
            .to_lowercase();
        (!key.is_empty() && !value.is_empty()).then_some(Self { key, op, value })
    }
}
```

`OrderBy`: add variant
```rust
    /// Sort by a frontmatter property (`or:prop:key` / `or:%key`). Notes
    /// without it sort last in either direction.
    Property {
        /// Lowercased property key.
        key: String,
        /// `true` to sort ascending, `false` to sort descending.
        asc: bool,
    },
```
and in `OrderBy::from_term`, before the `match`:
```rust
        if let Some(key) = term.strip_prefix("prop:").or_else(|| term.strip_prefix('%')) {
            let key = key.trim().to_lowercase();
            return (!key.is_empty()).then_some(OrderBy::Property { key, asc });
        }
```

`SearchTerms`: add fields with docs
```rust
    /// `prop:` / `%` filters (`key<op>value`).
    pub properties: Vec<PropertyFilter>,
    /// Negated `prop:` / `%` filters (`-prop:`, `-%`).
    pub excluded_properties: Vec<PropertyFilter>,
```
In `from_query_string`: `let mut properties = vec![]; let mut excluded_properties = vec![];`, match arms
```rust
                ElementType::Property => properties.extend(PropertyFilter::parse(&qp.term)),
                ElementType::ExcludedProperty => {
                    excluded_properties.extend(PropertyFilter::parse(&qp.term))
                }
```
and add both to the `Self { … }` literal. Update the `SearchTerms` doc list of prefixes with a `prop:` / `%` bullet, and `QueryTokenClass::FieldKey`'s doc to mention `%` / `prop:`.

`core/src/lib.rs` re-export: add `PropertyFilter, PropertyOp` to the `pub use index::search_terms::{…}` list.

`tui/src/components/query_panel.rs` `current_order`: replace the `None =>` arm with
```rust
            Some(OrderBy::Property { .. }) | None => (SortField::Name, SortOrder::Ascending),
```

- [ ] **Step 4: Run tests**

Run: `cargo test -p kimun_core --lib search_terms` then `cargo build --workspace` — Expected: PASS / builds.

- [ ] **Step 5: Checkpoint** — clippy clean (workspace); report green.

---

### Task 5: Query SQL and property sort

**Files:**
- Modify: `core/src/index/mod.rs` (`add_membership_query` ~1145; links/labels callers; `build_search_sql_query_inner` ~977; `NoteIndex::search` ~440)
- Test: `core/src/index/tests.rs`

**Interfaces:**
- Consumes: `SearchTerms.properties`/`excluded_properties`, `PropertyFilter`, `PropertyOp`, `OrderBy::Property` (Task 4); `properties` table (Task 3).
- Produces: `search()` honours `prop:` filters and property sort.

- [ ] **Step 1: Write the failing tests** — append to `core/src/index/tests.rs`:

```rust
async fn prop_fixture() -> (tempfile::TempDir, NoteIndex) {
    let (tmp, db) = open_temp().await;
    db.apply(added(vec![
        note("/a.md", "+++\nstatus = \"Done\"\npriority = 1\ndue = 2024-01-10\ndone = true\ntags = [\"x\", \"y\"]\nlabel = \"in progress\"\n+++\n"),
        note("/b.md", "---\nstatus: open\npriority: 3\ndue: 2024-03-01\ndone: false\ntags: [y]\n---\n"),
        note("/c.md", "+++\npriority = 2.5\nversion = \"10\"\n+++\n"),
        note("/d.md", "no properties"),
    ]))
    .await
    .unwrap();
    (tmp, db)
}

#[tokio::test]
async fn prop_equality_per_type() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(paths(&db.search("prop:status=done").await.unwrap()), vec!["/a.md"]);
    assert_eq!(paths(&db.search("%status=DONE").await.unwrap()), vec!["/a.md"]);
    assert_eq!(paths(&db.search("%priority=3").await.unwrap()), vec!["/b.md"]);
    assert_eq!(paths(&db.search("%priority=2.5").await.unwrap()), vec!["/c.md"]);
    assert_eq!(paths(&db.search("%due=2024-03-01").await.unwrap()), vec!["/b.md"]);
    assert_eq!(paths(&db.search("%done=true").await.unwrap()), vec!["/a.md"]);
    assert_eq!(paths(&db.search("%version=10").await.unwrap()), vec!["/c.md"], "numeric-looking query still matches text");
    assert!(db.search("%missing=x").await.unwrap().is_empty());
}

#[tokio::test]
async fn prop_ordering_numeric_and_date() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(paths(&db.search("%priority>1").await.unwrap()), vec!["/b.md", "/c.md"]);
    assert_eq!(paths(&db.search("%priority>=2.5").await.unwrap()), vec!["/b.md", "/c.md"]);
    assert_eq!(paths(&db.search("%priority<2").await.unwrap()), vec!["/a.md"]);
    assert_eq!(paths(&db.search("%priority<=1").await.unwrap()), vec!["/a.md"]);
    assert_eq!(paths(&db.search("%due<2024-02-01").await.unwrap()), vec!["/a.md"]);
    assert_eq!(paths(&db.search("%due>=2024-01-10").await.unwrap()), vec!["/a.md", "/b.md"]);
}

#[tokio::test]
async fn prop_type_mismatch_is_no_match() {
    let (_tmp, db) = prop_fixture().await;
    assert!(db.search("%due>5").await.unwrap().is_empty(), "number vs date");
    assert!(db.search("%tags>a").await.unwrap().is_empty(), "ordering on a list");
    assert!(db.search("%done>a").await.unwrap().is_empty(), "ordering on a bool");
}

#[tokio::test]
async fn prop_list_contains_and_not_contains() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(paths(&db.search("%tags=x").await.unwrap()), vec!["/a.md"]);
    assert_eq!(paths(&db.search("%tags=y").await.unwrap()), vec!["/a.md", "/b.md"]);
    assert_eq!(paths(&db.search("%tags!=x").await.unwrap()), vec!["/b.md"], "has tags, none equal x");
    assert_eq!(paths(&db.search("%status!=done").await.unwrap()), vec!["/b.md"]);
}

#[tokio::test]
async fn prop_exclusion() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(paths(&db.search("-prop:status=done").await.unwrap()), vec!["/b.md", "/c.md", "/d.md"]);
    assert_eq!(paths(&db.search("-%tags=y").await.unwrap()), vec!["/c.md", "/d.md"]);
    assert_eq!(paths(&db.search("%priority>0 -%status=open").await.unwrap()), vec!["/a.md", "/c.md"]);
}

// Review focus 4: value with spaces through the whole pipeline.
#[tokio::test]
async fn prop_quoted_value_with_spaces() {
    let (_tmp, db) = prop_fixture().await;
    assert_eq!(paths(&db.search("prop:\"label=in progress\"").await.unwrap()), vec!["/a.md"]);
}

#[tokio::test]
async fn sort_by_property() {
    let (_tmp, db) = prop_fixture().await;
    let order = |rows: Vec<(NoteEntryData, NoteContentData)>| {
        rows.into_iter().map(|(e, _)| e.path.to_string()).collect::<Vec<_>>()
    };
    // `-#zzz` matches every note (exclusion of an unused label).
    assert_eq!(
        order(db.search("-#zzz or:prop:priority").await.unwrap()),
        vec!["/a.md", "/c.md", "/b.md", "/d.md"]
    );
    assert_eq!(
        order(db.search("-#zzz -or:%priority").await.unwrap()),
        vec!["/b.md", "/c.md", "/a.md", "/d.md"],
        "missing values stay last when descending"
    );
    assert_eq!(
        order(db.search("-#zzz or:%due").await.unwrap())[..2],
        ["/a.md".to_string(), "/b.md".to_string()]
    );
}
```
(`paths()` returns sorted paths, so equality asserts don't depend on SQL row order. `NoteContentData` may need importing at the top of the test file: `use crate::note::NoteContentData;` if not already in scope via `use super::*`.)

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun_core --lib index::tests::prop_ index::tests::sort_by_property`
Expected: FAIL — filters ignored (results include every note / empty query).

- [ ] **Step 3: Make `add_membership_query` generic** so it can carry `PropertyFilter`s:

```rust
fn add_membership_query<T, F>(
    positives: &[T],
    excludeds: &[T],
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
    mk_subquery: F,
) where
    F: Fn(&T, &mut usize, &mut Vec<String>) -> Option<String>,
```
(body unchanged). Update its doc comment's first line to "Fan-out shared by membership-style operators (labels, links, properties)". Callers that pass a fn item taking `&str` (`link_subquery`, `forward_link_subquery`) now need wrapping:
```rust
        |t: &String, v: &mut usize, p: &mut Vec<String>| link_subquery(t, v, p),
```
(and the same for `forward_link_subquery`). The labels closure compiles unchanged.

- [ ] **Step 4: Add the property filter branch**

```rust
fn add_properties_query(
    s: &SearchTerms,
    var_num: &mut usize,
    params: &mut Vec<String>,
    queries: &mut Vec<String>,
) {
    add_membership_query(
        &s.properties,
        &s.excluded_properties,
        var_num,
        params,
        queries,
        |f, var_num, params| Some(property_subquery(f, var_num, params)),
    );
}

/// `SELECT path FROM properties …` for one `prop:` filter. A query value that
/// parses as a finite number compares numerically against `number` rows (and,
/// for `=`/`!=`, also textually against non-number rows, so `version=10`
/// still finds the text "10"); any other value compares `value_text`
/// lexicographically, which orders ISO dates correctly. Ordering operators
/// never match lists or bools; a type mismatch is simply no match. `!=` means
/// "has the key, and no value equal to this" (so on a list: does not contain).
fn property_subquery(f: &PropertyFilter, var_num: &mut usize, params: &mut Vec<String>) -> String {
    let k = *var_num;
    params.push(f.key.clone());
    *var_num += 1;
    let v = *var_num;
    params.push(f.value.clone());
    *var_num += 1;

    let numeric = f.value.parse::<f64>().is_ok_and(f64::is_finite);
    let eq = if numeric {
        format!(
            "((value_type = 'number' AND value_num = CAST(?{v} AS REAL)) \
             OR (value_type <> 'number' AND value_text = ?{v}))"
        )
    } else {
        format!("(value_type <> 'number' AND value_text = ?{v})")
    };
    match f.op {
        PropertyOp::Eq => format!("SELECT path FROM properties WHERE key = ?{k} AND {eq}"),
        PropertyOp::Ne => format!(
            "SELECT path FROM properties WHERE key = ?{k} \
             EXCEPT SELECT path FROM properties WHERE key = ?{k} AND {eq}"
        ),
        op if numeric => format!(
            "SELECT path FROM properties WHERE key = ?{k} \
             AND value_type = 'number' AND value_num {} CAST(?{v} AS REAL)",
            op.sql()
        ),
        op => format!(
            "SELECT path FROM properties WHERE key = ?{k} \
             AND value_type IN ('text', 'date', 'datetime') AND value_text {} ?{v}",
            op.sql()
        ),
    }
}
```
Import `PropertyFilter, PropertyOp` alongside `OrderBy, SearchTerms` in `use search_terms::{…}`. Call `add_properties_query(search_terms, &mut var_num, &mut params, &mut queries);` in `build_search_sql_query_inner` after `add_forward_links_query`.

- [ ] **Step 5: Add property sort** — free items near `search`:

```rust
/// A note's sort value for `or:prop:` — numbers sort before text.
#[derive(Debug, Clone, PartialEq)]
enum PropertySortKey {
    Number(f64),
    Text(String),
}

/// Each note's first value (`list_index = 0`) of `key`, by canonical path.
async fn property_sort_keys(
    pool: &SqlitePool,
    key: &str,
) -> Result<HashMap<String, PropertySortKey>, DBError> {
    let rows: Vec<(String, String, String, Option<f64>)> = sqlx::query_as(
        "SELECT path, value_type, value_text, value_num FROM properties \
         WHERE key = ? AND list_index = 0",
    )
    .bind(key)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(path, ty, text, num)| {
            let k = match (ty.as_str(), num) {
                ("number", Some(n)) => PropertySortKey::Number(n),
                _ => PropertySortKey::Text(text),
            };
            (path, k)
        })
        .collect())
}

/// Missing values sort last in both directions; direction applies otherwise.
fn cmp_property_sort_keys(
    a: Option<&PropertySortKey>,
    b: Option<&PropertySortKey>,
    asc: bool,
) -> std::cmp::Ordering {
    use std::cmp::Ordering::{Equal, Greater, Less};
    use PropertySortKey::{Number, Text};
    let ord = match (a, b) {
        (None, None) => return Equal,
        (None, Some(_)) => return Greater,
        (Some(_), None) => return Less,
        (Some(Number(x)), Some(Number(y))) => x.total_cmp(y),
        (Some(Text(x)), Some(Text(y))) => x.cmp(y),
        (Some(Number(_)), Some(Text(_))) => Less,
        (Some(Text(_)), Some(Number(_))) => Greater,
    };
    if asc {
        ord
    } else {
        ord.reverse()
    }
}
```

In `NoteIndex::search`, before `if !order_by.is_empty() {`:
```rust
        let mut prop_sort: HashMap<String, HashMap<String, PropertySortKey>> = HashMap::new();
        for ob in &order_by {
            if let OrderBy::Property { key, .. } = ob {
                if !prop_sort.contains_key(key) {
                    prop_sort.insert(key.clone(), property_sort_keys(&self.pool, key).await?);
                }
            }
        }
```
and a new arm in the sort `match ob`:
```rust
                        OrderBy::Property { key, asc } => {
                            let values = &prop_sort[key];
                            cmp_property_sort_keys(
                                values.get(&a_entry.path.to_string()),
                                values.get(&b_entry.path.to_string()),
                                *asc,
                            )
                        }
```

- [ ] **Step 6: Run tests**

Run: `cargo test -p kimun_core --lib index::` — Expected: all PASS (old label/link tests too, proving the generic refactor is behavior-neutral).

- [ ] **Step 7: Checkpoint** — clippy clean; report green.

---

### Task 6: Errors and public `NoteVault` API

**Files:**
- Modify: `core/src/error.rs`
- Modify: `core/src/lib.rs` (new methods after `replace_in_note` ~1240; new test module at end of file)

**Interfaces:**
- Consumes: `properties::{normalize_key, NoteProperties, FrontmatterError}`, `NoteDetails::properties_of`, `NoteIndex::labels_of`, `lock_note`, `save_note_unlocked`, `get_note_text`.
- Produces (public):
  - `FSError::InvalidFrontmatter { path: VaultPath, message: String }`
  - `VaultError::InvalidProperty { key: String, message: String }`
  - `NoteVault::get_tags(&self, &VaultPath) -> Result<Vec<String>, VaultError>`
  - `NoteVault::get_properties(&self, &VaultPath) -> Result<Vec<(String, PropertyValue)>, VaultError>`
  - `NoteVault::get_property(&self, &VaultPath, &str) -> Result<Option<PropertyValue>, VaultError>`
  - `NoteVault::set_property(&self, &VaultPath, &str, PropertyValue, FrontmatterFormat) -> Result<(), VaultError>`
  - `NoteVault::remove_property(&self, &VaultPath, &str) -> Result<bool, VaultError>`

- [ ] **Step 1: Write the failing tests**

In `core/src/error.rs` tests, add:
```rust
    #[test]
    fn property_errors_have_user_messages() {
        assert_eq!(
            VaultError::FSError(FSError::InvalidFrontmatter {
                path: VaultPath::note_path_from("a"),
                message: "boom".into(),
            })
            .user_message()
            .as_deref(),
            Some("Could not parse existing frontmatter in 'a.md': boom")
        );
        assert_eq!(
            VaultError::InvalidProperty { key: "".into(), message: "key is empty".into() }
                .user_message()
                .as_deref(),
            Some("Invalid property '': key is empty")
        );
    }
```

At the end of `core/src/lib.rs` add:
```rust
#[cfg(test)]
mod property_api_tests {
    use super::*;
    use crate::nfs::VaultPath;
    use crate::note::{FrontmatterFormat, PropertyValue};

    async fn new_vault() -> (tempfile::TempDir, NoteVault) {
        let tmp = tempfile::TempDir::new().unwrap();
        let cfg = VaultConfig::new(crate::system::sys(tmp.path()));
        let vault = NoteVault::new(cfg).await.unwrap();
        vault.validate_and_init().await.unwrap();
        (tmp, vault)
    }

    fn p(s: &str) -> VaultPath {
        VaultPath::note_path_from(s)
    }

    fn text(s: &str) -> PropertyValue {
        PropertyValue::Text(s.into())
    }

    #[tokio::test]
    async fn set_then_get_round_trips_and_creates_toml_by_default() {
        let (_tmp, vault) = new_vault().await;
        vault.create_note(&p("/n.md"), "# T\nbody").await.unwrap();
        vault.set_property(&p("/n.md"), "Status", text("Done"), FrontmatterFormat::default()).await.unwrap();
        vault.set_property(&p("/n.md"), "n", PropertyValue::Number(2.0), FrontmatterFormat::Yaml).await.unwrap();

        let raw = vault.get_note_text(&p("/n.md")).await.unwrap();
        assert!(raw.starts_with("+++\nstatus = \"Done\"\nn = 2\n+++\n# T"), "{raw}");
        assert_eq!(
            vault.get_properties(&p("/n.md")).await.unwrap(),
            vec![("status".to_string(), text("Done")), ("n".to_string(), PropertyValue::Number(2.0))]
        );
        assert_eq!(vault.get_property(&p("/n.md"), "STATUS").await.unwrap(), Some(text("Done")));
        assert_eq!(vault.get_property(&p("/n.md"), "nope").await.unwrap(), None);
        // The index saw the write.
        let hits = vault.search_notes("prop:status=done").await.unwrap();
        assert_eq!(hits.len(), 1);
    }

    #[tokio::test]
    async fn set_creates_yaml_block_on_request() {
        let (_tmp, vault) = new_vault().await;
        vault.create_note(&p("/n.md"), "body").await.unwrap();
        vault.set_property(&p("/n.md"), "a", text("x"), FrontmatterFormat::Yaml).await.unwrap();
        assert_eq!(vault.get_note_text(&p("/n.md")).await.unwrap(), "---\na: x\n---\nbody");
    }

    #[tokio::test]
    async fn existing_block_format_is_preserved() {
        let (_tmp, vault) = new_vault().await;
        vault.create_note(&p("/y.md"), "---\na: 1\n---\nbody").await.unwrap();
        vault.set_property(&p("/y.md"), "b", text("x"), FrontmatterFormat::Toml).await.unwrap();
        assert_eq!(vault.get_note_text(&p("/y.md")).await.unwrap(), "---\na: 1\nb: x\n---\nbody");

        vault.create_note(&p("/t.md"), "+++\na = 1\n+++\nbody").await.unwrap();
        vault.set_property(&p("/t.md"), "b", text("x"), FrontmatterFormat::Yaml).await.unwrap();
        assert_eq!(vault.get_note_text(&p("/t.md")).await.unwrap(), "+++\na = 1\nb = \"x\"\n+++\nbody");
    }

    #[tokio::test]
    async fn remove_property_only_touches_its_key() {
        let (_tmp, vault) = new_vault().await;
        vault.create_note(&p("/n.md"), "+++\na = 1\nb = 2\n+++\nbody").await.unwrap();
        assert!(vault.remove_property(&p("/n.md"), "A").await.unwrap());
        assert!(!vault.remove_property(&p("/n.md"), "a").await.unwrap());
        assert_eq!(
            vault.get_properties(&p("/n.md")).await.unwrap(),
            vec![("b".to_string(), PropertyValue::Number(2.0))]
        );
        assert!(vault.search_notes("prop:a=1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn unparseable_frontmatter_is_refused_on_write() {
        let (_tmp, vault) = new_vault().await;
        let original = "+++\nnot = = toml\n+++\nbody";
        vault.create_note(&p("/n.md"), original).await.unwrap();
        let err = vault.set_property(&p("/n.md"), "a", text("x"), FrontmatterFormat::Toml).await.unwrap_err();
        assert!(matches!(err, VaultError::FSError(FSError::InvalidFrontmatter { .. })), "{err:?}");
        let err = vault.remove_property(&p("/n.md"), "not").await.unwrap_err();
        assert!(matches!(err, VaultError::FSError(FSError::InvalidFrontmatter { .. })));
        assert_eq!(vault.get_note_text(&p("/n.md")).await.unwrap(), original, "file untouched");
        // Reads stay lenient.
        assert!(vault.get_properties(&p("/n.md")).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn invalid_key_and_value_are_rejected() {
        let (_tmp, vault) = new_vault().await;
        vault.create_note(&p("/n.md"), "body").await.unwrap();
        let err = vault.set_property(&p("/n.md"), "  ", text("x"), FrontmatterFormat::Toml).await.unwrap_err();
        assert!(matches!(err, VaultError::InvalidProperty { .. }));
        let err = vault
            .set_property(&p("/n.md"), "n", PropertyValue::Number(f64::NAN), FrontmatterFormat::Toml)
            .await
            .unwrap_err();
        assert!(matches!(err, VaultError::InvalidProperty { .. }));
    }

    #[tokio::test]
    async fn missing_note_is_not_found() {
        let (_tmp, vault) = new_vault().await;
        assert!(vault.get_properties(&p("/nope.md")).await.unwrap_err().is_not_found());
        assert!(vault.get_property(&p("/nope.md"), "a").await.unwrap_err().is_not_found());
        assert!(vault
            .set_property(&p("/nope.md"), "a", text("x"), FrontmatterFormat::Toml)
            .await
            .unwrap_err()
            .is_not_found());
    }

    #[tokio::test]
    async fn get_tags_unions_inline_and_frontmatter() {
        let (_tmp, vault) = new_vault().await;
        vault
            .create_note(&p("/n.md"), "---\ntags: [Fm, shared]\n---\nbody #shared #inline")
            .await
            .unwrap();
        assert_eq!(vault.get_tags(&p("/n.md")).await.unwrap(), vec!["fm", "inline", "shared"]);
    }

    // Review focus 3: CRLF note keeps CRLF and its single block.
    #[tokio::test]
    async fn crlf_note_keeps_endings_and_block() {
        let (tmp, vault) = new_vault().await;
        // Authored on Windows, outside the vault (same seeding as `crlf_index_tests`).
        tokio::fs::write(tmp.path().join("n.md"), "---\r\na: 1\r\n---\r\nbody\r\n")
            .await
            .unwrap();
        vault.set_property(&p("/n.md"), "b", text("x"), FrontmatterFormat::Toml).await.unwrap();
        assert_eq!(
            vault.get_note_text(&p("/n.md")).await.unwrap(),
            "---\r\na: 1\r\nb: x\r\n---\r\nbody\r\n"
        );
    }

    #[tokio::test]
    async fn concurrent_sets_on_one_note_both_land() {
        let (_tmp, vault) = new_vault().await;
        let vault = std::sync::Arc::new(vault);
        vault.create_note(&p("/n.md"), "body").await.unwrap();
        let tasks: Vec<_> = (0..8)
            .map(|i| {
                let v = vault.clone();
                tokio::spawn(async move {
                    v.set_property(&p("/n.md"), &format!("k{i}"), PropertyValue::Number(i as f64), FrontmatterFormat::Toml)
                        .await
                })
            })
            .collect();
        for t in tasks {
            t.await.unwrap().unwrap();
        }
        assert_eq!(vault.get_properties(&p("/n.md")).await.unwrap().len(), 8);
    }

    #[tokio::test]
    async fn full_reindex_populates_properties() {
        let (_tmp, vault) = new_vault().await;
        vault.create_note(&p("/n.md"), "+++\nstatus = \"open\"\n+++\n").await.unwrap();
        vault.recreate_index().await.unwrap();
        assert_eq!(vault.search_notes("%status=open").await.unwrap().len(), 1);
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p kimun_core --lib property_api_tests error::tests` — Expected: compile errors.

- [ ] **Step 3: Implement errors** — `core/src/error.rs`:

`FSError` (after `InvalidPath`):
```rust
    /// A note's existing frontmatter block does not parse, so a property write
    /// refused to touch it rather than guess.
    #[error("Invalid frontmatter in {path}: {message}")]
    InvalidFrontmatter {
        /// The note whose frontmatter failed to parse.
        path: VaultPath,
        /// The parser's explanation.
        message: String,
    },
```
`VaultError` (after `InvalidRegex`):
```rust
    /// A property write was given an unusable key (empty, multi-line) or value
    /// (a non-finite number).
    #[error("Invalid property '{key}': {message}")]
    InvalidProperty {
        /// The key as supplied.
        key: String,
        /// Why it was rejected.
        message: String,
    },
```
`user_message` arms:
```rust
            VaultError::FSError(FSError::InvalidFrontmatter { path, message }) => Some(format!(
                "Could not parse existing frontmatter in '{path}': {message}"
            )),
```
and add `| VaultError::InvalidProperty { .. }` to the `ReplaceTextNotFound | … | InvalidRegex` group (its Display is the user message).

- [ ] **Step 4: Implement the API** — `core/src/lib.rs`, after `preview_replace`:

```rust
    /// The note's labels: inline `#hashtags` and frontmatter `tags:` together,
    /// lowercased, sorted, distinct. Index-backed.
    pub async fn get_tags(&self, path: &VaultPath) -> Result<Vec<String>, VaultError> {
        Ok(self.index.labels_of(path).await?)
    }

    /// The note's frontmatter properties in file order, keys lowercased. Read
    /// from the note itself; a malformed block yields none. Missing-file
    /// behaviour matches [`Self::get_note_text`].
    pub async fn get_properties(
        &self,
        path: &VaultPath,
    ) -> Result<Vec<(String, PropertyValue)>, VaultError> {
        let text = self.get_note_text(path).await?;
        Ok(NoteDetails::properties_of(text))
    }

    /// One frontmatter property, `key` matched case-insensitively.
    pub async fn get_property(
        &self,
        path: &VaultPath,
        key: &str,
    ) -> Result<Option<PropertyValue>, VaultError> {
        let key = key.trim().to_lowercase();
        Ok(self
            .get_properties(path)
            .await?
            .into_iter()
            .find_map(|(k, v)| (k == key).then_some(v)))
    }

    /// Sets a frontmatter property, keeping the existing block's format,
    /// comments and key order. A note with no block gets one in
    /// `new_block_format`. Fails with [`FSError::InvalidFrontmatter`] (file
    /// untouched) when the existing block doesn't parse. Serialized per note.
    pub async fn set_property(
        &self,
        path: &VaultPath,
        key: &str,
        value: PropertyValue,
        new_block_format: FrontmatterFormat,
    ) -> Result<(), VaultError> {
        let norm = Self::property_key(key)?;
        if matches!(value, PropertyValue::Number(n) if !n.is_finite()) {
            return Err(VaultError::InvalidProperty {
                key: key.to_string(),
                message: "number must be finite".to_string(),
            });
        }
        let _guard = self.lock_note(path).await;
        let text = Self::lf(self.get_note_text(path).await?);
        let updated = properties::NoteProperties::new(&text, new_block_format)
            .set(&norm, &value)
            .map_err(|e| Self::frontmatter_error(path, e))?;
        if updated != text {
            self.save_note_unlocked(path, updated).await?;
        }
        Ok(())
    }

    /// Removes a frontmatter property (every case variant of `key`). Returns
    /// whether anything was removed. Same locking and refusal rules as
    /// [`Self::set_property`].
    pub async fn remove_property(&self, path: &VaultPath, key: &str) -> Result<bool, VaultError> {
        let norm = Self::property_key(key)?;
        let _guard = self.lock_note(path).await;
        let text = Self::lf(self.get_note_text(path).await?);
        match properties::NoteProperties::new(&text, FrontmatterFormat::default())
            .remove(&norm)
            .map_err(|e| Self::frontmatter_error(path, e))?
        {
            Some(updated) => {
                self.save_note_unlocked(path, updated).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    fn property_key(key: &str) -> Result<String, VaultError> {
        properties::normalize_key(key).ok_or_else(|| VaultError::InvalidProperty {
            key: key.to_string(),
            message: "key must be non-empty and on one line".to_string(),
        })
    }

    fn frontmatter_error(path: &VaultPath, e: properties::FrontmatterError) -> VaultError {
        VaultError::FSError(FSError::InvalidFrontmatter {
            path: path.clone(),
            message: e.0,
        })
    }

    /// Property edits work on LF text; `save_note_unlocked` restores the
    /// file's own line endings on write.
    fn lf(text: String) -> String {
        if text.contains('\r') {
            text.replace("\r\n", "\n")
        } else {
            text
        }
    }
```
Add imports at the top of `lib.rs` as needed: `use note::properties;` and `use note::{FrontmatterFormat, PropertyValue};` (check which of `FSError`/`NoteDetails` are already imported).

- [ ] **Step 5: Run tests**

Run: `cargo test -p kimun_core --lib` — Expected: all PASS.

- [ ] **Step 6: Checkpoint** — clippy clean; report green.

---

### Task 7: User docs, glossary, ADR, full gate run

**Files:**
- Modify: `docs/content/using-kimun/search.md` (Labels section ~117–141; new section before "## Excluding things"; sort docs wherever `or:` is documented)
- Modify: `docs/content/using-kimun/cli.md:127`
- Modify: `CONTEXT.md` (Language section)
- Create: `design/adr/0048-frontmatter-properties.md`

- [ ] **Step 1: search.md — labels rule.** In "Label rules", replace the frontmatter clause of the "Not indexed as labels" bullet and add a bullet:

```markdown
- **Not indexed as labels:** hashtags inside inline code or fenced code blocks, HTML, Markdown link spans `[text](url#fragment)`, or wikilinks `[[#section]]`. A `#word` written inside frontmatter is not a label either.
- **Frontmatter tags count too:** a `tags` property (`tags = ["a", "b"]` in TOML, `tags: [a, b]` or a `- a` list in YAML) adds its items as labels, so `#a` finds the note. A plain string (`tags: big project`) is one label. Frontmatter tags may contain characters inline hashtags can't (spaces, dashes); quote them in queries: `#"big project"`.
```

- [ ] **Step 2: search.md — new section** before `## Excluding things`:

````markdown
## Properties

Notes can carry typed properties in a frontmatter block at the very top — TOML between `+++` lines (Kimün's default) or YAML between `---` lines (what Obsidian writes):

```toml
+++
status = "in progress"
priority = 2
due = 2024-03-01
tags = ["work", "q1"]
+++
```

Query them with `prop:` or its short form `%`:

```
prop:status=done      → status equals "done" (case-insensitive)
%priority>=2          → numeric comparison
%due<2024-04-01       → dates compare chronologically
%tags=work            → a list property contains "work"
%tags!=work           → has tags, but not "work"
-%status=done         → excludes notes whose status is "done" (including notes with no status)
prop:"status=in progress"  → quote the whole term when the value has spaces
```

Operators: `=` `!=` `<` `<=` `>` `>=`. A comparison that doesn't fit the property's type (for example `%due>5` on a date, or `<` on a list) matches nothing rather than erroring.

Sort by a property with `or:prop:key` (ascending) or `-or:prop:key` (descending); `or:%key` also works. Notes without the property always come last.

Supported types: text, number, true/false, date (`2024-03-01`), date & time (`2024-03-01T14:30`), and lists of text. Nested tables are ignored. A block that fails to parse is still searchable as plain text, it just contributes no properties.
````

- [ ] **Step 3: search.md — order directive docs.** Wherever the `or:`/`^` sort directive is documented (search the file for `or:title`), add `or:prop:<key>` to its list of sort fields.

- [ ] **Step 4: cli.md:127** — change to:

```markdown
Labels come from in-text `#hashtag` tokens and from a frontmatter `tags` property (see [Search](@/using-kimun/search.md#labels) for full label rules — code / HTML / link bodies / wikilinks are excluded from indexing).
```

- [ ] **Step 5: CONTEXT.md** — add a glossary entry in the Language section, in the same style as neighbouring entries:

```markdown
**Property**
A typed key/value pair in a note's frontmatter block (`+++` TOML or `---` YAML): text, number, bool, date, date-time or list of text. Keys are case-insensitive (stored lowercase). Indexed in the `properties` table and queried with `prop:`/`%`. The `tags` property also feeds **Labels**. Read leniently (a malformed block yields none); written strictly (a malformed block refuses the write).
```

- [ ] **Step 6: ADR** — create `design/adr/0048-frontmatter-properties.md` following `design/adr/0047-*.md`'s layout (Title, Date `2026-10-03`, Status `Accepted`, Context, Decision, Consequences). Content: TOML is the native format and YAML is read and written on request; the format is chosen by delimiter only; properties are one contract composed in `NoteProperties`, which delegates all syntax work to a `PropertyFormatter` (`TomlFormatter`, `YamlFormatter`) so a new format is one new formatter; reads are lenient and writes strict (`InvalidFrontmatter`); TOML is edited with `toml_edit` and YAML with entry-line splicing that is re-parsed to verify the edit; index `value_text` is lowercased so matching is case-insensitive; `get_properties` reads the file while `get_tags` reads the index; frontmatter `tags` is unified into `labels` for queries only. Link the spec file.

- [ ] **Step 7: Full gate run** (from the repo root):

```bash
rtk proxy find core server tui -name '*.rs' -exec touch {} +
cargo fmt --all -- --check
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
cargo fmt --all -- --check   # again, last — later fixes can reflow lines
```
Expected: all green. Watch the doc gate: public items (`PropertyFilter`, `PropertyOp`, `OrderBy::Property`, `FrontmatterFormat`, `PropertyValue`, new error variants) need doc comments and must not link to `pub(crate)` items.

- [ ] **Step 8: Checkpoint** — report results of every gate; user commits.
