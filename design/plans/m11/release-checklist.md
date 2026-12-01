# Desktop app — release verification checklist (M11g)

Everything here needs a real window: the headless tests cannot see it. Run it per platform before a desktop release, tick what
passes, and turn each finding into a fix slice. Nothing in this list is new work: it gathers what the M8–M11 reports left "not tried
in a real window".

**Set up once per platform**
- Build the app: `cargo build --release -p kimun-gui` (Linux needs the dev libraries listed in `docs/content/using-kimun/desktop-app.md`).
- A scratch home so your real notes and config stay out of it:
  `export HOME=$(mktemp -d)` (Linux/macOS) or a fresh `%USERPROFILE%` (Windows), and a folder of ~20 notes with links, `#tags`,
  one with a long line, one long enough to scroll, and a git repository around them (`git init`, a few untracked files).
- Run it twice per theme: one dark (Gruvbox Dark), one light (Gruvbox Light).
- Platforms: Linux Wayland, Linux X11, Windows, macOS. Mark a column `n/a` where the platform is not available to you.

**Rehearsal first.** `bash .github/scripts/rehearse-release.sh` builds both apps in release mode, packages them with the release scripts, verifies, installs both from the archives into a scratch home and starts them (`.github/RELEASING.md` has the whole release procedure, including the GitHub dry run and the first pre-release).

**Automated first.** `.github/scripts/gui-smoke.sh target/release/kimun-gui` starts the app on an empty home and on a configured
workspace and fails if it exits or panics within a few seconds. Its pass is the floor, not a verification of anything below.
(It needs a display; with none it uses `xvfb-run`.)

Legend per row: **W** Wayland · **X** X11 · **Win** · **Mac**.

## 1. First run → onboarding → workspace

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 1.1 | Start `kimun-gui` on the empty home | Welcome: logo, "Kimün", the two dots over the ü bounce, then rest | | | | |
| 1.2 | Watch the dots for ~10 s | spring ≈ 0.6 s then a still ≈ 1.8 s; smooth, no stutter at the ends; the rest of the window does not flicker | | | | |
| 1.3 | Check CPU during the rest (task manager / `top`) | idle between springs (no steady frame loop) | | | | |
| 1.4 | Next → pick the notes folder → pick a theme → finish | each step shows; Esc/Back work; the chosen theme applies live | | | | |
| 1.5 | Finish | the editor opens on a note (or empty state), FILES lists the folder, footer shows indexing then idle | | | | |
| 1.6 | Quit and start again | starts on the same workspace and note, same layout | | | | |
| 1.7 | `reduce_motion = true` in `[gui]`, restart | the dots stay still; nothing else animates | | | | |

## 2. Title bar and window (client decorations)

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 2.1 | Drag the title bar | the window moves | | | | |
| 2.2 | Double-click the title bar | maximises / restores | | | | |
| 2.3 | Minimise, maximise, close buttons | work; close with unsaved edits asks first | | | | |
| 2.4 | Drag each edge and corner | resizes; the cursor shows the resize shape; the minimum size holds | | | | |
| 2.10 | Look for the workspace name (a chip with a chevron after the logo); click it | the switcher opens; switch workspace and the chip follows. With `"system"` decorations and in fullscreen the chip is at the left of the footer instead, never in both. Also: pressing the chip must not start dragging the window, on Windows included | | | | |
| 2.11 | Windows: start `kimun-gui.exe` from Explorer and from the Start-menu shortcut (if any) | the window opens with **no console window** beside it (the release build is `windows_subsystem = "windows"`; the release verifier also checks the PE header says GUI) | n/a | n/a | | n/a |
| 2.5 | Right-click the title bar (or its menu) | the window menu shows where the platform has one | | | | |
| 2.6 | Tile / snap the window (Win+arrows, compositor tiling, macOS full screen) | content reflows, no clipped rail, no drawing outside the frame | | | | |
| 2.7 | `window_decorations = "system"`, restart | the OS title bar and frame; the app has no second bar | | | | |
| 2.8 | macOS only | native traffic lights stay whatever the setting says | n/a | n/a | n/a | |
| 2.9 | Move between a normal and a HiDPI monitor | text and edges re-render crisp; sizes keep their proportions | | | | |

