# GUI inline images: manual check

Run this in the real GUI (`cargo run -p kimun-gui` or the installed build). The headless tests do not prove the look.

## Build the test vault

Run the script. It makes the folder, the images, and the notes. It needs Python 3 and Pillow (`pip install pillow`).

```
python3 plans/make-imgvault.py ~/imgvault
```

Then open `~/imgvault` as a workspace in the GUI. The script stops if the folder is not empty. Pass `--force` to overwrite its own files. The folder holds these notes: `main.md`, `rotated.md`, `missing.md`, `huge.md`, `inline.md`, `remote.md`, `fence.md`, `adjacent.md`, `crlf.md`, `frontmatter.md`, `many.md`, `later.md`, `a/pick.md`, `b/pick.md`, and `journal/n.md`. Each note says at the top what you must see.

## Checks

- [ ] Open `main.md` at display scale 1. Each image is sharp, with no blur or banding.
- [ ] Repeat at display scale 2 (HiDPI). Images are still sharp, not blurry.
- [ ] `wide.png` is never wider than the text column.
- [ ] `tall.png` is never taller than 60% of the pane height.
- [ ] `pic.png` shows at its natural size when it fits.
- [ ] `anim.gif` shows its first frame and does not move.
- [ ] SVG, WebP, and JPEG files show.
- [ ] Both `![alt](path)` and `![[name]]` forms show the same image.
- [ ] Open `missing.md`. Each line shows a one-line note in place of the image: "image not found" for the missing files, "image format not supported" for `old.bmp`, and "cannot draw image" for `broken.png`.
- [ ] Look at the placeholder in a light theme and in a dark theme. The note is readable in both.
- [ ] Open `huge.md`. The file is 26 MB, over the 20 MB limit, so the note reads "image too large: big.png". The app does not freeze.
- [ ] Hover an image for about a second. A tooltip with the alt text appears near the pointer, after a short delay, and goes away when you move off.
- [ ] Scroll `main.md` up and down. Images clip at the edge of the pane. Nothing draws over the footer or the tab strip.
- [ ] Put the cursor on an embed line. The line shows as raw text and the image shows below it. The layout grows by one row. The same line stays in view and the text does not jump.
- [ ] Move the cursor off the line. The raw text goes away and the image shows alone.
- [ ] Click an image. The cursor goes to its line.
- [ ] Right-click an image. The attachment menu opens. Press `Esc`, then right-click again and click outside. Both close the menu.
- [ ] From the menu, rename the image. The note shows "image not found" for it at once, with no need to reopen the note. The embed text is unchanged.
- [ ] From the menu, delete the image. The note shows "image not found" at once.
- [ ] With the cursor on an image line, press `Ctrl+Enter` (follow link). The attachment view shows.
- [ ] Open the same note in two split panes. Both show the image.
- [ ] Open `many.md`. It opens without a stall. Scroll through it: text does not jump while images load.
- [ ] Open `a/pick.md`. It shows the image from `a/`. Open `b/pick.md`. It shows the image from `b/` (closest file wins).
- [ ] Open `inline.md`. The embed inside the sentence stays plain styled text. No image shows.
- [ ] Open `remote.md`. The line stays a styled line. No image shows and nothing is fetched.
- [ ] Resize the window wider and narrower. Images shrink to fit the text and the layout settles with no gaps or overlap.
- [ ] Open `rotated.md`. The picture is an upright portrait with the letter F the right way up, and it is not squashed. (This is a phone-style photo with an EXIF turn tag.)
- [ ] Open `main.md` and look at `anim.webp` and `anim.gif`. Both show "FRAME 1" and do not move. The app stays responsive.
- [ ] `tiny.png` (40 pixels) draws small, not stretched. `one.png` (1 pixel) draws as a dot and nothing breaks.
- [ ] Open `adjacent.md`. Two pictures with no text between them do not overlap. The picture on the very last line shows too.
- [ ] Open `fence.md`. The embed in the code block, in the list item, and in the quote stay plain text. No picture shows.
- [ ] Open `crlf.md` and `frontmatter.md`. The pictures show.
- [ ] Open `journal/n.md`. The green picture from the root `assets` folder shows. Double-click it, then press `Ctrl+Enter` on its line. `asset.png` opens in the attachment view each time.
- [ ] Open `later.md`. It shows "image not found". Copy `_spare/later.png` to the vault root, then click back into the window. The picture shows. Copy `_spare/later-v2.png` over `later.png` (same name) and come back again. The new picture ("N") shows.
- [ ] In `main.md`, type a few letters at the end of an embed line with the cursor on it. The raw text edits normally and the picture below stays. Press `Ctrl+Z` until the typing is gone. Nothing breaks.
- [ ] Select a range that spans an embed line and copy it. Paste into another note. The raw markdown pastes, not the picture.
- [ ] Open a very small window (shorter than one picture). Nothing crashes. The picture is cut at the pane edge.
- [ ] Open the same vault in the terminal app (`kimun`). It looks and works as before, with no images.

