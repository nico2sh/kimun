+++
title = "Troubleshooting"
weight = 10
+++

# Troubleshooting

Most problems below are about the terminal app. Terminals cannot send some key combinations. To see which keys your terminal can send, run `kimun doctor` in that terminal.

## Ctrl+Enter acts like Enter

Many terminals cannot tell `Ctrl+Enter` from `Enter`. Press `Ctrl+U` instead. It follows a link in the same way.

Kitty, Ghostty, and foot support `Ctrl+Enter`. In WezTerm, add `config.enable_kitty_keyboard = true` to `~/.wezterm.lua`.

## Ctrl+B does not make text bold

`Ctrl+B` starts a command sequence. For bold, press `Ctrl+B`, then `t`, then `b`. For italic, press `Ctrl+B`, `t`, `i`. In the desktop app, use `Ctrl+Shift+B` in place of `Ctrl+B`.

## Backspace moves focus instead of deleting

Some terminals send the same code for `Backspace` and `Ctrl+H`. To make `Backspace` delete, add this line to `config.toml`:

```toml
ctrl_h = "backspace"
```

Then `Ctrl+H` no longer moves focus left. Use `Ctrl+L` and `Ctrl+H` on a terminal that can tell the keys apart, or bind another key.

## Middle-click paste or text selection does not work

Kimün uses the mouse. To use the mouse of your terminal for one action, hold `Shift`. To give the mouse back to your terminal, set `mouse = false` in the `[global]` section of `config.toml`. Then restart Kimün.

## Search misses a note

Run `kimun workspace reindex`. This rebuilds the search index of the current workspace. For another workspace, add its name, for example `kimun workspace reindex --name work`.

## Kimün says the index was made by a newer version

The message reads "This vault's index was made by a newer version of Kimün". The index is the search data that Kimün keeps for a vault. You use two versions of Kimün on this vault, and the newer one made the index.

Update the older app. In the terminal app, run `kimun update`. In the desktop app, open Preferences, go to Display, and select Check now. The desktop app also shows the version of the terminal app in the same place.

A reindex does not fix this message. The older app will not open the vault until you update it.

## Every folder shows 0 notes, or note autocomplete finds nothing

The terminal app and the desktop app probably have different versions. An older version can rebuild the index of a vault that a newer version uses. The newer app then finds no notes.

Update the older app. In the terminal app, run `kimun update`. In the desktop app, open Preferences, go to Display, and select Check now. Then open the vault again. The newer app rebuilds the index on its own.

The desktop app shows a red message at start when the two versions differ. It also shows the version of the terminal app in Preferences, in the Display section.

## The kimun command says "no such file" or "command not found" on macOS

You moved `Kimun.app` or put it in the Trash. `~/.local/bin/kimun` is a link to the terminal app inside `Kimun.app`, and the link now points to nothing.

If you removed the desktop app, remove the link:

```sh
rm ~/.local/bin/kimun
```

If you moved `Kimun.app`, make the link again. This example uses `~/Applications`, where the install script puts it. Use the folder where `Kimun.app` is now:

```sh
ln -sfn ~/Applications/Kimun.app/Contents/MacOS/kimun ~/.local/bin/kimun
```

## The kimun command runs a Homebrew or Cargo copy

The install script or the desktop app installed the terminal app, but the `kimun` command runs another copy, for example one from Homebrew or Cargo. That copy comes first on your `PATH`. To see which file runs, use `command -v kimun` on macOS and Linux, or `Get-Command kimun` in PowerShell.

Remove the other copy with its own command, such as `brew uninstall kimun` or `cargo uninstall kimun-notes`. Or put the folder of the terminal app first on your `PATH`: `~/.local/bin` on macOS and Linux, `%LOCALAPPDATA%\Programs\kimun` on Windows.

## kimun is not found after you install it from Preferences

On Linux and Windows, the desktop app puts the terminal app in its own folder. That is `~/.local/bin` on Linux and `%LOCALAPPDATA%\Programs\kimun` on Windows, if you used the install script. If that folder is not on your `PATH`, the `kimun` command is not found. Add that folder to your `PATH`, or install both apps with the install script. See [Installation](@/getting-started/installation.md).

## The two-version message stays after a desktop app update

