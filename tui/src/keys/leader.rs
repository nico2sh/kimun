//! The **leader engine** — the non-modal key-sequence state machine behind
//! the leader gateway (Ctrl-B by default; Ctrl-K stays
//! the note browser). The gateway starts a sequence in every context;
//! subsequent keys walk the leader tree until a leaf fires, `Esc` cancels, or
//! `Backspace` steps up a level. The which-key overlay renders
//! the pending node; this module is pure input logic.

use std::time::Instant;

use crate::logic::input::{Key, KeyInput};
use crate::logic::nav::DrawerView;
use crate::logic::nav::LinksTab;

/// What a leader leaf does. Executed by the editor screen, which owns every
/// surface the actions touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaderAction {
    // +open drawer
    OpenDrawer(DrawerView),
    // +find — these route to the existing pickers/drawers until the
    // telescope modal (phase 08) takes the list-style leaves over.
    FindFiles,
    FindGrep,
    FindTags,
    FindBacklinks,
    FindRecent,
    FindSaved,
    FindHeadings,
    // +note
    NoteNew,
    NoteNewDirectory,
    NoteClip,
    NoteDaily,
    NoteFromTemplate,
    NoteRename,
    NoteMove,
    NoteDelete,
    NoteProperties,
    // +links (for the open note)
    LinksTab(LinksTab),
    LinksGraph,
    // +git/sync
    GitStatus,
    GitSync,
    GitLog,
    GitDiff,
    // +vault
    VaultSwitch,
    VaultReindex,
    VaultWikiSetup,
    VaultConfig,
    VaultTheme,
    VaultPreferences,
    // +window
    WindowZen,
    WindowSplit,
    WindowGrowDrawer,
    WindowShrinkDrawer,
    // +this note (m)
    NoteToggleTodo,
    NotePreview,
    NoteCopyWikilink,
    NoteExport,
    NoteYankPath,
    /// Jump to pinned note N (1..=9); leader root digits.
    PinnedJump(u8),
    /// Open the pinned-notes dialog (`f p`).
    FindPinned,
    /// Pin or unpin the open note (`m p`).
    NoteTogglePin,
    // +ask (a) — the Ask workspace's conversation.
    AskFocus,
    AskNew,
    AskCopy,
    AskSave,
    AskRegenerate,
    AskSource,
    AskLint,
    AskIngest,
    /// Put `task: ` in the Ask composer (Task mode).
    AskTask,
    // +text (t) — markdown formatting. Deliberately leader-only: `Ctrl+I` is
    // Tab's byte outside the kitty keyboard protocol, so no Ctrl chord can be
    // the route that works on every terminal. See `settings::default_keybindings`.
    TextBold,
    TextItalic,
    TextStrikethrough,
    /// Open the command palette.
    Palette,
    // help
    Help,
    // +vim / universal
    /// Flush the autosave immediately (vim `:w` / `:write`).
    NoteSave,
    /// Quit the application (vim `:q` / `:qa` / `:wq` / `:x`).
    AppQuit,
    /// Open the guided-setup (onboarding) flow.
    AppOnboarding,
    /// Open the update dialog (or report up-to-date / check now).
    AppCheckUpdates,
}

