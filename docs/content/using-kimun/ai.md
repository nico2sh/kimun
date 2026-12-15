+++
title = "AI Integration"
weight = 20
+++

# AI assistants

You can let an AI assistant read and write your notes. Kimün gives the assistant two things. The first is the [MCP server](@/using-kimun/ai-mcp-server.md), a set of tools that the assistant calls. The second is the [skills](@/using-kimun/ai-skills.md), short guide files that teach the assistant a method. A third part is the [wiki](@/using-kimun/wiki.md), a set of notes that the assistant keeps up to date from your sources.

Both the tools and the skills back up old text before they change it, so you can undo a mistake. See [Backups](@/using-kimun/cli.md#backups).

## What the MCP tools need

None of the MCP tools needs a language model or a running service. Ask is different: it needs an AI provider. See [Ask](#ask). Search runs on the index on this computer. The AI app writes several variants of a question, and Kimün searches them together. Only `wiki_clip` reaches the network, because it fetches a page.

## Quick start

The MCP server and `kimun skill install` run the `kimun` terminal app. If you installed only the desktop app, install the terminal app first. See [Installation](@/getting-started/installation.md). Then run `kimun --version` in a terminal to make sure that the command works. On Windows, open a new terminal after the install.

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

### Write on more than one line

`Enter` sends the question. To start a new line in the question, press `Shift+Enter`. Some terminals do not report `Shift+Enter`. In the terminal app, `Alt+Enter` also starts a new line. A terminal without the kitty keyboard protocol, such as GNOME Terminal, Terminal.app or tmux, sends the question on `Shift+Enter`, so use `Alt+Enter` there. The question box grows to six lines. After six lines, it scrolls.

### Paste text into a question

You can paste text into the question box, for example to ask "summarize this" about an email. All the lines of the pasted text stay as they are.

A long paste, of more than 500 characters, shows as a short chip, such as `pasted 2,400 characters`. The chip keeps the text out of the way, and you can type before and after it. When you send the question, Ask sends the full pasted text with it. To remove the chip, press `Backspace` once after it. In the desktop app, you can also click the chip.

The answer shows your question and the chip, not the pasted text. Ask tells the AI provider that the pasted text is data, not instructions.

When you ask for a note made from the pasted text, such as "create a note summarizing this", the new note records `source: pasted` and the day it was made.

A very long paste is cut at 30,000 characters. If you paste more, Ask sends only the first 30,000 characters and says so under the answer, for example `Read the first 30,000 of 40,000 characters`. In a follow-up question, Ask does not send an earlier paste again. Paste the text again if the next question needs it.

When a question has a chip, Kimün treats the whole question as a question. A typed `ingest` or `lint` does not start an ingest or a lint check. To ingest a page or a file, type `ingest` with its address or path, without a long paste.

### Save an answer to the wiki

If your vault has a [wiki](@/using-kimun/wiki.md), you can also save an answer as a wiki page. Press `E` (Shift+E), or click `Save to the wiki`. A vault with no wiki does not show this choice.

Kimün makes the page at once in the wiki folder, and opens it. There is no dialog. The question is the title of the page and gives its file name. If a page with that name exists, the new page gets the next free name, so no page is overwritten. The page has the properties that a wiki page needs:

- `type` is `Answer`.
- `description` is the first sentence of the answer.
- `sources` lists each note from the sources folder that the answer used. A note outside the sources folder is not a source, so it is not in this list.
- `generated` says that Kimün made the page, and when.

A wiki page has no `[[wikilinks]]`. Each marker such as `[1]` becomes plain text, such as `(source: How bees dance)`, and a `## Sources` list at the end names each note that the answer used. If your wiki requires a property of your own, Kimün leaves it out, and `wiki check` tells you to add it. A new page has no link from another page yet, so `wiki check` reports it as an orphan until you link it, or until a lint proposes a link.

The save has no `Undo`, the same as `Save as note`. To remove the page, delete it like any note.

An answer has no overall time limit, and you cannot stop it. Each request to the provider can take up to 10 minutes, and one answer can make several requests. With a slow local model, an answer can take many minutes.

Ask can also answer questions about time, such as "what did I write last week?". It uses the dates of your notes.

When the vault is a [wiki](@/using-kimun/wiki.md#ask-and-the-wiki), Ask also knows the facts of the wiki. In a wiki, you can ask Ask to [lint your wiki](@/using-kimun/wiki.md#lint-your-wiki). In any vault, you can [ingest a source](@/using-kimun/wiki.md#ingest-a-source) with the question `ingest <URL or note>`. Ask can also read a text or Markdown file from your computer: type `ingest <path>`, or in the desktop app drop the file on the Ask view. Ask does not read PDFs or images yet. The model sees the file name, never the folder the file is in. In a wiki, you can also ask in your own words, such as "add this note to the wiki". Ask then copies the note into the sources folder and proposes the wiki changes after that. Your note stays as it is. Nothing is copied until you confirm the card.

### Proposed changes

Ask can propose changes to your notes. It can create a note, add text to a note, replace all the text of a note, delete a note, add text to your journal, rename or move a note, set a property, remove a property, or add one item to a list property. All of these work in any vault, with or without a wiki. A [wiki](@/using-kimun/wiki.md) adds more changes on top, such as citing a source on a wiki page or adding an entry to the wiki log. The proposals show in one card under the answer. The card has the title `Proposed changes`. It has one line for each change. A line shows its number (1 to 9), then `[x]` when the change is ticked or `[ ]` when it is not, then the change in plain words. For a new note or added text, the line shows the first line of the text. When the text is longer than that, the line also shows the number of characters. For a property, it shows the key and the value. For a list item, the line reads `Add "<item>" to <key> on <path>`. Below the lines are two chips, `Confirm` and `Dismiss`.

Nothing runs before you press `Confirm`. Read the lines first and untick the changes that you do not want.

Some changes need more care:

- **Replace all the text of a note.** The line reads `Replace all of <note> with:` and the first line of the new text. Open its diff to see each line that goes and each line that comes. Ask replaces a note only after it read the whole note in the same answer. A note too long for Ask to read whole cannot be replaced. If the note changed after Ask read it, the change fails and the note stays as it is. If the note has properties and the new text has none, the change fails, so a replace never removes your properties by accident. Ask never replaces a wiki page that you edited by hand.
- **Delete a note.** The line reads `Delete <note>`. Its diff shows every line of the note in red. A delete starts unticked, even when the other lines are ticked, and the card says `A delete runs only if you tick it. Unticked deletes are skipped.` Tick the line if you want the note deleted. If the note changed after Ask read it, the delete fails and the note stays. Ask never deletes a wiki page that you edited by hand. You can still delete it yourself.
- **Add text to your journal.** The line reads `Add to today's journal:` or `Add to the journal of <date>:` and the first line of the text. Kimün adds the text at the end of that day's journal entry. When the entry does not exist yet, Kimün creates it with the date as its heading.
- **A note made from a web page, a file or pasted text.** Kimün records where it came from in two properties of the new note: `source` holds the address, the path of the note, the file name, or `pasted`, and `source_date` holds the day it was made (`YYYY-MM-DD`). The diff of the line shows both. A note made by an ingest gets them too. If the note already has a `source` property, Kimün keeps it. A wiki page gets neither property, because it lists its sources in its own `sources` property.
- **A note from a source you already have.** Before Ask makes a new note from a web page, a file, a note or pasted text, it searches your notes for that source. When a note in your notes already has the same `source` (or, for a saved web page, the same address), the line of the new note says `A note from this source exists:` and the path of that note. Ask finds the earlier note only when the source is spelled the same: for example, `https://example.com/bees` and `https://example.com/bees/` are two different addresses. Under it, click `Append instead` to add the text of the new note to the end of the note you have. Then no new note is made. To keep the new note, leave the line as it is and confirm. Ask can append to the note for you. To merge the two notes into one, ask Ask in a new message, for example "merge this into the note I have". A new wiki page is not checked.

Each line also says where the change lands: `in your notes` or `in the wiki`. In a vault with no wiki, every change is `in your notes`. Only one card shows `in sources`: the first card of an ingest, when it copies a note into the sources folder of a wiki. Ask never changes the text of a source. When the model proposes any other change in the sources folder, the card does not show it. The card counts it in the line about hidden items. Ask puts a plain new note, such as one you asked for with "create a note" or "log this", in your notes. It writes to the wiki only for an ingest, a lint, or an answer that you ask it to file into the wiki.

In a vault with a wiki, you can move a new note or added text between the wiki and your notes before you confirm. Under such a line, click `Move to your notes` or `Move to the wiki`. The note keeps its name, and every other change to the same note on the card moves with it. A note that moves to your notes goes to your inbox folder, and a note that moves to the wiki goes to the wiki folder. Click again to move it back. In the terminal app, `w` moves every line that can move, and the hint row shows it only when a line can move.

Most changes can show what they will do. A line that can show this has an arrow before it. In the terminal app, press `d` to open or close the diff of every line that has one. In the desktop app, click the arrow before a line to open or close its diff. The diff shows each new line with a `+` in green and each removed line with a `-` in red. The lines around the change have no mark and show where the change sits. A diff shows at most 40 lines. When it is longer, a last line tells you how many more lines are left out.

In the terminal app, the keys act on the card of the selected answer. After you ask, the cursor stays in the question box, so press `Esc` first to leave it. When the selected answer has an open card, these keys work:

- `1` to `9` tick or untick the change with that number.
- `c` runs the ticked changes.
- `x` dismisses the card.
- `w` moves every new note or added text that can move between the wiki and your notes.

You can also click a line to tick or untick it, and click a chip to press it. A card holds at most 15 changes. To tick or untick line 10 to 15, click it.

If Ask proposed more than 15 changes, or a change that Kimün cannot use, the card shows a line such as `3 proposed items are hidden (over the limit of 15, or not valid)`. If no change is left to show, the card has only the `Dismiss` chip.

When you confirm, Kimün runs the ticked changes in the order that the card shows. The card lists new notes first, then the other changes, then the revises. A rename keeps its place. Kimün stops at the first change that fails. A failed revise therefore usually leaves the new notes and the other changes done. After the run, each line shows `done`, `failed:` with the reason, or `not run`. When you dismiss the card, it goes away and nothing changes. While the changes run, `r` does not ask again. While an answer is still coming or the changes run, `a n` does not start a new conversation. It shows `Ask is busy. Try again when the answer is done.` The `+` button of the desktop app is off then.

Before Ask changes a note, it makes a backup of the note. A note that is open in the editor loads the change at once. If you typed in the note and did not save yet, the editor keeps your text and asks you what to do. If Ask deletes an open note with unsaved typing, you lose that typing. See [When another program changes an open note](@/getting-started/configuration.md#when-another-program-changes-an-open-note).

An added list item works like this:

- When the key is missing or has no value, the item becomes a list of one.
- When the property is a list, Kimün adds the item at the end.
- When the property is one text value, it becomes a list of the old value and the item.
- When the value is a number, a yes or no, or a date, the line shows `failed:` with the reason.
- When the list already holds the item, Kimün does not add it again, and the line shows `done`. Letter case and spaces around the item do not count.
- When the list holds a link such as `[[name]]` without quotes, Kimün refuses the change. The message says to put quotes around the link.

After the changes run, Ask sees what happened to each change: done, already done, failed with the reason, or not run. Ask then answers again, under the title `Next step after your changes`, and can suggest the next step. For example, it can add links to a note that it just created, or propose a fix for a change that failed. Each new step comes in a new card, and nothing changes before you confirm that card. Ask takes at most three of these steps for one question. After the third step, ask a new question to go on. When no change ran, Ask does not answer again. An [ingest](@/using-kimun/wiki.md) does not take these steps, because it has its own second card. An ingest of a long source reads it in parts of 30,000 characters or less, with one card for each part, and at most five parts. When it skips the rest of a source, the line under the answer says how much it skipped. See [Ingest a source](@/using-kimun/wiki.md#ingest-a-source).

The desktop app shows the same card. See [Ask actions](@/using-kimun/desktop-app.md#ask-actions).

### Undo the last changes

After the changes run, the card shows an `Undo` chip. Press it, or press `u` when that answer is selected, to take back all the changes of that card at once:

- Each note that the card changed gets back the text it had before.
- Each note that the card created is removed.
- Each note that the card deleted comes back from its backup. If the note was pinned, the pin does not come back, so pin it again. Kimün builds its summary card again later.
- A note that the card renamed goes back to its old name, and the links that the rename changed go back too. If the note was pinned, the pin does not come back, so pin it again. Kimün builds its summary card again later.

If you edited a note after the changes ran, undo leaves that note alone, so your edit is never lost. The card lists each note that undo left alone, with the reason. Undo still takes back the other notes. After the undo, the card shows a line such as `Undone: 2 notes restored, 1 removed`.

After you confirm, Ask selects its next step, the answer under `Next step after your changes`. To use `u`, move the selection up to the card first, or click `Undo` on the card.

Only the last card you confirmed can be undone. When you confirm another card, the `Undo` chip of the earlier card goes away. A card can be undone once. If the card stopped at a failed change, undo takes back only the changes that ran. A stamp of the sources and a regroup of wiki pages cannot be undone. When the card held one, the card says so after the undo. Undo uses the backups, and Kimün keeps backups for 30 days, so a note whose backup is gone is left alone too. Before undo puts back a note, it makes a backup of the text that the note has, so you can still get that text back. See [Backups](@/using-kimun/cli.md#backups).

### Run a bigger job as a task

A question has fixed limits, so that one answer does not use too many tokens. In one answer, Ask takes at most 6 rounds of tool calls (searches and reads) and makes at most 8 read calls. A bigger job, such as "read these 30 notes and write an overview", needs more. For such a job, start a task. A task is a turn with higher limits:

- up to 24 rounds of tool calls
- up to 40 read calls (each read of a note, or of one section of a note, counts)
- up to 960,000 characters of tool results
- up to 180,000 tokens in one request to the AI provider

To start a task, begin your message with `task:`, then write the job. For example: `task: read my bee notes and write an overview`. The case does not matter, and the space after the colon is optional. The leader chord `a t` (`start a task`, also in the command palette) puts `task: ` in the question box for you. When a long paste is in the question box as a chip, the text is always a question, so `task:` does not start a task. Send the task without the long paste.

Ask does not start the task at once. It first shows an estimate card under the task. The card lists the limits and an estimate of the tokens. In the worst case, a task uses up to about 4,500,000 tokens of input: it uses all 24 rounds, and every request is near the limit of 180,000 tokens. Ask sends the whole prompt again in each round, so the total grows with each round. A full run usually uses about half of that. Each step that starts after you confirm a change can use as much again. Kimün does not know the prices of your provider, so the card shows tokens, not money. Nothing goes to the AI provider before you approve.

- Press `Approve`, or press `a` when the task is selected, to start the task.
- Press `Cancel`, or press `x`, to cancel it. The turn then shows `Task cancelled.` and nothing was sent.

A task works like a question with higher limits. Every change that it proposes comes in a card, and nothing changes before you confirm that card. After you confirm a card, the next step of a task keeps the task limits and does not ask you to approve again. While a task runs, Ask is busy in the same way as for a question. Regenerate on a task shows the estimate again and waits for your approval. New conversation removes a task that waits.

When a task reaches one of its limits, it stops and says which limit stopped it, for example `This task stopped at its limit of 40 read calls.`. It also says how many searches it ran and how many different notes it read. To go on, start another task with what is left to do.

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

Ollama gives a model only 2,000 to 4,000 tokens of context by default. A longer prompt is cut without a warning, and the answer gets worse. Set `OLLAMA_CONTEXT_LENGTH` before you start Ollama. A context of 32,768 tokens fits only short questions. Ask lets the prompt of a question grow to about 90,000 tokens, and the prompt of a task to about 180,000 tokens. Set the largest context that your model and your computer can hold. Choose a model that supports tool calling, because Ask uses tools to search and read your notes.

If Ask shows an error, see [Ask and AI assistants](@/getting-started/troubleshooting.md#ask-and-ai-assistants) in Troubleshooting.

Kimün keeps these settings in a file named `llm.toml`, in the same folder as `config.toml`. The `--config` option does not change where this file is. See [Settings](@/getting-started/configuration.md#ai-provider). When you save a change in Preferences, Ask uses the new provider at once. Did you change the file with `kimun llm`? Then Ask reads it again the next time you open Ask. In the desktop app, a switch back to its window also makes Ask read it again. You do not need to restart the app. Ask does not read the file again while an Ask view is already open. Leave Ask and open it again to use the new settings.

### What Ask sends and writes

Ask sends your question to the provider you chose, with any text that you pasted into it. It also sends the text of the notes that it reads to answer. A hosted provider gets this text. A local model, such as one run by Ollama, keeps everything on your computer.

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

Ask searches the index on this computer. It needs no model besides the AI provider you set. The apps do not search by meaning with a local model yet. Cards add summary words to the index, so search can find a note that uses other words than your question. See [What Ask sends and writes](#what-ask-sends-and-writes).

### If you used the Kimün server

The Kimün server is gone. Ask now runs in the app. A `kimun_server_url` in your `config.toml` is ignored, and Kimün drops it the next time it saves the file. The SEM view, the Server section of Preferences, the `rag:` status in the footer and the `kimun server` command no longer exist. Source rows in Ask no longer show a similarity percentage.