## 3. Fonts and the editor surface

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 3.1 | UI text (rail, footer, dialogs) | Inter, not a fallback; weights differ between normal and semibold | | | | |
| 3.2 | A note with **bold**, *italic*, ~~strike~~, `code`, a heading, a list, a quote, a rule | each reads right; bold is a real bold (or an even synthetic one), no blur | | | | |
| 3.3 | A line with wide characters (CJK, emoji, flags) | cells line up; the caret sits right over and after them | | | | |
| 3.4 | Type, select with the mouse, drag past the edge, double-click a link | caret, selection and follow behave; no one-cell offsets | | | | |
| 3.5 | Change the OS display scale (100%, 125%, 150%, 200%) with the app open and on restart | grid, caret, footer and popups all follow; nothing overlaps or blurs. (The app has no font-size control of its own yet, so the OS scale is how "zoomed" is tried.) | | | | |
| 3.6 | IME: compose a word (Japanese or Chinese, or a dead-key accent) | the preedit shows at the caret, commits cleanly, never reaches the buffer before | | | | |
| 3.7 | Vim backend: `i`, type, Esc, `:` | the mode line shows; `:` opens the palette | | | | |

## 4. Layout: slots, drop zones, zoom

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 4.1 | Drag a view (FIND) by its slot header over each side of the editor | the drop zone highlights where it will land, in dark and light | | | | |
| 4.2 | Aim at the 24 px edge strips of the window | a thin strip is easy enough to hit; it highlights; dropping makes a new slot there | | | | |
| 4.3 | Drag and leave the window, release outside | nothing moves, no stuck highlight, the next drag works | | | | |
| 4.4 | Drop where there is no room | the flash "No room for <view> here" shows and the layout is unchanged | | | | |
| 4.5 | Drag a divider | slots resize live; weights persist after a restart | | | | |
| 4.6 | `Ctrl+Shift+M` | the focused view fills the window; the same chord restores; the footer says "Zoomed" | | | | |
| 4.7 | Apply a preset from a `layouts.toml`, then "Reset to preset" | layout follows; a broken file gives one error toast and keeps the layout | | | | |

## 5. Autocomplete (M11b, M11c)

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 5.1 | In a note type `[[` then a few letters | popup below the caret, whole cells, readable in dark and light | | | | |
| 5.2 | Trigger it at the end of a long line, at the last visible row, near the right edge | it flips above / slides left and stays inside the window | | | | |
| 5.3 | Repeat 5.1 at 125% / 200% display scale and on a HiDPI monitor | popup stays cell-aligned under the caret; rows are not clipped | | | | |
| 5.4 | Up/Down/Tab/Enter/Esc; click a row; hover rows | as documented; a click on a row never moves the caret first | | | | |
| 5.5 | `#` in a note; in a code block, in frontmatter, in vim Normal | tags in text; nothing in the others | | | | |
| 5.6 | IME while the popup is open | composing does not open it; committing text can | | | | |
| 5.7 | FIND / `Ctrl+K` / finder: `#`, `<`, `?` | popup under the field, as wide as it; Tab accepts; `?name` names FIND | | | | |
| 5.8 | Click a suggestion in a field | it is taken, and the field keeps the keyboard (not blurred first) | | | | |
| 5.9 | Esc with the popup open in FIND and in `Ctrl+K` | closes the popup only; a second Esc closes FIND / the browser | | | | |
| 5.10 | Switch notes while the popup is open | it closes | | | | |

## 6. Footer, toasts, git

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 6.1 | Open a note in the git workspace | footer shows `git ●N` and the count matches `git status --short` | | | | |
| 6.2 | Save an edit; commit everything outside the app | footer follows after the next save or `g s` | | | | |
| 6.3 | Leader `g s` | toast with the branch, ahead/behind, and counts by kind | | | | |
| 6.4 | Narrow the window | footer segments give up room in the intended order; none overlaps; the path ellipsises | | | | |
| 6.5 | A workspace that is not a repository | no git segment; `g s` says "Not a git repository" | | | | |

## 7. Updates (fake provider, no network)

