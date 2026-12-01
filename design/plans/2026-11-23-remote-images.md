# Remote Images Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A note shows a remote image (`![alt](https://...)`) in every surface that draws images. The app starts no request until the reader asks or the host is allowed.

**Architecture:** Core finds the remote embeds and owns the image cache folder. The GUI fetches through one shared store and saves the bytes through core. The saved file is an ordinary image file. The existing loader sizes, decodes, caches, and pins it. Each surface draws a two-row placeholder with two actions until the image is saved.

**Tech Stack:** Rust, GPUI, the `url` crate (already in core), `ureq` 2 (already in the terminal crate), the existing `gui/src/inline_image.rs` and `gui/src/image_core.rs`.

**Spec:** `design/specs/remote-images.md`. Decisions: `design/adr/0063-remote-images-load-only-on-request.md`. Glossary: "Remote image", "Allowed host", "Image cache" in `CONTEXT.md`. The work is on branch `remote-images`, which starts from `images-readonly-views`.

## Global Constraints

- No request before a click, except to an allowed host. An allowed host loads only the embeds on screen. A fetch for one address runs once at a time, however many views show it, and at most 4 fetches run at once.
- Only `https` loads. An `http` address is found and shows "Not loaded: http is not secure" with no action.
- The fetch follows at most 3 redirects. A redirect to a host that is not allowed ends the fetch. The address then shows the placeholder with that host. "Load" there lets this one address follow the redirect for the session. "Always load from" allows the new host. "Retry" does not carry the one-address permission over.
- Limits: 15 seconds for the connection and for each wait for data, 60 seconds in total, 20 MB per image. A download of more than 20 MB stops.
- The format comes from the first bytes: PNG, JPEG, GIF (first frame), WebP. The `Content-Type` header is ignored. SVG and every other format fail with "Format not supported" or "Not an image". A failed file is not saved.
- A remote embed needs no image extension.
- No cookies, no `Referer`, and a generic `User-Agent` that names no user, system, or version.
- Host matching ignores case and the port, and uses the ASCII form of the host. A host is an exact name, never a parent domain.
- The cache key comes from the address. The key drops the fragment, the angle brackets, and the title. It lower-cases the scheme and the host.
- The image cache is under the app folder (`app_dir`), never in the vault. A save writes a temporary file and then renames it. The cap is 200 MB. Eviction runs after each save, removes the oldest copies by save time, and never removes the copy just saved.
- A saved copy wins over every other state. It shows with no request after its host leaves the allowed list.
- A failure lives in memory for the session. No view asks again for that address until the reader retries.
- A placeholder takes two rows. A loaded image takes the rows of its height, from the header of the saved file. The text below moves once.
- Core owns every file step. The GUI reads files and fetches, and it never writes a file. Core stays free of network code (ADR-0019).
- Tests use no network. The fetch has a seam, and tests replace it.
- Vault image behavior and every existing image test stay unchanged. The terminal app does not change.
- The first 100 embeds of a note or chunk are drawn, and remote embeds count in that 100.
- Do not stage or commit `design/specs/inline-images-readonly-views.md`. Commit `design/specs/remote-images.md` with Task 9. `adr/` and `plans/` are ignored by git.
- One HTTP client serves every remote fetch. The store makes one `ureq::Agent` for the real fetcher. The fetcher reuses that agent for each fetch and each redirect hop. No other code builds a client or calls `ureq`.
- One placeholder piece draws every remote look (placeholder, insecure, redirect-blocked, loading, failed) and finds its button hits. The editor and the read-only views call it. No surface paints its own placeholder or hit-tests its own buttons.
- The plan names the interfaces. If the code forces a different shape, the builder uses the code's shape and says so in the report.

## Review Focus

- A note, a facet view, a preview, and the Source reader that hold remote embeds on hosts that are not allowed must start zero fetches. A test counts the fetch seam calls.
- A redirect chain: allowed host to allowed host follows. Allowed host to a host that is not allowed stops at the placeholder. The fourth redirect fails. The test uses the fetch seam.
- A dead address on an allowed host is fetched once per session, not at each redraw, scroll, or note open.
- A half written file never shows as a saved copy. Eviction never removes the copy just saved. A body over 20 MB, a body that is not an image, and an SVG are never saved.
- A press on a placeholder button never moves the caret in the editor and never selects a result in a preview. After the image loads, the text shifts once. A preview keeps its top line and its first match in view.
- Each of these addresses must parse, key, and match as the spec says: a query string, balanced parentheses, angle brackets, a title, uppercase letters, a port, and no extension.

---

### Task 1: The remote embed finder (core)

