//! The toolkit: what Kimün's own apps need to draw and edit note text.
//!
//! The toolkit is for Kimün's own apps, the terminal app and the desktop app.
//! It is **not** part of the stable API of this crate, and it can change in
//! any release, a patch release included. An app that builds on the vault
//! library uses the items at the crate root and in [`nfs`](crate::nfs),
//! [`note`](crate::note), [`system`](crate::system) and
//! [`workspace`](crate::workspace), and leaves the `toolkit` feature off.
//!
//! The toolkit holds:
//!
//! - [`scan`]: live text analysis over the editor buffer.
//! - The editor helpers: [`toggle_task`], [`wikilink_target_spans`],
//!   [`markdown_attachment`] and [`TagPlacement`].
//! - The query lexer, for syntax coloring and the cursor in a query box:
//!   [`lex_query`], [`query_token_at`] and [`query_token_spans`].
//! - The facet view and the facet family, with [`NoteFacets`] and
//!   [`note_facets`].
//! - The image embeds and [`ImageCache`].
//! - [`NoteTarget::from_span`](crate::note::NoteTarget::from_span). It is an
//!   inherent method on a stable type, and it is visible only with the
//!   feature on.
//!
//! See `design/adr/0093-core-has-a-stable-tier-and-a-toolkit.md`.

/// Scan helpers: live text analysis over editor buffer fragments. Link and
/// wikilink spans, exclusion zones (code, frontmatter, links), label tokens,
/// URL classification, list markers and container prefixes. The apps use
/// these to drive WYSIWYG behaviour on text that is *being edited*;
/// whole-note extraction (title, chunks, links) goes through
/// [`NoteDetails`](crate::note::NoteDetails) instead.
pub mod scan {
    pub use crate::note::scan::*;
}

// Editor helpers.
pub use crate::note::link_target::markdown_attachment;
pub use crate::note::property_links::wikilink_target_spans;
pub use crate::note::scan::TagPlacement;
pub use crate::note::tasks::toggle_task;

// Query lexer, for syntax coloring and the query-box cursor.
pub use crate::index::query_lexer::{
    lex_query, query_token_at, QueryField, QueryToken, QueryTokenAt,
};
pub use crate::index::search_terms::{
    expand_bare_note_prefixes, query_has_unterminated_quote, query_token_spans, QueryTokenClass,
    QueryTokenSpan,
};

// Facets: what a user can pick to narrow a note to the blocks tied to it
// (see `CONTEXT.md`, **Facet**). Pure functions over note text.
pub use crate::note::blocks::{BlockKind, NoteBlock};
pub use crate::note::collection::{merge_entries, plan_collection, select_collection, NotePlan};
pub use crate::note::facet_counts::{in_view_count, in_view_counts};
pub use crate::note::facet_view::{
    plan_chunks, reveal, reveal_gap, ChunkPlan, Crumb, Reveal, GAP_SHOW_ALL_MAX, MAX_RANGES,
};
pub use crate::note::facets::{
    note_facets, select_blocks, Facet, FacetEntry, FacetKind, NoteFacets,
};

// Image embeds and their cache.
pub use crate::note::image_embed::{
    all_image_embeds, allow_host, forget_host, host_listed, host_matches, host_of,
    normalize_image_url, resolve_image_embed, AllowedHosts, FoundEmbed, ImageEmbed,
    RemoteImageEmbed,
};
pub use crate::system::image_cache::{image_extension, ImageCache, IMAGE_CACHE_CAP};
