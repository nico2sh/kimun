+++
title = "Semantic Search & Ask (Server)"
weight = 23
+++

# Semantic search and Ask

> This feature is experimental. It can change between releases.

Normal search finds exact words. The optional Kimün server adds two things:

- Semantic search finds notes by meaning. A search for "how do I deploy" also finds a note about the "release procedure".
- Ask answers a question in plain language, using your notes. The answer shows which notes it used.

You do not need the server to use Kimün. When you connect a server, the new views appear by themselves.

The server never reads your files. Kimün sends it the text of your notes. The server can run on your own computer, so your notes stay with you.

## Ask a question

1. Open ASK in the rail, or press `F6`.
2. Type a question and press `Enter`.
3. Read the answer. The markers `[1]`, `[2]` point to the notes that it used. Click a marker to see that note.
4. Type a follow-up question in the same box.

With an answer selected, press `y` to copy it, `e` to save it as a new note, or `r` to ask again. Ask needs a language model (LLM) that you set up in the server. Without one, you get semantic search only.

Ask can also answer questions about time, such as "what did I write last week?". It uses the dates of your notes. After you upgrade the server, Kimün sends your notes to it again once, so the server can store dates, tags and links. This takes a while on a large vault.

When the vault is a [wiki](@/using-kimun/wiki.md#ask-and-the-wiki), Kimün sends the facts of the wiki with each question in the optional field `vault_context`. An older server ignores the field, and a newer server without the field answers as before.

In a wiki, you can also ask Ask to [lint your wiki](@/using-kimun/wiki.md#lint-your-wiki). In any vault, you can [ingest a source](@/using-kimun/wiki.md#ingest-a-source) with the question `ingest <URL or note>`.

### Proposed changes

Ask can propose changes to your notes. It can create a note, add text to a note, rename or move a note, set a property, remove a property, or add one item to a list property. The proposals show in one card under the answer. The card has the title `Proposed changes`. It has one line for each change. A line shows its number (1 to 9), then `[x]` when the change is ticked or `[ ]` when it is not, then the change in plain words. For a new note or added text, the line shows the first line of the text. When the text is longer than that, the line also shows the number of characters. For a property, it shows the key and the value. For a list item, the line reads `Add "<item>" to <key> on <path>`. Below the lines are two chips, `Confirm` and `Dismiss`.

Nothing runs before you press `Confirm`. Read the lines first and untick the changes that you do not want.

In the terminal app, the keys act on the card of the selected answer. After you ask, the cursor stays in the question box, so press `Esc` first to leave it. When the selected answer has an open card, these keys work:

- `1` to `9` tick or untick the change with that number.
- `c` runs the ticked changes.
- `x` dismisses the card.

You can also click a line to tick or untick it, and click a chip to press it. A card holds at most 15 changes. To tick or untick line 10 to 15, click it.

If Ask proposed more than 15 changes, or a change that Kimün cannot use, the card shows a line such as `3 proposed items are hidden (over the limit of 15, or not valid)`. If no change is left to show, the card has only the `Dismiss` chip.

When you confirm, Kimün runs the ticked changes in the order that the card shows. The card lists new notes first, then the other changes, then the revises. A rename keeps its place. Kimün stops at the first change that fails. A failed revise therefore usually leaves the new notes and the other changes done. After the run, each line shows `done`, `failed:` with the reason, or `not run`. When you dismiss the card, it goes away and nothing changes. While the changes run, `r` does not ask again. While an answer is still coming or the changes run, `a n` does not start a new conversation. It shows `Ask is busy. Try again when the answer is done.` The `New` button of the desktop app is off then.

Before Ask changes a note, it makes a backup of the note. Backups are the way back, because the card has no undo button. A note that is open in the editor loads the change at once. If you typed in the note and did not save yet, the editor keeps your text. It tells you that the note changed on disk. When the editor saves your text, your text replaces the change.

An added list item works like this:

- When the key is missing or has no value, the item becomes a list of one.
- When the property is a list, Kimün adds the item at the end.
- When the property is one text value, it becomes a list of the old value and the item.
- When the value is a number, a yes or no, or a date, the line shows `failed:` with the reason.
- When the list already holds the item, Kimün does not add it again, and the line shows `done`. Letter case and spaces around the item do not count.
- When the list holds a link such as `[[name]]` without quotes, Kimün refuses the change. The message says to put quotes around the link.

Ask cannot see the result of a change in the same answer. To go on, ask a new question after the run.

The server must be new enough to send proposals. If the server is older, Ask shows no card. The desktop app shows the same card. See [Ask actions](@/using-kimun/desktop-app.md#ask-actions).

## Set up

Install the server with the script. The option `--service` starts the server at login. If the server stops, the option restarts it:

```sh
curl -fsSL https://kimun.2co.dev/install-server.sh | sh -s -- --service
```

It works on Linux and on macOS with Apple silicon.

On Windows, there is no install script. Use one of these ways:

- Docker. This is the simplest way. The [server README](https://github.com/nico2sh/kimun/tree/main/server) has the command.
- WSL2 (Linux inside Windows). Open a WSL2 terminal and run the same install command. WSL2 must have systemd turned on for the `--service` option.

Intel Macs have no prebuilt server. Use Docker there. The server README also describes the install with Cargo.

Then tell Kimün where the server is. Open Preferences, go to Server, and enter the address. The default local address is `http://localhost:7573`. To turn the feature off, leave the address empty.

You can also set the address from a terminal:

```sh
kimun server use http://localhost:7573
kimun server use https://kimun.example.com --token SECRET
kimun server use --off
kimun server status
```

- `kimun server use` saves the address. Give `--token` for a server that needs one.
- A token that you type on the command line stays in your shell history. Preferences has no token field. If you share the computer or your shell keeps its history, start the command with a space (when your shell is set to ignore such commands), or remove the line from the history afterwards.
- When you change the address and give no `--token`, Kimün clears the saved token. It keeps the token only for the same address.
- `kimun server use --off` removes the address and the token.
- `kimun server status` shows the state of the server and the next step. It checks the address and not the token. A wrong token shows up only in a failed search, with a message that the server rejected the token.

The command only writes the settings file. It does not install or start the server.

Restart your AI app after you change the address. The MCP server reads the address at its start.

### What the AI tools do with the server

The tool `semantic_search` uses the server. The tool `vault_info` reports its state: `none`, `stopped`, `unreachable`, `unconfigured`, `semantic-only`, or `full`. The state `stopped` means that the install script put the server on this computer and it does not answer. When the server is not ready, the tools tell the AI app the next step, and the AI app passes it to you. The tools never start the server. See [MCP server](@/using-kimun/ai-mcp-server.md#server-state).

To change the server's own settings, such as the model, click `Open server settings` in the same place. It opens the server's page in your browser.

The footer shows the connection: `rag: online`, `rag: syncing`, `rag: offline`, or `rag: not configured`.

If you share the server with other people, or open it to the network, read the security notes in the server README first. The server uses plain HTTP, so it is meant for a trusted network.

## Filter a search

A program can call the server's `POST /api/embeddings` search with filters. A request with no filter works as before. These fields are optional:

- `date_from` and `date_to`: a range of days, written `YYYY-MM-DD`. Give both or neither. The start must not be after the end.
- `date_key`: which date to use, such as `journal` for journal notes. It needs `date_from` and `date_to`.
- `folder`: only notes inside this folder.
- `tags`: only notes that have all of these tags.

The server reports `search_filters: true` on its `/health` page when it accepts these fields. An older server does not report it.

If the server uses Qdrant as its store, it refuses any filter and returns an error. The default SQLite store supports all filters.

## Update the server

When a new server version exists, the desktop app tells you. What happens next depends on how you installed the server.

If you installed it with the script and the `--service` option, and the server runs on your computer, the message has an `Update now` button. Preferences, Server shows the same button. The app downloads the new version, checks its signature, and restarts the server. If the new server does not start, the app puts the old one back and tells you.

For every other server, update it the way you installed it. This includes a server on another computer, a Docker container, a server on Windows, and a server that you installed with Cargo. To update a server that you installed with the script, run the same command again. The script restarts the server for you.

If you installed the script version before this feature existed, the button does not appear yet. Run the install command once. After that, the button works.

Some server updates change how the server stores your notes. After such an update, the server starts with an empty store, and Kimün sends your notes to it again. The server then embeds the notes again, which can take several minutes for a large vault. Until that ends, search and Ask find nothing for that vault. The Jobs page of the server web UI shows the progress. Do not restart the server while a job runs, because a restart stops the job and Kimün has to start it again.