impl LeaderAction {
    /// Stable identifier for config files (`[leader]` overrides) and docs.
    /// Renaming one breaks user configs — treat as public API.
    pub fn id(&self) -> &'static str {
        match self {
            LeaderAction::OpenDrawer(DrawerView::Files) => "drawer.files",
            LeaderAction::OpenDrawer(DrawerView::Find) => "drawer.find",
            LeaderAction::OpenDrawer(DrawerView::Ask) => "drawer.ask",
            LeaderAction::OpenDrawer(DrawerView::Tags) => "drawer.tags",
            LeaderAction::OpenDrawer(DrawerView::Links) => "drawer.links",
            LeaderAction::OpenDrawer(DrawerView::Outline) => "drawer.outline",
            LeaderAction::OpenDrawer(DrawerView::Config) => "drawer.config",
            LeaderAction::FindFiles => "find.files",
            LeaderAction::FindGrep => "find.grep",
            LeaderAction::FindTags => "find.tags",
            LeaderAction::FindBacklinks => "find.backlinks",
            LeaderAction::FindRecent => "find.recent",
            LeaderAction::FindSaved => "find.saved",
            LeaderAction::FindHeadings => "find.headings",
            LeaderAction::NoteNew => "note.new",
            LeaderAction::NoteNewDirectory => "note.new-directory",
            LeaderAction::NoteClip => "note.clip",
            LeaderAction::NoteDaily => "note.daily",
            LeaderAction::NoteFromTemplate => "note.template",
            LeaderAction::NoteRename => "note.rename",
            LeaderAction::NoteMove => "note.move",
            LeaderAction::NoteDelete => "note.delete",
            LeaderAction::NoteProperties => "note.properties",
            LeaderAction::LinksTab(LinksTab::Backlinks) => "links.backlinks",
            LeaderAction::LinksTab(LinksTab::Outgoing) => "links.outgoing",
            LeaderAction::LinksTab(LinksTab::Unlinked) => "links.unlinked",
            LeaderAction::LinksGraph => "links.graph",
            LeaderAction::GitStatus => "git.status",
            LeaderAction::GitSync => "git.sync",
            LeaderAction::GitLog => "git.log",
            LeaderAction::GitDiff => "git.diff",
            LeaderAction::VaultSwitch => "vault.switch",
            LeaderAction::VaultReindex => "vault.reindex",
            LeaderAction::VaultWikiSetup => "vault.wiki-setup",
            LeaderAction::VaultConfig => "vault.config",
            LeaderAction::VaultTheme => "vault.theme",
            LeaderAction::VaultPreferences => "vault.settings",
            LeaderAction::WindowZen => "window.zen",
            LeaderAction::WindowSplit => "window.split",
            LeaderAction::WindowGrowDrawer => "window.grow",
            LeaderAction::WindowShrinkDrawer => "window.shrink",
            LeaderAction::NoteToggleTodo => "this.todo",
            LeaderAction::NotePreview => "this.preview",
            LeaderAction::NoteCopyWikilink => "this.copy-link",
            LeaderAction::NoteExport => "this.export",
            LeaderAction::NoteYankPath => "this.yank-path",
            LeaderAction::PinnedJump(1) => "pinned.1",
            LeaderAction::PinnedJump(2) => "pinned.2",
            LeaderAction::PinnedJump(3) => "pinned.3",
            LeaderAction::PinnedJump(4) => "pinned.4",
            LeaderAction::PinnedJump(5) => "pinned.5",
            LeaderAction::PinnedJump(6) => "pinned.6",
            LeaderAction::PinnedJump(7) => "pinned.7",
            LeaderAction::PinnedJump(8) => "pinned.8",
            LeaderAction::PinnedJump(9) => "pinned.9",
            LeaderAction::PinnedJump(_) => "pinned.invalid",
            LeaderAction::FindPinned => "find.pinned",
            LeaderAction::NoteTogglePin => "this.toggle-pin",
            LeaderAction::AskFocus => "ask.focus",
            LeaderAction::AskNew => "ask.new",
            LeaderAction::AskCopy => "ask.copy",
            LeaderAction::AskSave => "ask.save",
            LeaderAction::AskRegenerate => "ask.regenerate",
            LeaderAction::AskSource => "ask.source",
            LeaderAction::AskLint => "ask.lint",
            LeaderAction::AskIngest => "ask.ingest",
            LeaderAction::AskTask => "ask.task",
            LeaderAction::TextBold => "text.bold",
            LeaderAction::TextItalic => "text.italic",
            LeaderAction::TextStrikethrough => "text.strike",
            LeaderAction::Palette => "palette",
            LeaderAction::Help => "help",
            LeaderAction::NoteSave => "note.save",
            LeaderAction::AppQuit => "app.quit",
            LeaderAction::AppOnboarding => "app.onboarding",
            LeaderAction::AppCheckUpdates => "app.check-updates",
        }
    }

    /// Every action, for id lookup and docs.
    pub const ALL: [LeaderAction; 73] = [
        LeaderAction::OpenDrawer(DrawerView::Files),
        LeaderAction::OpenDrawer(DrawerView::Find),
        LeaderAction::OpenDrawer(DrawerView::Tags),
        LeaderAction::OpenDrawer(DrawerView::Links),
        LeaderAction::OpenDrawer(DrawerView::Outline),
        LeaderAction::OpenDrawer(DrawerView::Config),
        LeaderAction::FindFiles,
        LeaderAction::FindGrep,
        LeaderAction::FindTags,
        LeaderAction::FindBacklinks,
        LeaderAction::FindRecent,
        LeaderAction::FindSaved,
        LeaderAction::FindHeadings,
        LeaderAction::NoteNew,
        LeaderAction::NoteNewDirectory,
        LeaderAction::NoteClip,
        LeaderAction::NoteDaily,
        LeaderAction::NoteFromTemplate,
        LeaderAction::NoteRename,
        LeaderAction::NoteMove,
        LeaderAction::NoteDelete,
        LeaderAction::NoteProperties,
        LeaderAction::LinksTab(LinksTab::Backlinks),
        LeaderAction::LinksTab(LinksTab::Outgoing),
        LeaderAction::LinksTab(LinksTab::Unlinked),
        LeaderAction::LinksGraph,
        LeaderAction::GitStatus,
        LeaderAction::GitSync,
        LeaderAction::GitLog,
        LeaderAction::GitDiff,
        LeaderAction::VaultSwitch,
        LeaderAction::VaultReindex,
        LeaderAction::VaultWikiSetup,
        LeaderAction::VaultConfig,
        LeaderAction::VaultTheme,
        LeaderAction::VaultPreferences,
        LeaderAction::WindowZen,
        LeaderAction::WindowSplit,
        LeaderAction::WindowGrowDrawer,
        LeaderAction::WindowShrinkDrawer,
        LeaderAction::NoteToggleTodo,
        LeaderAction::NotePreview,
        LeaderAction::NoteCopyWikilink,
        LeaderAction::NoteExport,
        LeaderAction::NoteYankPath,
        LeaderAction::PinnedJump(1),
        LeaderAction::PinnedJump(2),
        LeaderAction::PinnedJump(3),
        LeaderAction::PinnedJump(4),
        LeaderAction::PinnedJump(5),
        LeaderAction::PinnedJump(6),
        LeaderAction::PinnedJump(7),
        LeaderAction::PinnedJump(8),
        LeaderAction::PinnedJump(9),
        LeaderAction::FindPinned,
        LeaderAction::NoteTogglePin,
        LeaderAction::AskFocus,
        LeaderAction::AskNew,
        LeaderAction::AskCopy,
        LeaderAction::AskSave,
        LeaderAction::AskRegenerate,
        LeaderAction::AskSource,
        LeaderAction::AskLint,
        LeaderAction::AskIngest,
        LeaderAction::AskTask,
        LeaderAction::TextBold,
        LeaderAction::TextItalic,
        LeaderAction::TextStrikethrough,
        LeaderAction::Palette,
        LeaderAction::NoteSave,
        LeaderAction::AppQuit,
        LeaderAction::AppOnboarding,
        LeaderAction::AppCheckUpdates,
    ];

    /// Look an action up by its config id. `Help` is included via ALL? It is
    /// not — `help` resolves explicitly so ALL's length stays the leaf count.
    pub fn from_id(id: &str) -> Option<LeaderAction> {
        if id == "help" {
            return Some(LeaderAction::Help);
        }
        // "vault.settings" is the stable id; accept the screen's current name
        // as an alias.
        if id == "vault.preferences" {
            return Some(LeaderAction::VaultPreferences);
        }
        // "note.new-directory" is the stable id; an earlier release spelled it
        // with an underscore, and a keymap file can still use that.
        if id == "note.new_directory" {
            return Some(LeaderAction::NoteNewDirectory);
        }
        Self::ALL.into_iter().find(|a| a.id() == id)
    }

    /// Default display label for config-added leaves (the built-in tree
    /// carries hand-written labels; an override that adds an action somewhere
    /// new falls back to this).
    pub fn default_label(&self) -> &'static str {
        match self {
            LeaderAction::OpenDrawer(_) => "open drawer",
            LeaderAction::FindFiles => "files",
            LeaderAction::FindGrep => "grep/query",
            LeaderAction::FindTags => "tags",
            LeaderAction::FindBacklinks => "backlinks",
            LeaderAction::FindRecent => "recent",
            LeaderAction::FindSaved => "saved searches",
            LeaderAction::FindHeadings => "headings",
            LeaderAction::NoteNew => "new note",
            LeaderAction::NoteNewDirectory => "new directory",
            LeaderAction::NoteClip => "clip web page",
            LeaderAction::NoteDaily => "daily",
            LeaderAction::NoteFromTemplate => "from template",
            LeaderAction::NoteRename => "rename",
            LeaderAction::NoteMove => "move",
            LeaderAction::NoteDelete => "delete",
            LeaderAction::NoteProperties => "properties",
            LeaderAction::LinksTab(_) => "links",
            LeaderAction::LinksGraph => "local graph",
            LeaderAction::GitStatus => "git status",
            LeaderAction::GitSync => "git sync",
            LeaderAction::GitLog => "git log",
            LeaderAction::GitDiff => "git diff",
            LeaderAction::VaultSwitch => "switch vault",
            LeaderAction::VaultReindex => "reindex",
            LeaderAction::VaultWikiSetup => "set up wiki",
            LeaderAction::VaultConfig => "config",
            LeaderAction::VaultTheme => "theme picker",
            LeaderAction::VaultPreferences => "preferences",
            LeaderAction::WindowZen => "zen",
            LeaderAction::WindowSplit => "split",
            LeaderAction::WindowGrowDrawer => "grow active view",
            LeaderAction::WindowShrinkDrawer => "shrink active view",
            LeaderAction::NoteToggleTodo => "toggle todo",
            LeaderAction::NotePreview => "preview",
            LeaderAction::NoteCopyWikilink => "copy wikilink",
            LeaderAction::NoteExport => "export",
            LeaderAction::NoteYankPath => "yank note path",
            LeaderAction::PinnedJump(_) => "pinned note",
            LeaderAction::FindPinned => "pinned notes",
            LeaderAction::NoteTogglePin => "pin / unpin",
            LeaderAction::AskFocus => "focus composer",
            LeaderAction::AskNew => "new conversation",
            LeaderAction::AskCopy => "copy answer",
            LeaderAction::AskSave => "save as note",
            LeaderAction::AskRegenerate => "regenerate",
            LeaderAction::AskSource => "open top source",
            LeaderAction::AskLint => "lint wiki",
            LeaderAction::AskIngest => "ingest",
            LeaderAction::AskTask => "start a task",
            LeaderAction::TextBold => "bold",
            LeaderAction::TextItalic => "italic",
            LeaderAction::TextStrikethrough => "strikethrough",
            LeaderAction::Palette => "command palette",
            LeaderAction::Help => "help / cheatsheet",
            LeaderAction::NoteSave => "write (save now)",
            LeaderAction::AppQuit => "quit kimün",
            LeaderAction::AppOnboarding => "guided setup",
            LeaderAction::AppCheckUpdates => "check for updates",
        }
    }
}

