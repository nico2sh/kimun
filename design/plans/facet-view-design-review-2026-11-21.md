# Facet view design review (2026-11-21)

Scope: the GUI facet view on branch `facet-core-slice-1`, with the uncommitted changes. The review reads `gui/src/workspace/facet.rs`, `gui/src/workspace/facet/*.rs`, `facet_ui.rs`, `theme.rs` and `motion.rs`. The yardsticks are `.impeccable.md` and the gpui-kit Design Guides. No screenshots exist. The picture of the screen comes from the code.

Contrast numbers come from a small script. It applies the color formulas of `theme.rs` to the 20 built-in themes in `tui/src/settings/themes/builtin.rs`. The formulas are `muted`, `slot_header_background`, `hover_background` and `focus_ring`.

## Verdict

The view is calm and mostly quiet. All colors come from the theme. The keyboard reaches every control. The focus ring is never clipped. The bar motion follows the reduced-motion setting. Nothing blocks shipping.

Three of the new changes do not yet do their job:

- The two gap buttons use the same icon. Only the tooltip tells them apart.
- The down gap row is as far from the piece it extends as from the next piece. So it reads as part of the wrong piece.
- The crumbs strip takes its color from the panel, not from the view. It is invisible in some themes and heavy in others. Hover inside it disappears in most themes.

Counts: P0 0, P1 3, P2 8, P3 7.

## P0

None.

## P1

### P1-1. The two gap buttons look the same

Where:

- `gui/src/workspace/facet/gaps.rs:26`, `:42`, `:59`
- `gui/src/assets.rs:62`

What the user sees: piece A ends. Then comes a button with the `UnfoldVertical` icon. Then comes the crumbs strip of piece B. Then comes a second button with the same icon. The first button shows the next block under A. The second shows the previous block above B. Both buttons sit between A and B. So the place does not say which way each one goes. Only the tooltips say it ("Show next block", "Show previous block").

Why it matters: design principle 3 says a control shows what it does by shape and place, not only by a tooltip. The guide says icons must not make the user guess. `UnfoldVertical` points both up and down.

Fix: use two directional Lucide icons. Use `ArrowDownToLine` (or `ChevronsDown`) for the down button. Use `ArrowUpToLine` (or `ChevronsUp`) for the up button. Add both to the `icon_assets!` list in `assets.rs`. Replace `GAP_ICON` with two constants. Keep the tooltips.

### P1-2. The down gap row floats between two pieces

Where:

- `gui/src/workspace/facet/body.rs:128-137` (the lead gap row is its own column item)
- `gui/src/workspace/facet/render.rs:400` (`gap(rows::column_gap())`)
- `gui/src/workspace/facet/rows.rs:13`

What the user sees: the text of A, then 12 px, then "[icon] 3 blocks hidden  Show all", then 12 px, then the crumbs strip of B. The down button adds text to A. But nothing in the layout ties the row to A. It looks like a header of B.

Why it matters: the guide says equal gaps imply equal relationships. Related things must be closer than separate groups. The up row already does this right. It sits inside the group of B, 3 px above the text of B.

Fix: draw the lead gap row inside the group of the piece above, under its text. The tail gap row and the up row already work this way. A smaller fix is a new constant in `rows.rs`, for example `GAP_ROW_PULL_REMS = 0.5`. Use it as a negative top margin on the lead row. Use the same value in the height table at `window.rs:279-280`. Then the row sits 4 px under A and 12 px above B.

### P1-3. The crumbs strip color depends on the panel

Where:

- `gui/src/theme.rs:241-248` (`slot_header_background` starts from `bg_panel`)
- `gui/src/workspace/facet/render.rs:158`
- `gui/src/workspace/facet_ui.rs:201`, `:218` (crumbs and `Open note` use `hover_background`, which also starts from the panel)

What the user sees: the view sits on `background`, but the strip uses the panel color. Contrast of strip against view:

- 1.00 in One Dark and Kanagawa Wave. The strip does not show at all.
- 1.04 or 1.05 in Catppuccin Mocha, Tokyo Night, Dracula, Monokai and Everforest Dark.
- 1.42 in Nord. Each piece gets a clear grey box.

