# Facet core (slice 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Core can split a note into display blocks, list its facets (headings, tags, note links) with their scopes, and select the blocks that a set of picked facets shows.

**Architecture:** Two new modules under `core/src/note/`: `blocks.rs` (a flat, document-order list of display blocks built from one pulldown-cmark parse) and `facets.rs` (facet extraction, scope as a range of block indexes, and the combine rule). Tag and link positions come from the existing `walk::walk` pass, so a facet is a tag or link exactly when the indexer says so. No filesystem access, no UI.

**Tech Stack:** Rust, `pulldown-cmark` (already a dependency), existing `note::walk`, `NoteTarget`, `note_headings`.

**Spec:** `design/adr/0061-facet-view-is-a-read-only-editor-group-content-kind.md`, and the Facet entries in `CONTEXT.md` (Facet, Facet kind, Facet scope, Facet view, Collection).

## Global Constraints

- Core owns all of this logic. The GUI (slice 2) only draws the result. No `std::fs` or `tokio::fs` in these modules.
- Never hardcode `.md` or `/`. Use `VaultPath::get_clean_name` for a note's clean name.
- Matching is case-insensitive. Facet keys are lowercase. A heading key also drops diacritics (`crate::note::diacritics::remove_diacritics`), as `heading_section_range` does.
- Facet kinds: heading, tag, note link only. External URLs, attachments, images and properties are not facets.
- Tag and note link scope: the nearest enclosing block and everything nested in it, never its parents. Heading scope: its section, sub-headings included. Table: the row, with the header row carried as a lead. Blockquote: the inner paragraph or list item. Code and frontmatter hold no facets.
- Combine rule: facets of the same kind combine with OR, facets of different kinds combine with AND. Equal facets merge by text across notes. Case and heading level do not count.
- No facet picked means every block is shown.
- The user commits themselves. Tasks end at green tests, with no commit step.

## Review Focus

- A CRLF note must give the same blocks, scopes and selections as the same note in LF (Task 1 and Task 2 tests).
- A tag in a heading line owns that heading's section, not only the line (Task 2).
- Headings that skip levels (`#` then `###`, then `##`) end sections correctly (Task 2).
- A note with no headings, an empty note, and a note with only frontmatter give no panic and sensible output (Task 1 and Task 2).
- The same tag written twice in one block gives one scope, and a tag inside inline code, a fenced block or frontmatter gives none (Task 2).

---

### Task 1: The block model

**Files:**
- Create: `core/src/note/blocks.rs`
- Modify: `core/src/note/mod.rs` (add `pub(crate) mod blocks;` beside the other modules)
- Modify: `core/src/note/walk.rs` (make `body_start` `pub(in crate::note)`)
- Test: inline `#[cfg(test)] mod tests` in `blocks.rs`

**Interfaces:**
- Consumes: `walk::body_start(note: &str) -> (usize, Option<Range<usize>>)`.
- Produces:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind { Heading(u8), Paragraph, ListItem, TableRow, Code, Html, Rule }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteBlock {
    /// Byte range of the block's own text in the note as given.
    /// A list item's range stops where its first nested list starts.
    pub range: Range<usize>,
    pub kind: BlockKind,
    /// List nesting depth, 0 for a top-level item and for every non-item block.
    pub depth: u8,
    /// A table row's header row (and delimiter row) range, `None` otherwise.
    pub lead: Option<Range<usize>>,
}