/// One node of the leader tree.
pub enum LeaderNode {
    Group {
        /// Owned-or-static so config can rename groups (`[leader.labels]`).
        label: std::borrow::Cow<'static, str>,
        children: Vec<(char, LeaderNode)>,
    },
    Leaf {
        label: &'static str,
        action: LeaderAction,
    },
}

impl LeaderNode {
    pub fn child(&self, key: char) -> Option<&LeaderNode> {
        match self {
            LeaderNode::Group { children, .. } => children
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, node)| node),
            LeaderNode::Leaf { .. } => None,
        }
    }

    /// The node's display label (group caption or leaf description).
    pub fn label(&self) -> &str {
        match self {
            LeaderNode::Group { label, .. } => label,
            LeaderNode::Leaf { label, .. } => label,
        }
    }

    /// Children of a group node, raw and uncollapsed — engine navigation,
    /// the command palette's walk, and the cheatsheet's nested (non-root)
    /// walk all read this directly. The which-key overlay and the
    /// cheatsheet's root row use [`Self::display_children`] instead. Empty
    /// for leaves.
    pub fn children(&self) -> &[(char, LeaderNode)] {
        match self {
            LeaderNode::Group { children, .. } => children,
            LeaderNode::Leaf { .. } => &[],
        }
    }

    /// The rows a which-key panel or cheatsheet shows for this node's
    /// children: one per child, except that a run of consecutive
    /// [`LeaderAction::PinnedJump`] leaves becomes one `1–9 → pinned note`
    /// row. The engine still accepts each digit separately.
    pub fn display_children(&self) -> Vec<DisplayChild> {
        let mut rows = Vec::new();
        let mut in_pinned_run = false;
        for (key, child) in self.children() {
            let is_pinned_jump = matches!(
                child,
                LeaderNode::Leaf {
                    action: LeaderAction::PinnedJump(_),
                    ..
                }
            );
            if is_pinned_jump {
                if !in_pinned_run {
                    rows.push(DisplayChild {
                        keys: "1–9".to_string(),
                        label: "pinned note".to_string(),
                        is_group: false,
                    });
                    in_pinned_run = true;
                }
                continue;
            }
            in_pinned_run = false;
            rows.push(DisplayChild {
                keys: key.to_string(),
                label: child.label().to_string(),
                is_group: matches!(child, LeaderNode::Group { .. }),
            });
        }
        rows
    }
}

/// One row of a which-key panel or cheatsheet. Usually one child; the nine
/// pinned-note digit leaves collapse into a single `1–9` row so the root
/// stays readable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayChild {
    pub keys: String,
    pub label: String,
    pub is_group: bool,
}

