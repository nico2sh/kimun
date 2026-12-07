# Warn when the terminal app version differs: design

Date: 2026-12-07. Status: draft, waiting for approval.

## Intent

If the installed terminal app (`kimun`) reports a different version, the desktop app warns the user at launch. The glossary calls this a terminal app mismatch (see `CONTEXT.md`, GUI).

The reason is a real failure from 2026-12-07. A desktop app built that morning read index format 0.20. The installed terminal app was 0.24.8, older than the newer-index guard (`DBError::IndexNewer`). It treated the 0.20 index as outdated and rebuilt it as format 0.19. The open desktop app then got empty query results with no error. Every folder showed "0 notes", and note autocomplete stopped working.

From 0.25 on, every build refuses a newer index, so a mismatch gives an error instead of a silent rebuild. The user chose not to change the index code. The user still wants a warning, because an error about the index does not tell the user that the cause is a second app.

## Goals

- At launch, the desktop app tells the user that the two versions differ.
- The warning says what to do for each direction.
- A user who keeps a mismatch on purpose can silence the warning for that pair of versions.
- The Preferences row about the terminal app gives a hint in both directions.

## Non-goals

- The desktop app does not install or update the terminal app. This rule comes from the terminal app row feature (2026-11-22) and stays.
- No change to the index code, the index format, or `DBError::IndexNewer`.
- No comparison of index formats. The terminal app cannot report its index format.
- No periodic check while the app runs.

## Anti-goals

- A warning for two apps from the same release. Releases ship in lockstep, so a correct install must never warn.
- A warning that shows for an unknown or missing terminal app. That is not a mismatch, and a false alarm teaches the user to ignore the toast.
- A warning that the user cannot turn off for a mismatch they keep on purpose. An example is a developer who runs a desktop app built from source.

## Constraints

- End-user text says "terminal app" and "desktop app", never "CLI" or "GUI" (`CONTEXT.md`, GUI).
- The lookup starts a process and can take up to 2 seconds. It must run on tokio's blocking pool, never on the UI thread.
- Under `cfg(test)`, the window has no real lookup. A test never starts a process on the machine.
- Host file writes go through `kimun_core::system` (`replace_atomically`), as `update_state.toml` does.
- The GUI has no users yet, so its behavior can change freely.

## Approaches

Two ways to build the check were considered.

1. A separate launch check that extends the terminal app module (`gui/src/workspace/terminal_app.rs`). The rules live in `logic::update`, next to `terminal_app_text`. This one was picked.
2. The check inside the update flow's state machine (`UpdateMachine`), because both run at launch. It was rejected. That machine handles releases, throttling, and installs, and the mismatch has nothing to do with them. It also ties the warning to the `update_check` setting.

A third idea compared index formats instead of versions. It was dropped, because the terminal app cannot report its index format and the index code stays unchanged.

## Design

### What counts as a mismatch

The lookup is `kimun_notes::update::detect_terminal_app`, unchanged. A mismatch needs all of these conditions:

1. The lookup returns `TerminalApp::Installed { version }`.
2. Both that version and the desktop app's version (`kimun_notes::update::CURRENT_VERSION`) parse as plain `X.Y.Z` with `parse_version`.
3. The two parsed versions differ in any part, including the patch number.

`NotInstalled`, `VersionUnknown`, a version that does not parse, and a failed lookup task give no warning. The direction comes from the compare: the terminal app is older or newer than the desktop app.

### When the check runs

The check runs once per launch, at the same point as the update check (`Workspace::check_updates_on_start`). That point is after the window enters what it starts on, and never while the setup assistant has the window. When the assistant finishes and the vault opens, the check runs. The check ignores the `update_check` setting, because that setting is about new releases.

The check is independent of the update check. It has its own "done" flag, and a failure of one does not stop the other.

### The toast

If the check finds a mismatch that is not dismissed, the window shows one error-style toast (red), because the problem can hide all notes. The text has one sentence for the cause and one for the fix:

```
Older terminal app:
The terminal app is 0.24.8, but this app is 0.26.0. Different versions can
break the notes index. Run `kimun update` in a terminal.

Newer terminal app:
The terminal app is 0.27.0, but this app is 0.26.0. Different versions can
break the notes index. Check for updates in Preferences > Display.
```

The words live in `logic::update`, next to `terminal_app_text`, so that the logic tests cover them.

The toast has the kit's close button and one action, "Do not warn for these versions". It stays until the user closes it or clicks the action. It does not close after `ACTION_TOAST_LIFETIME`. Today `flash_actionable` always starts that ten-second timer, so the window needs a variant without the timer. The kit never hides a toast with an action on its own.