**Files:**
- Modify: `core/src/note/image_embed.rs`, and the `pub use` list of `core/src/note/mod.rs` (find where `ImageEmbed` and `image_embeds` are exported).
- Test: `core/src/note/image_embed.rs` (`#[cfg(test)]`).

**Interfaces:**
- Produces, in `core/src/note/image_embed.rs`, exported next to `ImageEmbed`:
  - `pub struct RemoteImageEmbed { pub row: usize, pub alt: String, pub title: Option<String>, pub url: String, pub host: String, pub secure: bool }`. The `url` has the angle brackets and the title removed and keeps the query. The `host` is in lower case and has no port. `secure` is true for `https`.
  - `pub enum FoundEmbed { Vault(ImageEmbed), Remote(RemoteImageEmbed) }`.
  - `pub fn all_image_embeds(text: &str) -> Vec<FoundEmbed>`: the vault embeds and the remote embeds in row order.
  - `pub fn normalize_image_url(url: &str) -> Option<String>`: the cache key text. It removes the fragment, lower-cases the scheme and host, and returns `None` for an address that is not `http` or `https` or has no host.
  - `pub fn host_matches(allowed: &str, host: &str) -> bool`: the exact-host rule (case, port, and ASCII form ignored). Both `AppSettings::host_allowed` and the store call it.
  - `pub fn host_of(url: &str) -> Option<String>`: the lower-case ASCII host without the port.
  - `pub fn host_matches(allowed: &str, host: &str) -> bool`: the exact-host rule. It ignores case, the port, and the form of the name. The settings and the store both call it.
- Consumes: `ExclusionZones`, `is_remote_url` from `content_extractor`.
- `image_embeds` keeps its exact current behavior and result.

- [ ] **Step 1: Write the failing tests.**
  - `a_remote_markdown_image_line_is_a_remote_embed`: `![a](https://x.com/p.png)` gives one `Remote` with `alt == "a"`, `host == "x.com"`, `secure`.
  - `a_remote_embed_needs_no_image_extension`: `![](https://x.com/img?id=3)` and `![](https://x.com/avatar/123)` are embeds.
  - `a_query_string_and_a_port_stay_in_the_url_and_leave_the_host`: `![a](https://X.com:8080/p?w=800&q=80)` gives `host == "x.com"` and a `url` that keeps `?w=800&q=80`.
  - `balanced_parentheses_are_part_of_the_address`: `![a](https://x.com/Mars_(planet).png)` is one embed whose `url` ends with `.png`.
  - `an_address_in_angle_brackets_may_hold_a_space`: `![a](<https://x.com/a b.png>)` gives `url == "https://x.com/a b.png"`.
  - `a_title_after_the_address_is_kept_apart`: `![a](https://x.com/a.png "the title")` gives `title == Some("the title")` and a `url` with no title.
  - `an_http_address_is_found_and_not_secure`.
  - `a_wikilink_with_an_address_is_not_an_embed`: `![[https://x.com/a.png]]` gives no `Remote`.
  - `an_address_over_2048_characters_is_not_an_embed`.
  - `remote_embeds_follow_the_zone_and_line_rules`: not in code, not in frontmatter, not inside prose, not two on a line, an indented line and CRLF count, rows are right.
  - `all_image_embeds_merges_in_row_order`: a note with a vault embed, a remote embed, and a vault embed gives rows in order.
  - `image_embeds_still_skips_remote_addresses` (the existing test `remote_url_is_not_an_embed` stays and passes).
  - `normalize_image_url_drops_the_fragment_and_lowers_scheme_and_host_only`: `HTTPS://X.com/Path#top` gives `https://x.com/Path`. A path keeps its case.
  - `host_of_ignores_case_and_port_and_uses_the_ascii_form`: `https://Bücher.example:8443/a` gives the punycode host in lower case. Use the `url` crate.
  - `normalize_image_url_rejects_other_schemes`: `ftp://`, `file://`, `javascript:`, and no host give `None`.
- [ ] **Step 2:** Run `cargo test -p kimun-core image_embed` and make sure the new tests fail.
- [ ] **Step 3:** Implement. The remote line parser is its own function, `whole_line_remote_embed(row, line)`. It finds the alt text between `![` and the `]` that starts `](`. It reads the destination as `<...>` or as a run with balanced parentheses and no space. An optional title in double quotes follows. The closing `)` ends the line. Use the `url` crate for the host and normalization. `all_image_embeds` runs the vault finder and the remote finder over the same zones and merges by row.
- [ ] **Step 4:** Run `cargo test -p kimun-core` and make sure everything passes.
- [ ] **Step 5:** Commit `feat(core): find remote image embeds`.

### Task 2: The image cache (core)