/// The leader tree (the gateway key is noted in the module
/// docs). Group letters: f n l o g v w m t a, plus `p` `q` `?` and the digits
/// `1`–`9` (pinned-note jumps).
///
/// `+text` is the only route to markdown formatting: the chord table binds no
/// text action, because `Ctrl+I` is Tab's byte on every terminal without the
/// kitty keyboard protocol and one formatting chord that silently did nothing
/// was worse than none.
pub fn leader_tree() -> LeaderNode {
    use DrawerView as DV;
    use LeaderAction as A;
    use LeaderNode::{Group, Leaf};

    fn leaf(label: &'static str, action: LeaderAction) -> LeaderNode {
        Leaf { label, action }
    }

    Group {
        label: "leader — pick a group".into(),
        children: vec![
            (
                'f',
                Group {
                    label: "+find".into(),
                    children: vec![
                        ('f', leaf("files", A::FindFiles)),
                        ('g', leaf("grep/query", A::FindGrep)),
                        ('t', leaf("tags", A::FindTags)),
                        ('b', leaf("backlinks", A::FindBacklinks)),
                        ('r', leaf("recent", A::FindRecent)),
                        ('s', leaf("saved searches", A::FindSaved)),
                        ('h', leaf("headings", A::FindHeadings)),
                        ('p', leaf("pinned notes", A::FindPinned)),
                    ],
                },
            ),
            (
                'n',
                Group {
                    label: "+note".into(),
                    children: vec![
                        ('n', leaf("new", A::NoteNew)),
                        ('d', leaf("new directory", A::NoteNewDirectory)),
                        ('c', leaf("clip web page", A::NoteClip)),
                        ('j', leaf("daily", A::NoteDaily)),
                        ('t', leaf("from template", A::NoteFromTemplate)),
                        ('r', leaf("rename", A::NoteRename)),
                        ('m', leaf("move", A::NoteMove)),
                        ('p', leaf("properties", A::NoteProperties)),
                        ('D', leaf("delete", A::NoteDelete)),
                        ('w', leaf("write (save now)", A::NoteSave)),
                    ],
                },
            ),
            (
                'l',
                Group {
                    label: "+links".into(),
                    children: vec![
                        ('b', leaf("backlinks", A::LinksTab(LinksTab::Backlinks))),
                        ('o', leaf("outgoing", A::LinksTab(LinksTab::Outgoing))),
                        ('u', leaf("unlinked", A::LinksTab(LinksTab::Unlinked))),
                        ('g', leaf("local graph", A::LinksGraph)),
                    ],
                },
            ),
            (
                'o',
                Group {
                    label: "+open drawer".into(),
                    children: vec![
                        ('f', leaf("files", A::OpenDrawer(DV::Files))),
                        ('s', leaf("search", A::OpenDrawer(DV::Find))),
                        ('t', leaf("tags", A::OpenDrawer(DV::Tags))),
                        ('l', leaf("links", A::OpenDrawer(DV::Links))),
                        ('o', leaf("outline", A::OpenDrawer(DV::Outline))),
                    ],
                },
            ),
            (
                'g',
                Group {
                    label: "+git/sync".into(),
                    children: vec![
                        ('s', leaf("status", A::GitStatus)),
                        ('p', leaf("sync/push", A::GitSync)),
                        ('l', leaf("log", A::GitLog)),
                        ('d', leaf("diff", A::GitDiff)),
                    ],
                },
            ),
            (
                'v',
                Group {
                    label: "+vault".into(),
                    children: vec![
                        ('s', leaf("switch vault", A::VaultSwitch)),
                        ('r', leaf("reindex", A::VaultReindex)),
                        ('c', leaf("config", A::VaultConfig)),
                        ('t', leaf("theme picker", A::VaultTheme)),
                        ('p', leaf("preferences", A::VaultPreferences)),
                        ('o', leaf("guided setup", A::AppOnboarding)),
                        ('w', leaf("set up wiki", A::VaultWikiSetup)),
                        ('u', leaf("check for updates", A::AppCheckUpdates)),
                    ],
                },
            ),
            (
                'w',
                Group {
                    label: "+window".into(),
                    children: vec![
                        ('z', leaf("zen", A::WindowZen)),
                        ('v', leaf("split (soon)", A::WindowSplit)),
                        ('l', leaf("grow active view", A::WindowGrowDrawer)),
                        ('h', leaf("shrink active view", A::WindowShrinkDrawer)),
                    ],
                },
            ),
            (
                'm',
                Group {
                    label: "+this note".into(),
                    children: vec![
                        ('t', leaf("toggle todo", A::NoteToggleTodo)),
                        ('v', leaf("preview", A::NotePreview)),
                        ('c', leaf("copy wikilink", A::NoteCopyWikilink)),
                        ('e', leaf("export (soon)", A::NoteExport)),
                        // Same dialog as `n r` — every rename rewrites
                        // backlinks (core NoteRename), so the labels match.
                        ('r', leaf("rename", A::NoteRename)),
                        ('y', leaf("yank note path", A::NoteYankPath)),
                        ('p', leaf("pin / unpin", A::NoteTogglePin)),
                    ],
                },
            ),
            (
                't',
                Group {
                    label: "+text".into(),
                    children: vec![
                        ('b', leaf("bold", A::TextBold)),
                        ('i', leaf("italic", A::TextItalic)),
                        ('s', leaf("strikethrough", A::TextStrikethrough)),
                    ],
                },
            ),
            (
                'a',
                Group {
                    label: "+ask".into(),
                    children: vec![
                        ('a', leaf("focus composer", A::AskFocus)),
                        ('n', leaf("new conversation", A::AskNew)),
                        ('y', leaf("copy answer", A::AskCopy)),
                        ('s', leaf("save as note", A::AskSave)),
                        ('r', leaf("regenerate", A::AskRegenerate)),
                        ('o', leaf("open top source", A::AskSource)),
                        ('l', leaf("lint wiki", A::AskLint)),
                        ('i', leaf("ingest", A::AskIngest)),
                        ('t', leaf("start a task", A::AskTask)),
                    ],
                },
            ),
            ('p', leaf("command palette", A::Palette)),
            ('q', leaf("quit kimün", A::AppQuit)),
            ('?', leaf("help / cheatsheet", A::Help)),
            ('1', leaf("pinned note 1", A::PinnedJump(1))),
            ('2', leaf("pinned note 2", A::PinnedJump(2))),
            ('3', leaf("pinned note 3", A::PinnedJump(3))),
            ('4', leaf("pinned note 4", A::PinnedJump(4))),
            ('5', leaf("pinned note 5", A::PinnedJump(5))),
            ('6', leaf("pinned note 6", A::PinnedJump(6))),
            ('7', leaf("pinned note 7", A::PinnedJump(7))),
            ('8', leaf("pinned note 8", A::PinnedJump(8))),
            ('9', leaf("pinned note 9", A::PinnedJump(9))),
        ],
    }
}

