# 0064. An interactive shortcut edit takes the chord, and the loader never does

Date: 2026-11-24

## Status

Accepted

Amends ADR-0050 §6. The loader's collision rule stands for files. The edit path in
Preferences is new.

## Context

The GUI keymap reads `[gui.keys]` overrides through `Keymap::load`. Sometimes another
action in an overlapping scope already holds the chord. The loader then drops the
new chord and keeps the old one (ADR-0050 §6). A default is never displaced.

Preferences gets a Keyboard section that edits one chord per action. A person who
picks a chord that another action holds means to take it. If the section rejected the
pick, the person must find the holder and clear it first.

## Decision

1. **Two paths, two rules.** An interactive edit in the Keyboard section takes the
   chord. The holder loses it, and the row shows a warning before Save ("Ctrl+E was
   Open files. Saving clears it there."). A hand-edited `[gui.keys]` keeps the
   loader's rule: the chord stays with the action that holds it, and the clashing
   chord is dropped and listed. Defaults bind first, then overrides in action order,
   not file order. Only the clashing chord goes, not the whole line. An imported
   keymap file takes its chords as an edit does (changed 2026-11-25): each line takes
   its chord from the action that holds it, by default or in an earlier line, and the
   import lists each take. The reason is that an exported file holds every shortcut
   (see `KeyDraft::export_all`), so an old file must win over defaults a later
   version changes.
2. **One overlap test.** Both paths call the same `Scope::overlaps`. If two scopes
   do not overlap, their actions can share a chord. No grouping of scopes exists.
   Overlap is not transitive: a Query chord shadows an Everywhere chord, and both
   overlap Shell. No partition matches that.
3. **A loss is written down.** The holder is saved as an override with no chord
   (`Action = []`). If the file left it out, the holder returns to its default at the
   next load. The loader then drops the new chord, and the steal is undone.
4. **One chord per action** in the section. The file format keeps its lists, so older
   overrides load. Changing a row replaces all of its chords. The vim twin is not
   added, as for any override, because an override is taken literally.
   A holder loses its vim twins too, for the same reason. On Linux and Windows,
   taking Ctrl+E from Open files also removes its Ctrl+Shift+E twin.
5. **Draft model.** Changes stay in the Preferences draft until Save, and Cancel
   discards them. Import fills the draft. Save rebuilds the keymap and installs it
   with `keymap::init`, so no restart is needed.

## Considered options

- **Reject the pick, as the loader does.** This is consistent. But the person must
  clear the holder first, with no sign of which action holds the chord.
- **Take the chord in the loader too.** A file then changes meaning with the order of
  its lines, and an old file can silently strip a default.
- **Apply each pick at once (instant-apply).** A half-finished change leaves keys that
  no one can predict. The warning also needs a Save to mean anything.

## Consequences

- `Scope` and its `overlaps` function become reachable from the section.
- The export file is a standalone `[keys]` table with overrides only, and it includes
  cleared actions. It uses `primary`, so one file works on every platform.
- The section allows a chord that the vim rule takes (Ctrl+R, C, X, V on Linux and
  Windows) and shows a note on the row. It does not refuse that chord.
- The section does not list the text formatting actions (`TextEditor-Bold` and the
  others). The GUI routes no resolved `Text` chord: the editor passes it on and the
  workspace ignores it. Formatting stays on the palette and the leader. A
  hand-written `[gui.keys]` entry for one still loads and does nothing.

## Addendum, 2026-11-25: the keymap file names its platform

5. **A label, and a skip rule across families.** An export writes every bindable
   action, vim twins included, so a same-platform round trip is exact: an override is
   literal, and a line without the twin would drop the vim user's Ctrl+Shift chord.
   The file also gets a top-level `platform` line (`macos`, `linux`, `windows`). The
   default file name carries the platform, but an import never reads the name, because
   people rename files. Linux and Windows are one family, as they share one default
   table. An import from the other family skips each line that equals the source
   system's defaults, and reports one line with the count ("Skipped 41 lines that match
   the macOS defaults."). Lines the user changed stay. A file with no label, or an
   unknown one, imports in full, as before. `primary` already hides Cmd and Ctrl, so no
   chord is rewritten. A literal `ctrl` on a Mac, or `cmd` on Windows, keeps its meaning.