**Files:**
- Create: `core/src/system/image_cache.rs`. Declare it in `core/src/system/mod.rs` and export it from the crate where `system` items are exported.
- Test: `core/src/system/image_cache.rs` (`#[cfg(test)]`, with `tempfile`).

**Interfaces:**
- Produces: `pub struct ImageCache` with
  - `pub fn at(root: SystemPath) -> ImageCache`.
  - `pub fn in_app_dir() -> Result<ImageCache, SystemError>`. The folder is `image-cache` under `app_dir()`. The first save makes it.
  - `pub fn save(&self, url: &str, bytes: &[u8]) -> Result<PathBuf, SystemError>`: writes a temporary file in the cache folder, renames it to the final name, then evicts. It returns the final path.
  - `pub fn find(&self, url: &str) -> Option<PathBuf>`.
  - `pub fn remove(&self, url: &str) -> Result<(), SystemError>`: removes one copy. A missing copy is not an error.
  - `pub fn size(&self) -> u64` and `pub fn clear(&self) -> Result<(), SystemError>`.
  - `pub fn evict_to(&self, cap: u64, keep: &Path) -> Result<(), SystemError>`: removes the oldest copies by modification time until the total is at most `cap`. It never removes `keep`.
  - `pub const IMAGE_CACHE_CAP: u64 = 200 * 1024 * 1024`.
  - `pub fn image_extension(bytes: &[u8]) -> Option<&'static str>`: `png`, `jpg`, `gif`, or `webp` from the first bytes, and `None` for any other data. `save` uses it for the file name and fails for `None`. Task 4 uses it for the format check, so the rule exists once.
- The file name comes from a hash of `normalize_image_url(url)` (Task 1) in hex. The existing loader reads the format from the file extension, so the copy needs one. Name the copy with the extension that its first bytes show (`png`, `jpg`, `gif`, `webp`). Make `find` look for each. The builder can use another rule and says which.
- Consumes: `normalize_image_url` from Task 1.

- [ ] **Step 1: Write the failing tests.**
  - `save_then_find_returns_the_same_bytes`.
  - `two_spellings_of_one_image_share_one_copy`: the fragment and the host case differ.
  - `find_is_none_for_an_unsaved_address_and_for_a_bad_address`.
  - `a_save_leaves_no_temporary_file_behind`: list the folder after a save.
  - `an_interrupted_write_is_never_found`: a stray temporary file in the folder is never returned by `find`. The call `evict_to` removes stale temporary files.
  - `remove_deletes_one_copy_and_ignores_a_missing_one`.
  - `size_and_clear`: three copies, `size` is their sum, `clear` empties the folder and keeps the folder usable.
  - `evict_to_removes_the_oldest_and_never_the_kept_copy`: set the modification times with `filetime` or `File::set_modified`, cap at one copy, keep the newest.
  - `a_save_over_the_cap_evicts_the_oldest_and_keeps_the_new_copy`: use a small cap through `evict_to`, or a `with_cap` constructor for tests.
  - `the_cache_folder_is_under_the_app_dir_and_not_in_a_vault` (use `app_dir_under` with a temp home).
- [ ] **Step 2:** Run `cargo test -p kimun-core image_cache` and make sure the new tests fail.
- [ ] **Step 3:** Implement inside `system`, because the cache is host-scoped. Use the existing helpers there for the atomic replace and the directory work. Run `python3 .github/scripts/check-host-fs.py` and make sure it passes.
- [ ] **Step 4:** Run `cargo test -p kimun-core` and make sure everything passes.
- [ ] **Step 5:** Commit `feat(core): the image cache`.

### Task 3: The allowed hosts setting

**Files:**
- Modify: `tui/src/settings/mod.rs` (`AppSettings`), and the settings default and migration tests next to it.
- Test: `tui/src/settings` tests.

**Interfaces:**
- Produces: `AppSettings::remote_image_hosts: Vec<String>` with `#[serde(default)]`. A host is stored in lower case and in ASCII form. The list keeps its order and has no duplicates.
  - `pub fn host_allowed(&self, host: &str) -> bool`: compares as the global constraints say.
  - `pub fn allow_host(&mut self, host: &str) -> bool` and `pub fn forget_host(&mut self, host: &str) -> bool`. Each returns true after it changes the list. `allow_host` stores the normalized host. Both ignore a blank or invalid host.
- Consumes: `host_of` from Task 1 for the normalization of an address that the caller passes as a host with a port.

- [ ] **Step 1: Write the failing tests.**
  - `an_old_config_file_loads_with_no_allowed_hosts`.
  - `allowed_hosts_round_trip_through_the_file_as_plain_names`.
  - `host_allowed_ignores_case_and_port`.
  - `a_parent_domain_does_not_allow_its_subdomain`: `example.com` does not allow `cdn.example.com` and the reverse.
  - `allow_host_adds_once_and_forget_host_removes`.
  - `a_blank_or_invalid_host_is_ignored`.