/// Apply config overrides onto the default tree: each entry maps a key
/// sequence (space-separated keys after the gateway, e.g. `"o f"` or `"x"`)
/// to an action id — or `"none"` to remove the binding. Unknown ids and
/// empty sequences are skipped with a warning; intermediate groups are
/// created on demand (labelled `+<key>`).
pub fn apply_overrides<'a, I>(mut tree: LeaderNode, overrides: I) -> LeaderNode
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    for (seq, action_id) in overrides {
        let keys: Vec<char> = seq
            .split_whitespace()
            .filter_map(|t| {
                let mut chars = t.chars();
                let c = chars.next()?;
                chars.next().is_none().then_some(c)
            })
            .collect();
        if keys.is_empty() || keys.len() != seq.split_whitespace().count() {
            tracing::warn!("[leader] ignoring invalid sequence {seq:?} (single-char keys only)");
            continue;
        }
        if action_id.eq_ignore_ascii_case("none") {
            remove_at(&mut tree, &keys);
            continue;
        }
        let Some(action) = LeaderAction::from_id(action_id) else {
            tracing::warn!("[leader] ignoring unknown action id {action_id:?} for {seq:?}");
            continue;
        };
        insert_at(&mut tree, &keys, action);
    }
    tree
}

/// Caption for on-demand groups created by overrides; `[leader.labels]`
/// renames them (and any built-in group).
fn synth_group_label(key: char) -> std::borrow::Cow<'static, str> {
    std::borrow::Cow::Owned(format!("+{key}"))
}

/// Apply `[leader.labels]` overrides: each entry maps the key sequence of a
/// GROUP (e.g. `"f"`, or `"y z"` for a nested one) to its caption. Unknown
/// sequences and leaves are skipped with a warning.
pub fn apply_labels<'a, I>(mut tree: LeaderNode, labels: I) -> LeaderNode
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    for (seq, label) in labels {
        let keys: Vec<char> = seq
            .split_whitespace()
            .filter_map(|t| {
                let mut chars = t.chars();
                let c = chars.next()?;
                chars.next().is_none().then_some(c)
            })
            .collect();
        if keys.is_empty() || keys.len() != seq.split_whitespace().count() {
            tracing::warn!("[leader.labels] ignoring invalid sequence {seq:?}");
            continue;
        }
        let mut node = Some(&mut tree);
        for key in &keys {
            node = node.and_then(|n| match n {
                LeaderNode::Group { children, .. } => children
                    .iter_mut()
                    .find(|(k, _)| k == key)
                    .map(|(_, child)| child),
                LeaderNode::Leaf { .. } => None,
            });
        }
        match node {
            Some(LeaderNode::Group { label: slot, .. }) => {
                *slot = std::borrow::Cow::Owned(label.to_string());
            }
            _ => tracing::warn!("[leader.labels] {seq:?} is not a group; ignored"),
        }
    }
    tree
}

fn insert_at(node: &mut LeaderNode, keys: &[char], action: LeaderAction) {
    let LeaderNode::Group { children, .. } = node else {
        return; // a leaf can't be descended into; overrides target groups
    };
    let (head, rest) = (keys[0], &keys[1..]);
    if rest.is_empty() {
        let leaf = LeaderNode::Leaf {
            label: action.default_label(),
            action,
        };
        if let Some((_, child)) = children.iter_mut().find(|(k, _)| *k == head) {
            if matches!(child, LeaderNode::Group { .. }) {
                // Loud: a one-key override replacing a whole group is more
                // often a typo (`"f"` for `"f f"`) than an intent.
                tracing::warn!(
                    "[leader.bind] key {head:?} replaces an entire group with \
                     a single action — its sub-bindings are gone"
                );
            }
            *child = leaf;
        } else {
            children.push((head, leaf));
        }
        return;
    }
    // Descend, creating (or replacing a leaf with) a group as needed.
    let needs_group = !matches!(
        children.iter().find(|(k, _)| *k == head),
        Some((_, LeaderNode::Group { .. }))
    );
    if needs_group {
        let group = LeaderNode::Group {
            label: synth_group_label(head),
            children: Vec::new(),
        };
        if let Some((_, child)) = children.iter_mut().find(|(k, _)| *k == head) {
            *child = group;
        } else {
            children.push((head, group));
        }
    }
    let (_, child) = children
        .iter_mut()
        .find(|(k, _)| *k == head)
        .expect("just ensured");
    insert_at(child, rest, action);
}

fn remove_at(node: &mut LeaderNode, keys: &[char]) {
    let LeaderNode::Group { children, .. } = node else {
        return;
    };
    let (head, rest) = (keys[0], &keys[1..]);
    if rest.is_empty() {
        children.retain(|(k, _)| *k != head);
        return;
    }
    if let Some((_, child)) = children.iter_mut().find(|(k, _)| *k == head) {
        remove_at(child, rest);
        // Drop a group emptied by the removal.
        if matches!(child, LeaderNode::Group { children, .. } if children.is_empty()) {
            children.retain(|(k, _)| *k != head);
        }
    }
}

/// What feeding a key into a pending sequence produced.
#[derive(Debug, PartialEq, Eq)]
pub enum LeaderOutcome {
    /// Stepped into a group; sequence still pending.
    Descended,
    /// A leaf fired.
    Fired(LeaderAction),
    /// The key matched nothing; sequence stays where it was (gentle no-op).
    Invalid,
    /// Sequence cancelled (Esc).
    Cancelled,
    /// Stepped up one level (Backspace); pending unless at the root… in
    /// which case it cancels.
    SteppedUp,
    /// A key with no leader meaning (arrows, function keys, …): swallowed,
    /// the sequence stays pending.
    Swallowed,
    /// A Ctrl chord: not the leader's. The engine is unchanged; the caller
    /// cancels the sequence and dispatches the chord normally.
    Passed,
}

/// The pending-sequence state machine. `start()` arms it; `feed()` walks the
/// tree. Not pending = idle, all keys flow normally.
pub struct LeaderEngine {
    tree: LeaderNode,
    /// Keys pressed since the gateway, in order. Empty = at the root.
    path: Vec<char>,
    /// When the sequence was last advanced — the which-key overlay reveals
    /// itself when `now - since > timeout` (phase 06).
    since: Option<Instant>,
}

