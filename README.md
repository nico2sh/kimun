<div align="center">
  <img src="assets/logo.png" alt="Kimün Logo" width="80" height="80" />

  <h1>Kimün</h1>
  <p><strong>Simple note-taking. Fast, expressive search. AI-ready.</strong></p>

  <p>
    <a href="https://nico2sh.github.io/kimun/"><img src="https://img.shields.io/badge/docs-github%20pages-brightgreen?style=flat-square" alt="Documentation"></a>
    <a href="https://github.com/nico2sh/kimun/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="License"></a>
    <a href="https://crates.io/crates/kimun-notes"><img src="https://img.shields.io/crates/v/kimun-notes?style=flat-square&color=orange" alt="Crates.io"></a>
    <a href="https://github.com/nico2sh/kimun/stargazers"><img src="https://img.shields.io/github/stars/nico2sh/kimun?style=flat-square&label=stars" alt="Stars"></a>
    <a href="https://ratatui.rs/"><img src="https://img.shields.io/badge/Built_With_Ratatui-000?logo=ratatui&logoColor=fff" alt="Built With Ratatui"></a>
  </p>

  <em><strong>Kimün</strong> (Mapudungun): Knowledge, learning, or wisdom.</em>
</div>

---

**Kimün** is a note-taking app with a desktop app and a terminal app. Both use the same notes. Your notes are plain Markdown files in a folder that you own, so Kimün works next to tools like Obsidian, Logseq, and QOwnNotes. Everything stays on your computer. There is no account and no tracking.

Kimün is in heavy development. A new version can break your configuration file or your custom themes. If the app does not start after an update, remove your configuration file. Kimün then creates a new one.

<div align="center">
  <img src="assets/screenshot-gui.png" alt="The Kimün desktop app with the file list, the search panel, a note, and Ask" width="100%" />
</div>

---

## Quick Start

1. Install Kimün.

   On macOS and Linux, run this command in a terminal:

   ```bash
   curl -fsSL https://kimun.2co.dev/install.sh | sh
   ```

   On Windows, run this command in PowerShell:

   ```powershell
   irm https://kimun.2co.dev/install.ps1 | iex
   ```