Build with the fake: `cargo run -p kimun-gui --features fake-update` with `KIMUN_GUI_FAKE_UPDATE` set to `9.9.9`
(installable), `9.9.9:fail`, `9.9.9:managed`, `9.9.9:download`, `offline` or `current`.

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 7.1 | Start with `9.9.9` | one toast "Kimün 9.9.9 is available" with `View`; the window works at once | | | | |
| 7.2 | `View` → `Install update` | progress, then "Updated to 9.9.9. Restart Kimün to use it." | | | | |
| 7.3 | `9.9.9:fail` → install | the error inline and `Retry` | | | | |
| 7.4 | `9.9.9:managed`, `9.9.9:download` | the package manager's / releases page's words instead of Install | | | | |
| 7.5 | `offline`, `current`; leader `v u` | an error toast / "up to date" toast | | | | |
| 7.8 | A real in-place update (needs two stable releases; see `.github/RELEASING.md`): install release N with the installer, publish N+1, start the app | toast "Kimün N+1 is available"; `View`, `Install update` downloads `kimun-gui-<N+1>-<platform>`, "Updated to N+1. Restart Kimün to use it."; after a restart the app is N+1 and the launcher/icon still work | | | | n/a |
| 7.7 | Dry-run assets (`release-assets` artifact of the manual `build.yml` run): put `kimun-gui-<v>-<platform>` where the app runs from, and run it with a fake release naming that version | `Install update` on a non-fake build is not testable before a real release; check the asset's name and checksum line match what `update::platform` builds (the verify step does) | | | | |
| 7.6 | Real server reporting a newer release of itself (if you can) | one toast, not repeated | | | | |

## 8. Identity (packaging)

| # | Step | Expect | W | X | Win | Mac |
|---|---|---|---|---|---|---|
| 8.1 | Install `assets/packaging/linux/kimun.desktop` and the hicolor icons (`~/.local/share/applications`, `~/.local/share/icons`), launch from the menu | name "Kimün", the logo at every size, one taskbar entry (no duplicate "kimun-gui") | | | n/a | n/a |
| 8.2 | Windows: build with Visual Studio build tools, look at `kimun-gui.exe` in Explorer, the taskbar and Alt-Tab | the logo icon and file properties ("Kimün") | n/a | n/a | | n/a |
| 8.3 | macOS: download `kimun-gui-<v>-macos-<arch>.dmg` (from the dry-run artifact, through a browser, on a Mac that did not build it), drag `Kimun.app` to Applications, start it | no "unidentified developer" / "damaged" warning; `spctl --assess --type execute -v` says accepted, source Notarized Developer ID; `codesign --verify --deep --strict` clean; the Dock and Finder show the icon; the app opens a workspace. (Steps in `assets/packaging/macos/SIGNING.md`.) | n/a | n/a | n/a | |
| 8.5 | Installer against the dry-run assets: unzip the `release-assets` artifact, then `KIMUN_VERSION=0.0.0-dryrun KIMUN_DOWNLOAD_BASE=file://$PWD sh install.sh --gui` (Linux, macOS; use a scratch `HOME`) | binary in `~/.local/bin`, marker written; Linux: entry + icons under `~/.local/share`, the app appears in the menu with the logo and starts; macOS: the raw binary runs from a terminal | | | n/a | |
| 8.4 | Open `docs/content/using-kimun/desktop-app.md` rendered (`zola serve` in `docs/`) | reads right; links resolve; the tables render | | | | |

## Sign-off

Platform, date and who ran it; the failing rows as fix slices (one line each: row, what you saw, expected).

| Platform | Date | By | Failing rows |
|---|---|---|---|
| | | | |

## Smoke test in CI

`.github/workflows/gui-smoke.yml` runs the script on a Linux runner under `xvfb-run` with Mesa's software Vulkan, **manual
trigger only** for now. It is not part of the required checks: whether a GitHub runner can host GPUI's window with a software
renderer has not been proven (the machine this was written on has a real display and no Xvfb). Run it once from the Actions tab;
if it is green, move the job into `check.yml`'s lint job (Linux only). If it is red for a graphics reason, the checklist stays the
gate.