Contrast of hover fill against strip is 1.00 to 1.05 in 13 of the 20 themes. Examples: Gruvbox Dark 1.00, Nord 1.02, One Light 1.02, Solarized Light 1.03. A pointer over a crumb or over `Open note` shows no change in those themes.

Why it matters: the strip marks the crumbs row as a header. It does that in some themes and not in others. In Nord it is a box on every piece. That goes against principle 2 (space and weight before lines and boxes). The guide asks for a hover cue and for checks of each custom surface in all themes.

Fix:

1. Add a theme function for this surface that starts from `background`. Call it, for example, `facet_header_background`.
2. Mix `background` toward `foreground` in small steps until contrast against `background` is about 1.08. `muted` already uses this kind of search.
3. Add a matching hover color that steps further, to about 1.2 against the strip.
4. Use both in `render_crumbs`. Use the hover color in `text_frame` for stops on the strip.

## P2

### P2-1. Four different left edges in the reading column

Where:

- `gui/src/workspace/facet/collection.rs:353-363` (dateline title at the column edge)
- `gui/src/workspace/facet/gaps.rs:46` (down button at the edge)
- `gaps.rs:69` (up button 3 px in)
- `render.rs:156` with `facet_ui.rs:210` (first crumb label 8 px in: 3 + 1 + 4)
- `gui/src/editor_view.rs:435` (piece text 16 px in, `PANE_PAD_X_REMS = 1.0`)

What the user sees: edges at 0, 0, 3, 8 and 16 px. The eye finds no single left edge.

Why it matters: the guide asks for one shared inset per level. It calls a one-pixel mismatch a defect. Indentation must show real hierarchy.

Fix: make the text edge the spine. Give the crumbs strip, the up row and the gap rows a left padding. The first label or icon then lands at `rows::pane_x() / 2`. Put that value in `rows.rs`, so the drawing and the height table read the same number. If the dateline title stays at 0 as an outdent, write that decision down.

### P2-2. Type steps are too close, and the view title can be smaller than note titles

Where:

- `gui/src/workspace/facet_ui.rs:90`, `:215` (chips, crumbs and `Open note` at `text_xs`, 12 px)
- `gui/src/workspace/facet/rows.rs:20` (gap and meta text, 12 px)
- `gui/src/editor_font.rs:64-68` (body text defaults to `mono_font_size`, 13 px in gpui-component 0.9.1)
- `gui/src/workspace/facet/collection.rs:74-76` (dateline title at the editor size, semibold)
- `collection.rs:481-491` (collection title sets no size)

What the user sees: crumbs in the text color at 12 px sit over body text at 13 px. The ratio is 1.08. So the crumbs read almost like body text, and the strip has to separate them. The collection title is semibold at the root size. That is 16 px by default (inferred). Some writers set the editor size to 16 or 18. Then each note title is as big as the view title, or bigger.

Why it matters: impeccable asks for a ratio of at least 1.25 between steps. The guide asks for few clear levels, with the page title above section titles.

Fix: size the collection title from the editor size, for example `dateline_title_size(cx) * 1.25`. Then it stays one step above the datelines. For crumbs, use a quieter color at rest, for example `theme::secondary` or `muted`. Use the text color on hover and focus. Then the strip can be fainter or go.

### P2-3. The same numbers show two or three times

Where:

- `gui/src/workspace/facet/render.rs:98-117` (bar summary, "Showing text tagged #a · 3 pieces", `Role::Status`)
- `gui/src/workspace/facet/collection.rs:441-473`, `:499-512` (collection line, "3 pieces in 2 of 23 notes · list from 10:42", `Role::Status`)
- `collection.rs:462-464` ("showing 100 of 340") and `render.rs:278-280` ("100 of 340 pieces shown")
- `collection.rs:475-495` (title row)

What the user sees:

- Two muted 12 px lines, 20 px apart, one on each side of the hairline. Both give the piece count.
- The cap count shows at the top and again at the bottom.
- The query shows in the tab, the window title and the title row. The code comment at `collection.rs:477` says so. All three cut it with an ellipsis.

