# 0030. Ask workspace is panel content, not a screen or overlay

Date: 2026-07-16
Status: Superseded by 0053

## Context

The Ask (question-answering) surface is being revamped from a centered
modal overlay (`RagAnswerOverlay`: one question, one answer, sources as a
flat list) into a conversation workspace: a **thread** of turns with a
docked composer, plus a per-turn **sources view** whose reader shows the
retrieved note section without leaving the answer.

Three homes were considered:

- **A new full screen** (`ScreenKind::Ask`). A clean slate, but it forfeits
  the activity rail and drawer, duplicates layout/focus/divider machinery
  that `PanelSet` already owns, and makes entering Ask a screen swap —
  leaving the editor rather than sitting beside it.
- **A bigger overlay.** Overlays are transient and modal by definition
  (CONTEXT.md); a conversation the user reads, revisits, and cross-checks
  against notes is neither. A three-panel workspace inside a modal also
  can't coexist with browsing the vault.
- **Rail-selected panel content.** The ASK rail entry swaps the drawer to
  the sources view and the editor area to the thread. ADR-0017 already made
  the editor area a sum type (editor ⊕ attachment view) precisely so
  non-editor content could live there; this adds a third arm.

## Decision

The Ask workspace is panel content inside the editor screen: selecting the
ASK rail entry switches the drawer view to Sources and the editor-area
content to the Thread. No new `ScreenKind`; the overlay is deleted.

What this buys, concretely: `PanelSet` focus cycling, drawer
toggle/resize, mouse hit-testing, and the rail all work on the Ask
workspace for free; the open note's buffer is untouched by entering Ask
(same guarantee as opening an attachment); and "back to my notes" is the
same gesture as every other view switch — a rail click.

Two consequences follow from not being an overlay:

- Answer delivery leaves the `OverlayData` family. `OverlayData` is routed
  only to the `OverlayHost` (CONTEXT.md: **overlay data**), so turn results
  arrive as their own app-event family addressed to the Ask panel, with
  per-request ids making stale answers droppable — the same correlation
  discipline `OverlayData` established.
- The rail entry is capability-gated (shown only when the Kimün server is
  reachable with an LLM configured), so the workspace must tolerate the
  entry disappearing while it is open: capability loss disables the
  composer but never evicts the thread, which is local data.

## Consequences

- New Ask affordances must land as drawer-view or editor-area behaviour;
  reintroducing modal Ask surfaces (beyond ordinary dialogs) works against
  the shape chosen here.
- The editor-area sum type grows its third arm; a future fourth
  (e.g. a graph view) follows the same recipe rather than a new screen.
- Thread state lives with the panel and is per-vault-session by design;
  persistence (saved conversations) would be a deliberate later decision,
  not a side effect of this one.
