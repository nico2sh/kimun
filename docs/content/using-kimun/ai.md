+++
title = "AI Integration"
weight = 20
+++

# AI assistants

You can let an AI assistant read and write your notes. Kimün gives the assistant two things. The first is the [MCP server](@/using-kimun/ai-mcp-server.md), a set of tools that the assistant calls. The second is the [skills](@/using-kimun/ai-skills.md), short guide files that teach the assistant a method. A third part is the [wiki](@/using-kimun/wiki.md), a set of notes that the assistant keeps up to date from your sources.

Both the tools and the skills back up old text before they change it, so you can undo a mistake. See [Backups](@/using-kimun/cli.md#backups).

## What the tools need

None of the tools needs a language model or a running service. Search runs on the index on this computer. The AI app writes several variants of a question, and Kimün searches them together. Only `wiki_clip` reaches the network, because it fetches a page.

## Quick start

### 1. Add the MCP server

For Claude Code, run this command:

```sh
claude mcp add kimun -- kimun mcp
```

For another app, run this command:

```sh
kimun mcp --print-config
```

The command writes the JSON block to standard output. Copy it into the settings of the app. The `claude mcp add` line goes to standard error, so it stays out of the JSON.

Then restart the app.

### 2. Add the skills

Run this command:

```sh
npx skills add nico2sh/kimun
```

To refresh the skills later, run `npx skills update`. If you do not have Node, run `kimun skill install` instead. See [Skills](@/using-kimun/ai-skills.md).

## Ask

Kimün can also use AI inside the apps. Ask answers a question in plain language, using your notes. The answer shows which notes it used. Ask runs in the app and talks to an AI provider that you choose. It needs no other program. See [Set an AI provider](#set-an-ai-provider).

### Ask a question

1. Open ASK in the rail, or press `F6`.
2. Type a question and press `Enter`.
3. Read the answer. The markers `[1]`, `[2]` point to the notes that it used. Click a marker to see that note.
4. Type a follow-up question in the same box.

With an answer selected, press `y` to copy it, `e` to save it as a new note, or `r` to ask again. Ask needs an AI provider. Without one, the ASK entry is hidden in the rail.

An answer has no overall time limit, and you cannot stop it. Each request to the provider can take up to 10 minutes, and one answer can make several requests. With a slow local model, an answer can take many minutes.

Ask can also answer questions about time, such as "what did I write last week?". It uses the dates of your notes.

When the vault is a [wiki](@/using-kimun/wiki.md#ask-and-the-wiki), Ask also knows the facts of the wiki. In a wiki, you can ask Ask to [lint your wiki](@/using-kimun/wiki.md#lint-your-wiki). In any vault, you can [ingest a source](@/using-kimun/wiki.md#ingest-a-source) with the question `ingest <URL or note>`.

### Proposed changes

Ask can propose changes to your notes. It can create a note, add text to a note, rename or move a note, set a property, remove a property, or add one item to a list property. The proposals show in one card under the answer. The card has the title `Proposed changes`. It has one line for each change. A line shows its number (1 to 9), then `[x]` when the change is ticked or `[ ]` when it is not, then the change in plain words. For a new note or added text, the line shows the first line of the text. When the text is longer than that, the line also shows the number of characters. For a property, it shows the key and the value. For a list item, the line reads `Add "<item>" to <key> on <path>`. Below the lines are two chips, `Confirm` and `Dismiss`.

Nothing runs before you press `Confirm`. Read the lines first and untick the changes that you do not want.

In the terminal app, the keys act on the card of the selected answer. After you ask, the cursor stays in the question box, so press `Esc` first to leave it. When the selected answer has an open card, these keys work:

- `1` to `9` tick or untick the change with that number.
- `c` runs the ticked changes.
- `x` dismisses the card.

You can also click a line to tick or untick it, and click a chip to press it. A card holds at most 15 changes. To tick or untick line 10 to 15, click it.

If Ask proposed more than 15 changes, or a change that Kimün cannot use, the card shows a line such as `3 proposed items are hidden (over the limit of 15, or not valid)`. If no change is left to show, the card has only the `Dismiss` chip.

When you confirm, Kimün runs the ticked changes in the order that the card shows. The card lists new notes first, then the other changes, then the revises. A rename keeps its place. Kimün stops at the first change that fails. A failed revise therefore usually leaves the new notes and the other changes done. After the run, each line shows `done`, `failed:` with the reason, or `not run`. When you dismiss the card, it goes away and nothing changes. While the changes run, `r` does not ask again. While an answer is still coming or the changes run, `a n` does not start a new conversation. It shows `Ask is busy. Try again when the answer is done.` The `+` button of the desktop app is off then.

Before Ask changes a note, it makes a backup of the note. Backups are the way back, because the card has no undo button. A note that is open in the editor loads the change at once. If you typed in the note and did not save yet, the editor keeps your text. It tells you that the note changed on disk. When the editor saves your text, your text replaces the change.

An added list item works like this:

- When the key is missing or has no value, the item becomes a list of one.
- When the property is a list, Kimün adds the item at the end.
- When the property is one text value, it becomes a list of the old value and the item.
- When the value is a number, a yes or no, or a date, the line shows `failed:` with the reason.
- When the list already holds the item, Kimün does not add it again, and the line shows `done`. Letter case and spaces around the item do not count.
- When the list holds a link such as `[[name]]` without quotes, Kimün refuses the change. The message says to put quotes around the link.

Ask cannot see the result of a change in the same answer. To go on, ask a new question after the run.

The desktop app shows the same card. See [Ask actions](@/using-kimun/desktop-app.md#ask-actions).

### Set an AI provider

Ask talks to an AI provider directly. Set the provider in one of two ways:

- Open Preferences and go to **AI provider**. Choose the provider and type the model name.
- Run `kimun llm set --provider anthropic --model <model>` in a terminal.

Then give Kimün your API key. An API key is the secret that the provider gives you. You can set it in two ways:

- In Preferences, under **AI provider**, type the key in the **API key** field and press Save. In both apps, you can paste the key. It shows as dots in the desktop app and as asterisks (`*`) in the terminal app. In the desktop app, the button at the end of the field shows the key that you typed. It never shows a saved key.
- In a terminal, run `kimun llm key` and type the key at the prompt. The key does not show while you type.

A first-time user can choose the provider, type the model and type the key, then press Save once. A typed key needs a model first. Until you type a model, the key does not count as a change, and the field says `Type a model first.`

The **API key** field never shows a stored key. If a key is saved, the field says `A key is saved. Type to replace it.` If you leave the field empty, Kimün keeps the saved key. To delete the saved key, press **Remove key**. The key line then reads `key: will be removed`, and Save deletes the key. Press **Undo remove** to keep it.

Under the field, Preferences shows where the key comes from: `key: from file`, `key: from ANTHROPIC_API_KEY`, or `key: not set`.

After you press Save, the next question in Ask uses the new key. You do not need to restart the app.

If the environment variable of the provider is set, it overrides the saved key. Preferences then shows a line such as `ANTHROPIC_API_KEY is set and overrides the key saved here.` You can still save a key. If you remove the variable later, Kimün uses the saved key.

If you set a `base_url` for another host, Kimün never sends the environment variable to that host. Kimün then uses the saved key, and Preferences does not show the override line.

When you change the provider or the base URL, Kimün removes the stored key from the file, so the key never goes to another host. If you type a new key in the same Save, Kimün keeps the new key. If you type no key, give the key again. A change of the model keeps the key.

Kimün can use these providers:

| Provider | Name in `llm.toml` | Environment variable for the key |
| --- | --- | --- |
| Anthropic | `anthropic` | `ANTHROPIC_API_KEY` |
| OpenAI | `openai` | `OPENAI_API_KEY` |
| Gemini | `gemini` | `GEMINI_API_KEY` |
| Mistral | `mistral` | `MISTRAL_API_KEY` |
| OpenRouter | `openrouter` | `OPENROUTER_API_KEY` |

If the environment variable is set, Kimün uses it instead of the key in the file. If `llm.toml` sets a base URL for another host, Kimün does not use the environment variable, because the requests go to that host. Kimün then uses only the key in the file.

To use a local model, choose `openai` and set a base URL. The base URL is the address of a local program that works like OpenAI, for example Ollama:

```sh
kimun llm set --provider openai --model llama3.2 --base-url http://localhost:11434/v1
```

A local model needs no key.

Ollama gives a model only 2,000 to 4,000 tokens of context by default. A longer prompt is cut without a warning, and the answer gets worse. Set `OLLAMA_CONTEXT_LENGTH` to 32768 or more before you start Ollama. Choose a model that supports tool calling, because Ask uses tools to search and read your notes.

Kimün keeps these settings in a file named `llm.toml`, in the same folder as `config.toml`. See [Settings](@/getting-started/configuration.md#ai-provider). When you save a change in Preferences, Ask uses the new provider at once. Did you change the file with `kimun llm`? Then Ask reads it again the next time you open Ask. In the desktop app, a switch back to its window also makes Ask read it again. You do not need to restart the app. Ask does not read the file again while an Ask view is already open. Leave Ask and open it again to use the new settings.

### What Ask sends and writes

Ask sends your question to the provider you chose. It also sends the text of the notes that it reads to answer. A hosted provider gets this text. A local model, such as one run by Ollama, keeps everything on your computer.

While Ask reads a note, it can write a card for it. A card is a short summary of the note, with keywords and questions. Cards help search find a note by meaning. Kimün saves each card as a file in the folder `.kimun/cards/` of your vault. These files sync with your vault. If you keep the vault in git, they show up in git. When you rename, move or delete a note in Kimün, its card moves or goes away with it. When a note changes after Ask wrote its card, Ask writes a new card the next time it reads the note. If you move or delete notes outside Kimün, the next time Kimün opens the vault, or when you run `kimun workspace reindex`, each card goes back to its note or is removed 7 days after it reached this computer. A computer that does not see a note, for example because of a partial sync, removes the card of that note, and the removal syncs to your other computers. Ask then writes the card again.

To stop Ask from writing cards, clear the checkbox **Write retrieval cards during Ask** in Preferences, under **AI provider**, and press Save. The checkbox is on until you clear it. The setting is for the open vault. If no workspace is open, or the folder of the workspace does not exist, the checkbox is disabled and you cannot change it. If you change the current workspace in Preferences before you press Save, Kimün drops the change to the checkbox and tells you so. Set the checkbox again for the new workspace.

Kimün saves the setting in `.kimun/retrieval.toml` in your vault, so it applies on every computer that syncs the vault. The next question uses it. You do not need to reopen the workspace.

Each card adds output tokens to a question, because Ask writes the card with the provider. If you want fewer tokens, turn cards off. Without new cards, search has no card words to find a note by meaning.

If you edit the file yourself, put this line in `.kimun/retrieval.toml`:

```toml
write_cards = false
```

If the file has an error, Preferences shows the error and disables the checkbox. Kimün does not write over the file. While Ask cannot read the file, it writes no cards.

When you turn cards off, the cards that exist stay, and search still uses them.

### Search by meaning

Ask searches the index on this computer. It needs no model besides the AI provider you set. A build of Kimün made with the `embeddings` feature can also search by meaning on this computer. The feature is off by default, and you must build Kimün from source to turn it on.

### If you used the Kimün server

The Kimün server is gone. Ask now runs in the app. A `kimun_server_url` in your `config.toml` is ignored, and Kimün drops it the next time it saves the file. The SEM view, the Server section of Preferences, the `rag:` status in the footer and the `kimun server` command no longer exist. Source rows in Ask no longer show a similarity percentage.