The close button hides the warning for this launch only. The warning returns at the next launch.

### Dismissal

The action "Do not warn for these versions" stores the pair (desktop app version, terminal app version) and closes the toast. At later launches, the check shows no toast for that exact pair. If either version changes, the pair no longer matches, and the warning returns.

The file keeps one pair. A new dismissal replaces the old one, like `dismissed_version` in `update_state.toml`. An older pair can never match again, because any version change brings the warning back.

The pair lives in a new file in the configuration directory, next to `update_state.toml`. Only the desktop app writes it. It does not go into `update_state.toml`, because the terminal app rewrites that file after each update check. An older terminal app does not know a new field, so its save drops that field. The older terminal app is the exact case that this warning is for, so the dismissal disappears.

The file follows the pattern of `UpdateState`: TOML with a do-not-edit header, a `load` that returns the empty default for a missing or unreadable file, and a `save` through `kimun_core::system::replace_atomically`. The code lives in the terminal app's `update` module (`tui/src/update/`), next to `state.rs`. Load and save run off the UI thread.

If the save fails, the warning toast closes, and an error toast says "Cannot save the choice: <reason>". The warning then returns at the next launch.

### Preferences

Preferences keeps its current behavior. It looks for the terminal app each time it opens, and it changes only its own row. It never shows the toast, and it does not close an open toast.

The row text (`terminal_app_text`) gains a hint for a newer terminal app:

```
Terminal app: 0.27.0 (this app is 0.26.0). Update this app with Check now.
```

The older-direction text stays: "Terminal app: 0.24.8 (this app is 0.26.0). Run `kimun update` to update it." `Check now` is the update button on the same Preferences page. A dismissal does not hide either hint, because Preferences reports facts.

### Documentation

- `CONTEXT.md`: the term "Terminal app mismatch" and the updated GUI paragraph. Both are done.
- `docs/content/using-kimun/desktop-app.md`: a short paragraph about the launch warning, the two fixes, and "Do not warn for these versions".
- `docs/content/getting-started/troubleshooting.md`: an entry for "every folder shows 0 notes" or "autocomplete finds no notes". It points to a terminal app mismatch and to `kimun update`.
- A release note line, written by the owner.

No ADR. The decision is easy to reverse and not surprising. This spec records why the dismissal uses its own file.

### Tests

The logic tests cover these cases:

- the mismatch rule, with older, newer, equal, patch-only, and unparseable versions
- `NotInstalled` and `VersionUnknown`
- the dismissed-pair rule
- the toast text and the row text for both directions

The state file tests cover a missing file, a corrupt file, a round trip, and replacement of the pair.

The GUI tests use the existing `TerminalAppLookup` seam (`set_terminal_app_lookup`) with a fake lookup. They cover these cases:

- One toast at launch for a mismatch.
- No toast for a match, a missing app, or an unknown version.
- No toast for a dismissed pair.
- The action stores the pair and closes the toast.
- A failed save shows the error toast.
- The toast does not close after ten seconds.
- The check runs with `update_check` off.
- The check waits for the setup assistant to finish.

The dismissal store needs a seam too, so that no test writes to the real configuration directory.

## Calls left to the builder

- The name of the new state file and of its field.
- How the toast is keyed, so that it never shows twice in one launch.
- The shape of the dismissal store seam.
- Whether the launch check and the Preferences row share one lookup result. They can stay separate, because Preferences already looks again on each open.

## Amendment, 2026-12-07: the row hint for a newer terminal app

The row hint for a newer terminal app changes from "Update this app with Check now." to "Check for updates with Check now.":

```
Terminal app: 0.27.0 (this app is 0.26.0). Check for updates with Check now.
```

The first text was not true on every install. `Check now` installs the update only on the script and direct channels. On the macOS bundle, it gives a download link. On Homebrew, cargo and unknown channels, it says to use the package manager. The new text is true on every channel, and it uses the same verb as the launch warning. The user approved the change on 2026-12-07.

## Amendment, 2026-12-07: the warning lifetime

The warning has no timer, as the Design section says. The window does not start the ten-second `ACTION_TOAST_LIFETIME` timer for it.

The window shows at most four flash toasts (`MAX_FLASH_TOASTS`). If four newer toasts appear, the oldest toast leaves the stack. The warning follows this rule like any other flash toast, so "stays until the user closes it or clicks the action" is not true in that case.

If four newer toasts push the warning out, the warning returns at the next launch, because the app stored no dismissal. The shared toast code stays as it is. A change to it affects every toast in the window, and the case needs four new toasts while the warning is open. The user approved this on 2026-12-07.
