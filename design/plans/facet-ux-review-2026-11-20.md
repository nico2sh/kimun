# Facet view: UX and interaction review

Date: 2026-11-20. Branch: facet-core-slice-1. The reviewer did not run the GUI. Every judgment about size, overlap or contrast on screen is marked "verify on screen" where it matters.

Scope: the single-note facet view, the collection view, their entry points, and the end-user page `docs/content/using-kimun/facet-view.md`. Guidelines applied: impeccable SKILL.md (interaction, spatial, typography, color, UX writing, motion) and the four references named in the brief.

Grades: P1 = the user will likely be confused, miss a feature, or lose work. P2 = friction. P3 = polish.

## Summary

The model is sound. The parts are a quiet bar of kind menus, a row of picks, and pieces with hidden-block rows. That is the right shape for "skim a long note by topic". The weak spots are in three places:

1. The last step of the job. After triage, `Open source` lands at the top of the note, not at the piece.
2. The lists do not help the user build a good filter. Counts ignore the current narrowing, so cross-kind picks often lead to an empty view. The open list also hides the picks it creates.
3. State is invisible or fragile. The focus ring disappears on picked pills in the default theme. `Esc` clears all picks with no undo. Reveals reset on any save. A collection never says how many notes it holds or how fresh its list is.

Findings: 3 P1, 10 P2, 2 P3.

## Strengths worth keeping

- The empty-result state names the empty combination and offers `Remove last pick` (`facet.rs:550-563`, `facet.rs:1041-1072`). This is the "empty state that teaches" pattern. Keep it.
- Pills use the kind's own syntax, not only color (`facet_ui.rs:147-153`, `facet_ui.rs:190-191`). A tag reads `#tag`, a link reads `[[link]]`, and a picked heading has the outline icon. The kind is never told by color alone.
- The hidden-block row is a known pattern (GitHub diff context expanders). Gaps never cross a note boundary in a collection (`members.rs:13-17`). That is the correct mental model.
- The summary line is a live status region (`facet.rs:818`). Screen readers hear the result of each pick.
- Outer breadcrumb headings shrink first, so the innermost heading stays readable (`facet_ui.rs:99-121`). Same idea as VS Code breadcrumbs.
- A list stays open for several picks (`facet.rs:740-748`). This matches Linear and Notion filter menus and suits a keyboard-first user.

## Findings (ranked)

### 1. P1. `Open source` opens the note at the top, not at the piece

Evidence: the view emits the piece's first source line (`facet/keys.rs:324-327`, `facet.rs:210`). The host drops it: `FacetEvent::OpenSource { note, .. } => self.open_note_in_new_tab(...)` (`facet_group.rs:212`). The docs say the same: "The note opens at the top, not at the piece" (`facet-view.md:62`).

What the user does: they triage a 3,000-line journal down to one piece, press `Open source` to fix a line, and land at line 1. They must scroll or search to find the piece again. This breaks the last step of the main job. The label also says "source". That word suggests "the source of this piece", so the user expects to land there.

Alternatives:
- A. Open at the piece's first line, with the caret there and the line scrolled to the upper third. As now, go to an open pane of the note first. (Recommended. The data is already in the event.)
- B. Keep the top, rename the button `Open note`. Cheaper, but leaves the job broken.

Also rename the label to `Open note` (or `Edit`) in both cases. "Source" is jargon here.

### 2. P1. The focus ring is invisible on picked pills in the default theme, and thin everywhere

Evidence: a tab stop shows focus by a change of its 1px border to `focus_border` (`facet/keys.rs:173-178`). A picked pill already has an `accent` border (`facet_ui.rs:213-215`). Gruvbox Dark is the default theme (`themes/mod.rs:470-471`). In it, `focus_border` and `accent` are both `#fabd2f` (`themes/builtin.rs:62-63`). So Tab onto a picked pill changes nothing on screen. Text buttons use a transparent 1px border for the ring (`facet_ui.rs:136-138`), so the ring is a 1px outline on 12px muted text. The guideline asks for a 2 to 3px ring with 3:1 contrast, offset from the element.

