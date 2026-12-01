# Wiki MCP tools and clip Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add `kimun wiki clip <url>`, the five `wiki_*` MCP tools, and the wiki state in `vault_info`. Also make protection refusals reach MCP agents as clear, recoverable messages.

**Architecture:** Core stays network-free and gains one function, `NoteVault::save_source`, that writes a clipped page into the sources folder. A new self-contained module `tui/src/clip/` in `kimun-notes` does the network fetch and the HTML-to-markdown step. The CLI command and the MCP tool both call one `clip_url` function. The MCP tools reuse the text formatters of the CLI.

**Tech Stack:** Rust, `ureq` 2 (already a dependency), `dom_smoothie` (article extraction) and `htmd` (HTML to markdown), `rmcp` tool macros, `tokio` tests.

**Spec:** `design/adr/0068-a-wiki-is-declared-in-the-vault-as-strict-toml-and-a-visible-schema-note.md` (decisions 12 and 14). The limits of ADR 0063 (https only, 20 MB cap, 15 second connect time, 60 second total time) apply to the fetch. The slice 1 plan is `design/plans/2026-11-27-wiki-core-cli.md` and its ledger in `.superpowers/sdd/2026-11-27-wiki-core-cli/progress.md` holds the carried-forward items.

## Global Constraints

- Core's public API takes and returns `VaultPath` for vault paths. Never write `.md` or `/` as a literal in logic. Build note paths with `VaultPath::note_path_from`.
- Core makes no network call (ADR 0019). The fetch lives only in `tui/src/clip/`.
- All filesystem calls in core live in `nfs` or `system`. `python3 .github/scripts/check-host-fs.py` must pass. The clip module makes no filesystem call.
- Paths are case-insensitive and lower case by default. The code must work on Windows, macOS, and Linux.
- The module `tui/src/clip/` must not name `crate::` outside its own subtree. It talks to the vault only through `kimun_core::`. Task 9 adds it to the CI boundary check.
- The request sends one generic header, `User-Agent: kimun-clip/<version>`. It sends no vault name, path, user name, or email.
- Only `https` loads, redirects included. A connection to a private, loopback, or link-local address is refused, redirects and DNS answers included.
- Test files start with `#![cfg(test)]` where the existing files do.
- Text that you write (messages, help, comments) uses plain English: short sentences, no em-dashes, no semicolons in prose.
- The user commits the work. The plan has no commit steps. After each task, run the targeted tests and the gates named in the task, and report what passed.

## Review Focus

1. A redirect to `http://`, a redirect to a private address, and a host name that resolves to a private address are all refused. The refusal names the reason, and no request reaches the private address. (Tasks 3 and 4)
2. A response can be endless or larger than 20 MB. The fetch stops at the cap or at the 60 second limit. It gives a clear error and uses bounded memory. (Task 4)
3. A page can have no title, a title with emoji or non-Latin letters, or a title of 500 characters. Each case gives a valid, unique note path and does not panic. Two clips of the same URL on the same day give two notes. (Task 2)
4. A clipped page whose markdown starts with `---` or `+++` does not break the frontmatter that `save_source` writes. `wiki stamp` and `wiki check` treat the saved source as stamped and unmodified. (Task 2)
5. Four MCP tools can hit a protection refusal: `rename_note`, `move_note`, `append_note`, and `journal`. The agent must get a recoverable tool error that gives the true reason. It must never get an internal error or "Note not found". (Task 1)

---

### Task 1: Protection errors reach MCP agents as clear messages

Slice 1 found two defects that only show through MCP. `rename_note` and `move_note` print "Note not found or destination already exists" for every user error, including a protection refusal. `append_note` and `journal` turn every core error into an internal protocol error.

**Files:**
- Modify: `tui/src/cli/commands/mcp/mod.rs` (the `rename_note`, `move_note`, `append_note`, and `journal` handlers, near lines 357, 648, 785, 817)
- Test: the `mod tests` block in the same file (it already has `make_handler()` and calls tool methods directly)

**Interfaces:**
- Consumes: `vault_err(e: VaultError) -> Result<CallToolResult, McpError>` (same file), `VaultError::user_message()`, `VaultConfig::with_protected_sources(true)`.
- Produces: no new public items.