## Read-only views

Rebuild the vault first (`--force` on the same folder) so it has `search-me.md`, `search-plain.md`, `preview-tall.md`, `fa/`, `fb/` and `ask-source.md`.

- [ ] Open `main.md` and open its facet view. The images show. No raw embed text shows in any chunk.
- [ ] Point at an image in the facet view. The alt text shows (the file name for a `![[name]]` embed).
- [ ] Click, right-click and Ctrl+click an image in the facet view. Nothing happens: no menu, no jump. A link next to an image still follows when you click it.
- [ ] Open the facet view of `missing.md`. A short note shows in place of each missing image.
- [ ] Open a collection facet view of folders `fa/` and `fb/` (a query that returns both notes). The chunk of `facet-a.md` shows the red picture and the chunk of `facet-b.md` shows the blue one.
- [ ] Search for `findme` in the search browser and select `search-me.md`. The embed line that holds the match shows its raw text with the picture below it.
- [ ] Select `search-plain.md`. The picture shows with no raw line for the embed. The match line shows as text.
- [ ] Select `preview-tall.md` and scroll through the tall picture. No seam shows between its rows. The text after it stays in view.
- [ ] Switch the preview between Collapsed, Context and Full. The images re-fit the new height and the same text stays in view.
- [ ] Resize the window. The images re-fit and nothing breaks.
- [ ] Repeat at scale 1, 1.25 and 2. Pictures are sharp. At 1.25 look at the bottom edge of a tall picture for a clipped strip.
- [ ] Point at the first, the middle and the last row of the tall picture. The alt text shows on each row.
- [ ] Click and right-click a picture in a preview. Nothing happens.
- [ ] If available, open the FIND and SEM previews. They show pictures the same way.
- [ ] If an Ask server is available (needs a server with an LLM): ask about `ask-source.md`, open the source in the Source reader. The embed line inside the marked section shows the raw line and the picture. Keep this check short.
- [ ] Open the vault in the terminal app (`kimun`). No view shows an image.
- [ ] Copy a new image into the vault from outside the app, click back into the window and select the note again. The picture shows.
- [ ] Replace an image outside the app while a preview shows it, then click back into the window. The new picture shows, not an empty box. A note for a missing file turns into the picture after you click back and the preview reloads.

Known limits of these views:

- Only the first 100 embeds of a note draw a picture.
- A preview reads the first 256 KB of a note only.
- A picture that another view is already decoding can show an empty box until you scroll.
- A note row for a long file name is cut at the pane edge.

## Known limits (not bugs)

- Press `Down` onto an image line: the caret goes to the end of the line.
- Embeds inside a list item or a quote are not drawn. Only a line that holds just the embed becomes a picture.
- A markdown embed with `)`, `%20`, or a title in the path is not a picture.
- A file replaced with the same size and the same timestamp keeps its old pixels.
- A picture taller than your graphics card allows (about 16000 pixels) draws nothing.
- On a HiDPI screen, an SVG can look half size.

## Attachment view

Open each file from the files list (Enter or a click).