pub fn note_blocks(text: &str) -> Vec<NoteBlock>
```

Block order is document order. A blockquote contributes the blocks inside it (its paragraphs and items), not a block of its own. A table contributes one `TableRow` block per body row. A paragraph inside a list item that is not the item's first text is part of the item's range, not a block.

- [ ] **Step 1: Write the failing tests** in `blocks.rs`, as `fn kinds(text) -> Vec<(BlockKind, u8)>` plus these tests, each asserting the exact `(kind, depth)` list and, where named, the exact `&text[range]` slice:
  - `paragraphs_and_headings_in_order`: `"# A\n\nOne.\n\nTwo.\n"` gives `[Heading(1), Paragraph, Paragraph]`.
  - `list_item_own_text_stops_at_the_nested_list`: `"- a\n  - b\n  - c\n- d\n"` gives four `ListItem` blocks with depths `0,1,1,0`, and `&text[blocks[0].range]` is `"- a\n"` trimmed of the trailing newline.
  - `loose_item_with_two_paragraphs_is_one_block`: `"- a\n\n  more\n"` gives one `ListItem`.
  - `table_rows_carry_the_header`: a two-row table gives two `TableRow` blocks, each with `lead` equal to the header plus delimiter range.
  - `blockquote_contributes_inner_blocks`: `"> one\n>\n> - item\n"` gives `[Paragraph, ListItem]`.
  - `code_html_and_rule_are_blocks`: a fenced block, an HTML block and `---` give `Code`, `Html`, `Rule`.
  - `frontmatter_is_skipped`: `"---\nt: x\n---\nBody\n"` gives one `Paragraph` whose range starts after the closing fence.
  - `crlf_note_matches_lf_note`: the list and table samples in CRLF give equal `(kind, depth)` lists to their LF form.
  - `empty_and_frontmatter_only_notes_give_no_blocks`.
- [ ] **Step 2: Run to verify failure.** `cargo test -p kimun_core note::blocks` fails to compile (`note_blocks` undefined).
- [ ] **Step 3: Implement `note_blocks`.** Parse `&text[body_start..]` with `Parser::new_ext(.., Options::ENABLE_TABLES).into_offset_iter()` and add `body_start` to every range. Keep a stack of open containers to track list depth. Emit a block on the end of a paragraph, heading, code block, HTML block, rule, and table row. For a list item, emit one block at the item's start, with its range ending at the first nested `Tag::List` start (or the item's end), so the item block comes before its children. Skip any paragraph whose parent is a list item (its text is already in the item range). Pulldown may report `\r` inside ranges. Trim a block range's trailing `\r` and `\n`, so CRLF and LF slices agree.
- [ ] **Step 4: Run to verify they pass.** `cargo test -p kimun_core note::blocks` passes.

### Task 2: Facet extraction and scope

**Files:**
- Create: `core/src/note/facets.rs`
- Modify: `core/src/note/mod.rs` (add `pub(crate) mod facets;`)
- Modify: `core/src/note/walk.rs` (make `NoteWalk::listed_links` `pub(in crate::note)`)
- Test: inline `#[cfg(test)] mod tests` in `facets.rs`

**Interfaces:**
- Consumes: `note_blocks`, `NoteBlock`, `BlockKind` (Task 1); `walk::walk(text) -> NoteWalk` with `.tags: Vec<WalkTag { name, range }>`, `.listed_links()`, `.headings(text) -> Vec<NoteHeading>`; `NoteTarget::from_wikilink` and `NoteTarget::from_markdown(target, &VaultPath) -> Option<NoteTarget>`; `NoteTarget::path().get_clean_name()`.
- Produces:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FacetKind { Heading, Tag, NoteLink }

/// Identity of a facet: kind plus merge key (lowercase; heading keys also
/// drop diacritics). Equal facets in different notes are equal values.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Facet { pub kind: FacetKind, pub key: String }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetEntry {
    pub facet: Facet,
    /// The text of the first occurrence as written, for the pill.
    pub label: String,
    /// One block-index range per occurrence, ascending, overlaps merged.
    pub scopes: Vec<Range<usize>>,
    /// Number of occurrences in the note.
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteFacets {
    pub blocks: Vec<NoteBlock>,
    /// Document order of first occurrence.
    pub entries: Vec<FacetEntry>,
}

pub fn note_facets(text: &str, ref_path: &VaultPath) -> NoteFacets
```

Scope rules to implement (all as ranges of indexes into `blocks`):
- A tag or note link at byte `b` belongs to the block whose `range` contains `b`. If that block is a `ListItem` at depth `d`, the scope is the item plus the following blocks of depth greater than `d` (stop at the first block of depth `<= d`). A `Heading` block gives the heading's section scope. Any other block gives just that block.
- A heading facet's scope runs from its block to the block before the next `Heading` of level less than or equal to its own (or the last block).
- A `TableRow` block's `lead` travels with the block (Task 3 returns it through the block, nothing extra here).
- An occurrence whose byte falls in no block (frontmatter, between blocks) is dropped.
- Heading facets come from `Heading` blocks matched to `note_headings(text)` by line number (count of `\n` before the block start). A heading with no `NoteHeading` (empty) is no facet. The heading key is the heading text, lowercased, diacritics removed. The heading label is its `NoteHeading.text`.
- A tag key is `WalkTag.name` lowercased. A note link key is `NoteTarget::path().get_clean_name()` lowercased, from `from_wikilink` (wiki kinds) or `from_markdown` (inline, found, reference, autolink kinds). An image kind is skipped. A link that gives `None` is skipped.

- [ ] **Step 1: Write the failing tests** (each builds a note, calls `note_facets(text, &VaultPath::new("/n.md"))`, and asserts on `entries` keyed by `Facet`):
  - `tag_in_paragraph_owns_the_paragraph`.
  - `tag_in_list_item_owns_item_and_children_not_parents`: use the Lisbon note from the ADR discussion. `#travel` has two scopes: the first is the "Book hotel" item plus its two children, the second is only the "flight in the morning" item.
  - `tag_in_deep_nested_item_owns_only_that_subtree`: three levels, tag at level three.
  - `tag_in_heading_line_owns_the_section`.
  - `heading_scope_includes_subheadings_and_stops_at_a_peer`: `# A`, `## A1`, `# B`.
  - `skipped_heading_levels_end_sections_correctly`: `# A`, `### C`, `## B`. The scope of A holds all three sections, because `##` and `###` are deeper than `#`. Assert the exact range for each heading.
  - `table_tag_owns_one_row`: the scope is one index, and that block's `lead` is `Some`.
  - `blockquote_tag_owns_inner_paragraph`.
  - `note_link_wikilink_and_markdown_merge`: `[[plan]]` and `[p](work/plan.md)` give one entry with key `"plan"` and `count == 2`.
  - `tag_twice_in_one_block_is_one_scope_two_count`.
  - `tag_in_code_span_fence_and_frontmatter_is_no_facet`.
  - `external_url_and_image_are_no_facets`.
  - `heading_keys_ignore_case_level_and_diacritics`: `# Café` and `## cafe` give one entry.
  - `crlf_note_matches_lf_note`: entries equal for a mixed sample in both line endings.
  - `no_headings_and_empty_note`: no panic, empty or tag-only entries.