- [ ] **Step 1: Write the failing tests.** Add a helper `make_protected_handler()` that builds the vault with `.with_protected_sources(true)`, runs `wiki_init`, and creates `/sources/a` with text. Tests, each asserting `is_success` is false and the text matches the core message from `error.rs` (it names `.kimun/wiki.toml`):
  - `append_note_on_a_protected_source_is_a_recoverable_error`
  - `rename_note_on_a_protected_source_names_the_protection_not_a_missing_note`: the text must not contain "not found".
  - `move_note_on_a_protected_source_names_the_protection`
  - `rename_of_a_page_that_a_source_links_to_names_the_link_reason` (uses the `SourceProtectedByLink` text)
  - `journal_with_a_malformed_declaration_is_a_recoverable_error`: an unknown key in `wiki.toml`, the text names the file.
  - `rename_note_still_says_not_found_for_a_missing_note`: keeps the old message where it is true.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib mcp` and make sure the new tests fail.
- [ ] **Step 3: Implement.** In the four handlers, send a protection or declaration error through `vault_err`. Keep the old "not found or destination already exists" text for the two cases where it is true. Decide them by the `VaultError` variants for a missing note and an existing destination, not by `is_user_error()` alone. `append_note` and `journal` use `vault_err` for every core error.
- [ ] **Step 4: Run** the new tests, then `cargo test -p kimun-notes --lib`, `cargo test -p kimun-notes --test mcp_smoke`, and `cargo clippy --workspace --all-targets -- -D warnings`.

---

### Task 2: Core `save_source` and the slug helper

**Files:**
- Modify: `core/src/wiki.rs` (types and the pure `source_slug`), `core/src/vault_wiki.rs` (`save_source`), `core/src/lib.rs` (re-exports)
- Test: `core/src/tests/wiki_save_source.rs`, registered in `core/src/tests/mod.rs`

**Interfaces:**
- Consumes: `NoteVault::wiki_declaration`, `body_hash`, `NoteVault::create_note_avoiding_conflicts`, the property writer `properties::NoteProperties::set`.
- Produces:
  - `pub struct SaveSourceRequest { pub url: String, pub title: Option<String>, pub content_type: String, pub markdown: String }`
  - `pub fn source_slug(title: &str, fallback: &str) -> String` in `wiki.rs`. It lower-cases the title and keeps letters and digits of any script. It turns every other run of characters into one `-` and trims `-` at both ends. It cuts the result at 60 characters, on a character boundary. If the result is empty, it returns `fallback`, cleaned the same way. If that is empty too, it returns `source`. The result always passes `VaultPath::is_valid` as a note name.
  - `NoteVault::save_source(&self, request: &SaveSourceRequest) -> Result<VaultPath, VaultError>` and `pub(crate) async fn save_source_on(&self, date: NaiveDate, request: &SaveSourceRequest) -> Result<VaultPath, VaultError>`. `save_source` passes the local day (`chrono::Local::now().date_naive()`), as `wiki_stamp` does. Without a declaration it returns `WikiNotDeclared`.
- Behavior: the note path is the sources folder plus `YYYY-MM-DD-<slug>` as a note name, made unique with `create_note_avoiding_conflicts`. The frontmatter holds `source_url` (text), `ingested_at` (date), `content_type` (text), and `content_hash` (text, the `body_hash` of the final body). The body is the markdown. If the markdown does not start with an H1 line, the body starts with `# <title>` and a blank line. If the title is `None`, the host of the URL is the title. The write is an exclusive create, so protection allows it. Build the frontmatter with the property writer, so the URL is quoted correctly.

- [ ] **Step 1: Write the failing tests** in `core/src/tests/wiki_save_source.rs`:
  - `save_source_writes_the_four_properties_and_the_body`: read them back with `get_property`.
  - `saved_source_is_stamped_and_unmodified`: after the save, `wiki_check` reports no `Unstamped` and no `SourceModified` for it, and `wiki_stamp` stamps nothing.
  - `markdown_starting_with_a_rule_line_keeps_a_valid_frontmatter`: bodies starting with `---` and with `+++`. The properties still read back, and the stamp and check results are the same as above.
  - `title_gets_an_h1_only_when_the_body_has_none`.
  - `two_saves_of_the_same_url_on_one_day_give_two_notes`.
  - `save_source_works_on_a_protected_vault`.
  - `save_source_without_a_declaration_is_wiki_not_declared`.
  - `save_source_on_uses_the_given_date_in_the_path_and_in_ingested_at`.
  - Unit tests for `source_slug`. Cases: an ASCII title, a title of emoji only (falls back), and non-Latin letters (kept). Also 500 characters (cut at 60), a title of only punctuation (falls back), and an empty fallback (gives `source`). Add a multi-byte character at the cut point (no panic).
