+++
title = "Settings"
weight = 3
+++

# Settings

Most settings are in the Preferences screen. Press `Ctrl+,` or `F4` to open it. Kimün saves your changes in a file named `config.toml`. Both apps read this file.

You find the file here:

- Linux and macOS: `~/.config/kimun/config.toml`
- Windows: `%USERPROFILE%\kimun\config.toml`

To use a different file, start the terminal app with `kimun --config /path/to/config.toml`.

## Common settings

You can set these in Preferences, or edit them in `config.toml`.

| Setting | What it does |
|---|---|
| `theme` | The name of the color theme, for example `theme = "Nord"`. See [Themes](@/using-kimun/themes.md). |
| `editor_backend` | `"textarea"` is the normal editor. `"vim"` adds [vim keys](@/using-kimun/vim-mode.md). `"nvim"` uses your own Neovim. |
| `autosave_interval_secs` | How often Kimün saves your changes, in seconds. The default is 5. |
| `use_nerd_fonts` | Show extra symbols in the terminal app. If your terminal font has Nerd Font symbols, turn it on. Otherwise, keep it off. |
| `mouse` | Set `mouse = false` in the `[global]` section to give the mouse back to your terminal. |
| `[workspaces.<name>]` | One block for each workspace. The `path` line is the notes folder. |

An example:

```toml
theme = "Nord"
editor_backend = "vim"
autosave_interval_secs = 5

[global]
current_workspace = "default"

[workspaces.default]
path = "~/Documents/Notes"
```

### When another program changes an open note

Kimün checks the note on disk each time it saves. If another program changed or deleted the note after you opened it, Kimün does not save. It shows a dialog and pauses autosave for that note until you choose. Until you choose, your unsaved typing is not on disk, and you can lose it.

- If the note changed, the title is "This note changed on disk". **Reload** takes the text from the disk and drops your unsaved typing. **Overwrite** writes your text over the outside change. **Keep both** saves your text to a new note beside the original, and then shows the text from the disk. The new note has the name `<name>-conflict`. If that name is taken, Kimün adds a number.
- If the note was deleted or moved, the title is "This note was deleted or moved". **Save again** writes your text at the old place. **Discard** closes the note without saving.

If you press `Esc` or Cancel, the conflict stays. When you save, switch notes, do a file operation, close the note or quit, the dialog comes back. Each of these stops until you choose. A property edit that Kimün makes while your typing is not saved counts as an outside change. Kimün does not check a note with no unsaved typing. When you open such a note again, it shows the new text. In the desktop app, this dialog replaces any other dialog that is open, such as a rename dialog, and the name you typed is lost. The terminal app keeps the other dialog and brings it back. In the terminal app, you can rename or move a folder that holds the open note. Then the editor keeps the old place of the note. When you save the note next, the "This note was deleted or moved" dialog opens. **Save again** writes the note at the old place. The desktop app follows the note to its new place. The command line, the MCP server and Ask follow their own rules.

## AI provider

Ask uses an AI provider. Kimün keeps the provider in its own file, `llm.toml`, in the same folder as `config.toml`:

- Linux and macOS: `~/.config/kimun/llm.toml`
- Windows: `%USERPROFILE%\kimun\llm.toml`

The file can hold your API key. On Linux and macOS, only your user can read it. Do not share it or sync it. The `--config` option does not change where this file is.

Set the provider in Preferences, under **AI provider**, or with `kimun llm set`. Set the key in the **API key** field of Preferences, or with `kimun llm key`. Preferences never shows a stored key. An example file:

```toml
provider = "anthropic"
model = "<model>"
api_key = "<your key>"
```

| Setting | What it does |
|---|---|
| `provider` | `anthropic`, `openai`, `gemini`, `mistral` or `openrouter`. |
| `model` | The name of the model, as the provider spells it. |
| `base_url` | For `openai` only: the address of a server that works like OpenAI, such as Ollama. A local server needs no key. |
| `api_key` | Your API key. An environment variable such as `ANTHROPIC_API_KEY` replaces it. If `base_url` points to another host, the variable does not replace it. |
| `reasoning` | For `openrouter` only: `low`, `medium` or `high`. Kimün sends it as the reasoning effort of the model. Without it, the model uses its own default. Preferences and `kimun llm set` cannot set it, so add it to the file yourself. |

Ask sends your question and the notes it reads to this provider. A local server, such as Ollama, keeps everything on your computer. Ask also writes card files to `.kimun/cards/` in your vault. They sync with the vault and show up in git. To stop this, clear the checkbox **Write retrieval cards during Ask** in Preferences. The checkbox sets `write_cards = false` in `.kimun/retrieval.toml` in your vault. You can also edit that file yourself.

See [Set an AI provider](@/using-kimun/ai.md#set-an-ai-provider) and [What Ask sends and writes](@/using-kimun/ai.md#what-ask-sends-and-writes).

## Quick notes

A quick note is a short note that you save with `Ctrl+W`. Kimün saves it in the `/inbox` folder of your workspace. To use a different folder, set `inbox_path` in the workspace block:

```toml
[workspaces.default]
path = "~/Documents/Notes"
inbox_path = "/capture"
```

## Change a shortcut

To change a shortcut, add a `[key_bindings]` section to `config.toml`. This section replaces the whole list of default shortcuts. Copy the full list from [Keybindings](@/using-kimun/keybindings.md) and change the lines that you want. The desktop app has its own list. See the [desktop app](@/using-kimun/desktop-app.md#change-a-shortcut) page.

## Neovim

If you choose `nvim`, Kimün runs your installed Neovim in the background. Your `init.lua` and your plugins work. If Neovim does not start, Kimün uses the normal editor. If Neovim is not on your `PATH`, set `nvim_path = "/path/to/nvim"`.

With Neovim, a mouse click does not move the cursor. Use `Ctrl+U` to follow a link.