What the user sees: the ring vanishes on the picks row. The user cannot tell which pick `Enter` or `Space` will remove. This is the exact keyboard-first path the docs advertise (`facet-view.md:83-86`).

Alternatives:
- A. Draw the ring as a 2px outline outside the element, for every stop: chips, pills, crumbs, text buttons, gap arrows. Use a wrapper or a box shadow in `focus_border`. (Recommended. One ring style for the whole view.)
- B. Keep the border swap, but give picked pills a different resting border, for example `divider` plus the selected fill. Then `focus_border` always differs. Smaller change, still a 1px ring.

### 3. P1. Lists ignore the current narrowing, so cross-kind picks often end in an empty view

Evidence: chip counts are "unpicked facets of this kind in the whole note" (`facet_bar.rs:78-85`). List items are every unpicked facet with its whole-note count (`facet_bar.rs:99-118`, `facet_ui.rs:223-230`). Picks of different kinds narrow with AND (`facet-view.md:43`). Nothing in a list says whether a facet still co-occurs with the current picks.

What the user does: picks `#run`, opens `Links 14`, picks `[[Garden]]`, and gets "No text tagged #run and linking to Garden." They try again, blind. In a collection of hundreds of notes this happens on most cross-kind picks. Also, `Tags 12` drops to `Tags 11` after a pick. Many users will read the number as "results" and be surprised to see it move by one.

Known pattern: faceted search in macOS Finder, Amazon and Algolia. Each facet shows how many results it gives now. Facets that give zero are dimmed.

Alternatives:
- A. Context-aware counts. For a kind with no pick yet, show each facet's count inside the pieces shown now. Dim the facets that give nothing, or sort them last with `0`. For the kind that already has picks (OR), keep whole-note counts. (Recommended.)
- B. Keep static counts, but drop the number from the chips (`Tags ▾`). Show an "in view" marker on list items that co-occur with the picks. Cheaper, less precise.

### 4. P2. The open list hides the picks it creates, and its picked items vanish

Evidence: the list anchors under its chip in row 1 (`facet/line.rs:83`, `facet_list.rs:92-96`), 320px wide (`facet_list.rs:27`). Row 2, the picks, sits directly under row 1 (`facet.rs:767-786`). A pick removes the item from the list (`facet_bar.rs:105`) and adds a pill under the popover. The list draws items as a wrapping cloud of pills (`facet_list.rs:140`). Up and Down move through them in a line (`facet/keys.rs:378-389`). A filter that matches nothing shows only the field, with no message (`facet_list.rs:110-169`). The chip shows no open state: the popover trigger always reports "not selected" (`facet_list.rs:41-53`). The Sections list is flat, in document order, with no heading level (`facet_bar.rs:101-107`). Repeated journal headings like "Morning" lose their parent.

What the user sees: they pick three tags in a row. Each one disappears, and its new place stays out of sight until the list closes (verify on screen that the popover covers row 2). Up moves to the pill on the left, not the pill above. A typo in the filter gives a blank box.

Alternatives:
- A. Keep picked items in the list with a tick, as Linear and Notion filter menus do. Make the list a vertical list of rows (label left, count right), so Up and Down match the layout. Add "No tags match 'xyz'" for an empty filter. Indent Sections by level, like the VS Code outline. (Recommended.)
- B. Keep the pill cloud. Open the list below the last row of the bar, so row 2 stays in view. Map Up and Down to the visual row. Harder to lay out, and it still loses the picked state.

### 5. P2. Large hidden gaps are slow to open, reveals give no feedback, and they reset on any save

