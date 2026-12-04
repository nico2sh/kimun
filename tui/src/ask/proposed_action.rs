//! The note actions of an Ask answer as the action cards read them. The
//! agent's own [`crate::agent::proposal::Proposal`] is converted into these
//! types ([`super::agent_output::proposed_action`]), so the views do not
//! depend on the agent module.

/// One note action the model proposes.
#[derive(Debug, Clone, PartialEq)]
pub enum ProposedAction {
    CreateNote {
        path: String,
        text: String,
    },
    AppendNote {
        path: String,
        text: String,
    },
    RenameNote {
        from: String,
        to: String,
    },
    SetProperty {
        path: String,
        key: String,
        value: String,
    },
    RemoveProperty {
        path: String,
        key: String,
    },
    ReviseNote {
        path: String,
        old: String,
        new: String,
    },
    StampSources,
    AddToList {
        path: String,
        key: String,
        item: String,
    },
    Regroup {
        folders: Vec<RegroupFolderWire>,
        parent: Option<RegroupParentWire>,
    },
}

/// One folder of a regroup proposal: its summary and the pages that move in.
#[derive(Debug, Clone, PartialEq)]
pub struct RegroupFolderWire {
    pub folder: String,
    pub summary: String,
    pub pages: Vec<String>,
}

/// The old group page of a split.
#[derive(Debug, Clone, PartialEq)]
pub struct RegroupParentWire {
    pub group_page: String,
    pub summary: String,
}
