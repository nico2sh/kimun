# 0063. Remote images load only on request

Date: 2026-11-23

## Status

Accepted. Builds on the inline images work (the editor, the read-only views, and the attachment view). Those draw vault images only.

## Context

A note can embed an image with a web address, `![alt](https://host/path)`. Today the GUI draws such a line as plain styled text and starts no network request. The core finder skips web addresses on purpose.

A remote image is different from a vault image in one way that matters. Drawing it means a request to a server that the reader did not choose. The server learns the reader's network address and that the note was open. A note from a shared vault or from pasted web text can embed a tracking image. Most apps load such images at once. Email clients learned that this is a privacy fault, and they block remote images until the reader asks.

Core is network-free (ADR-0019), and the GUI has no HTTP client today.

## Decision

1. **Nothing loads without a click or an allowed host.** A remote embed shows a placeholder that names the host. It has two actions: "Load" and "Always load from" that host. The same placeholder shows in every surface that draws images: the editor, the facet view, the Preview pane, and the Source reader. The read-only surfaces get the two actions on the placeholder only. A click anywhere else in them keeps its meaning, and a loaded image there has the tooltip only.
2. **An allowed host is an exact host name.** `cdn.example.com` does not allow `example.com` or `tracker.example.com`. The list is app-wide, stored in the app configuration as plain host names, and edited in Preferences. A parent-domain match was rejected. One entry such as `github.io` allows every user's subdomain.
3. **A redirect to a host that is not allowed stops and asks again.** The placeholder names the new host. "Load" on that placeholder lets that one address follow the redirect for the session, and "Always load from" allows the new host. A redirect to the host of the first address needs no check. The app follows at most 3 redirects. Without this rule, one allowed host can send the reader's address to any server.
4. **Only `https` loads.** An `http` address is recognized and shows a note that says it is not secure. It has no Load action.
5. **Only PNG, JPEG, GIF (first frame), and WebP are drawn.** The app decides the format from the first bytes and ignores the `Content-Type` header. A remote SVG is not drawn. An SVG can name further addresses and local file paths, and we have not checked what the renderer does with them. Adding remote SVG back is a small change once that check is done.
6. **Limits.** The vault limit of 20 MB also applies here, and a download stops when it passes that size. The time limits are 15 seconds to connect and for each wait on data, and 60 seconds in total. One known gap: a server that sends its response head very slowly can pass 60 seconds on one hop, and four such stuck fetches would hold every place of the limit of 4, so no remote image loads until the app restarts. An image whose header declares more than 64 megapixels fails and is not saved, and the loader does not decode a saved copy over that limit. At most 2 fetches run at one time for one host, inside the limit of 4. There is one automatic retry, only for a `429` (too many requests) or `503` (server busy) answer. It waits the seconds of the `Retry-After` header, at most 10 seconds, or 2 seconds with no number, and the wait counts inside the 60 second limit. A second `429` or `503` is a failure. A failure shows a one-line reason and a "Retry" action. A failure lives in memory for the session only, so a dead link does not repeat a request at each redraw or note open.
7. **Saved copies live in an image cache outside the vault.** The cache is in the app folder (`app_dir`), keyed by a hash of the normalized address (the address without its fragment), plus an extension from the first bytes of the image. A saved copy shows with no request, so a note shows its remote images offline, and the site sees the reader once. The total cap is 200 MB, and a save over it removes the oldest copies first, by modification time, and never the copy just saved. A changed image keeps its old copy until the reader reloads it. Core writes the cache through a new function, because the GUI never writes files. The fetch lives in the GUI, so core stays network-free.
8. **The editor menu on a loaded remote image has four actions.** The actions are "Open in browser", "Copy image address", "Reload", and "Clear image cache". The last one removes only this image's copy. "Reload" fetches the image again and keeps the old copy until the new bytes arrive. Core's save then replaces the copy in one step. A failed reload keeps the old copy, and the old image stays drawn. Double-click and FollowLink do the same as "Open in browser". The vault entry menu items do not apply, because there is no vault file.
9. **Preferences gets a "Remote images" section.** It lists each allowed host with a "Remove" button. It also has a "Clear cached images" button, and the cache size shows next to it. Removing a host does not delete its saved copies, because showing a saved copy makes no request. There is no master switch, because the default already loads nothing without a click.
10. **The finder recognizes remote embeds as a separate kind.** A whole line of the form `![alt](https://host/path?query)` counts. Balanced parentheses, an address in angle brackets, and an optional title are accepted, because web addresses use them. The wikilink form `![[https://...]]` is not an embed. An address over 2048 characters stays a plain line. The vault form keeps its current rules.
11. **The row count changes once on a click.** A remote image has no header read before the download. When the note opens, its size is not known. The placeholder takes a fixed two rows. When the image loads, the rows change to the image's height, and the text below moves once. The reader caused the move. Reserving the full height cap for every placeholder was rejected. It wastes space for every small image.

## Considered options

**Load at once, as most apps do.** It gives the smoothest note. It was rejected. It sends a request to a stranger's server at every note open. A note from someone else can use this to track the reader.

**Never load, with no way to ask.** It is the most private. It was rejected because the reader then cannot see an image that they want to see.

**Ask by a master switch in Preferences.** It was rejected. The placeholder already asks for each image. A switch adds a third state to every placeholder.

**Keep no copy.** Nothing lands on the disk. It was rejected because every restart and every second view asks the network again, and the site sees each one.

## Consequences

Surfaces that draw images share one fetch and cache path. The facet view can show a placeholder instead of a picture until the reader loads the image once in any view. The terminal app does not change.

The reader can fetch only what they chose, apart from allowed hosts. An allowed host loads on its own in all views, and a bad address on it is tried once per session. In the editor, the embed on the cursor row waits until the cursor leaves it, so an address that the reader types does not send a request for each keystroke.

A click on a remote embed whose address is on the reader's local network, such as `https://192.168.1.1/x` or `https://localhost:8443/`, makes the app start a TLS connection to that address. This follows from the rule that the reader chose the click. A redirect into the local network is still blocked unless the host is allowed.

A saved copy is an extra file store that the app owns. Clearing it is one click. The vault never holds it, and a vault backup or sync does not carry it.

## Open points

Remote SVG is out until the renderer is checked for web and local file requests.

Saving a remote image into the vault as an attachment is a later feature. It creates a file and needs a naming rule.

A changed remote image shows its old copy until the reader reloads it. A later decision can add a check by age.