Evidence: `Show all` exists only for gaps of 3 blocks or fewer (`facet.rs:855`, `GAP_SHOW_ALL_MAX = 3` in `core/src/note/facet_view.rs:13`). Each arrow click shows one block (`facet.rs:596-606`). A revealed block merges into the piece with no tint or motion, so matched text and context look the same. Any new text, also an autosave from another pane, plans again and resets every reveal (`facet.rs:42-44`, `facet.rs:381-395`). The count says `3 hidden` with no noun (`facet.rs:854`).

What the user does: between two matching entries there are 40 hidden blocks. To read the context they click 40 times. They also edit the note in a split pane, and every autosave folds the context away again.

Known pattern: GitHub expands about 20 lines per click and always offers "Expand all".

Alternatives:
- A. Reveal a step of blocks per click, for example 5, or up to the next heading. Always show `Show all N`. Tint revealed blocks with a faint background, or a brief 200ms fade from the selected fill, so context reads apart from the match. Keep a reveal across text changes while its block still exists. (Recommended.)
- B. Keep one block per click, add Shift+click to reveal all, and keep a muted gutter mark on revealed blocks. Less discoverable.

Also write `3 blocks hidden`.

### 6. P2. `Esc` clears every pick with no undo, and single-letter keys act while a caret is shown

Evidence: with no list open and the keyboard outside a piece, `Esc` clears all picks (`facet/keys.rs:291`, `facet.rs:572-579`). The first `Esc` closes the list, the second clears (`facet/keys.rs:288-291`). From inside a piece, `Esc` then `Esc` also clears. There is no undo. `r` runs the collection query again and resets reveals and the `Show more` limit (`collection.rs:146-160`, `facet/keys.rs:284`). The view takes `j`, `k`, `r` and `/` also from a piece that shows a text caret (`facet/keys.rs:276-284`).

What the user does: builds five picks, closes the list, presses `Esc` once more out of habit, and loses the set. Or clicks into a piece, where a caret appears and the text looks editable, types `r`, and the collection reloads and folds everything.

Alternatives:
- A. Keep `Esc` as clear, but add undo. `Ctrl+Z` (`Cmd+Z`) restores the previous pick set, and the summary row briefly reads "Picks cleared. Undo" with a button. (Recommended. Keeps the fast path.)
- B. `Esc` never clears. Clearing is `Clear`, or Backspace on an empty bar removes the last pick, as in Gmail and Slack search chips. Safer, but changes the documented key.

For `r`, ignore it while the keyboard is in a piece, or move refresh to `Shift+R`.

### 7. P2. A collection never says how many notes it holds, which ones did not match, or how many pieces are drawn

Evidence: with no picks, nothing states the note count. The "first 500 of N" line shows only for a capped query (`collection.rs:357-363`). With picks, the summary says `· 12 pieces in 5 notes` (`facet_bar.rs:183-200`) but not "of 23". Notes with no match are not drawn at all, not even their dateline (`collection.rs:253`). The summary count includes pieces past the 100 cap (`facet.rs:583-591`). Each dateline counts only drawn pieces (`collection.rs:257`). So the numbers disagree. The tab and header show the raw query as the title (`tab_strip.rs:181-183`).

What the user sees: a long column of datelines with no "you are reading 23 notes" frame. After a pick, 18 notes silently vanish. The summary says 340 pieces, but the column ends at 100 with `Show 100 more`.

Proposed change: give a collection one quiet line under the bar that always shows. It reads `23 notes` with no picks and `12 pieces in 5 of 23 notes` with picks. It adds `showing 100 of 340` for a capped view. Let the `Show N more` row repeat "100 of 340 pieces shown".

### 8. P2. Freshness of a collection is invisible

Evidence: the note list is frozen at open, and the text is live (`collection_group.rs:15-20`). Nothing on screen says so. While a query loads there is no loading state. The old content stays (`collection_group.rs:110-130`). A refresh during a load does nothing, silently (`collection_group.rs:11-12`). After a refresh that changes nothing, the screen does not change, so the user cannot tell it ran. Picks that the new list no longer holds are dropped with no message (`facet.rs:386-395`, `collection.rs:157-159`). In a lone pane the Refresh button sits at 35% opacity until hover (`group_header.rs:72`, `group_header.rs:253-255`).