2. Start the desktop app from your application menu, or type `kimun` in a terminal.
3. Follow the setup guide and choose a folder for your notes.
4. Optional: set an AI provider to ask questions about your notes. See [Ask](https://nico2sh.github.io/kimun/using-kimun/ai/#ask-without-a-server). The optional Kimün server adds search by meaning. See [Semantic search](#semantic-search-and-ask-optional).

Then you can write:

- Press `Ctrl+K` to search.
- Press `Ctrl+W` to write a quick note.
- Type `[[` to link to another note, and `#` to add a tag.

To try Kimün with sample notes, clone this repository and run `kimun --config ./example/config.toml`.

You can also install with Homebrew, Cargo, or a direct download. See the [Installation page](https://nico2sh.github.io/kimun/getting-started/installation/).

---

## Documentation

The [documentation site](https://nico2sh.github.io/kimun/) has guides for both apps, search, themes, and the command line.

---

## Features

- Search: find notes by words, name, tag, link, or property. The search is local and fast.
- Links: use `[[wikilinks]]` and Markdown links. Backlinks show where a note is linked from.
- Properties: add facts such as `status` or `due` to a note, and search by them.
- Journal: press `Ctrl+J` for a note for today.
- Workspaces: keep separate notes folders, for example `personal` and `work`, and switch with `F5`.
- Vim keys: use the built-in vim mode, or your own Neovim, in the terminal app.
- Themes: choose from 67 built-in themes, or make your own.
- Command line: use `kimun` in scripts. For example, `kimun journal "Finished the deploy"` adds a line to today's journal.
- Wiki: build a knowledge base that your AI assistant writes and keeps up to date, with the [Karpathy method](#a-wiki-that-your-ai-assistant-keeps) as a built-in feature.
- AI (optional): an AI assistant can read and write your notes. It uses an [MCP server or a skill](https://nico2sh.github.io/kimun/using-kimun/ai/). Ask answers questions from your notes with an AI provider that you choose. The optional [Kimün server](server/README.md) adds search by meaning.

<div align="center">
  <img src="assets/screenshot.png" alt="The Kimün terminal app with the rail, the file list, and the editor" width="100%" />
</div>

---

## Main shortcuts (terminal app)

| Shortcut | What it does |
| --- | --- |
| `Ctrl+K` | Search your notes |
| `Ctrl+O` | Find a note by name |
| `Ctrl+B` | Start a command sequence. For example, `Ctrl+B` then `f b` opens the backlinks |
| `Ctrl+U` | Follow the link under the cursor |
| `Ctrl+T` | Show or hide the side panel |
| `Ctrl+W` | Write a quick note |
| `Ctrl+J` | Open today's journal |
| `F5` | Switch workspace |

Press `F1` in the app for help. The desktop app has its own [shortcuts](https://nico2sh.github.io/kimun/using-kimun/desktop-app/#shortcuts).

---

## AI assistants

An AI assistant can search, read, and edit your notes. Kimün saves a backup of the old text before a change.

To add the MCP server to Claude Code, run this command one time:

```bash
claude mcp add kimun -- kimun mcp
```

To add the skills, run this command:

```bash
npx skills add nico2sh/kimun
```

Without Node, run `kimun skill install` instead.

The [documentation](https://nico2sh.github.io/kimun/using-kimun/ai-mcp-server/) has setup steps for other tools.

---

## A wiki that your AI assistant keeps

Kimün supports the wiki method that Andrej Karpathy [described](https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f), as a built-in feature. You collect raw sources, such as web pages and articles. An AI assistant reads them and writes wiki pages that sum them up and link to each other. Later you ask the wiki your questions. You do not dig through a pile of raw files. The pages are plain notes, so you can read, edit, and search them like any other note.

Kimün gives you the frame for it:

- Layout: `kimun wiki init` builds the folders, the rules note, and the log note. The apps do the same from Preferences, Wiki. You choose the folder names.
- Open format: the wiki uses the [Open Knowledge Format](https://github.com/open-knowledge-format/open-knowledge-format) (OKF). Kimün writes an `index.md` file in each wiki folder. Other tools and agents can read the wiki folder without Kimün.
- Skills: the `kimun-wiki` skill teaches your assistant the routine. It saves a source, updates the pages, answers from the wiki, and checks it.
- Tools: your assistant can save a web page as a source and check the wiki for stale pages, broken links, and missing facts.
- Protection: Kimün refuses edits to the sources folder, so the sources stay as you saved them.
- Retrieval: search, search by meaning, and Ask all work on the pages. Ask knows which notes are pages and which are sources, and it warns you about a page with a known problem.

Your assistant writes and judges. Kimün saves, protects, and checks. Kimün makes no call to an AI model for the wiki. To set up the skills, see [AI assistants](#ai-assistants). The [wiki guide](https://nico2sh.github.io/kimun/using-kimun/wiki/) has the full steps.

---

## Semantic search and Ask (optional)

Ask needs no server: set an AI provider in Preferences, or run `kimun llm set`. The Kimün server adds search by meaning, and it can also answer questions. It can run fully on your computer. To install it and start it at login, run this command:

```bash
curl -fsSL https://kimun.2co.dev/install-server.sh | sh -s -- --service
```

Then open Preferences, go to Server, and enter `http://localhost:7573`. The first start downloads a model of a few hundred MB, so wait a minute. The [server README](server/README.md) has the Docker and Cargo installs, and the configuration.

The script works on Linux and on macOS with Apple silicon. On Windows, run the server with Docker, or inside WSL2 with the same command. There is no Windows install script.

To update the server, run the same command again. If you installed the server with `--service` on the same computer, the desktop app also offers an `Update now` button.

---

## A note on AI usage

I used AI to build Kimün, mostly for the UI, both the TUI and the GUI. AI development is now common, and I think the specs are as important as the code, so they belong in the repository too. You can read the specs and documents I used in the `design/` directory. They show how the app was built and explain many of its design decisions.

I did not build this app by blindly prompting an AI. The design is intentional, and the codebase started as a personal project years ago. I made the logo by hand in Inkscape, after some drafts on paper. Do not use AI for art!

---

## Contributing

To send a fix or an improvement:

1. Fork the repository.
2. Create a branch (`git checkout -b feature/amazing-idea`).
3. Commit your changes (`git commit -m 'feat: Add amazing feature'`).
4. Push the branch (`git push origin feature/amazing-idea`).
5. Open a Pull Request.

---

## Credits

Kimün uses these projects and libraries, and took ideas from them:

- UI: [Ratatui](https://github.com/ratatui/ratatui) and [GPUI Kit](https://gpui-kit.com/).
- Search: [Nucleo](https://github.com/helix-editor/nucleo) for fuzzy matching, and [ignore](https://github.com/BurntSushi/ripgrep/tree/master/crates/ignore) for directory walking.
- Editor integration: [nvim-rs](https://github.com/KillTheMule/nvim-rs) for Neovim synchronization.
- Inspiration: [Obsidian](https://obsidian.md/), [Logseq](https://logseq.com/), and [QOwnNotes](https://www.qownnotes.org/).

---
