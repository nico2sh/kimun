# M9 — Preferences, CFG view, theme picker, FILES sort default (GUI)

Order fixed by the user (2026-11-06): Preferences → CFG view → theme picker → FILES sort default persist. Workspace
management (create/rename/delete workspaces) is NOT a separate early slice: it ships inside Preferences > Workspaces, as in
the TUI. Builds on M8: `Workspace::reopen`, `persist_settings` (off-thread, `save_to_disk_if_parsable`), `switch_workspace`,
the full-window assistant mechanism and folder chooser (M8c: `OnboardingView`, `list_subdirs`, `create_subdir`),
`logic::workspaces`, runtime theme apply (`Workspace::apply_theme`), `EditorView::set_vim`.

## What the TUI has (survey)
`app_screen/preferences.rs` (1900 lines) + `components/preferences/*` (2900 lines): sidebar of 7 sections, content area,
footer "Esc Save & Close". State and rules live inside the ratatui section widgets; the screen copies them into `AppSettings`.
- **Workspaces:** list (name, path, current), switch, new (name → folder browser), rename, delete (y/n), change the selected
  workspace's path (folder browser; `set_workspace_path` flags a reindex when the vault moves).
- **Appearance:** theme list, selecting previews live.
- **Display:** nerd fonts (TUI), update check, mouse capture (TUI, applies next launch), leader which-key delay (0–2000 ms, step 50).
- **Sorting:** default sort field/order, journal sort field/order.
- **Indexing:** Fast reindex, Full reindex (confirm), inert without a vault.
- **Editor:** autosave interval (5–300 s, step 5), editor backend (plain/vim/nvim).
- **Server:** one URL field → `kimun_server_url` (empty = server features off).
- **Save flow:** Esc with changes → confirm Save/Discard; if the vault path changed → throwaway vault `recreate_index()` with a
  progress overlay (CaseConflict → VaultConflict overlay), then `PreferencesSaved` (app reopens vault); else `save_to_disk` +
  `PreferencesSaved`. `VaultConflict` opens Preferences with an error overlay.
- **CFG drawer view:** read-only summary (theme, leader key, preferences key, leader delay, config path) + launchers: `t`/Enter
  theme picker, `p` Preferences.
- **Theme picker** (leader `v c`): fuzzy-filter list of themes, moving the selection previews live, Enter persists, Esc reverts.
- **FILES sort dialog "save as default":** persists `default_sort_*` via `save_to_disk` (editor.rs ~1023–1057).

## Slices (each: brief → opus agent → my 7 gates → report → your manual gate)
**M9a — logic seam (TUI refactor, no behaviour change).** `tui/src/logic/preferences.rs` (toolkit-free): `PreferencesModel`
(draft of every setting above, built from `&AppSettings`; ranges/steps/cycle rules as constants; server-URL normalisation; leader
delay and autosave stepping; sort field/order cycling; workspace ops `add/rename/delete/switch/set_path` with the existing
validation and `WorkspaceConfig` calls; `dirty(&initial)`; `vault_path_changed()`; `apply(&mut AppSettings)`), the reindex runner
(`recreate_index` on a throwaway vault → typed outcome `Ok(duration) | Conflict(msg) | Failed(msg)`) and the save plan
(`NeedsReindex | SaveOnly`). TUI sections/screen delegate; all existing tests stay green (move logic tests to `logic`).