impl LeaderEngine {
    pub fn new() -> Self {
        Self::with_tree(leader_tree())
    }

    /// Build the engine over a configured tree (defaults + `[leader]`
    /// overrides) — the same tree the which-key overlay, the cheatsheet,
    /// and the command palette must read.
    pub fn with_tree(tree: LeaderNode) -> Self {
        Self {
            tree,
            path: Vec::new(),
            since: None,
        }
    }

    /// The tree the engine walks — single source for every surface that
    /// documents it.
    pub fn tree(&self) -> &LeaderNode {
        &self.tree
    }

    pub fn is_pending(&self) -> bool {
        self.since.is_some()
    }

    /// The keys pressed since the gateway (for the which-key header).
    pub fn path(&self) -> &[char] {
        &self.path
    }

    /// When the pending sequence last advanced, for hesitation detection.
    pub fn pending_since(&self) -> Option<Instant> {
        self.since
    }

    /// The node the sequence currently sits on (root when just started).
    pub fn current_node(&self) -> &LeaderNode {
        let mut node = &self.tree;
        for key in &self.path {
            match node.child(*key) {
                Some(next) => node = next,
                None => break,
            }
        }
        node
    }

    /// Arm the engine: the gateway was pressed.
    pub fn start(&mut self) {
        self.path.clear();
        self.since = Some(Instant::now());
    }

    /// Disarm without firing.
    pub fn cancel(&mut self) {
        self.path.clear();
        self.since = None;
    }

    /// Feed a printable key into the pending sequence.
    pub fn feed(&mut self, key: char) -> LeaderOutcome {
        debug_assert!(self.is_pending());
        match self.current_node().child(key) {
            Some(LeaderNode::Leaf { action, .. }) => {
                let action = *action;
                self.cancel();
                LeaderOutcome::Fired(action)
            }
            Some(LeaderNode::Group { .. }) => {
                self.path.push(key);
                self.since = Some(Instant::now());
                LeaderOutcome::Descended
            }
            None => {
                // The user is clearly hesitating — restart the reveal timer
                // so the which-key overlay (phase 06) can help.
                self.since = Some(Instant::now());
                LeaderOutcome::Invalid
            }
        }
    }

    /// One key of a pending sequence, terminal-neutrally — the one key feed
    /// both frontends use. Esc cancels, Backspace steps up, a character
    /// without Ctrl walks the tree ([`Self::feed`]); a Ctrl chord is
    /// [`LeaderOutcome::Passed`] back, and anything else is swallowed. Esc and
    /// Backspace act whatever modifiers are held.
    pub fn key(&mut self, key: KeyInput) -> LeaderOutcome {
        match key.key {
            Key::Esc => {
                self.cancel();
                LeaderOutcome::Cancelled
            }
            Key::Backspace => self.step_up(),
            Key::Char(_) if key.mods.ctrl => LeaderOutcome::Passed,
            Key::Char(c) => self.feed(c),
            _ => LeaderOutcome::Swallowed,
        }
    }

    /// Step up one level (Backspace). At the root this cancels.
    pub fn step_up(&mut self) -> LeaderOutcome {
        if self.path.pop().is_some() {
            self.since = Some(Instant::now());
            LeaderOutcome::SteppedUp
        } else {
            self.cancel();
            LeaderOutcome::Cancelled
        }
    }
}

