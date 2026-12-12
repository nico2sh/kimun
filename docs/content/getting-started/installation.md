+++
title = "Installation"
weight = 2
+++

# Installation

## macOS and Linux

Run this command in a terminal:

```sh
curl -fsSL https://kimun.2co.dev/install.sh | sh
```

It installs the desktop app and the terminal app that comes with it. On macOS, open `Kimun.app` from Launchpad or Spotlight. On Linux, the desktop app appears in your application menu. The terminal app starts with the command `kimun`.

On macOS, `~/.local/bin/kimun` is a link to the terminal app inside `Kimun.app`.

If the script says that `~/.local/bin` is not on your `PATH`, follow the steps that it prints. If another `kimun` comes first on your `PATH`, for example one from Homebrew or Cargo, the script tells you. It does not remove that copy. See [The kimun command runs a Homebrew or Cargo copy](@/getting-started/troubleshooting.md#the-kimun-command-runs-a-homebrew-or-cargo-copy).

To install only one app, add `-s -- --tui` or `-s -- --gui` after `sh`:

- `--tui` installs only the terminal app. It updates itself with `kimun update`.
- `--gui` installs only the desktop app, with no `kimun` command.

On a Linux computer with no display, such as a server, the command with no option installs only the terminal app, as `--tui` does.

### Install folders

The script puts the apps in `~/.local/bin`. On macOS, `Kimun.app` goes to `~/Applications`. To use other folders, set `KIMUN_INSTALL_DIR` for the apps and `KIMUN_APP_DIR` for `Kimun.app` (macOS only):

```sh
curl -fsSL https://kimun.2co.dev/install.sh | KIMUN_INSTALL_DIR="$HOME/bin" sh
```

The script does not remember these folders. If you set one, set it again each time that you run the script.

## Windows

Run this command in PowerShell:

```powershell
irm https://kimun.2co.dev/install.ps1 | iex
```

It installs the desktop app and the terminal app that comes with it, in one folder. The folder is `%LOCALAPPDATA%\Programs\kimun`. To use another folder, run `$env:KIMUN_INSTALL_DIR = "D:\Apps\kimun"` first. It needs no admin rights. It adds a Start-menu shortcut for the desktop app. Open a new terminal to use the `kimun` command.

To install only one app, run `& ([scriptblock]::Create((irm https://kimun.2co.dev/install.ps1))) -Tui` or the same command with `-Gui`.

## Other ways to install

- Download a file from the [Downloads page](@/releases/_index.md). The download of the desktop app also contains the terminal app.
- Install with Homebrew: `brew tap nico2sh/kimun` and then `brew install kimun`.
- Install the terminal app with Cargo: `cargo install kimun-notes`.

## First start

When you start Kimün for the first time, a setup guide opens. It has six steps. Click `Next` to move on, or `Back` to go back.

![The first step of the setup guide](/img/gui-setup.png)

The guide asks for these choices:

1. The folder for your notes. Kimün suggests `~/kimun-notes`.
2. A theme.
3. An editor style: normal, or [vim](@/using-kimun/vim-mode.md).

The terminal app also asks whether your terminal font shows Nerd Font symbols. Choose yes only if the sample symbols look correct.

Kimün saves your choices only at the end. Press `Esc` at any step to cancel. To run the guide again, open the command palette and type "guided setup".

## Update

If you used the install script, Kimün tells you when a new version is ready. Click `Update now` in the message. You can also run the install command again.

If you installed only the terminal app with `--tui` (`-Tui` on Windows), add the same option when you run the install command again. A run with no option installs the desktop app too. The terminal app then comes with the desktop app and updates only with it.

If the terminal app comes with the desktop app, update the desktop app. One update of the desktop app updates both apps. When a new version is out, `kimun update` prints `This terminal app comes with the desktop app. Update the desktop app to update it.`

If you used Homebrew, run `brew upgrade kimun`. If you used Cargo, run `cargo install kimun-notes` again.

## Uninstall

Run the install script with `--uninstall`:

```sh
curl -fsSL https://kimun.2co.dev/install.sh | sh -s -- --uninstall
```

On Windows, run `& ([scriptblock]::Create((irm https://kimun.2co.dev/install.ps1))) -Uninstall` in PowerShell.

This removes the apps. To remove only one app, add `--tui` or `--gui` after `--uninstall` (`-Tui` or `-Gui` on Windows). If you remove only the desktop app (`sh -s -- --uninstall --gui`), the terminal app that comes with it goes too. The uninstall does not remove your notes or your settings. Your settings include `llm.toml`, which can hold your API key. To remove the key, delete `llm.toml`. See [Where Kimün keeps its files](#where-kimun-keeps-its-files).

## Where Kimün keeps its files

Your notes folder holds only your Markdown files. Kimün keeps its own files in a separate folder:

- Linux and macOS: `~/.config/kimun/`
- Windows: `%USERPROFILE%\kimun\`

That folder holds your settings (`config.toml`), the AI provider settings (`llm.toml`) and the search index of each workspace. `llm.toml` can hold your API key. Kimün can rebuild the index at any time, so you can delete it.