The desktop app shows a message at start that names two versions. The terminal app comes with the desktop app, but an update did not finish. If you set `KIMUN_INSTALL_DIR` (or `KIMUN_APP_DIR` on macOS) at the first install, set it to the same folder again. Then run the install script again. See [Install folders](@/getting-started/installation.md#install-folders).

## The two-version message shows after an install stopped

If the install script stopped part of the way, for example on a full disk, it can install the desktop app but not the terminal app. The two apps then have different versions. Free some space, then run the install script again.

## A desktop app update fails on Windows

A terminal still runs the `kimun.exe` that an earlier update replaced. This happens when a terminal session stays open across two desktop app updates. The first update renames the running file to `kimun.exe.old`. Windows keeps that old file while it runs, and the next update cannot remove it. The error names `kimun.exe.old`.

Close every terminal that runs `kimun`. Then update the desktop app again.

## kimun update says to update the desktop app, but the desktop app is gone

You deleted the desktop app (`kimun-gui`) by hand, without the uninstall. The install marker still says that the terminal app comes with the desktop app. The install marker is the file `install.toml`, which records how Kimün was installed. So `kimun update` always says `This terminal app comes with the desktop app. Update the desktop app to update it.`

Delete `install.toml`. It is in `~/.config/kimun/` on Linux and macOS, and in `%USERPROFILE%\kimun\` on Windows. The terminal app then finds out from its own path how it updates. To get a terminal app that updates itself, run the install script again with `--tui` (`-Tui` on Windows).

## Uninstall left a kimun command

The uninstall removes the terminal app from the install folder only. If the desktop app replaced a terminal app in another folder, remove that file yourself. Find it with `command -v kimun` or `Get-Command kimun`.

If you removed only the terminal app with `--uninstall --tui` (or `-Uninstall -Tui`), it stays removed. Preferences then shows the button `Install terminal app`.

## Ask and AI assistants

These entries cover [Ask](@/using-kimun/ai.md#ask) and the [MCP server](@/using-kimun/ai-mcp-server.md). Ask shows an error in place of the answer, or in the title of the question box.

### Ask says "no API key"

The message ends with ``no API key: set it with `kimun llm key`, or the ANTHROPIC_API_KEY environment variable``. The name of the variable changes with the provider. Kimün has no key for the provider that you chose. Type the key in Preferences, under AI provider, or run `kimun llm key`. See [Set an AI provider](@/using-kimun/ai.md#set-an-ai-provider).

If you set a base URL, Kimün does not use the environment variable. Then save the key with `kimun llm key`.

### Ask shows "model API error"

The message starts with `model API error:` and an HTTP status number. The text of the reply of the provider follows it. The status tells you the cause:

| Status | Usual cause | What to do |
|---|---|---|
| 401 or 403 | The API key is wrong, or it has no access. | Make a new key at the provider. Save it in Preferences or with `kimun llm key`. If the environment variable of the provider is set, it overrides the saved key. Then fix or remove the variable. |
| 404 | The model name is wrong. | Type the model name as the provider spells it. Run `kimun llm show` to see the name that Kimün uses. |
| 402 or 429 | You sent too many requests in a short time, or your account has no credit. | Wait, or add credit at the provider. |

### Ask shows "request to the model failed"

The message starts with `request to the model failed:`. Kimün did not get a reply. The provider is out of reach, or the request took too long.

If you use a local model, start the local program, for example Ollama. Make sure that the base URL is correct, for example `http://localhost:11434/v1`. Run `kimun llm show` to see it.

### Ask answers from few notes when you use a local model

Ask shows no error, but the answer uses only a few notes. The model does not support tool calling, so Ask cannot search again or read more notes. Ask answers from the results of its first search only.

To make sure that this is the cause, open the log file. See [Report a problem](#report-a-problem). Look for a line that contains `rejected tools`, such as `openai rejected tools (400 Bad Request):`. Then choose a model that supports tool calling.

### The AI app shows no Kimün tools

The AI app starts the `kimun` terminal app for the MCP server. If the AI app shows no tools from Kimün, do these steps:

1. Run `kimun --version` in a terminal. If the command is not found, install the terminal app. See [Installation](@/getting-started/installation.md). On Windows, open a new terminal after the install.
2. Restart the AI app. When the AI app starts, it starts the server. It does not start the server again later.

### The AI app finds old results

The AI app searches the index of the vault. If you, a sync tool or the AI app itself change notes outside Kimün, the index goes stale. Run `kimun workspace reindex`, then restart the AI app. See [Which vault the server opens](@/using-kimun/ai-mcp-server.md#which-vault-the-server-opens).

## Report a problem

Kimün writes a log file. Here is where you find it:

| System | Path |
|---|---|
| macOS | `~/Library/Application Support/kimun/kimun.log` |
| Linux | `~/.local/share/kimun/kimun.log` |
| Windows | `%APPDATA%\kimun\kimun.log` |

[Open an issue](https://github.com/nico2sh/kimun/issues) and include the last lines of this file. If Kimün crashed, include the lines that start with `[PANIC]`.
