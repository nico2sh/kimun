# Folder chooser: a location field, a ranked filter and a taller list

Status: design agreed on 2026-11-24 (a design interview with the user). Next: an
implementation plan, then the build on its own branch from the Keyboard work. The
glossary terms Folder chooser and Location field are in `CONTEXT.md`.
Reported by the user on 2026-11-24: "No way to type a path, so I have to scroll a lot
on directories with many files and subdirectories". The UI review of 2026-11-24 added
the taller list.

## What the Keyboard branch already changed in the chooser

- Files mode, off by default, used by the Import picker. It lists `.toml` files, folders
  and hidden folders. It hides hidden files.
- A folder or file icon in front of each name, and the accessible label names the kind.
- No `New folder…` button and no N key in files mode.
- The wheel over the list moves only the list. The page does not scroll with it.
- When the Keyboard section opens a chooser, it scrolls its pane to the bottom.

## Decisions

1. **One field.** The chooser gets one text field, the Location field. With nothing
   typed it shows the current folder. It replaces the plain path line.
2. **Path or filter by content.**
   - Text that starts with `~`, is a full path, or holds a path separator is a path. A
     relative path is read from the current folder. Core decides what a separator and a
     full path are. No `/` is written by hand. Core expands `~`, as in the Keyboard
     section.
   - Any other text is a filter.
3. **Enter on a path.** A folder opens in the list. It is not chosen: Ctrl+Enter chooses.
   In files mode, a path to a file with the right extension picks that file. In folder
   mode, a path to a file shows the message "That is a file, not a folder" under the field.
   A missing path shows the message "That folder does not exist" there.
   The chooser stays where it was. The message sits under the field. It goes at the next
   key. There is no Tab completion.
4. **Filter.** A fuzzy, ranked match through `nucleo`, like `file_ops::filter_directories`
   (the move dialog) and the palette. The best match is first and selected. A new helper
   on plain names goes in the toolkit-free logic layer, next to `filter_directories`. With
   an empty field the list stays alphabetical. In files mode the filter covers folders and
   files.
5. **Keyboard.**
   - On open, the field has the keyboard.
   - Up and Down move the selection from inside the field.
   - Enter opens the selected row, or goes to the typed path.
   - Ctrl+Enter chooses the current folder, as today.
   - Esc clears the text first. With an empty field it closes the chooser, the same order
     as the Keyboard filter.
   - Left and Right belong to the field's caret.
   - Alt+Up goes up one folder. So does Backspace in an empty field. The `Up` button stays.
   - The plain N shortcut goes. New folder is Ctrl+N and its button.
   - The hint lines change to match.
   - The GUI has no users yet, so changing these keys costs nothing.
6. **Height.** The list takes about 45 percent of the window height. The floor is today's
   14 rem and the ceiling is 36 rem. One rule in the shared chooser serves the setup
   assistant, Preferences > Workspaces and the Keyboard section. There is no setting.
7. **Keyboard section scroll.** The section keeps its scroll to the chooser. If the whole
   chooser does not fit in the pane, the pane shows the chooser's top, so the field and
   the list stay visible. Today it shows the bottom.
8. **Out of scope.** No last-folder memory. No home folder shortcut. `~` and Enter already
   go home.

## Cost and risk

- Shared file `gui/src/workspace/folder_chooser.rs` (about 700 lines), used by three hosts,
  so all three and their tests change. About 250 lines with tests, plus the logic helper.
- The key change touches the host key routing in the three hosts: the chooser handed its
  keys over from the host root before, and now a field holds the keyboard.
- Verdict: fix, as one piece. The field, the filter and the height are one change to the
  same panel.

## Test notes

- A headless test for each decision above, with RED first.
- Real events for the keys, as the Keyboard tests do.
- The wheel and height behavior need a window size in the test.
