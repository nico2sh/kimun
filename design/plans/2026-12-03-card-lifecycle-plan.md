# Card lifecycle: implementation plan

> For agentic workers: REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

Goal: A card stays true to its note. A card whose note changed no longer counts as a card, so Ask writes a new one. When a note is renamed or moved, its card moves with it. When a note is deleted, its card goes away. A card whose note is gone for other reasons follows the note it describes, or is removed.

Architecture: Two small changes in `kimun_core`, each with one TUI call site. Task 1 adds a card status to core: current, stale or none. The shared summary function of the TUI then treats a stale card as no card. Task 2 adds four best-effort hooks to `nfs::cards`, called from the rename, move and delete paths, beside the hooks that keep pinned notes right. Task 3 cleans up orphan cards during a full scan of the vault. Those are cards left behind by moves and deletes outside Kimün.

Tech stack: Rust, the `kimun_core` and `kimun-notes` crates. No new dependency.

Spec: `design/specs/2026-12-01-local-retrieval-design.md`, decisions 18 to 23 (cards) and the deferred item "Card garbage collection and moving a card on rename". The plan does both deferred parts. The eval of 2026-12-03 found the gaps: a card is never checked against its note after it is written, and no file operation touches `.kimun/cards/`.

## Decisions this plan adds

1. If a card's `source_hash` differs from the note's current source hash (`NoteVault::note_source_hash`), the card is stale. Case does not matter in the comparison.
2. A stale card shows as no card wherever a card summary shows: the agent's search hits, the MCP search hits, and the FIND panel of the TUI and the GUI. The agent then sees "no card" and writes a new card on its next read, which replaces the file. The prompt, the tool descriptions and the MCP guidance do not change.
3. The index keeps a stale card's words until a new card replaces it. The cost of this ruling: a rewritten note still matches its old card words until Ask reads it again.
4. A note rename or move moves its card file to the card path of the new note. The file keeps its `source_hash` and gets the new `source_path`. When the rename also rewrote the note's own links, the moved card is stale by decision 1. That is accepted.
5. A directory rename or move moves every card file below the folder, in the same way.
6. A note delete removes its card file. A directory delete removes the card folder below it. Card files get no backup, because Ask can write them again.
7. A card that moves onto a path that already has a card file (an orphan) replaces it.
8. Every hook is best-effort, like the pinned-notes hooks. A failure is logged with `log::warn!` and never fails the rename, move or delete.
9. The hooks of decisions 4 to 6 do not move or remove sync conflict copies of a card file. Task 3 removes the conflict copies of an orphan card with the card.
10. The index needs no change. Its rename already moves the card row and `notes.card_hash` with the note (`NOTE_PATH_TABLES`). The moved file has new text, so the next scan indexes the same card again.
11. An orphan card is a card file whose note does not exist. Task 3 looks for orphans only during a scan of the whole vault, which starts at the vault root and is recursive. A scan of one folder never removes a card, because it does not know every note.
12. Before it removes anything, the scan tries to reattach each orphan. If exactly one note has no card and its source hash equals the orphan's `source_hash`, the card moves to that note, as in decision 4. This keeps the card of a note that a file manager, git or a sync tool moved. Two or more matching notes (for example empty notes) mean no reattach.
13. An orphan that cannot be reattached is removed with its conflict copies, but only when it arrived on this machine more than 7 days ago (`ORPHAN_GRACE`). A sync tool can deliver a card before its note, and the grace period keeps that card. The arrival time is the file's creation time on this disk (`Metadata::created`). It is not the modified time, because sync tools copy the original modified time, so a card from a machine that was offline would look old on arrival. If the file system gives no creation time, the modified time stands in. The cost of this ruling: on such a file system, a card that syncs more than 7 days after it was written, and arrives before its note, is lost once. Ask writes it again.
14. Reattach and removal are best-effort, like decision 8. A failure is logged and never fails the scan.

## Global constraints

- Core owns every file operation on vault content (CLAUDE.md). All `std::fs` and `tokio::fs` calls of this plan live in `core/src/nfs/cards.rs`. Never hardcode `.md` or `/`. Card file paths come from `card_file_path`, and note paths from `note_path_of`.
- Core's public API uses `VaultPath`. The new public type is `kimun_core::CardStatus`.
- No change to the index schema, the card file format, the prompt or the MCP guidance.
- The owner commits. Do not commit, stage or stash. The controller snapshots the tree.
- Run cargo with `TMPDIR=/dev/shm/kimun-tmp`. If the folder is missing, create it.
- After each task, run the full test suites of every touched crate, and report the counts before and after. The crates are `kimun_core` and `kimun-notes`, plus `kimun-gui` for Task 1.
- Docs and design records use the plain-English style: short sentences, no semicolons, no em-dashes.