Why it matters: the guide says to let context carry context. Impeccable says not to repeat what the user can already see. Both lines are live status regions. A screen reader likely reads the piece count twice after each pick (inferred, not tested).

Fix:

1. In a collection, drop "· N pieces" from the bar summary. The collection line keeps the full count.
2. Drop "showing X of Y" from the collection line. The `Show more` row says it where it matters.
3. Make the collection line `Role::Label`. Use `Role::Status` only while it says "Loading" or a refresh report.
4. Remove the title row, or let it wrap to the full query. The tab cannot show the full query.

### P2-4. Muted text and the focus ring lose contrast in some themes

Where:

- `gui/src/theme.rs:185-194` (`muted` target is `min(4.5, text contrast / 1.5)`)
- `theme.rs:264-272` (`focus_ring` checks 3:1 against `background` only)

What the user sees: muted 12 px text is the collection line, gap count, dateline meta, hint and summary. Its contrast against the view:

- Solarized Light 2.80
- Solarized Dark 3.21
- Everforest Light 3.50
- Kanagawa Lotus 4.20

On the strip in Solarized Light, crumb text is 3.45, the separator is 2.34 and the focus ring is 2.85.

Why it matters: these users read for long stretches. Text at 12 px under 3:1 is hard to read. The guide asks for enough contrast for text and for the focus ring.

Fix: give `muted` a floor, for example `max(3.0, ...)`. In those themes muted then sits closer to the text color. Keep it quiet by size instead. Check `focus_ring` against the strip color for stops on the strip. The strip color from P1-3 stays close to `background`, which also helps.

### P2-5. A crumb toggles a pick but shows no state

Where:

- `gui/src/workspace/facet_ui.rs:149-163` (`crumb` has no picked input)
- `gui/src/workspace/facet/render.rs:138`

What the user sees: a click on a crumb picks that heading. A second click unpicks it. The crumb looks the same both times. A screen reader hears only the heading text and "button". A picked pill has a fill and says "Remove ...".

Why it matters: the guide says selection must show a lasting state. A control must predict its result.

Fix: pass `picked` to `crumb`. When picked, fill it with `selected_background`, as a picked pill is. Set `aria_toggled`. Name it "Remove <heading>", as `pill` does.

### P2-6. Buttons use the hand cursor and have no pressed state

Where: `gui/src/workspace/facet_ui.rs:92`, `:120`, `:217`, `:311`, `:410`. These lines set `cursor_pointer` on the chip, icon chip, text button and crumb, pill and list row. The same helpers set `hover` but no `active` style.

What the user sees: a hand cursor over each chip and button. Links in the text show the same hand. A press gives no feedback.

Why it matters: the guide keeps the arrow cursor for buttons and the hand for links. In this view the hand over links and tags is a real cue, and the buttons blur it. The guide also requires pressed feedback.

Fix: remove `cursor_pointer` from these helpers. Add an `active` style one step stronger than hover.

### P2-7. Two icon families in one bar

Where:

- `gui/src/workspace/facet/line.rs:67` (search chip text "\u{2315} Find")
- `line.rs:72` (caret "\u{25BE}")
- `gui/src/workspace/facet_ui.rs:45` (tick "\u{2713}")
- Compare `gaps.rs:26` and `facet_ui.rs:291-294`, which use Lucide icons.

What the user sees: the search chip uses the rare text glyph U+2315 next to Lucide icons. Its stroke and size differ. If the UI font lacks it, font fallback draws it from another face or as a box (inferred).

Why it matters: the guide asks for one icon family per product.

Fix: use `IconName::Search`, `IconName::ChevronDown` and `IconName::Check` with `Icon::new(...).size_3()`. The pill marks already work this way.

### P2-8. Headings have no level and pieces have no name

Where:

- `gui/src/workspace/facet/collection.rs:484` (title, `Role::Heading`)
- `collection.rs:346` (each dateline, `Role::Heading`)
- `gui/src/workspace/facet/render.rs:196` (each piece, `Role::Group` with no label)

