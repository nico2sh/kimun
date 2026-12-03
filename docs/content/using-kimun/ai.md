+++
title = "AI Integration"
weight = 20
+++

# AI assistants

You can let an AI assistant read and write your notes. Kimün gives the assistant two things. The first is the [MCP server](@/using-kimun/ai-mcp-server.md), a set of tools that the assistant calls. The second is the [skills](@/using-kimun/ai-skills.md), short guide files that teach the assistant a method. A third part is the [wiki](@/using-kimun/wiki.md), a set of notes that the assistant keeps up to date from your sources.

The Kimün server is optional. Most tools work without it. Both the tools and the skills back up old text before they change it, so you can undo a mistake. See [Backups](@/using-kimun/cli.md#backups).

## What needs a server

| Tool | Needs a Kimün server |
| --- | --- |
| `search_notes`, with its date filters | No |
| `get_chunks` and `show_note` | No |
| The links tools and the properties tools | No |
| The writing tools | No |
| The wiki tools (`wiki_init`, `wiki_check`, `wiki_catalogue`, `wiki_stamp`, `wiki_index`, `wiki_clip`) | No. `wiki_clip` needs internet access |
| `vault_info` | No |
| `write_card` | No |

Search needs no model and no server. The AI app writes several variants of a question, and Kimün searches them together.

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

### 3. Add a server (optional)

This step is optional. To get semantic search, install the server and start it at login. This works on Linux and on macOS with Apple silicon:

```sh
curl -fsSL https://kimun.2co.dev/install-server.sh | sh -s -- --service
```

Then save its address and check it:

```sh
kimun server use http://localhost:7573
kimun server status
```

Restart your AI app after you change the address. The MCP server reads the address at its start.

Windows has no install script. Use Docker or WSL2 (Linux inside Windows). The [server page](@/using-kimun/server.md) has the steps.

## Semantic search and Ask

Kimün can also use AI inside the apps. The server finds notes by meaning and answers questions from your notes. You do not need it to use Kimün.

## Ask without a server

Ask can talk to an AI provider directly. Then you do not need a server to ask questions about your notes. Set the provider in one of two ways:

- Open Preferences and go to **AI provider**. Choose the provider and type the model name.
- Run `kimun llm set --provider anthropic --model <model>` in a terminal.

Then give Kimün your API key. An API key is the secret that the provider gives you. Run this command and type the key at the prompt. The key does not show while you type:

```sh
kimun llm key
```

Preferences never shows the key. It shows only where the key comes from: `key: from file`, `key: from ANTHROPIC_API_KEY`, or `key: not set`.

Kimün can use these providers:

| Provider | Name in `llm.toml` | Environment variable for the key |
| --- | --- | --- |
| Anthropic | `anthropic` | `ANTHROPIC_API_KEY` |
| OpenAI | `openai` | `OPENAI_API_KEY` |
| Gemini | `gemini` | `GEMINI_API_KEY` |
| Mistral | `mistral` | `MISTRAL_API_KEY` |
| OpenRouter | `openrouter` | `OPENROUTER_API_KEY` |

If the environment variable is set, Kimün uses it instead of the key in the file.

To use a local model, choose `openai` and set a base URL. The base URL is the address of a server that works like OpenAI, for example Ollama:

```sh
kimun llm set --provider openai --model llama3.2 --base-url http://localhost:11434/v1
```

A local server needs no key.

Ollama gives a model only 2,000 to 4,000 tokens of context by default. A longer prompt is cut without a warning, and the answer gets worse. Set `OLLAMA_CONTEXT_LENGTH` to 32768 or more before you start Ollama. Choose a model that supports tool calling, because Ask uses tools to search and read your notes.

Kimün keeps these settings in a file named `llm.toml`, in the same folder as `config.toml`. See [Settings](@/getting-started/configuration.md#ai-provider). When this file is set up, Ask uses it, and not the server. When you save a change in Preferences, Ask uses the new provider at once. If you change the file with `kimun llm`, restart the app.

### What Ask sends and writes

Ask sends your question to the provider you chose. It also sends the text of the notes that it reads to answer. A hosted provider gets this text. A local server that works like OpenAI, such as Ollama, keeps everything on your computer.

While Ask reads a note, it can write a card for it. A card is a short summary of the note, with keywords and questions. Cards help search find a note by meaning. Kimün saves each card as a file in the folder `.kimun/cards/` of your vault. These files sync with your vault. If you keep the vault in git, they show up in git. When you rename, move or delete a note in Kimün, its card moves or goes away with it. When a note changes after Ask wrote its card, Ask writes a new card the next time it reads the note. If you move or delete notes outside Kimün, the next time Kimün opens the vault, or when you run `kimun workspace reindex`, each card goes back to its note or is removed 7 days after it reached this computer. A computer that does not see a note, for example because of a partial sync, removes the card of that note, and the removal syncs to your other computers. Ask then writes the card again.

To stop Ask from writing cards, create the file `.kimun/retrieval.toml` in your vault with this line:

```toml
write_cards = false
```

The cards that exist stay, and search still uses them.
