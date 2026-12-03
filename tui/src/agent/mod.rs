//! The agent: the model loop that answers questions about the vault, running in
//! the app. This module is kept extractable: nothing inside it may name `crate::`
//! outside its own subtree (enforced in .github/workflows/check.yml).
//!
//! Some AI-adjacent pieces stay in `crate::ask` until the Kimün server is
//! removed, because the server path uses them too and this module cannot
//! name the server's types: the lint question (`ask::lint::LINT_QUESTION`),
//! the ingest retrieval question (`ask::ingest::retrieval_question`), the
//! history window (`ask::HISTORY_WINDOW`), the citation parsing the Ask views
//! use (`ask::citations`), and the mapping of a proposal into the cards'
//! `CardProposal`, which wraps the server's `ProposedAction`
//! (`ask::agent_output::proposed_action`; Task 17 moves that type).

pub mod catalogue;
pub mod config;
pub mod context;
pub mod llm;
pub mod prompt;
pub mod proposal;
pub mod run;
pub mod sources;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod text;
pub mod tools;