What the user hears with a screen reader: the view title and each note title are headings with no level. Each piece is a "group" with no name.

Why it matters: screen reader users jump through heading levels as an outline. A group with no name gives no help.

Fix: set `aria_level(1)` on the collection title and `aria_level(2)` on datelines. GPUI has this call (`gpui-pre` `div.rs:1504`). Give each piece group an `aria_label` from its crumbs. In a collection, use the note title and the last crumb.

## P3

### P3-1. The strip corner is tighter than the buttons inside it

Where: `gui/src/workspace/facet/render.rs:157` (`rounded_sm`), `facet_ui.rs:42`, `facet_ui.rs:189-191`.

What the user sees: the strip has corners of about 2 px. The buttons inside have 6 px corners, 3 px from its edge. The focus ring has 9 px corners and reaches the strip edge. The shapes are not concentric.

Fix: round the strip with `ring_radius(rem)`. Then the ring and the strip share their corner.

### P3-2. A raw pixel margin stands in for a space

Where: `gui/src/workspace/facet/collection.rs:407` (`.mr(px(-4.))`).

What the user sees: the space between the folder and the dot is right at one size. It drifts at other font sizes and zoom levels.

Fix: draw "folder ·" as text in one element. Or use a rem value from `rows.rs`.

### P3-3. A derived color is mixed at the call site

Where: `gui/src/workspace/facet_ui.rs:70` (`mix_rgba(divider, background, 0.5)`).

Fix: add a `theme::divider_faint` function in `theme.rs` and call it here. Then the theme layer owns the role.

### P3-4. The 12 px text size comes from two sources

Where: `text_xs` at `facet_ui.rs:90`, `:215`, `:310`, `:409`, `render.rs:131`, `:255`, `:347` and `collection.rs:507`. `rows::small_text` at `rows.rs:20`.

Why it matters: the height table reads `rows.rs`. If the kit changes `text_xs`, the crumbs row and the table drift apart.

Fix: use `rows::small_text()` for all 12 px text in the facet view.

### P3-5. Hand-built controls where gpui-kit has components

Where: `gui/src/workspace/facet_ui.rs:61-139` (`chip`, `icon_chip`, `text_button`).

Note: the gpui-kit `Button` covers these. It has `ghost` and `outline` variants, `Size::Small` (24 px), an icon and a tooltip. It also brings pressed, disabled and cursor rules. The custom tab-stop ring and the height table are good reasons to stay custom. The kit `Breadcrumb` has no shrink order and no stop tracking, so the custom crumb is right. If the controls stay custom, copy the `Button` states (see P2-6).

### P3-6. Wording in the hint and the loading line

Where: `gui/src/workspace/facet.rs:189-192`, `gui/src/workspace/facet/collection.rs:444`.

What the user sees: the hint ends with "/ finds, j and k step". The words "j and k step" do not say what steps. "Loading..." uses three periods.

Fix: write "Press / to find. Press j or k to move between pieces. Click a tag or link to open it." Write "Loading…" with the single ellipsis character, as the guide asks.

### P3-7. Many tab stops per piece

Where: `gui/src/workspace/facet/keys.rs:1-18`.

What the user sees: Tab walks each crumb, `Open note`, both gap buttons and `Show all` of each piece. A collection of 100 pieces has several hundred stops. The `j` and `k` keys help. No key opens the top piece or shows more around it.

Idea: add `o` for `Open note` of the top piece. Add `[` and `]` (or similar) for the up and down reveal of that piece. Show these keys in the hint.

## Checked and fine

- The facet code has no color literals. `gpui_kit::transparent_black()` for the clear border is a named value. The 1 px dateline rule is a hairline exception.
- Gap buttons and chips are 24 px tall or more (`rows.rs:23`). This fits the small button frame of the guide.
- Each control has a role and a name. Icon-only buttons have tooltips.
- The bar motion snaps under reduced motion (`bar_motion.rs:200`, `:355`). A width change or a capped bar also makes it snap.
- Empty states name the case and give one next step. Examples: "Nothing matches the picks." with `Remove last pick`, and "No notes match this query." with `Refresh`.
