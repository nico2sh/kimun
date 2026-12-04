//! The search query, toolkit-free: query variables and the context they
//! resolve against ([`QueryContext`], [`resolve_query`]), the saved-search
//! breadcrumb ([`SavedSearchBreadcrumb`]), the emphasis needles a query
//! implies ([`emphasis_needles`]) and its parse problem ([`error_reason`]),
//! the query builder's rows ([`BuilderModel`]), the Query panel's rows and
//! their loader ([`BacklinkEntry`], [`BacklinkSource`], [`load_query`]), and
//! the query-syntax reference card ([`SYNTAX`]). The order directive helpers are in
//! [`crate::logic::sort`]. See CONTEXT.md (Query panel, Query variable,
//! Saved search) and design/adr/0049.

mod breadcrumb;
mod builder;
mod collection;
mod emphasis;
mod find;
mod syntax;
mod vars;

pub use self::breadcrumb::SavedSearchBreadcrumb;
pub use self::builder::{
    BuilderModel, BuilderRow, PROPERTY_OPS, RowKind, property_op_label, property_op_name,
};
pub use self::collection::{
    COLLECTION_NOTE_CAP, CollectionLoad, LoadedNote, load_collection, resolve_collection_query,
};
pub use self::emphasis::{emphasis_needles, error_reason};
pub use self::find::{
    BacklinkEntry, BacklinkSource, CARD_LABEL, DEFAULT_QUERY, DEFAULT_QUERY_LONG, QueryCount,
    QueryHit, QueryPage, QueryPageSource, count_query, cut_context, extract_context_multi,
    is_default_query, load_query, load_query_page, search_failure, split_paragraphs,
};
pub use self::syntax::{SYNTAX, SyntaxSection};
pub use self::vars::{
    QueryContext, VAR_NOTE, query_has_variables, query_is_unresolvable, resolve_for_search,
    resolve_query,
};
