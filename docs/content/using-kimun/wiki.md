+++
title = "Wiki"
weight = 24
+++

# Wiki

> This feature is experimental. It can change between releases.

A wiki is a set of notes that an AI agent writes and keeps up to date for you. The idea comes from a method that Andrej Karpathy [described](https://gist.github.com/karpathy/442a6bf555914893e9891c11519de94f). You collect raw sources, such as web pages and articles. The agent reads each source and writes wiki pages that sum it up. Over time the pages link to each other and form a body of knowledge about your topics.

The method has three parts:

- Sources are raw notes. Nobody changes them after they are saved. They are the ground truth.
- Wiki pages are notes that the agent writes and updates. Each page says which sources it draws on.
- The schema note is a normal note with the rules. You and the agent both follow it.

Kimün does the parts that need no judgment. It saves web pages as sources, protects the sources, and checks the wiki for facts that are wrong. The agent does the parts that need judgment, such as writing pages. Kimün makes no call to an AI model for the wiki.

A vault that is not a wiki does not change. Kimün treats a vault as a wiki only after you set it up.

## What Kimün provides

Kimün supports this method as a built-in feature. It gives you a frame for a knowledge base that an AI agent builds and maintains. You search it and ask it questions later.

- Layout: one command, one click in Preferences, or one key sequence builds the folders and the notes. You choose the folder names.
- Skills: the `kimun-wiki` skill teaches an agent the routine. The agent learns to save a source, update pages, answer from the wiki, and check it.
- Tools: an agent can save a web page as a source, stamp a source, list the pages, and check the wiki. The same steps work from the command line.
- Protection: Kimün refuses edits to the sources folder, so the sources stay as you saved them.
- Retrieval: the pages are normal notes. You find them with search, search by meaning, and Ask. Ask knows which notes are pages and which are sources. It warns you about a page with a known problem.

The agent writes the pages and judges the facts. Kimün saves, protects, and checks. The agent keeps the pages tidy and linked, so the knowledge base is easy to search.

## Set up

Run this command in a workspace:

```sh
kimun wiki init
```

The command creates these items:

- The file `.kimun/wiki.toml`. It declares the vault as a wiki. It is hidden, so it never appears as a note.
- The folder `sources`, for raw sources.
- The folder `wiki`, for the pages.
- The note `wiki/schema.md`, with starter rules.
- The note `wiki/log.md`, where the agent writes one entry for each piece of work.

The command prints one line for each item. The word `created` means that it made the item. The word `kept` means that the item was already there. The command never overwrites anything, so you can run it again at any time.

To use other folder names, add the flags:

```sh
kimun wiki init --sources raw --wiki notes/wiki
```

The log note and the schema note go inside the wiki folder.

The schema note has a Folders section. It says that the wiki is flat until the first regroup. After that, each page goes in the subfolder of its topic and gets a link on the group page of that subfolder.

Edit `wiki/schema.md` to fit your needs. It tells the agent how to name pages, which properties to set, and how to ingest a source. The AI agent reads it before it writes.

## The declaration file

The file `.kimun/wiki.toml` holds the rules that Kimün can check. This is the default file:

```toml
sources = "/sources"
wiki = "/wiki"
log = "/wiki/log.md"
schema = "/wiki/schema.md"
required_properties = [
    "summary",
    "sources",
    "updated",
]
```

The keys have these meanings:

| Key | Meaning |
| --- | --- |
| `sources` | The folder of raw sources. Kimün protects this folder. |
| `wiki` | The folder of wiki pages. |
| `log` | The note where the agent logs its work. |
| `schema` | The note that holds the prose rules. |
| `required_properties` | The properties that every wiki page must have. |

Each rule has a limit. The sources folder and the wiki folder must be different, and one must not contain the other. Neither can be the vault root. The log note and the schema note must be different notes, and neither can be inside the sources folder.

An unknown key is an error, so a typo never turns a rule off silently. If the file has a mistake, the commands tell you what to change.

## Sources are protected

When an automated tool changes a note in the sources folder, Kimün refuses. This holds for the `kimun` commands and for the MCP server. These actions on an existing source fail:

- Overwrite or replace text
- Append
- Move or rename
- Delete

This is the message:

```
Error: /sources/bees.md is in the sources folder that .kimun/wiki.toml protects. Automated edits cannot change it.
```

The command exits with code 2. Creating a new source is allowed. You can still edit a source yourself in the editor, because the rule guards against a mistake of the agent and not against you.

## Save a web page

The terminal app and the desktop app can also clip a page. See [Clip a web page](@/using-kimun/tui.md#clip-a-web-page) and [Clip a web page](@/using-kimun/desktop-app.md#clip-a-web-page). In a wiki vault, the clip defaults to a source. One toggle makes it a plain note.

```sh
kimun wiki clip https://example.com/article
```

The command fetches the page, keeps the main content, converts it to Markdown, and saves it as a new source. It prints the path, the number of words that it saved, and the title:

```
Saved /sources/2026-11-28-example-domain (28 words)
Title: Example Domain
```

If the page has 100 words or fewer, the command adds a line that starts with `Warning`. A login page or a block page that a site sends as a normal page is usually this short. Open the note and make sure that it has the text you wanted.

The note name is the date and a short form of the title. The note starts with these properties:

| Property | Value |
| --- | --- |
| `source_url` | The address you gave. |
| `ingested_at` | The date of the clip. |
| `content_type` | The kind of content, such as `text/html`. |
| `content_hash` | A fingerprint of the text. |

The first heading of the note is the title of the page. For a Markdown page, the title is the first of these that exists: the `title` of its front matter block, its first heading, or the file name of the address. For a plain text page, the rule is shorter. If the text starts with a front matter block, the title is its `title`. Otherwise the title is the file name of the address, such as `rfc2616.txt`. If the address has no file name, the title is the host. Kimün removes a front matter block from the saved text of both kinds, because the note has its own properties.

If you clip the same address again, Kimün saves a second note with the ending `_0`. It does not check for duplicates. Look at the sources folder first.

### What the command accepts

The command protects your computer, because an AI agent can choose the address. These limits apply:

- The address must start with `https`. Every redirect must lead to `https` too. A page can redirect at most five times.
- The address must be on the public internet. Addresses on a private or local network are refused, for example `localhost` or `192.168.1.5`. Kimün checks every connection, so a redirect cannot lead to a private address.
- The page can have at most 20 MB. An HTML page can have at most 2 MB of source text.
- Loading must finish in about a minute. The conversion has its own time limit.
- The page must be HTML, Markdown, or plain text. Kimün saves Markdown and plain text as they are. Other kinds, such as PDF files, are refused.
- Kimün reads the page as UTF-8. A page in another encoding can show wrong characters.
- A page that needs a login, or that builds its text with JavaScript, gives little or no content. Kimün does not run JavaScript.

Kimün does not use a proxy from your environment.

When a clip fails, the command exits with code 2 and gives one of these messages:

| Message | Cause |
| --- | --- |
| `Only https addresses can be clipped: ...` | The address starts with `http` or another scheme. |
| `The host ... is on a private or local network and is not allowed.` | The address is not public. |
| `This is not a usable web address: ...` | The address does not parse. |
| `This vault has no wiki declaration. Run kimun wiki init.` | You did not set up the wiki. |
| `The page is larger than the limit of N MB.` | The page is over a size limit. |
| `The page took too long to load.` | A time limit passed. |
| `The address redirected too many times.` | The page redirected more than five times. |
| `The server answered with status N.` | The server gave an error, such as 404. For 401, 403, 429, and 451, the message adds that some sites refuse automated requests. |
| `This kind of content cannot be clipped: ...` | The page is not HTML, Markdown, or plain text. |
| `The page has no readable content.` | Kimün found no text. |
| `The network request failed: ...` | The connection failed. |

## Check the wiki

```sh
kimun wiki check
```

The command reads the index and checks the notes against the rules. It never calls an AI model, so it is fast and gives the same result on every computer. If you changed notes outside Kimün, run `kimun workspace reindex` first.

Each finding is one line. It has the level, the rule, the note, and a message:

```
problem  unresolved_link  /wiki/bees  The link "nowhere" points to no note.
info  unstamped  /sources/bees  The source has no content_hash, so a change to it cannot be found.
7 problems, 1 info, 4 notes checked.
```

A vault without a wiki declaration gets the first three rules. A wiki gets all of them.

| Rule | What it finds | Level |
| --- | --- | --- |
| `orphan` | A note that no other note links to. | problem |
| `unresolved_link` | A link that points to no note. This is also a page that is missing. | problem |
| `ambiguous_link` | A link that matches more than one note. | problem |
| `missing_property` | A wiki page that lacks a required property. A page whose properties do not parse gets one finding that says so. | problem |
| `missing_source` | An item in the `sources` property of a page that names no note. | problem |
| `source_modified` | A source whose text no longer matches its `content_hash`. | problem |
| `stale_page` | A page with an `updated` date before the `ingested_at` date of a source that it cites. The same day is not stale. | problem |
| `unstamped` | A source with no `content_hash`, so Kimün has nothing to compare. | info |
| `catalogue_too_large` | A group with more than 200 pages. | info |
| `long_summary` | A summary with more than 200 characters. | info |
| `missing_group_page` | A subfolder of the wiki without a group page, or a group page without a `summary`. | info |

Put quotes around a property value that has a colon and a space, such as `summary: "Mites: how to count them"`. Without the quotes, the whole properties block fails to parse. Kimün then reports one `missing_property` finding that says so.

Give sources and wiki pages different names. If `/sources/bees` and `/wiki/bees` both exist, the link `[[bees]]` is ambiguous. Then the stale check cannot use that source.

If the command finds a problem, it exits with code 1. An `info` finding alone gives code 0. To get the findings as data, add `--format json`:

```sh
kimun wiki check --format json
```

The JSON has the fields `declared`, `notes_checked`, and `findings`. Each finding has `rule`, `severity`, `path`, and `message`.

To list only the notes that have a finding, add `--format paths`. The command prints each path once, one on each line. If the wiki is clean, it prints nothing. The exit code stays the same.

Kimün cannot find contradictions, claims that are out of date, or topics that the wiki covers too thinly. These need judgment. The AI agent checks them with the [skill](@/using-kimun/ai-skills.md).

## Stamp sources

When a source has a `content_hash`, it has a baseline. The command `wiki clip` writes the hash for you. A source that you or a sync tool created has none. Run this command to add the properties:

```sh
kimun wiki stamp
```

The command writes `content_hash` and `ingested_at` into every source that lacks a hash, and prints the path of each one. It uses the current text as the baseline and today as the date. If it cannot stamp a source, it prints that source and exits with code 1. When all sources have a hash, the command prints `Nothing to stamp.`

This is the one write that protection allows on an existing source.

## The catalogue

```sh
kimun wiki catalogue
```

If the wiki has up to 200 pages, the command lists each page with its path, title, type, and summary. The type comes from the `type` property and the summary from the `summary` property. To change the limit, add `--limit 50`. For data, add `--format json`.

If the wiki has more pages than the limit and its pages fall into two or more groups, the command gives an overview. The pages at the top of the wiki count as one group. The overview shows one line for each group:

```
group /wiki/bees  42 pages  How to keep bees and read the hive
group /wiki/honey  18 pages  titles: Harvest, Storage
212 pages in 9 groups. List one group with the group argument.
```

A group is a subfolder of the wiki folder. A line shows the summary of the group page. If the group has no group page summary, the line lists page titles instead. A summary shows at most 200 characters.

To list the pages of one group, add its folder path. Use the folder path from the overview line.

```sh
kimun wiki catalogue --group /wiki/bees
```

If the group has more pages than the limit, the command cuts the list. The last line then says how many pages it shows. For example, `--group /wiki/bees --limit 20` ends with `20 of 42 pages shown`. If the group has no pages, the command prints `No pages in group /wiki/bees.`

If the wiki has more pages than the limit but no groups, the command never gives an overview. A flat wiki has one group only. The command lists the first pages up to the limit and ends with `N of M pages shown`, with the full total.

The MCP tool `wiki_catalogue` takes the same choice as the argument `group`.

## Groups and group pages

A group page is a note with the name of its folder, such as `/wiki/bees/bees`. It has a `summary` and an `updated` date. It needs no `sources`. It links to each page of its group. The agent writes it. Group pages never show as orphans.

A parent page is a wiki page directly at the top of the wiki folder that links at least one group page. Like a group page, it needs only `summary` and `updated`, and it never gets an orphan finding. A split leaves the old group page at the top of the wiki as a parent page.

The group page gives the overview its text. A group page without a summary makes the line fall back to page titles, and `wiki check` reports `missing_group_page`.

## Regroup a large wiki

If a group has more than 200 pages, `wiki check` reports `catalogue_too_large`. A regroup splits the group into subfolders by topic. Ask proposes it when you lint the wiki. The agent can also do it with the `kimun-wiki` skill.

The regroup follows these rules:

- Kimün moves each page itself, so links to it keep working. An agent that works through MCP uses the tool `move_note` for the same job.
- Each note that Kimün changes is backed up first.
- Folders never nest. A group is one folder below the wiki folder.
- If a split replaces an old group page, Kimün moves it to the top of the wiki. It stays there as a parent page. It never deletes it.
- If a note anywhere in the vault already has the name of a new group page, Kimün refuses that folder. A link to that name then becomes ambiguous.
- Kimün never merges groups back.

## Run the check on a schedule

Kimün has no scheduler, because the app is not always running. Use the scheduler of your system, or the scheduler of your AI agent.

On Linux and macOS, add a line to your crontab with `crontab -e`. This line checks the wiki every Monday at 8:00 and saves the result:

```sh
0 8 * * 1 kimun wiki check --format json > "$HOME/wiki-report.json"
```

Cron uses a short path. If it cannot find `kimun`, write the full path of the program, which `which kimun` shows. The command uses the current workspace. When there are problems, the exit code is 1. Use it to run a command that tells you:

```sh
0 8 * * 1 kimun wiki check > "$HOME/wiki-report.txt" || notify-send "The wiki has problems"
```

With an AI agent that has a scheduler, give it a task such as this one:

> Every Monday, call `wiki_check`. Fix each problem that it names. Then tell me what you fixed and what is still open.

## In the desktop app

The desktop app sets up a wiki and changes its folders. It has no screen for the other wiki commands.

To set up a wiki, open Preferences and choose Wiki. The section comes after Server. It shows five fields:

- Sources folder
- Wiki folder
- Log note
- Schema note
- Required properties

The fields start with the defaults of `kimun wiki init`. Separate the required properties with commas. If you change the wiki folder, the log note and the schema note follow it, unless you edited them.

If the vault is not a wiki, the button reads `Set up wiki`. Click it to create the declaration, the folders, and the two notes. Below the button, one line for each folder and note says `Created` or `Kept`.

If the vault is a wiki, the fields show the saved declaration and the button reads `Apply`. Click it to save your changes. Apply creates what is missing and never moves a note. The old folders and their notes stay where they are.

If you change the sources folder, the section tells you before you click. The old folder is no longer protected, and the new folder is. If the schema note exists, Apply does not change its text. Edit it so that it names the new layout.

If the file `.kimun/wiki.toml` has a mistake, the section says so. It shows the words of the file reader in a box with a monospace font, so the pointer under the faulty text lines up. Fix the fields and click `Set up wiki`. The button replaces the file.

If the vault already has a folder with the name of the sources folder, Kimün uses it as the sources folder. From then on, Kimün protects it from automated edits.

The section acts at once. Save and Cancel do not apply to it, because the declaration is stored with your notes.

To set up a wiki with the defaults, press `Ctrl+Shift+B v w`. You can also open the command palette and run `+vault · set up wiki`. The app tells you the result in one line:

- `Wiki set up: created ...` lists the items that it made.
- `This vault is already a wiki. Change its folders in Preferences, Wiki.` means that nothing was missing.
- `The wiki declaration has a mistake. Fix it in Preferences, Wiki.` means that the file needs a repair.

If you deleted the wiki folder by accident, open Preferences, Wiki and click `Apply`. You can also run `+vault · set up wiki` in the palette. Both make the folder again.

## In the terminal app

The terminal app sets up a wiki and changes its folders, like the desktop app. It has no screen for the other wiki commands.

To set up a wiki, open Preferences and choose Wiki. The section comes after Server. It shows the same five fields as the desktop app:

- Sources folder
- Wiki folder
- Log note
- Schema note
- Required properties

Each field has a hint under its name. Separate the required properties with commas. If you change the wiki folder, the log note and the schema note follow it, unless you edited them.

Press `Tab` or `Down` to move to the next field. The last stop is the button. Press `Shift+Tab` or `Up` to go back. `Left` and `Right` move the cursor in a field.

If the vault is not a wiki, two lines explain what a wiki is. The button reads `Set up wiki`. Press `Enter` on it, or click it, to create the declaration, the folders, and the two notes. Below the button, one line for each folder and note says `Created` or `Kept`.

If the vault is a wiki, the fields show the saved declaration and the button reads `Apply`. Press `Enter` on it to save your changes. Apply creates what is missing and never moves a note.

Press `Enter` in a field to apply too. After an apply, the keyboard focus moves to the button.

If you change the sources folder, the section tells you before you apply. The old folder is no longer protected, and the new folder is.

If the file `.kimun/wiki.toml` has a mistake, the section shows the words of the file reader in a box. Fix the fields and apply. The button replaces the file.

The section acts at once. The Save command does not apply to it, because the declaration is stored with your notes. If you press `Esc` before you apply, the app drops the values that you typed.

To set up a wiki with the defaults, press `Ctrl+B v w`. The leaf `set up wiki` is in the `+vault` group. It also shows in the command palette, the help, and the panel that lists your choices. The app tells you the result in one line. The lines are the same as in the desktop app.

## Ask and the wiki

When the vault is a wiki, Ask knows it. Ask knows which folder holds the pages and which holds the sources. It also knows the text of the schema note. A very long schema note is cut at 8,000 characters, so Ask sees only the first part. Ask knows the count for each rule of `kimun wiki check` and the first 20 findings, problems first.

If Ask relies on a page that has a finding, such as a stale page, it is told to warn you. If a page and a source disagree, it is told to warn you too. The model decides this from the notes it read, so the warning is not guaranteed.

In the Sources view of an answer, a note under the wiki folder shows the word `Wiki`. A note under the sources folder shows the word `Source`. The log note and the schema note show `Wiki`, because they are in the wiki folder. Other notes show no word.

Ask has a `wiki_catalogue` tool. The model can call it to list the pages, or the groups of a large wiki. Ask still searches the whole vault first. This includes your journal. A note that is not in the wiki can still answer the question.

The app collects these facts once for each thread. If you change a note or fix a finding during a thread, the thread does not see it. Start a new thread to see the change. If the check takes more than two seconds, the thread has no findings. It still has the roles and the schema.

Ask can [propose changes](@/using-kimun/server.md#proposed-changes) to your notes in every vault. In a wiki, the model never creates a file in the sources folder. It never edits the text of a source, so your sources stay as they were. Two actions that you confirm write into that folder. The save on the first card of an [ingest](#ingest-a-source) adds a source. The lint fix for `unstamped` adds the stamp properties to the sources that have none, and does not change their text.

A vault that is not a wiki does not change. Ask needs the [server](@/using-kimun/server.md), so a wiki without a server has no Ask.

### Lint your wiki

Lint asks the model to explain the problems of your wiki and to fix some of them. It needs a wiki, the [server](@/using-kimun/server.md), and a language model (LLM) on the server. An older server cannot lint, so its answer can say that, or it can answer from the short summary that it gets with every question.

To start a lint run, use one of these:

- Press the leader chord `a l`, the leaf `lint wiki` of the `ask` group.
- Choose `lint wiki` in the command palette.
- Type the word `lint` alone in the question box. Any letter case works, and spaces around the word are fine.

While an answer is still coming or a card runs, the terminal app refuses the typed word and the `a l` chord. It shows `Ask is busy. Try again when the answer is done.` and keeps the typed text. The desktop app does the same.

The typed word starts a lint run only in a vault that has a wiki. In any other vault, the word is a normal question. In a vault without a wiki, lint from the leaf or from the palette fails. The turn shows the message `This vault has no wiki. Lint needs a wiki.`

Each lint run checks the wiki again with `wiki check`, in the background. It stops after 30 seconds and shows the message `The wiki check took longer than 30 seconds, so Kimün stopped it. Try again.` Kimün then sends a report of the findings with the question.

The report holds the count of every kind of problem. It holds up to 10 findings of each kind and at most 50 findings in all. The answer tells you how many findings were left out. Lint has no "continue". To see more, fix some problems and run lint again. The fixed problems drop out of the report.

The answer explains the findings in groups. The model reads the pages that the findings name. If it sees a contradiction or a stale claim in those pages, it mentions it. It mentions no others. It does not scan the whole vault for contradictions, and the answer says so. If the report is empty, the answer says that the wiki is clean. A clean answer is not proof that the wiki has no contradictions. The check looks for rule problems, and the model reads only the pages that the findings name.

Eight kinds of problems get a fix card:

- A page that lacks a required property (`missing_property`). The fix sets the property.
- A page that no other page links to (`orphan`). The fix links the page from its group page, from a parent page, or from a related page.
- A link to a page that does not exist (`unresolved_link`). The fix creates the page. If the model is sure which note you meant, the fix edits the link text instead.
- A link that points to several notes (`ambiguous_link`). If the model is sure which note you meant, the fix edits the link text.
- A source that has no stamp (`unstamped`). The fix stamps every unstamped source.
- A group with more than 200 pages (`catalogue_too_large`). The fix is a regroup. See [The regroup card](#the-regroup-card).
- A summary with more than 200 characters (`long_summary`). The fix sets a shorter summary.
- A subfolder without a group page, or a group page without a summary (`missing_group_page`). The fix creates the group page or sets its summary.

The card works like the one in Ask. Tick the changes that you want, then press `Confirm` (`Apply N changes` in the desktop app). See [proposed changes](@/using-kimun/server.md#proposed-changes). The model is told never to set `updated` to hide a stale page, and you confirm every change on the card.

Three kinds of problems are only explained: `stale_page`, `source_modified`, and `missing_source`. Each one needs your judgment about the content. A lint answer ends with a line such as `Pages to review: /wiki/old.md [7], /wiki/other.md [8]`. In the terminal app, a click on a number selects that note in the Sources view. Press `o` there to open the note. In the desktop app, a click on a number opens the Sources view at that note.

When you ask again with `r` on a lint answer, Kimün runs a fresh check. The desktop app has a `Lint wiki` item in the Ask `⋯` menu. In a vault with a wiki, an empty conversation also has a `Lint wiki` button. See [Ask actions](@/using-kimun/desktop-app.md#ask-actions).

### The regroup card

A regroup item on the card reads like this: `Regroup: move 212 pages into 9 folders. 3 notes outside the wiki change.` The count covers the notes outside the wiki whose text changes. Those are notes with a link by a full path, or a link by a name that is not unique. Kimün fixes those links.

The item has a list of the moves. The list also shows the summary that each new group page gets, in lines such as `New group page /wiki/bees/bees: "Bees and hives"`. For a split, it also shows the move of the old group page. In the terminal app, a mark shows at the item: `▸` for a closed list and `▾` for an open list. Press `d` to open or close the lists. If a list exists, the key hints show `d`, also after you confirm. A click on a line of the list does nothing. In the desktop app, click the mark, or press `d`.

One confirmation runs every move. Links keep working. Kimün backs up each changed note. A split moves the old group page to the top of the wiki and never deletes it.

### Ingest a source

Ingest takes a web page or a note and asks the model to add it to your wiki. It needs the [server](@/using-kimun/server.md) and a language model (LLM) on the server. You confirm every change.

To start an ingest, use one of these:

- Type `ingest` and a URL or a note path in the question box, then send it. Any letter case works. If the note name has spaces, put it in double quotes, for example `ingest "Bee health"`. You can also paste a URL into the question box. Only the first line of a paste is used.
- Press the leader chord `a i`, the leaf `ingest` of the `ask` group. In the terminal app, it fills the question box with `ingest `, moves the cursor there, and does not send. If the box already has text, the word goes in front of that text. Type the URL or the note path, then send it. In the desktop app, it opens a chooser where you pick a note or type a URL. See [Ask actions](@/using-kimun/desktop-app.md#ask-actions).

While an answer is still coming or a card runs, the terminal app refuses a typed `ingest` and its argument. It shows `Ask is busy. Try again when the answer is done.` and keeps the typed text.

The word `ingest` alone is a normal question. So is `ingest` followed by more than one word without quotes, such as `ingest the news from today`.

The first card saves the source. In a wiki, a URL gives the card `Save <url> as a source`. A note outside the sources folder gives the card `Copy <note> into the sources folder as a source`. A note that is already in the sources folder gives no card, and the follow-up turn starts at once. When you press `Confirm` (`Apply N changes` in the desktop app), or click the chip, Kimün saves the page. If you dismiss the card, nothing follows.

A URL always gets its card. Kimün refuses the page only after you confirm. If the page is not https, the line shows `failed: Only https addresses can be clipped:` and the address. If the host is on a private or local network, the line shows `failed:` and the message that the host is not allowed. Any other failed save also shows `failed:` with the reason. When a save fails, nothing follows.

A URL or a note that you saved before is not saved again. The line of the card then says `done (already saved)`. An ingest of the same note again uses the copy that Kimün saved the first time. If you changed the note after that, the model does not see your changes. To send the new text, delete the earlier copy from the sources folder, then run the ingest again.

When the first card ran, the follow-up turn starts by itself. Its title is `Ingest <name>: wiki changes`. If the page was saved before, the title ends with ` (already saved)`. Kimün sends the model the text of the source, up to 30,000 characters. If Kimün cut the text, the answer says so. The model proposes one group of up to 15 changes as cards. In a wiki, the group can hold these changes:

- Updates to existing pages. A revise card shows `Revise <page>: "<old>" becomes "<new>"`. Each text is a short preview of about 60 characters. The preview shows the part of the text that changes.
- Sources added to existing pages. An existing page that the source touches gets the source in its `sources` list. The card reads `Add "[[name]]" to sources on <page>`, where `name` is the name of the source.
- New pages. A new page lists the source in its `sources` property.
- A new date in `updated` on each page that it touches.
- A `summary` on each new page. Kimün lists the pages of the wiki by their summaries, so no index note exists.
- A line added to the log.

Kimün matches the old text the way Ask read it. A revise therefore works on a line that holds a link, bold or italic text, a tag, or a list bullet. Ask reads `[[hive-health]]` as `hive-health`. The new text replaces the whole matched text in the file, link included. If the new text leaves out the link, the link is gone.

When Ask revises a list item, the new text can use a different bullet, for example `*` in place of `-`. An item of a numbered list can lose its number. Read the revise line before you confirm. If the bullet changed, fix it by hand.

The card shows the changes in the order that Kimün runs them. New pages come first. The other changes come next. The revises come last. A rename keeps its place, and no change moves across it. The changes still run in the order of the card and stop at the first failure. Kimün puts the revises last in each part of the card between renames. A failed revise therefore usually leaves the new pages and the other changes done. If the group is over 15 changes, Kimün usually cuts the revises at the end.

A revise fails with a plain message in three cases. The old text is missing, the old text appears twice, or the change breaks the properties block of the page. The old text must match exactly one place in the page. Some notes have Windows line endings (CRLF). On such a note, a revise whose old text has more than one line fails. The message says that the text is not found. Ask never replaces a whole `sources` list. It adds one source at a time. A source that is already in the list is not added twice.

If the source needs more than 15 changes, type `ingest` with the same source again. Kimün shows the first card again. Confirm it (`Apply 1 change` in the desktop app). Kimün does not save the source again, the line of the card reads `done (already saved)`, and the follow-up turn starts. The model then looks for the pages that already cite the source.

Ask never changes the text of a source. Two writes into the sources folder are possible, and you confirm each one. The first is the save on the first card of an ingest. The second is the lint fix for `unstamped`, which adds the stamp properties to the sources that have none.

A vault without a wiki works too. A URL gives the card `Save <url> as a note in <inbox>`, where `<inbox>` is your inbox folder. A note gives no card. The follow-up turn is titled `Ingest <name>: summary note`. The model proposes one new summary note, linked to the saved note and placed in a folder near related notes. It can also append links to related notes. It does not revise your notes.

The desktop app has an `Ingest…` item in the Ask `⋯` menu. An empty conversation also has an `Ingest a page or note` button. See [Ask actions](@/using-kimun/desktop-app.md#ask-actions).

## Work with an AI agent

The [MCP server](@/using-kimun/ai-mcp-server.md) has one tool for each wiki command: `wiki_init`, `wiki_check`, `wiki_catalogue`, `wiki_stamp`, and `wiki_clip`. The tool `vault_info` tells the agent whether the vault is a wiki and where the folders are. The tools give the same text as the commands.

The `kimun-wiki` [skill](@/using-kimun/ai-skills.md) teaches the agent the method: how to ingest a source, how to answer a question from the wiki, how to check it, and how to regroup a large wiki.