- [ ] **Step 2:** Run `cargo test -p kimun-notes settings` (use the package name in `tui/Cargo.toml`) and make sure the new tests fail.
- [ ] **Step 3:** Implement. Follow the pattern of the other defaulted fields in the struct.
- [ ] **Step 4:** Run the settings tests and the full `cargo test -p kimun-notes`.
- [ ] **Step 5:** Commit `feat(settings): the allowed hosts for remote images`.

### Task 4: The fetcher and the remote store (GUI)

**Files:**
- Create: `gui/src/remote_image.rs`. Declare it in `gui/src/main.rs`.
- Modify: `gui/Cargo.toml` (add `ureq = "2"` with the same features as the terminal crate).
- Test: `gui/src/remote_image.rs` (`#[cfg(test)]`).

**Interfaces:**
- Produces:
  - `pub(crate) enum Hop { Body(Vec<u8>), Redirect(String), Failed(FetchFailure) }` and `pub(crate) trait Fetcher: Send + Sync { fn get(&self, url: &str) -> Hop; }`. The real fetcher holds one `ureq::Agent`, built once and reused for every fetch and every redirect hop, with `redirects(0)`. It applies the time limits and the 20 MB stop from the constraints. It sends no cookies, no `Referer`, and the generic `User-Agent`. Tests install a fake.
  - `pub(crate) enum FetchFailure { TimedOut, Offline, Status(u16), TooLarge, NotAnImage, Unsupported, TooManyRedirects, Other(String) }` with `fn note(&self) -> String` that returns the one-line reason. An example is "Load failed: timed out".
  - `pub(crate) enum RemoteState { Blocked { host: String }, RedirectBlocked { host: String }, Insecure, Loading, Saved(PathBuf), Failed(FetchFailure) }`.
  - `pub(crate) struct RemoteImages` (a GPUI `Global`) with:
    - `fn set_allowed_hosts(&mut self, hosts: &[String])`: the store keeps its own copy of the allowed list. The workspace calls it once the settings load (Task 6) and after each change of the list (Tasks 6 and 8).
    - `fn is_allowed(&self, host: &str) -> bool`: the host matching of the global constraints, over the store's copy.
    - `fn state(&self, url: &str) -> RemoteState`: pure, starts no work. A saved copy (the cache `find`) wins. Then the session failure, then loading, then insecure, then the allowed check against the store's copy.
    - `fn load(&mut self, url: &str, cx: &mut App, on_done: impl FnOnce(&mut App) + 'static)`: starts the fetch for the address at the reader's request. It runs on a background thread. At most 4 run at once, and a fifth waits in a queue. A second call for an address that is loading adds its `on_done` and starts nothing. At the end of the fetch, `on_done` runs on the UI thread.
    - `fn allow_redirect_once(&mut self, url: &str)`: the one-address permission for a redirect, kept for the session. Adding a host to the allowed list is not here. It goes through the settings writer (Task 6). This store only reads the allowed check that the caller passes.
    - `fn retry(&mut self, url: &str)` clears the session failure and the one-address permission. `fn reload(&mut self, url: &str, cx, on_done)` removes the saved copy and loads. `fn clear_copy(&mut self, url: &str)` removes the saved copy and the session state.
    - `fn auto_load(&mut self, urls: &[(String, String)], cx, on_done)`: for each visible address on an allowed host that is `Blocked`-but-allowed and has no session failure, start `load`. It starts nothing else.
  - `pub(crate) fn set_fetcher(cx: &mut App, fetcher: Arc<dyn Fetcher>)` for tests, and `pub(crate) fn fetch_count(cx: &App) -> usize` (a counter of `Fetcher::get` calls, test only).
- Consumes: `ImageCache` (Task 2), `host_of` and `normalize_image_url` (Task 1), the host matching rule of `AppSettings::host_allowed` (Task 3). Use one shared pure function for both, placed in core next to `host_of`, so the two cannot differ.
- The fetch loop, per address: call `get` for the first address. On `Body`, check the first bytes (PNG, JPEG, GIF, WebP magic). Then call `ImageCache::save`. The state is then `Saved(path)`.
- On `Redirect(location)`, resolve it against the current address and count the hop. The fourth hop fails with `TooManyRedirects`. The new address must use `https`. Its host must be allowed or must have the one-address permission. If not, the state is `RedirectBlocked { host }`.
- On `Failed`, the state is `Failed`.

