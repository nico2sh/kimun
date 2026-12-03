+++
title = "CLI"
weight = 17
+++

# Command line

The `kimun` command lets you work with your notes from a terminal. Run `kimun --help` to see every command. This page shows the common ones.

## Find notes

```sh
kimun search "rust"                       # notes that contain "rust"
kimun search "#important -#archived"      # tagged important, not archived
kimun search "<projects"                  # notes that link to "projects"
kimun notes                               # list all notes
kimun notes --path "journal/"             # list the notes in a folder
kimun labels                              # list all tags
```

The query is the same as in the apps. See [Search](@/using-kimun/search.md).

## Read a note

```sh
kimun note show "projects/garden"
```

You can leave out the `.md` ending.

## Write notes

```sh
kimun note create "projects/garden" "First idea"     # new note (fails if it exists)
kimun note append "projects/garden" "Another idea"   # add to the end (creates the note if needed)
kimun note quick "Look into async patterns"          # save to the inbox
kimun journal "Met with Alex"                        # add to today's journal
```

You can also send text to a command from another program:

```sh
echo "Piped idea" | kimun note quick
```

To change text in a note, use `replace`. To replace the whole note, use `overwrite`. To remove a note, use `delete`. The last two need `--force`.

```sh
kimun note replace "projects/garden" "TODO" "DONE" --all
kimun note delete "inbox/old-idea" --force
```

### Properties

```sh
kimun note prop list "projects/garden"
kimun note prop set "projects/garden" status active
kimun note prop remove "projects/garden" status
```

## Backups

Before a command overwrites, replaces, or deletes text, Kimün saves the old text in a hidden folder in your notes folder. Kimün keeps these backups for 30 days. Search does not show them. Editing in the apps does not make backups, because the editor has undo.

## Workspaces

```sh
kimun workspace init --name work ~/work-notes
kimun workspace list
kimun workspace use work
```

See [Workspaces](@/getting-started/workspaces.md).

## Kimün server

```sh
kimun server use http://localhost:7573    # save the address
kimun server use <url> --token SECRET     # save the address and a token
kimun server use --off                    # remove the address and the token
kimun server status                       # show the state and the next step
```

Without `--token`, a changed address clears the saved token. See [Semantic search and Ask](@/using-kimun/server.md).

## AI provider

```sh
kimun llm show                                       # show the provider, the model and where the key comes from
kimun llm set --provider anthropic --model <model>   # set the provider and the model
kimun llm set --provider openai --model <model> --base-url http://localhost:11434/v1
kimun llm key                                        # type the API key at a hidden prompt
echo "$KEY" | kimun llm key                          # read the key from standard input
```

The providers are `anthropic`, `openai`, `gemini`, `mistral` and `openrouter`. `--base-url` works with `openai` only. `kimun llm set` keeps a key that is already in the file. When `kimun llm key` does not run in a terminal, it reads one line from standard input. An empty key removes the key from the file. No command shows the key. See [Ask without a server](@/using-kimun/ai.md#ask-without-a-server).

## Wiki

```sh
kimun wiki init                           # set up /wiki, /wiki/sources, the schema note, the log and the first index.md
kimun wiki clip https://example.com/page  # save a web page as a source
kimun wiki check                          # check the wiki rules (exit code 1 on a problem)
kimun wiki check --format json            # the same, as data
kimun wiki catalogue                      # list the wiki pages, or the groups of a large wiki
kimun wiki catalogue --group /wiki/bees  # list the pages of one group
kimun wiki stamp                          # give each source a hash and an ingest date
kimun wiki index                          # rewrite the index.md files of the wiki
```

A wiki of up to 200 pages gives one list. If the pages of a larger wiki fall into two or more groups, you get one line for each group. `--group` lists one group. A larger wiki with only one group gives the first pages and the total, and ends with `N of M pages shown`. With `--format json`, the output has a `view` field. The value is `"pages"` for a list of pages, or `"overview"` for the groups. `kimun wiki index` writes one `index.md` file in each wiki folder that holds pages, and prints each file that it changed. A wiki is a set of notes that an AI agent keeps up to date from your sources. See [Wiki](@/using-kimun/wiki.md).

## AI assistants

```sh
kimun mcp --print-config                  # JSON settings for an AI app
kimun skill install                       # copy the skills to Claude Code and Codex
kimun skill install --only ask            # install one skill: ask, cli or wiki
kimun skill install --dir ~/my-skills     # write into another folder
kimun skill install --force               # replace a folder that differs
```

`kimun mcp --print-config` writes the JSON block to standard output. Copy it into the settings of the app. The `claude mcp add` line goes to standard error. `kimun skill install` refuses a skill folder that is itself a symbolic link, and it does not follow such a link to replace the folder. A skills folder that is a link is used as it is. See [Skills](@/using-kimun/ai-skills.md) and [MCP server](@/using-kimun/ai-mcp-server.md).

## Check your keys

```sh
kimun doctor
```

This shows which keys your terminal can send. See [Troubleshooting](@/getting-started/troubleshooting.md).

## Use another settings file

```sh
kimun --config /path/to/config.toml <command>
```
