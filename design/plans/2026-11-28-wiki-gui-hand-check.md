# Hand check of the Wiki section and the palette row

Run this once in a real window. The tests cover the logic. Nobody saw the screen yet.

## Setup

A debug build uses its own folder, `kimun_debug`, so it never reads your real notes or configuration.

1. Make a scratch folder: `mkdir -p /tmp/wikicheck`.
2. Start the app: `cargo run -p kimun-gui`.
3. Add `/tmp/wikicheck` as a workspace. Use the setup assistant, or Preferences, Workspaces.

For each step, write down what you see. If the text differs from the text in quotes, mark the step as failed.

## A. The section

1. Open Preferences. The section list has Wiki right after Server.
2. Open Wiki. The state line reads "This vault is not a wiki."
3. The five fields show `/sources`, `/wiki`, `/wiki/log.md`, `/wiki/schema.md`, and `summary, sources, updated`. The labels are "Sources folder", "Wiki folder", "Log note", "Schema note", and "Required properties".
4. The button reads "Set up wiki". No effect note shows.

## B. Set up

1. Press "Set up wiki". Result lines show `Created folder /sources.`, `Created folder /wiki.`, `Created note /wiki/schema.md.`, and `Created note /wiki/log.md.`
2. The state line now reads "This vault is a wiki." The button now reads "Apply".
3. Close Preferences. The files list shows the folders `sources` and `wiki`. The wiki folder holds `schema` and `log`. Open `schema` and read it. It lists `summary`, `sources`, and `updated`.

## C. Change the layout

1. Open Preferences, Wiki. Type `raw` in "Sources folder".
2. An effect note shows: "Notes in /sources stay where they are and are no longer protected. /raw is the new protected folder." A second line says that the schema note keeps its text.
3. Press "Apply". A result line shows `Created folder /raw.` Close Preferences. The files list shows `raw` and still shows `sources`.
4. Open the section again. Type `/raw/x` in "Wiki folder". An error shows and the button is disabled. Type `atlas` instead. "Log note" changes to `/atlas/log.md` and "Schema note" to `/atlas/schema.md`.
5. Type a new log path by hand. Then change "Wiki folder" again. The log path you typed stays.
6. Put `owner` in "Required properties", next to the others. Apply. Open the old note `/wiki/schema`. It did NOT change, because Kimün never rewrites a schema note. Open the new note `/atlas/schema`. It is new, and its property list includes `owner`.

## D. Edits stay

1. Type something in a field. Do not apply. Open another section, for example Display, and come back. Your text is still there.
2. Apply, or clear the edits by typing the saved text back. Leave and come back. The section shows the saved values.

## E. Repair

1. Close the app. In a file manager, delete the folder `/tmp/wikicheck/atlas`. Start the app, then open Preferences, Wiki.
2. Press "Apply" with no change. Result lines show `Created folder /atlas.` and the notes. The files list shows the folder again.

## F. The palette row

Use a second scratch vault, `/tmp/wikicheck2`, for a plain vault. Switch to it in Preferences, Workspaces.

1. Open the command palette and type `wiki`. The row "Set up wiki" shows. Run it. A message shows: "Wiki set up: created" followed by the list of what it created. The files list shows `sources` and `wiki` without any other action.
2. Run it again. The message reads: "This vault is already a wiki. Change its folders in Preferences, Wiki."
3. Open `/tmp/wikicheck2/.kimun/wiki.toml` in a text editor and type garbage into it. Run the row. The message reads: "The wiki declaration has a mistake. Fix it in Preferences, Wiki." Nothing else changes.
4. Open Preferences, Wiki. The state line shows the message about the file, and the fields show the defaults. Press "Set up wiki". The file is replaced, and the state line reads "This vault is a wiki."

## G. Look and feel

1. Make the window narrow. The section list becomes a row of tabs, and the fields still fit.
2. Press Tab. The focus visits the five fields, then the button. Press Shift+Tab to go back. Press Enter in a field. If Apply is possible, Enter applies.
3. Try a light theme and a dark theme. Text and the effect note stay readable.
4. While a section action runs, nothing flickers or jumps.

## What to send back

For each failed step, send the step number and what you saw. Add a screenshot when you can. Also note anything that felt confusing, even a step that matches the text above. I fix the failures as small commits on this branch.