- [ ] **Step 1: Write the failing tests** (a fake `Fetcher` with a script of hops and a call log, a temp cache, and the GPUI test context):
  - `a_blocked_host_starts_no_fetch_until_load_is_called` (`state` and `auto_load` of a non-allowed host leave `fetch_count == 0`).
  - `load_fetches_checks_the_bytes_saves_and_reports_saved`.
  - `a_saved_copy_wins_over_blocked_and_over_a_removed_host`.
  - `an_http_address_is_insecure_and_never_fetched`.
  - `a_body_that_is_not_an_image_fails_and_is_not_saved`, `an_svg_fails_as_unsupported_and_is_not_saved`, `a_body_over_20_mb_fails_as_too_large_and_is_not_saved` (the fake reports `TooLarge`, and the real fetcher test below checks the stop).
  - `a_failed_address_is_not_asked_again_by_auto_load` (an allowed host, one call count after three `auto_load` calls).
  - `retry_clears_the_failure_and_load_asks_again`.
  - `a_redirect_to_an_allowed_host_is_followed`, `a_redirect_to_a_host_that_is_not_allowed_stops_with_redirect_blocked`, `load_on_a_redirect_blocked_address_follows_it_once_for_the_session`, `retry_does_not_keep_the_one_address_permission`, `the_fourth_redirect_fails`, `a_redirect_to_http_fails`.
  - `two_loads_of_one_address_make_one_fetch_and_call_both_on_done`.
  - `at_most_four_fetches_run_at_once_and_the_rest_wait` (a fake that blocks until released).
  - `reload_removes_the_copy_and_fetches_again`, `clear_copy_returns_the_address_to_blocked`.
  - `the_real_fetcher_reuses_one_agent_for_every_fetch` (a local server counts the connections or the agent builds, and a second fetch builds no new agent).
  - `no_other_module_builds_a_client` (a test that reads the GUI sources and finds `ureq::` only in `remote_image.rs`).
  - `the_real_fetcher_stops_a_body_over_the_limit_and_sends_no_cookie_or_referer` (a local `std::net::TcpListener` server in the test, bound to `127.0.0.1`, no outside network).
- [ ] **Step 2:** Run `cargo test -p kimun-gui remote_image` and make sure the new tests fail.
- [ ] **Step 3:** Implement. A finished fetch never starts another request. The state map and the queue live in the global. `state` reads only.
- [ ] **Step 4:** Run `cargo test -p kimun-gui remote_image` and the full `cargo test -p kimun-gui`.
- [ ] **Step 5:** Commit `feat(gui): the remote image store and fetcher`.

### Task 5: Remote embeds in the shared image core

**Files:**
- Create: `gui/src/remote_placeholder.rs`, and declare it in `gui/src/main.rs`.
- Modify: `gui/src/image_core.rs`. Reuse `image_note` and `image_placeholder`. If the work needs a helper or a role, add it to `gui/src/inline_image.rs` or `gui/src/theme.rs`.
- Test: `gui/src/image_core.rs` (`#[cfg(test)]`).

**Interfaces:**
- Produces:
  - `Embed` gains `remote: Option<RemoteRef>` where `pub(crate) struct RemoteRef { pub url: String, pub host: String, pub secure: bool, pub title: Option<String> }`. A vault embed has `remote: None`. `Embed::tip` for a remote embed returns the alt text, or the title, or the host and file name.
  - `embeds_of` uses `all_image_embeds` and builds both kinds, in row order, with the same limit.
  - `ImageLook` gains `Remote(RemoteLook)` with `pub(crate) enum RemoteLook { Placeholder { host: String, actions: Actions }, Insecure, RedirectBlocked { host: String, actions: Actions }, Loading { host: String }, Failed { note: String, retry: bool } }` and `pub(crate) struct Actions { pub load: bool, pub always: bool }`. For a `Saved` address, `look_of` returns the usual `Ready`, `Pending`, or `Note`, because the embed's `file` is the saved path.
  - `pub(crate) fn remote_rows() -> usize` returns 2: the rows of any non-image remote look.
  - The one shared placeholder piece, in a new file `gui/src/remote_placeholder.rs`: `pub(crate) fn paint_remote_look(window: &mut Window, rect: Bounds<Pixels>, clip: Bounds<Pixels>, look: &RemoteLook, colors: PlaceholderColors) -> Vec<(Bounds<Pixels>, RemoteAction)>` and `pub(crate) enum RemoteAction { Load, AlwaysLoad, Retry }`. It paints the host or the note in muted text and the buttons that the look offers. It returns the bounds of each button. `pub(crate) fn action_at(hits: &[(Bounds<Pixels>, RemoteAction)], point: Point<Pixels>) -> Option<RemoteAction>` finds the button under a point. For a placeholder that spans several rows, the caller paints it once over the rows and clips each row.