- [ ] **Step 2: Run** `cargo test -p kimun_core wiki_save_source` and make sure the tests fail to compile or fail.
- [ ] **Step 3: Implement** the types, `source_slug`, `save_source_on`, and `save_source`.
- [ ] **Step 4: Run** the targeted tests, then `cargo test -p kimun_core`, clippy, and `python3 .github/scripts/check-host-fs.py`. Public doc comments must not link to private items.

---

### Task 3: The clip module, part 1: fetch policy and address filter

**Files:**
- Create: `tui/src/clip/mod.rs` (the policy, the error type, re-exports), `tui/src/clip/address.rs` (the filter)
- Modify: `tui/src/lib.rs` (declare `pub mod clip;` next to `update`), `tui/Cargo.toml` (no new crates in this task)
- Test: unit tests inside `address.rs` and `mod.rs`

**Interfaces:**
- Produces:
  - `pub struct FetchPolicy { pub allow_http: bool, pub allow_private: bool, pub max_bytes: usize, pub connect_timeout: Duration, pub total_timeout: Duration, pub max_redirects: u8 }`. `FetchPolicy::strict()` gives `false`, `false`, `20 * 1024 * 1024`, 15 seconds, 60 seconds, 5. `#[cfg(test)] pub(crate) fn for_tests() -> Self` allows `http` and private addresses and keeps the other fields.
  - `pub enum ClipError` with `Display` and `std::error::Error`, one plain-English sentence for each variant: `BadUrl(String)`, `NotHttps(String)`, `PrivateAddress(String)`, `TooLarge { limit: usize }`, `Timeout`, `TooManyRedirects`, `Status(u16)`, `UnsupportedType(String)`, `NoContent`, `Network(String)`.
  - `pub fn is_public_address(ip: &std::net::IpAddr) -> bool` in `address.rs`.

