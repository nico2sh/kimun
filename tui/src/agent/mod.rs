//! The agent: the model loop that answers questions about the vault, running in
//! the app. This module is kept extractable: nothing inside it may name `crate::`
//! outside its own subtree (enforced in .github/workflows/check.yml).
//!
//! Some AI-adjacent pieces live in `crate::ask`, next to the Ask views that
//! use them: the lint question (`ask::lint::LINT_QUESTION`), the ingest
//! retrieval question (`ask::ingest::retrieval_question`), the history
//! window (`ask::HISTORY_WINDOW`), and the mapping of a proposal into the cards'
//! `CardProposal` (`ask::agent_output::proposed_action`).

pub mod catalogue;
pub mod citations;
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