impl Default for LeaderEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_sequence_fires_leaf() {
        let mut e = LeaderEngine::new();
        e.start();
        assert_eq!(e.feed('o'), LeaderOutcome::Descended);
        assert_eq!(
            e.feed('f'),
            LeaderOutcome::Fired(LeaderAction::OpenDrawer(DrawerView::Files))
        );
        assert!(!e.is_pending());
    }

    #[test]
    fn invalid_key_keeps_sequence_pending() {
        let mut e = LeaderEngine::new();
        e.start();
        assert_eq!(e.feed('x'), LeaderOutcome::Invalid);
        assert!(e.is_pending());
        assert_eq!(e.feed('o'), LeaderOutcome::Descended);
    }

    #[test]
    fn backspace_steps_up_then_cancels() {
        let mut e = LeaderEngine::new();
        e.start();
        e.feed('f');
        assert_eq!(e.step_up(), LeaderOutcome::SteppedUp);
        assert!(e.is_pending());
        assert_eq!(e.step_up(), LeaderOutcome::Cancelled);
        assert!(!e.is_pending());
    }

    /// The neutral key feed: Esc cancels, Backspace steps up (and cancels at
    /// the root), a char walks the tree, an unknown char is Invalid and stays
    /// pending, a Ctrl chord is passed back untouched, and other keys are
    /// swallowed.
    #[test]
    fn key_feed_table() {
        use crate::logic::input::{KeyInput as K, Mods};
        let mut e = LeaderEngine::new();
        e.start();
        assert_eq!(e.key(K::plain(Key::Backspace)), LeaderOutcome::Cancelled);
        assert!(!e.is_pending(), "Backspace at the root cancels");

        e.start();
        assert_eq!(e.key(K::plain(Key::Char('z'))), LeaderOutcome::Invalid);
        assert!(e.is_pending());
        assert_eq!(e.key(K::ctrl('f')), LeaderOutcome::Passed);
        assert!(
            e.is_pending(),
            "a passed chord leaves the engine to the caller"
        );
        assert_eq!(e.key(K::plain(Key::Down)), LeaderOutcome::Swallowed);
        assert_eq!(e.key(K::plain(Key::Char('o'))), LeaderOutcome::Descended);
        assert_eq!(e.key(K::plain(Key::Backspace)), LeaderOutcome::SteppedUp);
        assert_eq!(e.key(K::plain(Key::Char('o'))), LeaderOutcome::Descended);
        assert_eq!(
            e.key(K::new(Key::Char('f'), Mods::ALT)),
            LeaderOutcome::Fired(LeaderAction::OpenDrawer(DrawerView::Files)),
            "only Ctrl makes a char a chord"
        );

        e.start();
        e.key(K::plain(Key::Char('f')));
        assert_eq!(
            e.key(K::new(Key::Esc, Mods::SHIFT)),
            LeaderOutcome::Cancelled
        );
        assert!(!e.is_pending());
    }

    #[test]
    fn cancel_disarms() {
        let mut e = LeaderEngine::new();
        e.start();
        e.feed('n');
        e.cancel();
        assert!(!e.is_pending());
        assert!(e.path().is_empty());
    }

    #[test]
    fn vault_w_is_the_wiki_setup_leaf() {
        let mut e = LeaderEngine::new();
        e.start();
        e.feed('v');
        assert_eq!(
            e.feed('w'),
            LeaderOutcome::Fired(LeaderAction::VaultWikiSetup)
        );
        assert_eq!(LeaderAction::VaultWikiSetup.id(), "vault.wiki-setup");
        let tree = leader_tree();
        let leaf = tree.child('v').and_then(|g| g.child('w')).unwrap();
        assert_eq!(leaf.label(), "set up wiki");
        assert_eq!(LeaderAction::VaultWikiSetup.default_label(), "set up wiki");
    }

    #[test]
    fn tree_matches_spec_groups() {
        let tree = leader_tree();
        let groups: Vec<char> = tree.children().iter().map(|(k, _)| *k).collect();
        assert_eq!(
            groups,
            vec![
                'f', 'n', 'l', 'o', 'g', 'v', 'w', 'm', 't', 'a', 'p', 'q', '?', '1', '2', '3',
                '4', '5', '6', '7', '8', '9'
            ]
        );
        // Doubled letters fire the group's most-common action.
        let mut e = LeaderEngine::new();
        e.start();
        e.feed('f');
        assert_eq!(e.feed('f'), LeaderOutcome::Fired(LeaderAction::FindFiles));
        e.start();
        e.feed('n');
        assert_eq!(e.feed('n'), LeaderOutcome::Fired(LeaderAction::NoteNew));
    }

    #[test]
    fn the_ask_group_has_a_lint_wiki_leaf() {
        let tree = leader_tree();
        let group = tree.child('a').expect("+ask group");
        assert!(matches!(
            group.child('l'),
            Some(LeaderNode::Leaf {
                label: "lint wiki",
                action: LeaderAction::AskLint
            })
        ));
        assert_eq!(LeaderAction::AskLint.id(), "ask.lint");
        assert_eq!(LeaderAction::AskLint.default_label(), "lint wiki");
        assert_eq!(
            LeaderAction::from_id("ask.lint"),
            Some(LeaderAction::AskLint)
        );
    }

    #[test]
    fn the_ask_group_has_an_ingest_leaf() {
        let tree = leader_tree();
        let group = tree.child('a').expect("+ask group");
        assert!(matches!(
            group.child('i'),
            Some(LeaderNode::Leaf {
                label: "ingest",
                action: LeaderAction::AskIngest
            })
        ));
        assert_eq!(LeaderAction::AskIngest.id(), "ask.ingest");
        assert_eq!(LeaderAction::AskIngest.default_label(), "ingest");
        assert_eq!(
            LeaderAction::from_id("ask.ingest"),
            Some(LeaderAction::AskIngest)
        );
    }

    #[test]
    fn the_note_group_has_a_clip_web_page_leaf() {
        let tree = leader_tree();
        let group = tree.child('n').expect("+note group");
        assert!(matches!(
            group.child('c'),
            Some(LeaderNode::Leaf {
                label: "clip web page",
                action: LeaderAction::NoteClip
            })
        ));
        assert_eq!(LeaderAction::NoteClip.id(), "note.clip");
        assert_eq!(LeaderAction::NoteClip.default_label(), "clip web page");
    }

    #[test]
    fn overrides_remap_add_and_remove() {
        let tree = apply_overrides(
            leader_tree(),
            [
                ("o f", "find.files"),    // remap an existing leaf
                ("x", "note.daily"),      // add a new top-level leaf
                ("y z", "vault.theme"),   // add under a new on-demand group
                ("g p", "none"),          // remove a leaf
                ("bad seq!", "note.new"), // invalid (multi-char key) → skipped
                ("A", "no.such.action"),  // unknown id → skipped
            ],
        );
        let mut e = LeaderEngine::with_tree(tree);

        e.start();
        e.feed('o');
        assert_eq!(e.feed('f'), LeaderOutcome::Fired(LeaderAction::FindFiles));

        e.start();
        assert_eq!(e.feed('x'), LeaderOutcome::Fired(LeaderAction::NoteDaily));

        e.start();
        assert_eq!(e.feed('y'), LeaderOutcome::Descended);
        assert_eq!(e.feed('z'), LeaderOutcome::Fired(LeaderAction::VaultTheme));

        e.start();
        e.feed('g');
        assert_eq!(e.feed('p'), LeaderOutcome::Invalid); // removed

        e.start();
        assert_eq!(e.feed('A'), LeaderOutcome::Invalid); // unknown id skipped
    }

    #[test]
    fn labels_rename_groups_including_synth_ones() {
        let tree = apply_overrides(leader_tree(), [("y z", "vault.theme")]);
        let tree = apply_labels(
            tree,
            [
                ("f", "+search"), // rename a built-in group
                ("y", "+mine"),   // rename an override-created group
                ("n n", "+nope"), // a leaf → warned + ignored
                ("zz", "+bad"),   // invalid sequence → ignored
            ],
        );
        let find = tree.children().iter().find(|(k, _)| *k == 'f').unwrap();
        assert_eq!(find.1.label(), "+search");
        let mine = tree.children().iter().find(|(k, _)| *k == 'y').unwrap();
        assert_eq!(mine.1.label(), "+mine");
        // Leaf labels untouched.
        let note = tree.children().iter().find(|(k, _)| *k == 'n').unwrap();
        let nn = note.1.children().iter().find(|(k, _)| *k == 'n').unwrap();
        assert_eq!(nn.1.label(), "new");
    }

    /// Every action reachable through the default tree must resolve through
    /// `from_id` — catches a new leaf variant missing its `ALL` entry, which
    /// would silently break `[leader.bind]` overrides for it.
    #[test]
    fn every_tree_leaf_is_id_addressable() {
        fn walk(node: &LeaderNode, out: &mut Vec<LeaderAction>) {
            for (_, child) in node.children() {
                match child {
                    LeaderNode::Leaf { action, .. } => out.push(*action),
                    LeaderNode::Group { .. } => walk(child, out),
                }
            }
        }
        let mut leaves = Vec::new();
        walk(&leader_tree(), &mut leaves);
        for action in leaves {
            assert_eq!(
                LeaderAction::from_id(action.id()),
                Some(action),
                "{action:?} (id {:?}) missing from LeaderAction::ALL",
                action.id()
            );
        }
    }

    #[test]
    fn action_ids_round_trip() {
        for action in LeaderAction::ALL {
            assert_eq!(
                LeaderAction::from_id(action.id()),
                Some(action),
                "id round-trip failed for {action:?}"
            );
        }
        assert_eq!(LeaderAction::from_id("help"), Some(LeaderAction::Help));
        assert_eq!(LeaderAction::from_id("nope"), None);
        // Every id is lowercase words joined by hyphens, with dots between the
        // group and the name.
        for action in LeaderAction::ALL {
            let id = action.id();
            assert!(!id.contains('_'), "{id} must use hyphens");
        }
        // The old underscore spelling still resolves.
        assert_eq!(
            LeaderAction::from_id("note.new_directory"),
            Some(LeaderAction::NoteNewDirectory)
        );
        assert_eq!(LeaderAction::NoteNewDirectory.id(), "note.new-directory");
    }

    #[test]
    fn capital_letters_are_distinct_keys() {
        let mut e = LeaderEngine::new();
        e.start();
        e.feed('n');
        assert_eq!(e.feed('j'), LeaderOutcome::Fired(LeaderAction::NoteDaily));
        e.start();
        e.feed('n');
        assert_eq!(e.feed('D'), LeaderOutcome::Fired(LeaderAction::NoteDelete));
    }

    #[test]
    fn app_onboarding_round_trip_from_id() {
        assert_eq!(
            LeaderAction::from_id("app.onboarding"),
            Some(LeaderAction::AppOnboarding)
        );
        assert_eq!(LeaderAction::AppOnboarding.id(), "app.onboarding");
    }

    #[test]
    fn note_save_and_app_quit_round_trip_from_id() {
        assert_eq!(
            LeaderAction::from_id("note.save"),
            Some(LeaderAction::NoteSave)
        );
        assert_eq!(
            LeaderAction::from_id("app.quit"),
            Some(LeaderAction::AppQuit)
        );
        assert_eq!(LeaderAction::NoteSave.id(), "note.save");
        assert_eq!(LeaderAction::AppQuit.id(), "app.quit");
    }

    /// Formatting lives here and nowhere else. `Ctrl+I` is byte `0x09` — the
    /// same byte as Tab — on every terminal without the kitty keyboard
    /// protocol, so a Ctrl chord could never be the route that works
    /// everywhere; and `Ctrl+B`/`Ctrl+S` working while `Ctrl+I` silently did
    /// not was the inconsistency worth removing. Leader keys are plain
    /// characters after the gateway and carry no such collision.
    #[test]
    fn format_actions_fire_from_the_text_group() {
        let mut e = LeaderEngine::new();
        for (key, expected) in [
            ('b', LeaderAction::TextBold),
            ('i', LeaderAction::TextItalic),
            ('s', LeaderAction::TextStrikethrough),
        ] {
            e.start();
            assert_eq!(e.feed('t'), LeaderOutcome::Descended, "`t` is a group");
            assert_eq!(e.feed(key), LeaderOutcome::Fired(expected));
        }
    }

    #[test]
    fn format_ids_round_trip() {
        for action in [
            LeaderAction::TextBold,
            LeaderAction::TextItalic,
            LeaderAction::TextStrikethrough,
        ] {
            assert_eq!(LeaderAction::from_id(action.id()), Some(action));
        }
        assert_eq!(LeaderAction::TextBold.id(), "text.bold");
    }

    #[test]
    fn root_digits_jump_to_pinned_notes() {
        let mut e = LeaderEngine::new();
        for n in 1..=9u8 {
            e.start();
            let key = char::from(b'0' + n);
            assert_eq!(
                e.feed(key),
                LeaderOutcome::Fired(LeaderAction::PinnedJump(n))
            );
        }
        e.start();
        e.feed('f');
        assert_eq!(e.feed('p'), LeaderOutcome::Fired(LeaderAction::FindPinned));
        e.start();
        e.feed('m');
        assert_eq!(
            e.feed('p'),
            LeaderOutcome::Fired(LeaderAction::NoteTogglePin)
        );
    }

    #[test]
    fn pinned_ids_round_trip() {
        assert_eq!(LeaderAction::PinnedJump(3).id(), "pinned.3");
        assert_eq!(
            LeaderAction::from_id("pinned.9"),
            Some(LeaderAction::PinnedJump(9))
        );
        assert_eq!(LeaderAction::from_id("pinned.0"), None);
        assert_eq!(
            LeaderAction::from_id("find.pinned"),
            Some(LeaderAction::FindPinned)
        );
        assert_eq!(
            LeaderAction::from_id("this.toggle-pin"),
            Some(LeaderAction::NoteTogglePin)
        );
    }

    #[test]
    fn display_children_collapse_the_digit_run() {
        let tree = leader_tree();
        let rows = tree.display_children();
        let digits: Vec<&DisplayChild> = rows.iter().filter(|r| r.keys == "1–9").collect();
        assert_eq!(digits.len(), 1, "nine digit leaves collapse to one row");
        assert_eq!(digits[0].label, "pinned note");
        assert!(!digits[0].is_group);
        assert!(!rows.iter().any(|r| r.keys == "2"), "no per-digit rows");
        // Non-digit rows are untouched.
        assert!(rows.iter().any(|r| r.keys == "f" && r.is_group));
        assert!(rows.iter().any(|r| r.keys == "p" && !r.is_group));
        // A group without the run passes through one row per child.
        let find = tree.child('f').unwrap();
        assert_eq!(find.display_children().len(), find.children().len());
    }

    #[test]
    fn n_p_fires_note_properties() {
        let mut e = LeaderEngine::new();
        e.start();
        e.feed('n');
        assert_eq!(
            e.feed('p'),
            LeaderOutcome::Fired(LeaderAction::NoteProperties)
        );
        assert_eq!(LeaderAction::NoteProperties.id(), "note.properties");
        assert_eq!(
            LeaderAction::from_id("note.properties"),
            Some(LeaderAction::NoteProperties)
        );
    }
}