**M9b — GUI Preferences view.** Full-window view with a left section list (same mechanism and look as the onboarding assistant;
entered from `OpenPreferences`: leader/palette/CFG launcher, bound action). Sections in the TUI order, GUI-relevant settings only
(decision 2). Workspaces section with the full management flow (M8c folder chooser + name validation reused; delete = inline
confirm; "Switch" uses M8b). Indexing section buttons run Fast/Full (confirm) off the UI thread with progress; inert without a
vault. Appearance = theme list, live preview. Editor = autosave stepper + plain/vim (no nvim), Server = URL field.
Save semantics per decision 3. Split in two briefs if large: **M9b-1** shell + Appearance, Display, Sorting, Editor, Server,
save/discard/confirm and live apply; **M9b-2** Workspaces, Indexing, vault-path-change reindex flow, `VaultConflict` entry.
Live apply after Save without restart: theme (`apply_theme`), vim/plain (`set_vim`), autosave interval (the GUI timer), leader tree
+ which-key delay (`LeaderState`), server URL (rag restart via `PreferencesSaved` → M8b reopen); anything that needs a restart
says so in the control's help text (honestly, like M8c).

**M9c — CFG view + theme picker + entry points.** Replace the CFG "Coming soon" placeholder with the read-only summary and the two
launchers (theme picker, Preferences), clicks and keys as the TUI. Theme picker: kit dialog (modelled on the pinned/switcher
dialogs, fuzzy filter via the shared picker), live preview on selection, Enter persists through `persist_settings`, Esc reverts.
Leader `v c` and palette entry open it; leader `OpenPreferences` + a default chord for `OpenPreferences` (TUI default, if free);
remove the remaining `NOT_YET`s for these routes. The Appearance section reuses the same theme-apply helper.

**M9d — FILES sort "save as default".** The sort dialog's FILES target gets the TUI's "save as default" (decision from the M7
inventory: persist through a targeted settings write): sets `default_sort_field/order` in the shared settings, persisted via
`persist_settings`; later folder opens use it (TUI semantics in logic/files.rs). Journal sort default likewise if the TUI offers it.

## Decisions needed (recommendation first)
1. **Preferences surface.** Rec: full-window view with a section sidebar, like onboarding (large form, no stacked dialogs).
   Alternative: a big kit dialog.
2. **TUI-only settings.** Rec: hide nerd fonts and mouse capture in GUI Preferences (consistent with dropping nerd fonts from
   onboarding); the model still carries them untouched so the config round-trips. Alternative: show them as "terminal app only".
3. **Save semantics (decided, with the user's addition 2026-11-06).** Edit a draft; two explicit footer BUTTONS: `Save` (applies
   and persists, then closes) and `Cancel` (discards, then closes; asks "Discard your changes?" first when the draft is dirty).
   Closing is by button, never by Esc-saves-like-the-TUI: Esc never saves; Esc = the Cancel button (same dirty confirm). `Save`
   is disabled while the draft is clean or invalid. Theme previews live and reverts on Cancel.
4. **Vault path change.** Rec: same flow as the TUI (throwaway vault `recreate_index` with progress; CaseConflict reported in the
   view; only then persist + reopen). Alternative: persist first and let the normal reopen index it.
5. **Keyboard/help.** The M7 inventory parked "F1 key help → M9 (Preferences > Keyboard)". The TUI Preferences has no Keyboard
   section. Rec: not in M9; leave to M10 polish. Alternative: add a read-only "Keyboard" section listing the active chords.

## Rules (every brief)
NEVER run git write commands. GUI only reads files; all FS mutation in core / `kimun_core::system`; never hardcode `.md` or `/`;
`tui/src/logic` must not name UI crates or `crate::{components,app,app_screen}`; every file read async and off the UI thread.
Read `.agents/skills/gpui-kit/SKILL.md`, `references/coding-guides.md`, design guides. Never invent a GPUI API (grep
~/.cargo/registry/src/*/gpui-pre-0.3.11/, gpui-kit-0.9.0/, gpui-component-0.9.0/). No subagent spawning. Don't delete in /tmp or
example/. A new kit widget needs its colour roles in `gui/src/theme.rs apply_to_kit` + test. Build on the uncommitted tree; keep
skills-lock.json, config.toml, example/personal/ask/ out of anything. Gates: the 7 (fmt, clippy -D warnings, nextest,
rustdoc -D warnings, bench check, check-host-fs.py, check-logic-layer.sh). Reports: plans/m9/task-<slice>-report.md.