- `look_of`, `natural_of` take the extra inputs they need, for example `&RemoteImages` and the allowed check, through the `ImageStore` call style that exists today. Keep the vault paths of both functions unchanged in result.
- Consumes: `RemoteImages::state` (Task 4), `RemoteImageEmbed` and `FoundEmbed` (Task 1).

- [ ] **Step 1: Write the failing tests.**
  - `embeds_of_returns_vault_and_remote_embeds_in_row_order_and_limits_both`.
  - `a_remote_embed_on_an_unallowed_host_looks_like_a_placeholder_with_both_actions`.
  - `a_remote_embed_on_an_allowed_host_has_no_always_action` (it loads on its own).
  - `an_http_embed_looks_insecure_with_no_actions`.
  - `a_redirect_blocked_embed_names_the_new_host_and_offers_both_actions`.
  - `a_failed_remote_embed_shows_the_note_and_a_retry_action`.
  - `a_saved_remote_embed_resolves_to_the_cache_file_and_looks_like_a_vault_image` (a `Sized` header gives `Pending`, a decoded one `Ready`).
  - `natural_of_is_none_for_every_non_saved_remote_state_and_the_size_for_a_saved_one`.
  - `the_remote_tooltip_prefers_alt_then_title_then_host_and_file`.
  - `paint_remote_look_returns_one_hit_per_offered_button_and_none_for_insecure`.
  - `action_at_finds_the_button_under_a_point_and_none_outside`.
  - `vault_embeds_look_the_same_as_before` (the existing tests pass unchanged).