What the user does: adds a new note tagged `#run` in another pane and does not see it in the `#run` collection. Nothing hints that a refresh is needed.

Proposed change: add the age of the list to the collection line from finding 7 (`23 notes · list from 10:42`). Show a muted "Loading…" there while the query runs. After a refresh, flash "Refreshed: 2 notes added, 1 removed, 1 pick dropped" in the same line. Consider a muted "list can be out of date" mark after a vault change to a note that can match the query.

### 9. P2. The follow gesture is undiscoverable, and tags in pieces look clickable but do nothing

Evidence: a plain click in a piece only places a caret (owner decision). Follow is `Ctrl` or `Cmd`+click. The pointer turns into a hand only while the modifier is held (`facet/keys.rs:205-213`, `facet.rs:285-287`). There is no tooltip, and the hint line does not mention it (`facet.rs:246-247`). Tags and links keep their editor colors, so they look like links.

Effect of the owner decision: users from Obsidian or Bear expect a click on `#run` to filter or search. Here nothing happens, with no hint why. Most will never learn that Ctrl+click exists.

Proposed change: show a tooltip "Ctrl+click to open" ("Cmd+click" on macOS) after a short hover on a link or tag in a piece. VS Code does this for links in its editor. Optionally add one clause to the first-use hint (finding 12).

### 10. P2. Breadcrumb headings are toggles with no visible state

Evidence: a crumb press toggles the pick of its heading (`facet/keys.rs:319-323`). A crumb looks the same for a picked and an unpicked heading (`facet_ui.rs:107-121`, `facet.rs:910`). There is no tooltip. In the picks row, a picked heading shows an outline icon (`facet_ui.rs:155-159`). The crumb shows nothing.

What the user does: they expect a breadcrumb to "go to" or "scope to" that section, as in VS Code or the Finder path bar. They click `July`, which is already picked, and the pick disappears. Or they click `Week 3` with `July` picked and get both (OR inside a kind). That widens the view instead of narrowing it.

Proposed change: draw a picked crumb in the picked style (accent text or selected fill). Give every crumb a tooltip: "Show only this section" or "Stop showing this section". Consider a crumb press that replaces other heading picks (scope-to). That matches the breadcrumb pattern better than a toggle.

### 11. P2. Muted text fails contrast, and the type hierarchy is flat

Evidence: these all use `text_xs` in `theme::muted`: every bar control, the hint, the summary, the crumbs, the gap rows, `Open source` and dateline meta. See `facet_ui.rs:48-49`, `facet_ui.rs:139-140`, `facet.rs:820-821`, `facet.rs:869-870`, `facet.rs:1085-1086` and `collection.rs:325-338`. `muted` is the `gray` of the theme (`theme.rs:171-173`). In Gruvbox Dark, `#7c6f64` on `#282828` is about 3.0:1. In Gruvbox Light, `#a89984` on `#fbf1c7` is about 2.4:1 (`themes/builtin.rs:43,59,83,99`). AA asks 4.5:1 for 12px text. The dateline title is 13px (`collection.rs:102`, `collection.rs:274`). That is likely smaller than the body text under it, the mono size of the editor (verify on screen).

What the user sees: on a squint test, chips, summary, hint, crumbs and gap counts are one grey band. The note title in a collection reads smaller than its own content.

Proposed change: give interactive labels the normal foreground: chip labels, `Clear`, `Show all`, crumbs. Keep `muted` for meta text only: counts, hint, dateline meta. Set the dateline title at the body size or one step up, semibold, and keep it quiet with space instead of size. This keeps the muted look and meets contrast. The `muted` contrast issue is app-wide, so fix it in the theme mapping, not only here.

### 12. P2. Entry points and keys are hard to find