- [ ] **Step 2: Run to verify failure.** `cargo test -p kimun_core note::facets` fails to compile.
- [ ] **Step 3: Implement `note_facets`.** One `walk(text)`, one `note_blocks(text)`. Find a byte's block by binary search over `blocks[i].range.start`. Group occurrences by `Facet` in an insertion-ordered map. Sort and merge scope ranges per entry.
- [ ] **Step 4: Run to verify they pass.** `cargo test -p kimun_core note::facets` passes. Also run `cargo test -p kimun_core note::walk` to confirm the visibility change broke nothing.

### Task 3: Selection and the combine rule

**Files:**
- Modify: `core/src/note/facets.rs`
- Test: inline tests in `facets.rs`

**Interfaces:**
- Consumes: `NoteFacets`, `Facet`, `FacetKind` (Task 2).
- Produces:

```rust
/// Block-index ranges to show for `picks`: ascending, non-overlapping,
/// touching ranges merged. Empty `picks` shows every block.
/// Per kind: union of the scopes of the picked facets of that kind; a pick the
/// note does not hold adds nothing. Across the kinds that have picks:
/// intersection. A kind whose picks are all absent gives an empty result.
pub fn select_blocks(facets: &NoteFacets, picks: &[Facet]) -> Vec<Range<usize>>
```

- [ ] **Step 1: Write the failing tests:**
  - `no_picks_show_every_block`: result is `[0..blocks.len()]`, and `[]` for an empty note.
  - `two_tags_union`: `#a` and `#idea` blocks both shown.
  - `heading_and_tag_intersect`: journal note with two dated headings and `#idea` under each. Picking date one plus `#idea` shows only the idea blocks inside date one.
  - `overlapping_headings_dedupe`: pick `# A` and its `## A1`, blocks shown once.
  - `absent_pick_in_a_kind_gives_nothing`: pick a tag the note lacks, result is `[]`.
  - `absent_pick_among_present_picks_of_the_same_kind_is_ignored`: tags `#a` (present) and `#zzz` (absent) give the scope of `#a`.
  - `touching_ranges_merge`: two adjacent scopes give one range.
  - `tag_and_note_link_are_different_kinds`: picking one of each intersects.
- [ ] **Step 2: Run to verify failure.** `cargo test -p kimun_core note::facets::select` fails to compile.
- [ ] **Step 3: Implement `select_blocks`** with a block-index bitset per kind, `OR` into a kind's set, `AND` across kind sets, then collapse set bits into ranges.
- [ ] **Step 4: Run to verify they pass.** `cargo test -p kimun_core note::facets` passes.

### Task 4: Public surface and checks

**Files:**
- Modify: `core/src/note/mod.rs` (re-export `note_facets`, `select_blocks`, `NoteFacets`, `FacetEntry`, `Facet`, `FacetKind`, `NoteBlock`, `BlockKind`, with a doc comment pointing to `CONTEXT.md` Facet; `note_blocks` stays crate-visible unless the GUI needs it, which slice 2 decides)
- Modify: `CONTEXT.md` (only if a term changed during the build)

**Interfaces:**
- Consumes: everything above.
- Produces: `kimun_core::note::{note_facets, select_blocks, NoteFacets, FacetEntry, Facet, FacetKind, NoteBlock, BlockKind}` for slice 2.

- [ ] **Step 1: Add a doc test** on `note_facets` using the Lisbon note: assert the `travel` entry's two scopes and `select_blocks` for it. It must compile and pass with `cargo test -p kimun_core --doc note::facets`.
- [ ] **Step 2: Run the whole core suite.** `cargo test -p kimun_core` passes with no new warnings from `cargo clippy -p kimun_core --all-targets -- -D warnings`.
- [ ] **Step 3: Run the project's CI gate set** before the user pushes. The list is in the CI workflow under `.github/workflows/` and in the memory note on gates. Report any gate you could not run.
