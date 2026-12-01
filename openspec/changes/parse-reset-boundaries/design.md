# Design — Parse-reset boundaries

## Today's shape

```text
edit ─► compute_damage_range
        │
        ▼
   widen_to_safe                  (best-effort safe boundary)
        │
        ▼
   structural-marker guard        (catch what widening missed)
        │
        ▼
   ParsedBuffer::parse_range
        │
        ▼
   undamaged-row verify           (release-build correctness backstop)
        │
        ▼
   splice or fall back to full parse
```

Four layers, three of them defensive.

## After

```text
edit ─► compute_damage_range
        │
        ▼
   expand_to_reset_boundary       (provably equivalent to fresh parse)
        │
        ▼
   ParsedBuffer::parse_range
        │
        ▼
   splice
```

Single happy path. The verify step survives only under
`#[cfg(debug_assertions)]` plus `KIMUN_VIEW_VERIFY_INCREMENTAL`, as a
property-test corroboration of the reset-boundary invariant.

## What is a reset boundary?

A row index `b` such that **pulldown-cmark parsing of `lines[b..]` in
isolation produces a `ParsedLine` for row `b` identical to the row's
`ParsedLine` in a full-buffer parse**.

Pragmatically, `b` is a reset boundary iff every open syntactic
construct at row `b-1` is closed before row `b`. Concretely:

- The row at index `b` is `Blank` AND the row at `b-1` is not inside
  any of:
    - an open fenced code block (no closing fence yet)
    - an open HTML block of type 1, 2, 6, 7 (CommonMark §4.6)
    - a lazy-continuation context (open paragraph, open list item)

The existing `kinds` array already encodes enough to compute this
inline during the parse walk. Each `Event::End` marks a candidate
boundary; the walk filters out candidates that are not followed by
Blank or EOF.

## Populating the boundary set during parse

Single pass alongside the existing `kinds` population:

```rust
// inside the pulldown event walk
match event {
    Event::End(TagEnd::Paragraph | TagEnd::List(_) | TagEnd::CodeBlock
              | TagEnd::BlockQuote | TagEnd::HtmlBlock) => {
        if er + 1 < lines.len() && kinds[er + 1] == LineConstructKind::Blank {
            reset_boundaries.push(er + 1);
        }
    }
    _ => {}
}
// Row 0 is always a reset boundary (start of buffer).
// lines.len() is always a reset boundary (end of buffer).
```

The set is then deduped and sorted. Empty buffers produce `[0]`.

## `expand_to_reset_boundary`

```rust
fn expand_to_reset(
    boundaries: &[usize],
    lines_len: usize,
    damaged: Range<usize>,
) -> Range<usize> {
    let start = boundaries
        .iter()
        .rev()
        .find(|&&b| b <= damaged.start)
        .copied()
        .unwrap_or(0);
    let end = boundaries
        .iter()
        .find(|&&b| b >= damaged.end)
        .copied()
        .unwrap_or(lines_len); // sentinel `lines_len` is always present
                               // in a well-formed boundary set
    start..end
}
```

Replaces `widen_up` + `widen_down` + D5 + cap-trip. The cap-trip
returns `WidenResult::FullRebuild` if `end - start > cap_abs ||
(end - start) > cap_frac` (preserved from today's cap semantics).

Spec deviation from original draft: the end-fallback was
`unwrap_or(0)` which would silently produce an inverted range; the
correct fallback is `lines_len`. In a well-formed boundary set
`lines_len` is always present so the fallback is unreachable, but
the typo would have papered over a missing sentinel.

## Conservative boundary scope (starting point)

The boundary definition above only treats Blank-prefixed rows as
boundaries. A 5000-line buffer with no blank lines (e.g. a long
single list) gets only `[0, len]`, defeating the widening
optimisation. The cap-trip absorbs this — those buffers fall back to
full parse on every edit, same as today's `widen_to_safe` plus
cap-trip path. Production markdown notes typically have
blank-separated blocks so the starting set covers them.

Future improvement: extend the boundary detection to non-Blank
"hard" boundaries (e.g. the row AFTER an ATX heading, the row
following a closed fence, the row starting a top-level list). Done
as a follow-up once the proptest harness confirms the conservative
set is correct.

## Migration risk

The big risk is that pulldown-cmark's `Event::End` set does not cover
all real reset boundaries (or covers too few, forcing more
fallbacks). Mitigated by:

1. Keep the `KIMUN_VIEW_VERIFY_INCREMENTAL` debug verification as a
   proptest gate during migration.
2. Extend the existing proptest harness
   (`tui/tests/incremental_property.rs`) with boundary-invariant
   checks before removing the structural-marker guard.
3. Land in two PRs: (1) add `reset_boundaries` field and verify it
   matches the existing widen behavior on the proptest corpus; (2)
   only then remove the structural-marker guard and the
   undamaged-row post-verify.
