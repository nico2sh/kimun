+++
title = "MCP Server"
weight = 22
+++

# MCP server

MCP (Model Context Protocol) is a standard way to connect an AI app to other tools. Kimün includes an MCP server. When your AI app needs it, the app starts it. You do not start it yourself.

## Set up

The MCP server runs in the `kimun` terminal app. If you installed only the desktop app, install the terminal app first. See [Installation](@/getting-started/installation.md). Then run `kimun --version` in a terminal to make sure that the command works. On Windows, open a new terminal after the install. If the AI app cannot start `kimun`, `claude mcp add` still succeeds, and the AI app shows no Kimün tools later.

For Claude Code, run this command:

```sh
claude mcp add kimun -- kimun mcp
```

For another app, run this command:

```sh
kimun mcp --print-config
```

It prints the settings to add to your AI app. The JSON block goes to standard output. Copy it into the settings of the app. The `claude mcp add` line goes to standard error, so you can send standard output straight into a settings file. The output names the program as `kimun`. If `kimun` on your path is a different program, or is not on your path, the output shows the full path instead.

```json
{
  "mcpServers": {
    "kimun": {
      "command": "kimun",
      "args": ["mcp"]
    }
  }
}
```

Then restart your AI app.

## Which vault the server opens

When the AI app starts the server, the server opens the current workspace. It keeps that workspace until the AI app stops it. To serve another workspace, run `kimun workspace use <name>`, then restart the AI app.

You can also give the server its own configuration file. Put `--config` and the path of the file before `mcp`, for example `claude mcp add kimun -- kimun --config ~/work.toml mcp`. The output of `kimun mcp --print-config` does not include `--config`, so add it to the `args` list yourself. In the `args` list, write the full path of the file, because `~` does not expand there. If the file does not exist, Kimün writes a new configuration file with no workspace at that path. The server then stops with the error `No workspace configured. Run 'kimun' to set up a workspace.`, and the AI app shows no Kimün tools.

When its own tools change notes, the server keeps its search index in step. If notes change outside these tools, the index goes stale, and search can miss notes. For example, the editor of another app, a sync tool, or an AI app that writes files with its own file tools can cause this. Run `kimun workspace reindex`, then restart the AI app. If the server uses `--config`, put the same flag before `workspace`, for example `kimun --config ~/work.toml workspace reindex`.

## Tools

These are the tools:

- `search_notes` searches by words, labels, properties, and links. It also filters by date, with `date_from`, `date_to`, and `date_key`.
- `get_chunks` reads one section of a note. Give it a heading name in `section`, and it returns the text under that heading. An empty `section` lists the headings. `show_note` reads a whole note.
- `list_notes` lists the notes in a folder.
- `get_backlinks` and `get_outlinks` show which notes link to a note, and which notes it links to.
- `get_properties`, `set_property`, and `remove_property` read and change the properties of a note.
- `create_note`, `append_note`, `replace_in_note`, `overwrite_note`, and `delete_note` write notes.
- `rename_note` and `move_note` rename or move a note. Kimün updates the links in your other notes.
- `journal` adds to your journal. `quick_note` saves a note to your inbox.
- `vault_info` gives today's date, the date keys, and whether the vault is a [wiki](@/using-kimun/wiki.md).
- `wiki_init`, `wiki_check`, `wiki_catalogue`, `wiki_stamp`, `wiki_index`, and `wiki_clip` work with a wiki. They do the same as the `kimun wiki` commands. After a writing tool changes a note in the wiki folder, Kimün rewrites the `index.md` files of the wiki. `wiki_clip` is the only tool that reaches the network. It saves a web page as a source, and it refuses addresses that are not public https addresses. See [Wiki](@/using-kimun/wiki.md).

`search_notes` has two forms. With `query`, it searches the words, with stems and synonyms, and gives the best match first. With `queries`, the AI app gives 4 to 10 short variants of one question. Kimün searches all of them, merges the results into one list, and shows which lists found each note (`matched_by: q1, q3`: `q1` is the first variant). When a note has a card, it shows the card summary of the note. If the evidence is thin, the list starts with `weak: true`, and the AI app searches again with other variants. Kimün makes no call to a language model: the AI app writes the variants.

`write_card` saves a card for a note: a summary, keywords, questions and entities. The AI app writes the card after it reads a note that has none, with the `source_hash` that `show_note` prints. Cards help search find a note by meaning. Set `write_cards = false` in `.kimun/retrieval.toml` in the vault to turn this off. The tool then says so, and the AI app stops calling it.

The server also lists each note as a resource, with an address such as `note://journal/2026-12-07.md`. An AI app that shows resources can open a note this way.

Tell the AI app dates as `YYYY-MM-DD`. The AI app works out phrases such as "last week" itself. Both ends of a date range count.

## Wiki state

The tool `vault_info` ends with the wiki state. A vault that is not a wiki gives the line `wiki: not declared`. A wiki gives the line `wiki: declared` and then the folders, the log note, the schema note, and the required properties. If the declaration file has a mistake, the tool gives one line that names the mistake, and the rest of the reply stays the same. The AI app reads the schema note before it writes a page.

## Safe writes

Your AI app can ask you before it changes or deletes anything. Kimün also saves a backup of the old text first. See [Backups](@/using-kimun/cli.md#backups).

The tools `create_note`, `append_note`, `overwrite_note`, `delete_note`, `rename_note`, `move_note` and `journal` follow the same rules as the changes that Ask makes:

- They always save a backup first, even when backups are off for the vault.
- They refuse to change a source in the [wiki](@/using-kimun/wiki.md) sources folder. `create_note` can still save a new source.
- `overwrite_note` and `delete_note` refuse a wiki page changed outside these tools. Change it in the editor, or in small steps with `replace_in_note`.
- `overwrite_note` refuses text that removes the properties block of a note. `overwrite_note`, `create_note`, and `append_note` on a new or empty note refuse properties that do not parse.
- `overwrite_note` on a note that does not exist fails with "not found". Use `create_note` for a new note.
- A wiki page that these tools or `replace_in_note` write gets a `generated` stamp by `mcp`. `replace_in_note` keeps the old stamp on a page changed outside these tools, so that page stays protected.

## No other program needed

The MCP server needs no other program. Search, cards and the wiki tools all run on the index on this computer. Earlier versions could use a separate Kimün server for search by meaning. That server and its tool are gone.

## Guidance for the AI

The MCP server sends your AI app a short method for answering questions about your notes. The `kimun-ask` [skill](@/using-kimun/ai-skills.md) holds the full method, with recipes.

## Prompts

The server also offers ready-made requests for a journal review, a weekly review, and sorting your inbox.

You can keep the desktop or terminal app open while the AI works.