Evidence: in a lone pane (the common layout) the funnel button sits at 35% opacity until hover (`group_header.rs:72`, `group_header.rs:253-257`). `Toggle facet view` has no default key (`facet-view.md:18`). A collection starts from an icon-only `Layers` button in the FIND tool bar (`find.rs:689-694`). Its palette command needs FIND to have the keyboard (`facet-view.md:106`). Inside the view, `j`, `k`, `r` and `Esc` appear only in the docs. The search chip reads `⌕ /` (`facet/line.rs:86`). The `⌕` glyph is uncommon and can render poorly in the mono font, and a bare `/` reads like a path. Its meaning is in a tooltip only (`facet/line.rs:47`, `facet/line.rs:88`). The first-use hint names none of the keys (`facet.rs:246-247`).

Proposed change: keep the funnel at full muted opacity. Dimming hides the one visible entry. Give `Toggle facet view` a default chord and show it in the funnel tooltip with the existing `tooltip_with_chord` (`group_header.rs:345`). Label the search chip `Find /` or `⌕ Find`, with `/` as a key hint. Extend the hint once: "Pick a tag, link or section to narrow this note. / to search, j k to step, Ctrl+click to open."

### 13. P2. Narrow and short panes: row 1 cannot wrap and the chrome stacks up

Evidence: row 1 never wraps, and every chip is `flex_none` (`facet/line.rs:99-111`, `facet_ui.rs:38`). A lone pane also reserves 4rem at the right for the corner buttons (`group_header.rs:73-77`, `facet.rs:779`). Three chips plus the search chip plus the reserve need about 380px (estimate). Above the column the view stacks the bar padding, row 1, the picks rows, the summary row and the border. Then come the "first N of M" line and the hint line (`facet.rs:1117-1119`). The bar can take 40% of the view (`facet.rs:775`).

What the user sees (verify on screen): in a three-way split, `Sections` or the search chip can be cut off. In a short window with a few picks, the bar, header and tab strip together can leave about half the height for content.

Proposed change: let row 1 shrink before it clips. First drop the caret, then turn the label into a symbol (`# 12`, `[[ ]] 3`, `§ 4`). Keep the full name in the tooltip and aria label. Move the summary to the end of the picks row while it fits. Put the "first N of M" note into the collection line from finding 7. Then there is one meta line, not three.

### 14. P3. Copy and terminology load

Evidence: the user meets "facet" in `Search facets` (`facet/line.rs:47`) and the list aria label "Facets" (`facet_list.rs:146`). The user also meets "pick", "piece", "block" (docs), "section" (chip) and "heading" (docs and outline icon) for overlapping ideas. The summary joins kinds with a comma that means AND: "tagged #run or #garden, in 2026-07-03" (`facet_bar.rs:183-200`). Gap tooltips say "Show one more below" with no noun (`facet.rs:873`, `facet.rs:877`). `Open source` is jargon (finding 1).

Proposed change: pick one word per idea and use it in UI and docs. Use "section" (not heading) for the kind and "block" for the hidden unit. Drop "facet" from visible copy (`Find tags, links, sections`). Write the AND: "tagged #run or #garden, and in 2026-07-03". Tooltips: "Show next block", "Show previous block".

### 15. P3. Screen-reader semantics and motion are thin

Evidence: kind chips have no expanded or collapsed state (`facet_list.rs:41-53`). A piece is `Role::Group` with no label (`facet.rs:954`), so a screen reader cannot say which note or section it is in. Datelines are `Role::Heading` with no level (`collection.rs:261`). Gap arrows have labels with no position ("Show one more below", `facet.rs:873`). There is no motion anywhere in the view. Reveals and `j`/`k` jumps snap (`facet/keys.rs:372`). You cannot select across two pieces, because each is its own editor. Copying several pieces takes several copies.

Proposed change: add an expanded state to chips. Label each piece with its note and innermost section ("Garden notes, July › Week 3"). Give datelines heading level 2. Name gap arrows with the block count. For motion, add only the reveal tint fade from finding 5 and an optional short eased scroll on `j`/`k`. Turn both off under reduced motion.