- [ ] `pic.png` fits the area below the header. Nothing scrolls.
- [ ] `tiny.png` stays small (natural size) and sits in the center.
- [ ] `wide.png` and `tall.png` scale down to fit the whole area (width and height), not 60%.
- [ ] `anim.gif` and `anim.webp` show their first frame and do not move.
- [ ] `logo.svg` shows as a picture, not as XML text.
- [ ] `rotated.jpg` shows upright.
- [ ] `old.bmp` shows "No preview" with "Open it externally to view it."
- [ ] `broken.png` shows "No preview" with the note "cannot draw image".
- [ ] `big.png` (26 MB) shows "No preview" with the note "image too large".
- [ ] Resize the window and drag the panel split: the image refits, no gap, no scrollbar.
- [ ] Scale 1, 1.25 and 2: the image is sharp.
- [ ] A light and a dark theme: the empty box and the note are readable.
- [ ] Replace `pic.png` outside the app while it shows, then click back into the window. Expected from the code: the picture repaints from the new file. The header size and date stay old. Reopen the file to refresh them.
- [ ] The "Open externally" button and Ctrl+Enter still open the file in the default program.
- [ ] A text file still shows its text. A zip still shows "No preview" with "Open it externally to view it."
- [ ] Open an image, then open a note: the editor returns and nothing stays on screen.

Known limits:
- The header size and date do not update while the view stays open.
- An SVG's text no longer shows in this view (use Open externally).
- A text file misnamed `.png` shows "No preview".

## Remote images

Setup: `python3 plans/make-imgvault.py imgvault --force`, then `python3 plans/serve-imgs.py` in a second terminal. Open `imgvault` as a workspace and open `remote-real.md`.

The app loads https only. The local server speaks http, so its addresses show "Not loaded: http is not secure" and have no Load. Check that first. To check real loads, use item 8 (a real https image, needs the internet) or an https front on the server with a trusted certificate (then edit the addresses in the note).

### Placeholder in every surface
- [ ] Editor: nothing loads on open. Each https embed shows a placeholder with the host, "Load", and "Always load from <host>". The server log shows no request.
- [ ] Facet view (a heading that holds the embed): the same placeholder, same two buttons.
- [ ] Preview pane (search for text in the note): the same placeholder.
- [ ] Source reader (Ask): the same placeholder.
- [ ] A click elsewhere in a read-only surface keeps its old meaning. A loaded image there has the tooltip only.
- [ ] Load on one image loads that image only. Then the other views draw it from the saved copy.

### Load, Always load, Preferences
- [ ] "Load" loads one image and does not allow the host.
- [ ] "Always load from <host>": the image loads, the host joins the list in Preferences > Remote images. Other images on that host load on their own once on screen.
- [ ] Preferences > Remote images lists the allowed hosts. "Remove" takes one off. Its saved copies stay and still show.
- [ ] The cache size shows next to "Clear cached images". It grows after a load.
- [ ] "Clear cached images" removes every saved copy. Every address starts from its placeholder. Embeds on allowed hosts load again on screen.

### Cases in remote-real.md
- [ ] 1 plain, 5 query string, 6 no extension: http shows "not secure". On https they load (the format comes from the bytes, not from the name).
- [ ] 2 redirect: the placeholder says "Remote image redirects to <host>". "Load" lets that one address follow for the session. "Always load from" allows the new host.
- [ ] 3 http address: "Not loaded: http is not secure", no Load.
- [ ] 4 dead address (404): a one-line "Load failed: HTTP 404" and "Retry". The failure is not saved. Reopen the note: it asks again after a click only.
- [ ] Slow (`/slow.png`, needs https front): "Load failed: timed out" after about 15 seconds.
- [ ] Big (`/big.png`): "Load failed" with a too large reason. The cache holds no copy.
- [ ] Wrong type (`/wrongtype.png`): the image draws, because the bytes decide.
- [ ] 7 SVG: not drawn, "format not supported".

### Editor menu on a loaded remote image
- [ ] "Open in browser" opens the address in the default browser.
- [ ] "Copy image address" puts the address on the clipboard.
- [ ] "Reload" fetches again. The server log shows a request.
- [ ] "Clear image cache" removes this copy only. Other copies stay.
- [ ] Double-click and Ctrl+Enter on the line open the address in the browser.

### Offline
- [ ] Load an image, stop the server (or go offline), close and reopen the note. The saved image still shows with no placeholder and no request.

### Known limits (not bugs)
- On an allowed host, "Clear image cache" removes the copy and the image loads again at once.
- A damaged saved copy shows a failure note in the editor and has no menu. "Clear cached images" in Preferences removes it.
- A changed remote image keeps its old copy until you use Reload.
- The hand cursor does not show over the placeholder buttons.
- A preview catches up at its next redraw when another view loads an image.
- A server that sends its response head very slowly can pass the 60 second limit on one hop.