## Review Focus

1. A note on disk with capital letters in its path (`Work/Projects/X.md`) is renamed. Its card file is found and moved, because card files use the canonical lowercase path. Test in Task 2.
2. A note with a card links to itself, and a move rewrites that link. The card moves, shows as no card (stale), and search still finds the note by the card words. Test in Task 2.
3. A folder moves onto a name whose card folder already exists, for example after an external move left orphans. The moved cards replace the orphans, and other files there stay. Test in Task 2.
4. A card file exists but its note does not (an orphan). `card_status` gives `CardStatus::None` and no error. Test in Task 1.
5. A wiki page has a stray card file that is stale. The summary falls back to the page's `description`. Today it does the same for a page with no card file. Test in Task 1.

---

### Task 1: A stale card counts as no card

Files:
- Modify: `core/src/card.rs` (the `CardStatus` enum)
- Modify: `core/src/vault_cards.rs` (`NoteVault::card_status`)
- Modify: `core/src/lib.rs` (export `CardStatus` beside `CardFile`)
- Modify: `tui/src/agent/tools/runner.rs` (`card_summary`, near line 197)
- Test: `core/src/tests/vault.rs` (card tests, after `stale_card_is_refused`)
- Test: `tui/src/agent/tools/runner.rs` (tests module, next to `search_hit_shows_the_card_summary`)
- Test: `tui/src/cli/commands/mcp/mod.rs` (next to `search_notes_with_queries_shows_the_card_summary`)

Interfaces:
- Produces: `pub enum CardStatus { None, Current(CardFile), Stale(CardFile) }` in `core/src/card.rs`, derives `Debug, Clone, PartialEq, Eq`.
- Produces: `pub async fn card_status(&self, path: &VaultPath) -> Result<CardStatus, VaultError>` on `NoteVault`. It reads the card file with `nfs::cards::read_card_file`. No file gives `None`. A missing note gives `None`. Otherwise it compares `source_hash` with `source_hash_of` of the note text (decision 1).
- Changes: `card_summary(vault, path)` keeps its signature (`Option<String>`). It calls `card_status`. Only `Current` gives the card summary. `Stale`, `None` and an error fall through to the `description` property, as today.

- [ ] Step 1: Write the failing core tests in `core/src/tests/vault.rs`.

```rust
#[tokio::test]
async fn card_status_turns_stale_when_the_note_changes() {
    let (_d, vault, path) = vault_with_note("first text").await;
    assert_eq!(vault.card_status(&path).await.unwrap(), CardStatus::None);
    let hash = vault.note_source_hash(&path).await.unwrap();
    vault.write_card(&path, &hash, sample_card(), stamp()).await.unwrap();
    assert!(matches!(vault.card_status(&path).await.unwrap(), CardStatus::Current(_)));

    vault.save_note(&path, "second text").await.unwrap();
    assert!(matches!(vault.card_status(&path).await.unwrap(), CardStatus::Stale(_)));
    // Decision 3: the stale card's words still find the note.
    assert_eq!(search_paths(&vault, "backpressure").await, vec!["/a.md"]);

    let hash = vault.note_source_hash(&path).await.unwrap();
    vault.write_card(&path, &hash, sample_card(), stamp()).await.unwrap();
    assert!(matches!(vault.card_status(&path).await.unwrap(), CardStatus::Current(_)));
}

#[tokio::test]
async fn card_status_of_an_orphan_card_is_none() {
    let (dir, vault, _path) = vault_with_note("text").await;
    let file = card_file_on_disk(dir.path(), "gone.md.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, card_json("/gone.md", "0000000000000000", "word", "2026-12-01T10:00:00Z")).unwrap();
    assert_eq!(vault.card_status(&VaultPath::new("/gone.md")).await.unwrap(), CardStatus::None);
}
```

- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core card_status`. Expected: compile failure, `card_status` and `CardStatus` do not exist. Record the RED run.

- [ ] Step 3: Add `CardStatus` to `core/src/card.rs`, export it from `core/src/lib.rs`, and add `NoteVault::card_status` to `core/src/vault_cards.rs` with the interface above. Its doc comment states decision 1.

- [ ] Step 4: Run the Step 2 command. Expected: both tests pass.

- [ ] Step 5: Write the failing TUI tests. In `runner.rs`, `search_hit_of_an_edited_note_says_no_card`: write a card for a note, then save new text to the note. Run the agent search for a card word. Assert that the hit line contains `— no card` and does not contain `card: How the service`. Also in `runner.rs`, `card_summary_falls_back_to_the_description_when_the_card_is_stale` (Review Focus 5): a wiki page with `description: Page summary` and a stray card file whose `source_hash` is `0000000000000000`, and `card_summary` gives `Some("Page summary")`. In `mcp/mod.rs`, `search_notes_hides_a_stale_card`: the same setup through `search_notes` with `queries`, and assert that the text does not contain `card: How the service lost messages under load.`. Build each test from the fixtures of its neighbor test.

- [ ] Step 6: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun-notes --lib stale`. Expected: the three tests fail on their assertions. Record the RED run.

- [ ] Step 7: Change `card_summary` in `tui/src/agent/tools/runner.rs` as the interface says. Update its doc comment: "A stale card (the note changed after the card was written) counts as no card, so the agent writes a new one."

- [ ] Step 8: Run the Step 6 command. Expected: pass. Then run the full suites of `kimun_core`, `kimun-notes --lib` and `kimun-gui`, and report the counts before and after. The GUI FIND panel reads `card_summary` through the TUI logic, so its tests must pass unchanged.

### Task 2: A card follows its note on rename, move and delete

Files:
- Modify: `core/src/nfs/cards.rs` (four hooks and one private move helper)
- Modify: `core/src/note_rename.rs` (call after `pinned_notes::on_note_renamed`, near line 125)
- Modify: `core/src/vault_entries.rs` (calls beside `pinned_notes::on_note_deleted`, `on_directory_deleted` and `on_directory_renamed`)
- Test: `core/src/tests/vault.rs` (card tests)

Interfaces:
- Consumes: `card_file_path`, `note_path_of`, `conflict_base`, `read_card_file`, `write_card_file` in `nfs::cards`. `VaultPath::relocated(&self, from, to) -> Option<VaultPath>` and `VaultPath::is_at_or_below`.
- Produces, all in `core/src/nfs/cards.rs`, all `pub(crate)`, all returning `()` and logging failures (decision 8):
  - `async fn on_note_renamed(workspace_path: &SystemPath, from: &VaultPath, to: &VaultPath)`
  - `async fn on_directory_renamed(workspace_path: &SystemPath, from: &VaultPath, to: &VaultPath)`
  - `async fn on_note_deleted(workspace_path: &SystemPath, path: &VaultPath)`
  - `async fn on_directory_deleted(workspace_path: &SystemPath, dir: &VaultPath)`
- A private helper `async fn move_card(workspace_path, from: &VaultPath, to: &VaultPath) -> Result<(), FSError>` reads the card at `from`. It sets `source_path` to `to.canonical()` and writes the card with `write_card_file`, which replaces an orphan (decision 7). Then it removes the old file. No card at `from` gives `Ok(())`.
- `on_directory_renamed` walks `.kimun/cards/<from>` and skips conflict copies (decision 9). It maps each card with `note_path_of` and `relocated`, and calls `move_card` for each. Then it removes the source card folders that are now empty.

- [ ] Step 1: Write the failing tests in `core/src/tests/vault.rs`. Each one starts from `vault_with_note` and `write_card` with the current hash.
  - `card_follows_a_note_rename`: rename `/a.md` to `/sub/c.md`. `a.md.json` is gone. `sub/c.md.json` exists and its JSON has `"source_path": "/sub/c.md"`. `card_status(/sub/c.md)` is `Current`. `search_paths("backpressure")` gives `["/sub/c.md"]`, before and after `index_notes(NotesValidation::Full)`.
  - `card_follows_a_note_with_capitals_in_its_path` (Review Focus 1): in a fresh vault, create the note on disk as `Work/A.md` and index it. Write its card and rename the note to `/work/b.md`. Assert that `card_status(/work/b.md)` is `Current`.
  - `a_moved_card_is_stale_when_the_move_rewrote_its_links` (Review Focus 2): a note `/d/a.md` with the text `see [b](../b.md)` and a card. Rename it to `/d/sub/a.md`. The move rewrites the link to `../../b.md`. Assert that `card_status(/d/sub/a.md)` is `Stale` and that `search_paths("backpressure")` gives `["/d/sub/a.md"]`.
  - `card_follows_a_directory_rename`: a note `/d/a.md` with a card. Rename `/d` to `/e`. The card is at `e/a.md.json`, and search finds `/e/a.md` after a full index.
  - `a_directory_move_replaces_orphans_and_keeps_other_files` (Review Focus 3): before the rename, write an orphan card for `/e/a.md` with the keyword `orphanword`, and an unrelated card file for `/e/other.md`. After the rename, `read_card(/e/a.md)` has `backpressure` and not `orphanword`, and `e/other.md.json` still exists.
  - `card_is_removed_with_its_note`: delete `/a.md`. `a.md.json` is gone. Create a new `/a.md` with other text. `card_status` is `None`, and `search_paths("backpressure")` is empty after a full index.
  - `cards_are_removed_with_their_directory`: delete `/d` that holds `/d/a.md` with a card. `.kimun/cards/d` is gone.
  - `a_failed_card_move_never_fails_the_rename`: create a plain file at `.kimun/cards/sub`, so the card cannot be written below it. `rename_note(/a.md, /sub/c.md)` returns `Ok`, and the note is at `/sub/c.md`.

- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core card_`. Expected: the new tests fail on their assertions (the card stays at the old path). `a_failed_card_move_never_fails_the_rename` already passes. Record the RED run.

- [ ] Step 3: Implement the four hooks and `move_card` in `core/src/nfs/cards.rs` with the interfaces above. Each hook's doc comment names its decision.

- [ ] Step 4: Call the hooks. In `core/src/note_rename.rs`, call `nfs::cards::on_note_renamed` right after `pinned_notes::on_note_renamed`. In `core/src/vault_entries.rs`, call `on_note_deleted` after `pinned_notes::on_note_deleted`, `on_directory_deleted` after `pinned_notes::on_directory_deleted`, and `on_directory_renamed` after `pinned_notes::on_directory_renamed`. The regroup and the wiki moves go through these paths, so they need no call of their own.

- [ ] Step 5: Run the Step 2 command. Expected: all pass.

- [ ] Step 6: Run the full suites of `kimun_core` and `kimun-notes --lib`, and report the counts before and after.

### Task 3: Orphan cards are reattached or removed during a full scan

Files:
- Modify: `core/src/nfs/cards.rs` (`ScannedCard` fields, `ORPHAN_GRACE`, `remove_orphan_card`)
- Modify: `core/src/sync/mod.rs` (`card_changes`, near line 83)
- Modify: `design/specs/2026-12-01-local-retrieval-design.md` (amendment)
- Modify: `docs/content/using-kimun/ai.md` (the cards paragraph, near line 122)
- Test: `core/src/tests/vault.rs` (card tests)

Interfaces:
- Consumes: `move_card` from Task 2. Make it `pub(crate)`, and make it return `Result<Option<String>, FSError>`: the text written, or `None` when there was no card at `from`.
- Produces in `core/src/nfs/cards.rs`:
  - `pub(crate) const ORPHAN_GRACE: Duration = Duration::from_secs(7 * 24 * 60 * 60);`
  - Two new fields on `ScannedCard`: `source_hash: String` (from the card file) and `arrived: Option<SystemTime>`. It holds the creation time of the card's own file, else its modified time, else `None`.
  - `pub(crate) fn orphan_expired(arrived: Option<SystemTime>, grace: Duration, now: SystemTime) -> bool`. It is true only when `arrived` is `Some` and more than `grace` before `now`. A time in the future gives false.
  - `pub(crate) async fn remove_orphan_card(workspace_path: &SystemPath, note: &VaultPath) -> Result<(), FSError>`. It removes the card file of `note` and its conflict copies (`conflict_base`). A missing file is `Ok(())`.
- Changes `VaultSync` in `core/src/sync/mod.rs`: a new field `orphan_grace: Duration`, set to `ORPHAN_GRACE` by `new`, and `pub(crate) fn with_orphan_grace(self, grace: Duration) -> Self`. Only tests call it, because a test cannot set a file's creation time.
- Changes `card_changes` in `core/src/sync/mod.rs`. After the loop over `note_hashes`, the cards left in `scanned` have no note in scope. Only when `path.is_root_or_empty()` and `recursive` are both true, handle them in this order. Both `index_notes` and a recursive `browse_vault` from the root reach this case.
  1. Collect the notes in scope that have no card file and are not wiki pages, keyed by `format_source_hash(hash)`. Keep only hashes that exactly one such note has.
  2. For each orphan whose `source_hash` matches one of those, call `move_card(orphan, note)`. On success, push `(note, Some(IndexedCard { .. }))` to the changes, with `file_hash` from the returned text, and drop the note from the map so that it takes no second card.
  3. For each other orphan where `orphan_expired(arrived, self.orphan_grace, SystemTime::now())` is true, call `remove_orphan_card`.
  4. Log each failure with `warn!` and go on (decision 14).

- [ ] Step 1: Write the failing tests. In `core/src/nfs/cards.rs`, the unit test `orphan_expired_counts_from_arrival` asserts: `None` gives false; 8 days before `now` with a 7-day grace gives true; 6 days gives false; 1 hour after `now` gives false. In `core/src/tests/vault.rs`, a "full scan with no grace" means `VaultSync::new(&vault.index, vault.workspace_path()).with_orphan_grace(Duration::ZERO).run(&VaultPath::root(), true, NotesValidation::Fast, None)`. A plain "full scan" means `index_notes(NotesValidation::Fast)`, with the real grace.
  - `an_externally_moved_note_gets_its_card_back`: write a card for `/a.md`. Move the note file on disk to `moved.md` with `std::fs::rename`, outside the vault API. After a full scan, `card_status(/moved.md)` is `Current`, `a.md.json` is gone, and `search_paths("backpressure")` gives `["/moved.md"]`.
  - `two_notes_with_the_same_text_get_no_reattached_card`: write a card for `/a.md`, then create `/c.md` and `/d.md` with the same text as `/a.md`. Delete `a.md` on disk with `std::fs::remove_file`. After a full scan, neither `/c.md` nor `/d.md` has a card, and `a.md.json` still exists, because its file is new.
  - `an_old_orphan_card_is_removed_with_its_conflict_copies`: write an orphan card for `/gone.md` and a conflict copy `gone.md.sync-conflict-20261201-120000-ABCDEFG.json`. After a full scan with no grace, both files are gone.
  - `a_card_written_long_ago_but_just_arrived_is_kept` (the slow sync of decision 13): write an orphan card for `/later.md`, and set its modified time to 30 days ago with `std::fs::File::set_modified`. After a full scan, the file still exists, because it arrived just now. Skip the assertion when `std::fs::metadata(..).created()` fails on the test machine. Then create `/later.md` with the text whose hash the card names. After the next full scan, `card_status(/later.md)` is `Current`.
  - `a_folder_scan_never_removes_cards` (decision 11): write an orphan card for `/d/gone.md`. Run the scan with no grace on the folder `/d` only: `run(&VaultPath::new("/d"), false, ..)`. The file still exists. After a full scan with no grace, it is gone.

- [ ] Step 2: Run `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core orphan`, `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core just_arrived` and `TMPDIR=/dev/shm/kimun-tmp cargo test -p kimun_core card_back`. Expected: the reattach and removal tests fail on their assertions. `a_card_written_long_ago_but_just_arrived_is_kept` and `two_notes_with_the_same_text_get_no_reattached_card` can already pass. Record the RED run.

- [ ] Step 3: Implement the fields, the constant, `orphan_expired` and `remove_orphan_card` in `core/src/nfs/cards.rs`, and change `move_card` as the interface says. Fill `arrived` in `scan_cards` from the metadata of the card's own file: `created()`, else `modified()`.

- [ ] Step 4: Add `orphan_grace` and `with_orphan_grace` to `VaultSync`, and change `card_changes` in `core/src/sync/mod.rs` as the interface says. Its doc comment states decisions 11 to 13.

- [ ] Step 5: Run the Step 2 commands. Expected: all pass. Then run the existing card tests (`cargo test -p kimun_core card`). `card_arriving_by_sync_is_indexed_on_next_scan` must pass unchanged.

- [ ] Step 6: Add `## Amendment, 2026-12-03: card lifecycle` to the spec. It states decisions 1 to 14 in short sentences and replaces nothing above it. It says that both deferred parts of the item "Card garbage collection and moving a card on rename" are now done.

- [ ] Step 7: Add three sentences to the cards paragraph of `docs/content/using-kimun/ai.md`: "When you rename, move or delete a note in Kimün, its card moves or goes away with it. When a note changes after Ask wrote its card, Ask writes a new card the next time it reads the note. If you move or delete notes outside Kimün, the next full scan gives each card back to its note or removes it 7 days after it reached this computer."

- [ ] Step 8: Run the full suites of `kimun_core` and `kimun-notes --lib`, and report the counts before and after. Then run every gate in `gates.sh`, after `find core tui gui -name '*.rs' -exec touch {} +`.