## Alternatives summary (top 6)

| # | Option A | Option B | Recommended |
| --- | --- | --- | --- |
| 1 | Open at the line of the piece, caret there | Keep top, rename to `Open note` | A |
| 2 | 2px outside ring for every stop | Change picked pill border so the 1px swap shows | A |
| 3 | Context-aware counts, dim zero-result facets | Drop chip numbers, mark "in view" items | A |
| 4 | Keep picked items with a tick, vertical list | Keep cloud, move list below the picks | A |
| 5 | Step reveal plus `Show all N` always, tint revealed blocks | One per click plus Shift+click for all | A |
| 6 | Keep `Esc` clear, add undo | `Esc` never clears, Backspace removes last pick | A |

## Discoverability map

| Action | How a new user finds it |
| --- | --- |
| Open a facet view | Visible funnel in pane header (dim at 35% in a lone pane), note menu (`F2` or right-click), palette |
| Leave the facet view | Visible pressed funnel with tooltip `Back to the editor`, note menu `Edit note` |
| Open a collection | Icon-only button in FIND with tooltip, palette (needs FIND focus) |
| Refresh a collection | Visible icon (dim in lone pane) with tooltip, `r` (docs only), palette |
| Open a kind list | Visible chip with caret |
| Open the all-kinds list | Visible `⌕ /` chip. Meaning in tooltip only. The `/` key shows in the label |
| Filter a list | Visible field, placeholder `Filter` |
| Move in a list, pick with Enter | Keyboard only, docs only |
| Remove one pick | Visible remove mark on the pill |
| Remove all picks | Visible `Clear`. `Esc` is docs only |
| Undo the last pick after an empty result | Visible `Remove last pick` |
| Pick or unpick a section from a piece | Visible crumbs, but no hint that they filter, no state |
| Open the note of a piece | Visible `Open source` |
| Follow a link or tag | Docs only (Ctrl or Cmd+click, hand cursor only while held) |
| Select and copy text | Implied by the caret, standard chord |
| Reveal one hidden block | Visible arrows with tooltip |
| Reveal a whole gap | Visible `Show all`, only for 3 blocks or fewer |
| Draw more pieces past 100 | Visible `Show N more` at the end of the column |
| Step between pieces | Keyboard only (`j`, `k`), docs only |
| Leave the text of a piece | `Esc` or `Tab`, docs only |
| Tab through controls | Standard, but ring invisible on picked pills (finding 2) |

## If the owner can do only three things

1. Make `Open source` open the note at the line of the piece, and call it `Open note`.
2. Make the lists context-aware: keep picked items with a tick, and show counts within the current view with zero-result facets dimmed.
3. Make state visible and safe: a 2px focus ring on every stop, undo for cleared picks, and one collection meta line with note count, matched notes and list age.

## Questions that need the real screen

1. Does the open list cover the picks row, and how much of the column under it?
2. At what pane width does row 1 clip, and what goes first: `Sections` or the search chip?
3. How tall is the bar with 0, 3 and 10 picks in a 700px-high window, and how much column is left?
4. Does `⌕` render in the default mono font, and does `⌕ /` read as a search control?
5. Is the dateline title (13px semibold) smaller than the body text at the default editor size?
6. For a piece with no breadcrumb, can a user tell where the piece ends and a gap row begins?
7. With the corner funnel at 35% opacity, is it visible at all on the default theme?
8. Is the 1px focus ring visible on chips and crumbs in Gruvbox Dark and Light?
9. A reveal adds a long block above the viewport. How does the column jump, and does the reading position hold?
10. In a single note, are repeated heading texts (for example "Morning" under each date) one Sections item or several? Can the user tell them apart?
11. What does the user see during a slow collection load: the old content, a blank pane, or no change?
12. Does the tag color in pieces read as clickable, and does the plain-click caret feel broken on a tag?
