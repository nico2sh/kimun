// tui/src/cli/commands/mod.rs
pub mod doctor;
mod folder_install;
pub mod journal;
pub mod labels;
pub mod llm;
pub mod mcp;
pub mod note_ops;
pub mod notes;
pub mod properties;
pub mod search;
pub mod skill;
pub mod update;
pub mod wiki;
pub mod workspace;

// Re-export for convenience
pub use journal::JournalArgs;
pub use note_ops::NoteSubcommand;
pub use workspace::WorkspaceSubcommand;