- [ ] **Step 2:** Run `cargo test -p kimun-gui image_core` and make sure the new tests fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test -p kimun-gui` and make sure everything passes.
- [ ] **Step 5:** Commit `feat(gui): remote embeds in the image core`.

### Task 6: The editor draws the placeholder and loaded remote images

**Files:**
- Modify: `gui/src/editor_view/images.rs` and `gui/src/editor_element.rs`.
- Modify: `gui/src/editor_view.rs` where the mouse path lives, and the editor's menu code for the image entry menu.
- Modify: `gui/src/workspace/follow.rs`, and the settings writer in `gui/src/workspace/reopen.rs` (`write_settings`).
- Test: `gui/src/workspace/inline_image_tests.rs` or a new `gui/src/workspace/remote_image_tests.rs`.

**Interfaces:**
- Produces:
  - The editor reserves `remote_rows()` lines for a remote embed that is not saved, and the rows of its height once it is saved.
  - A placeholder paints the host in muted text and the two actions as text buttons, with the `image_note` and `image_placeholder` roles. "Load" calls `RemoteImages::load`. "Always load from <host>" first adds the host (through `write_settings` and `allow_host`), then loads. On a `RedirectBlocked` placeholder, "Load" calls `allow_redirect_once` and then loads. A `Failed` look shows the note and "Retry".
  - The editor paints a remote look only through `paint_remote_look` and finds a press with `action_at`.
  - A press on a button does not move the caret and does not start a selection.
  - The cursor-row reveal of vault images applies to remote embeds: the raw line shows with the placeholder or image below it.
  - A right-click on a loaded remote image opens a menu with four items: "Open in browser", "Copy image address", "Reload", "Clear image cache". "Open in browser" uses the handler of `follow.rs`. Double-click and FollowLink on the line do the same. The vault entry menu does not appear. A right-click on a placeholder opens no menu.
  - When a fetch ends, the view redraws and fits its images again, once. The allowed-host auto load calls `RemoteImages::auto_load` for the embeds on screen only.
  - The tooltip uses `Embed::tip`.
- Consumes: `ImageLook::Remote`, `Actions`, `remote_rows` (Task 5), `RemoteImages` (Task 4), `AppSettings::allow_host` (Task 3).

- [ ] **Step 1: Write the failing tests** (the fake `Fetcher`, a headless editor, a temp cache):
  - `a_note_with_a_remote_embed_on_an_unallowed_host_starts_no_fetch` (open, scroll, move the caret, redraw: `fetch_count == 0`).
  - `a_placeholder_reserves_two_lines_and_the_text_below_does_not_move_until_the_load`.
  - `load_fetches_then_the_image_takes_the_rows_of_its_height_and_the_text_shifts_once` (assert the row counts before and after, and no change on later frames).
  - `always_load_adds_the_host_then_loads_and_a_second_embed_of_that_host_loads_on_its_own`.
  - `an_allowed_host_loads_on_screen_embeds_only` (an embed far below the view starts no fetch).
  - `a_dead_address_on_an_allowed_host_is_fetched_once_across_redraws`.
  - `a_press_on_a_placeholder_button_does_not_move_the_caret`.
  - `the_cursor_row_shows_the_raw_remote_line_with_the_placeholder_below`.
  - `a_failed_load_shows_the_note_and_retry_asks_again`.
  - `the_redirect_blocked_placeholder_names_the_host_and_load_follows_it_once`.
  - `an_http_embed_shows_the_insecure_note_and_no_actions`.
  - `the_menu_of_a_loaded_remote_image_has_the_four_items_and_not_the_vault_menu`.
  - `open_in_browser_double_click_and_followlink_use_the_handler_with_the_address` (a fake handler records the address).
  - `clear_image_cache_returns_the_line_to_the_placeholder_and_reload_fetches_again`.
  - `copy_image_address_puts_the_address_on_the_clipboard`.
  - `vault_images_are_unchanged` (the existing editor image tests pass).
- [ ] **Step 2:** Run the new tests and make sure they fail.
- [ ] **Step 3:** Implement. Hit-test the buttons with bounds that the paint step records, as the existing image hit-test does.
- [ ] **Step 4:** Run the focused tests and the full `cargo test -p kimun-gui`.
- [ ] **Step 5:** Commit `feat(gui): remote images in the editor`.

### Task 7: The read-only views

**Files:**
- Modify: `gui/src/workspace/search.rs` (the preview model and the Source reader), `gui/src/workspace/facet/chunks.rs`, `gui/src/workspace/facet/members.rs`, `gui/src/workspace/facet.rs`, `gui/src/editor_view/images.rs` (read-only pane use).
- Test: `gui/src/workspace/facet_image_tests.rs`, and the preview tests next to `search.rs`.

**Interfaces:**
- Produces:
  - A facet chunk and the preview draw a remote embed with the placeholder, the two actions, and the same states as the editor (Task 6). A saved or loaded image shows as a vault image does, with the tooltip only.
  - The facet chunk and the preview paint a remote look only through `paint_remote_look` and find a press with `action_at`. They do not paint or hit-test a placeholder of their own.
  - A click on a placeholder button in a preview calls the same actions as the editor. A click anywhere else in a preview keeps its meaning. The button press never selects a result.
  - In a preview, a placeholder takes `remote_rows()` image rows. A loaded image takes the rows of its height, from the header of the saved file.
  - At the end of a fetch, the rows are made again. The preview keeps its top line (note line and byte offset), its first-match anchor, and its section anchor.
  - The match rule is unchanged: an embed line that holds a match shows its raw line first.
  - Allowed hosts load on their own for the embeds that a surface shows on screen only.
- Consumes: Tasks 3, 4, 5, and 6.

- [ ] **Step 1: Write the failing tests:**
  - `a_facet_chunk_with_a_remote_embed_on_an_unallowed_host_starts_no_fetch`.
  - `a_facet_chunk_draws_the_placeholder_and_load_swaps_in_the_image` (the chunk grows once).
  - `the_preview_draws_a_placeholder_in_two_rows_for_a_remote_embed`.
  - `a_press_on_a_preview_placeholder_button_loads_and_does_not_select_the_result`, and `a_press_elsewhere_in_the_preview_still_selects`.
  - `after_a_load_the_preview_keeps_its_top_line_and_its_first_match_in_view`.
  - `the_source_reader_draws_the_placeholder_and_keeps_the_section_rule`.
  - `a_loaded_remote_image_in_a_read_only_view_has_the_tooltip_and_no_menu`.
  - `a_preview_of_a_note_with_a_saved_copy_draws_the_image_with_no_fetch` (rows right before the first frame).
  - `the_preview_does_not_fetch_for_an_embed_past_the_first_100_or_off_screen`.
  - `a_dead_address_on_an_allowed_host_is_fetched_once_in_the_preview_and_the_facet`.
  - `the_editor_and_the_read_only_views_use_the_one_placeholder_piece` (a test that reads the GUI sources and finds no placeholder paint outside `remote_placeholder.rs`).
  - `vault_images_in_the_read_only_views_are_unchanged`.
- [ ] **Step 2:** Run the new tests and make sure they fail.
- [ ] **Step 3:** Implement. Reuse the editor's action calls. Keep the row model: the placeholder is rows of the uniform height.
- [ ] **Step 4:** Run the focused tests and the full `cargo test -p kimun-gui`.
- [ ] **Step 5:** Commit `feat(gui): remote images in the read-only views`.

### Task 8: The Preferences section

**Files:**
- Modify: `gui/src/workspace/preferences.rs`. If the sections live in the `workspace/preferences/` folder, modify that folder.
- Modify: the settings seam that lets the open views read the allowed list at once.
- Test: the Preferences tests next to it.

**Interfaces:**
- Produces: a "Remote images" section with one row per allowed host. Each row has a "Remove" button. A "Clear cached images" button has the cache size beside it.
  - "Remove" calls `forget_host` through `write_settings`. It keeps the saved copies.
  - "Clear cached images" calls `ImageCache::clear` off the UI thread. The size then reads 0, and every open view shows placeholders again for the cleared addresses.
  - An empty list shows one muted line, "No hosts allowed". A change shows at once in the open views.
- Consumes: Task 2, Task 3, Task 4 (`clear_copy` for the session state).

- [ ] **Step 1: Write the failing tests:**
  - `the_section_lists_the_allowed_hosts_and_the_cache_size`.
  - `remove_forgets_the_host_and_keeps_the_saved_copies`.
  - `a_removed_host_loads_no_more_on_its_own_in_an_open_view`.
  - `clear_cached_images_empties_the_cache_and_updates_the_size_and_the_open_views`.
  - `an_empty_list_shows_the_no_hosts_line`.
- [ ] **Step 2:** Run the new tests and make sure they fail.
- [ ] **Step 3:** Implement, in the style of the other Preferences rows.
- [ ] **Step 4:** Run the focused tests and the full `cargo test -p kimun-gui`.
- [ ] **Step 5:** Commit `feat(gui): remote images in Preferences`.

### Task 9: Docs, glossary, gates, manual check

- [ ] **Step 1:** In `docs/content/using-kimun/desktop-app.md`, add a section on remote images: the placeholder and its two actions, the allowed hosts, the saved copies, `http` and SVG, the editor menu, and the Preferences section. Write plainly: short sentences, no contractions, no em-dashes, no semicolons.
- [ ] **Step 2:** In `CONTEXT.md`, edit the entry "Inline image": the sentence "A remote URL stays a styled line." becomes false. Point to "Remote image". Keep the glossary style. Check the three new entries against what was built.
- [ ] **Step 3:** Edit `design/adr/0063-remote-images-load-only-on-request.md`. In decision 3, add that "Load" on a redirect-blocked placeholder lets that one address follow the redirect for the session. If the code differs from the ADR, change the ADR text for the address key and the eviction rule.
- [ ] **Step 4:** Extend `plans/make-imgvault.py` with a note `remote-real.md`. It holds seven remote embeds. The first is a plain address on `http://127.0.0.1:8765`. The second redirects to a second host name. The third is an `http://` address. The fourth is a dead address. The fifth has a query string. The sixth has no extension. The seventh is an SVG.
- [ ] **Step 4b:** Write `plans/serve-imgs.py`, a small server for those addresses. It serves `pic.png`, a redirect, a 404, a slow answer, and a 25 MB body.
- [ ] **Step 5:** Commit `design/specs/remote-images.md` with the docs. Do not commit `design/specs/inline-images-readonly-views.md`.
- [ ] **Step 6:** Run the full CI gate set after a cold lint run (`find core server tui gui -name '*.rs' -exec touch {} +`): `cargo fmt --all -- --check`, the ropetext boundary grep (must print nothing), `python3 .github/scripts/check-host-fs.py`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --profile bench --workspace --all-targets`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`, `cargo test --workspace`. Re-run the fmt check last.
- [ ] **Step 7:** Add a section "Remote images" to `design/plans/2026-11-23-gui-inline-images-manual-check.md`: the placeholder in the editor, the facet view, the preview, and the Source reader. "Load", "Always load from", the allowed list in Preferences, the cache size, "Clear cached images". The redirect case, the `http` case, the dead address, the slow one, the big one, the SVG. The four menu items. Offline: stop the server and make sure that a saved image still shows. Add the known limits.
- [ ] **Step 8:** Commit `docs: remote images`.

## Self-Review

I ran these checks against the spec:

- **Spec coverage:** Task 1 covers the finder forms. Task 2 covers the cache, its key, and eviction. Task 3 covers the allowed list and host matching. Task 4 covers the fetch rules, limits, redirects, states, and the one-address permission. Task 5 covers the look and the actions. Task 6 covers the editor, the menu, and the follow. Task 7 covers the read-only views. Task 8 covers Preferences. Task 9 covers docs, glossary, and the ADR line.
- **Types:** Task 1 defines `RemoteImageEmbed`, `FoundEmbed`, `normalize_image_url`, and `host_of`. Task 2 defines `ImageCache`. Task 3 defines `host_allowed`, `allow_host`, and `forget_host`. Task 4 defines `Fetcher`, `Hop`, `FetchFailure`, `RemoteState`, and `RemoteImages`. Task 5 defines `RemoteRef`, `RemoteLook`, `Actions`, and `remote_rows`. Later tasks use each one as defined.
- **Left to the builder:** the cache file naming rule and the button geometry. Also the way the store reaches each surface, and the way a settings change reaches the open views.