- [ ] **Step 1: Write the failing tests.** Tests for `is_public_address`:
  - False for `127.0.0.1`, `10.0.0.1`, `172.16.0.1`, `172.31.255.255`, `192.168.1.1`, `169.254.169.254`, and `100.64.0.1`.
  - False for `0.0.0.0`, `255.255.255.255`, `224.0.0.1`, `::1`, `::`, `fe80::1`, `fc00::1`, `fd12::1`, and `ff02::1`.
  - False for the mapped forms `::ffff:127.0.0.1` and `::ffff:10.0.0.1`.
  - True for `93.184.216.34`, `8.8.8.8`, `172.32.0.1`, and `2606:4700:4700::1111`.
  - Tests for `ClipError`: each message is non-empty and has no em-dash. The `PrivateAddress` message names the host.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib clip` and make sure the tests fail.
- [ ] **Step 3: Implement** the policy, the error type, and the filter. Use explicit range checks, not unstable `IpAddr` methods.
- [ ] **Step 4: Run** the targeted tests and clippy.

---

### Task 4: The clip module, part 2: the fetch

**Files:**
- Create: `tui/src/clip/fetch.rs`
- Modify: `tui/src/clip/mod.rs` (re-export `fetch` and `Fetched`)
- Test: unit tests in `fetch.rs`, using a local `std::net::TcpListener` server in the style of `health_server` in `tui/src/cli/commands/mcp/info.rs`

**Interfaces:**
- Consumes: `FetchPolicy`, `ClipError`, `is_public_address`.
- Produces: `pub struct Fetched { pub final_url: String, pub content_type: Option<String>, pub body: String }` and `pub fn fetch(url: &str, policy: &FetchPolicy) -> Result<Fetched, ClipError>`. It blocks, so callers run it with `tokio::task::spawn_blocking`.
- Behavior:
  - Parse the URL with the `url` crate. Reject a scheme other than `https` (`NotHttps`), unless `policy.allow_http`.
  - Build a `ureq::AgentBuilder` with `.redirects(0)` and the connect and total timeouts from the policy. Give it a custom `ureq::Resolver`. The resolver uses `ToSocketAddrs` and keeps only public addresses. When `allow_private` is set, it keeps all addresses. When no address remains, the error is `PrivateAddress(host)`. Follow redirects by hand, in a loop of at most `max_redirects`. Then the https rule and the resolver apply to every hop. A `Location` header resolves against the current URL.
  - Read the body with a `take(max_bytes + 1)` reader. More than `max_bytes` gives `TooLarge`. Decode as UTF-8 with lossy replacement (this is a stated limit: pages in other encodings can show wrong characters).
  - A status of 400 or more gives `Status(code)`. An empty body gives `NoContent`. A timeout gives `Timeout`.
  - Send `User-Agent: kimun-clip/<crate version>` and `Accept: text/html, text/markdown, text/plain;q=0.9`.

- [ ] **Step 1: Write the failing tests.** Use the test policy and a local server. A helper serves one canned response for each connection, and takes the status line, headers, and body as arguments. The tests:
  - `fetch_returns_body_content_type_and_final_url`.
  - `fetch_follows_a_redirect_to_the_same_server`.
  - `fetch_refuses_a_redirect_to_http_when_the_policy_is_strict`: serve a 302 to `http://example.com/`. Use a policy that allows private addresses but not `http`, so the local server is reachable and the redirect is not.
  - `fetch_refuses_a_redirect_to_a_private_address`: a policy that allows `http` but not private addresses cannot reach the local server at all. So test the redirect case by a policy that allows the first hop through an allow-list seam, or test the resolver directly: give the resolver `localhost` and `127.0.0.1` and assert `PrivateAddress`. State in the test which one you did.
  - `strict_policy_refuses_a_loopback_address`: `https://127.0.0.1:<port>/` and `https://localhost:<port>/` give `PrivateAddress` and make no connection (the listener's accept count stays 0).
  - `fetch_stops_at_the_byte_cap`: a server that sends 2 MB with a policy of `max_bytes: 1024` gives `TooLarge { limit: 1024 }`.
  - `fetch_stops_at_the_time_limit`: a server that sends headers and then stalls, with a total timeout of 1 second, gives `Timeout` in under 5 seconds.
  - `too_many_redirects_is_an_error`.
  - `status_404_is_an_error_with_the_code`.
  - `an_https_url_with_a_bad_host_is_bad_url_not_a_panic`: `https://`, `https:///x`, `not a url`, `ftp://x`.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib clip::fetch` and make sure the tests fail.
- [ ] **Step 3: Implement** `fetch` and the resolver.
- [ ] **Step 4: Run** the targeted tests and clippy. Run the timeout and cap tests three times to check that they are not flaky.

---

### Task 5: The clip module, part 3: extract and convert

**Files:**
- Create: `tui/src/clip/extract.rs`
- Modify: `tui/Cargo.toml` (add `dom_smoothie` and `htmd`), `tui/src/clip/mod.rs`
- Test: unit tests in `extract.rs`

**Interfaces:**
- Produces: `pub struct Article { pub title: Option<String>, pub markdown: String }` and `pub fn extract_markdown(body: &str, content_type: Option<&str>, url: &str) -> Result<Article, ClipError>`.
- Behavior: for `text/html`, or an absent type with a body that starts with `<`, use `dom_smoothie` to take the main article. Then use `htmd` to convert it to markdown. If `dom_smoothie` cannot find an article, convert the whole `<body>`. An article that has a title gives that title. For `text/markdown` and `text/plain`, the body is the markdown and the title is `None`. Any other type gives `UnsupportedType(type)`. A result with only whitespace gives `NoContent`.

- [ ] **Step 1: Check the new crates before you add them.** Run `cargo info dom_smoothie` and `cargo info htmd`. Both licenses must be compatible with the repository license (`LICENSE` is MIT). Record the versions, the licenses, and the number of new crates in `cargo tree -p kimun-notes` in your report. If a license is not compatible, stop and report. If `dom_smoothie` pulls in a heavy dependency set, say so, and use `htmd` alone on the `<body>` as the fallback in your report.
- [ ] **Step 2: Write the failing tests.** The cases are below.
  - A small HTML article has navigation, a footer, and an `h1`. The markdown has the article text and heading, and not the navigation text.
  - A page with no article structure falls back to the body, and a title is returned.
  - A `text/markdown` body and a `text/plain` body pass through unchanged.
  - The type `application/pdf` gives `UnsupportedType`. An empty body and a whitespace body give `NoContent`.
  - The content of `<script>` and `<style>` does not leak into the markdown.
  - A page with `[[x]]` text converts without a panic. HTML with replacement characters converts without a panic.
- [ ] **Step 3: Run** `cargo test -p kimun-notes --lib clip::extract` and make sure the tests fail.
- [ ] **Step 4: Implement** `extract_markdown`.
- [ ] **Step 5: Run** the targeted tests, clippy, and `cargo check --profile bench --workspace --all-targets`.

---

### Task 6: `clip_url` and the `kimun wiki clip` command

**Files:**
- Modify: `tui/src/clip/mod.rs` (`clip_url`), `tui/src/cli/commands/wiki.rs` (the `Clip` subcommand), `tui/src/cli/mod.rs` (the `wiki` arm of `run_cli`, for any change to the vault build)
- Test: unit tests in `tui/src/clip/mod.rs` with the test policy and the local server, and CLI tests in `tui/tests/wiki_commands_test.rs`

**Interfaces:**
- Consumes: `fetch`, `extract_markdown`, `NoteVault::save_source`, `SaveSourceRequest`.
- Produces:
  - `pub struct ClipOutcome { pub path: VaultPath, pub title: String }`.
  - `pub async fn clip_url(vault: &NoteVault, url: &str, policy: &FetchPolicy) -> Result<ClipOutcome, ClipFailure>` where `pub enum ClipFailure { Clip(ClipError), Vault(VaultError) }` with `Display`. It runs `fetch` in `spawn_blocking`, then `extract_markdown`, then `save_source`. The `content_type` it passes is the response type or `text/html`.
  - `WikiSubcommand::Clip { url: String }`, help text: "Save a web page as a source. Needs an https address."
- Behavior: the CLI prints `Saved <path>` and the title. A `ClipError` and a `WikiNotDeclared` give exit code 2 with the message through `UserError` or `VaultError::user_message`. The CLI always uses `FetchPolicy::strict()`.

- [ ] **Step 1: Write the failing tests:**
  - Module tests with `FetchPolicy::for_tests()` and the local server: `clip_url_saves_a_source_from_an_html_page` (check path, title, the properties, and that `wiki_check` is clean for it), `clip_url_saves_markdown_as_is`, `clip_url_on_a_vault_without_a_declaration_is_wiki_not_declared_and_fetches_nothing` (assert the server was not contacted: check the declaration first, before the fetch), `clip_url_with_an_unsupported_type_saves_nothing` (no new note).
  - CLI tests that run the real binary: `wiki_clip_refuses_http` (exit 2, message mentions https), `wiki_clip_refuses_a_loopback_https_address` (exit 2, message names a private address), `wiki_clip_without_a_declaration_exits_two`. No CLI test fetches a real page.
- [ ] **Step 2: Run** the new tests and make sure they fail.
- [ ] **Step 3: Implement** `clip_url` (read the declaration first so that a vault with no wiki fails before any request) and the subcommand.
- [ ] **Step 4: Run** `cargo test -p kimun-notes --lib`, the CLI integration tests, `cargo test -p kimun_core`, and clippy. Then try `kimun wiki clip` by hand on a scratch workspace against `https://example.com`. If the network is not available, say so. Report the output and the exit code.

---

### Task 7: The five MCP tools

**Files:**
- Modify: `tui/src/cli/commands/wiki.rs` (make the four text formatters `pub(crate)`), `tui/src/cli/commands/mcp/mod.rs` (params, five tools, a `fetch_policy` field with a test-only setter), `tui/tests/mcp_smoke.rs` (the expected tool list)
- Test: the `mod tests` block in `mcp/mod.rs`

**Interfaces:**
- Consumes: the four `wiki_*` core methods, `clip_url`, the text formatters, `vault_err`.
- Produces: tools `wiki_init` (params `sources: Option<String>`, `wiki: Option<String>`), `wiki_check` (no params), `wiki_catalogue` (param `limit: Option<usize>`, default 200), `wiki_stamp` (no params), `wiki_clip` (param `url: String`). Param structs derive `Deserialize` and `schemars::JsonSchema` like the others. `KimunHandler` gets `fetch_policy: crate::clip::FetchPolicy` (strict by default) and `#[cfg(test)] fn with_fetch_policy(self, policy) -> Self`.
- Behavior: every tool returns the same text as the CLI, through the same formatter. Every core or clip error goes through `vault_err` or a plain tool error. A user error is never an internal error. A `wiki_check` run that finds problems is still a success result, because the tool ran. A skipped source in `wiki_stamp` shows in the text, and the result is a success. Tool descriptions are plain English. They name what the tool needs (a declared wiki) and say which tool to call first. The `wiki_clip` description says that it fetches a web page and saves it as a source, and that it needs an https address. Check `rmcp::model::ToolAnnotations`. If it has an open-world hint, set `annotations(open_world_hint = true)` on `wiki_clip`. `wiki_stamp` and `wiki_init` are not destructive.

- [ ] **Step 1: Write the failing tests** in `mcp/mod.rs`:
  - `wiki_tools_are_listed_with_descriptions_that_name_the_precondition`.
  - `wiki_init_creates_the_structure_and_a_second_call_keeps_it`.
  - `wiki_check_reports_problems_as_success_with_the_cli_text`: a page with a missing source gives a `problem` line, `is_success` is true.
  - `wiki_catalogue_respects_limit_and_prints_the_more_line`.
  - `wiki_stamp_stamps_and_reports_skipped_sources`.
  - `wiki_clip_saves_a_source_from_a_local_page_with_the_test_policy`.
  - `wiki_clip_refuses_http_with_a_recoverable_error`.
  - `wiki_catalogue_and_stamp_without_a_declaration_are_recoverable_errors_with_the_message`.
  - `wiki_tools_on_a_protected_vault_work`: init, stamp, and clip need the protection flag on and still succeed.
  - In `mcp_smoke.rs`, add the five names to `expected_tools` (read how the list is checked first).
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib mcp` and the smoke test, and make sure the new tests fail.
- [ ] **Step 3: Implement** the tools. Keep the formatters in `wiki.rs` and call them. Do not duplicate them.
- [ ] **Step 4: Run** the targeted tests, `cargo test -p kimun-notes --test mcp_smoke`, `cargo test -p kimun-notes --lib`, and clippy. Run `python3 .github/scripts/check-agent-guidance.py`. If it fails, read what it compares before you change anything.

---

### Task 8: The wiki state in `vault_info`

**Files:**
- Modify: `tui/src/cli/commands/mcp/info.rs` (`render`), and the `vault_info` tool description in `mod.rs`
- Test: the `mod tests` block in `info.rs`

**Interfaces:**
- Consumes: `NoteVault::wiki_declaration`.
- Produces: `render` adds lines after the semantic search lines:
  - With no declaration: `wiki: not declared`.
  - With a declaration: `wiki: declared`, then `wiki sources: <folder>`, `wiki pages: <folder>`, `wiki log: <note>`, `wiki schema: <note>`, `wiki required properties: <comma list>`.
  - With a broken declaration: `wiki: declaration error: <message>` on one line (replace line breaks with spaces). `render` must not fail because of it.
  - The tool description says that the reply also tells whether the vault is a wiki and names its schema note.

- [ ] **Step 1: Write the failing tests.** The cases are below.
  - No declaration gives the `wiki: not declared` line.
  - A declaration with defaults gives all five lines, with exact text.
  - A declaration with custom folders shows `./raw` as `/raw`.
  - A malformed declaration gives the error line, and the rest of the reply is intact.
  - The existing tests of `render` change only by the added line. Update those expectations in one place and say so in the report.
- [ ] **Step 2: Run** `cargo test -p kimun-notes --lib mcp::info` and make sure the new tests fail.
- [ ] **Step 3: Implement** the lines.
- [ ] **Step 4: Run** the targeted tests, the MCP tests, and clippy.

---

### Task 9: Gates and the CI boundary check

- [ ] **Step 1:** Extend the module boundary check so that `tui/src/clip` is covered. Edit the grep in `.github/workflows/check.yml` (the step that checks `tui/src/ropetext` and `tui/src/server_client`) to include `tui/src/clip` and to allow `crate::clip::`. Update the comment in `tui/src/lib.rs` that lists the self-contained modules.
- [ ] **Step 2:** Touch the sources so that clippy and rustdoc run cold: `rtk proxy find core server tui gui -name '*.rs' -exec touch {} +`.
- [ ] **Step 3:** Run the seven gates in this order and report each result:

```bash
cargo fmt --all -- --check
grep -rn --include='*.rs' -E '\bcrate::' tui/src/ropetext tui/src/server_client tui/src/clip | grep -vE '^[^:]+:[0-9]+: *//' | grep -vE '\bcrate::(ropetext|server_client|clip)::'
python3 .github/scripts/check-host-fs.py
cargo clippy --workspace --all-targets -- -D warnings
cargo check --profile bench --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo test --workspace
```

- [ ] **Step 4:** Run `python3 .github/scripts/check-agent-guidance.py`. If `cargo fmt` reflowed anything after an earlier gate, run `cargo fmt --all -- --check` last. If a GUI test fails, re-run `cargo test -p kimun-gui` once and report both results.
- [ ] **Step 5:** The user docs and the `kimun-wiki` skill are slice 3. Do not add them here. List in the report every command, tool, flag, and message that slice 3 must describe, including the `wiki clip` limits (https only, UTF-8 pages, 20 MB, private addresses refused, html, markdown, and plain text only).
