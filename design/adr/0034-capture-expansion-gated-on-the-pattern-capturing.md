# 0034. Replacement text expands `$1` only when the find pattern captures

Date: 2026-07-29

## Status

Accepted

Refines ADR-0033 (the find bar's replace field).

## Context

The **find pattern** is Rust regex, so the natural replacement syntax is the
`regex` crate's own: `$1`, `${name}`, `$0`, expanded by `Regex::replace_all`.
That is also what VS Code users expect.

The problem is what `regex` does with a `$name` that names no group: it expands
to the **empty string**, not to itself. So a replacement of `$5` silently becomes
``. Kimün edits markdown notes, where `$` is ordinary content — prices, and
inline LaTeX (`$x^2$`). The failure mode is not a confusing result; it is silent
deletion of text the user typed, in the one operation whose whole job is
rewriting text.

Escaping exists (`$$`), and nobody will remember it.

## Decision

The replacement expands captures **only when the compiled pattern actually
contains a capture group** (`re.captures_len() > 1`). Otherwise it is inserted
literally, `$` and all.

Within a capturing pattern, a `$` that names a group which **does not exist**
also stays literal. That second half is not a refinement, it is load-bearing:
`Captures::expand` erases unknown references, so in a capturing pattern `$100`
parses as group 100 and `$x^2$` as a group named `x`, and both expand to
nothing. Gating on "does the pattern capture at all" protects only patterns
with no groups — while the user who writes a capture group is exactly the user
who then writes `$1 costs $100`. A group that exists and merely matched the
empty string still expands to nothing, which is correct.

The rule states in one sentence: *`$1` works when you captured something.*

## Considered Options

- **Always expand** (plain `Regex::replace_all`). Standard, and what VS Code
  does. Rejected on the failure mode above: every simple word-swap — the
  overwhelmingly common use — would carry a silent-data-loss edge for a
  character that appears routinely in the content this app exists to edit.

- **Never expand** (literal replacement). Rejected: capture reordering
  (`(\w+) (\w+)` → `$2 $1`) is a large part of why regex replace is worth having,
  and the user asked for `%s`-class capability.

- **Vim's `\1` / `&` syntax.** Rejected: the pattern side has never been vim
  regex, so vim replacement syntax would be the only vim-shaped thing in the bar,
  and it would need a translation layer to reach `regex`.

## Consequences

- A pattern with a capture group is written by someone who knows what capture
  groups are, so expansion is enabled exactly where it is understood.
- Non-standard in one direction: a user writing `$$` to mean a literal `$` gets
  `$$` back when the pattern has no groups. Wrong, but in the safe direction, and
  only for a user who already learned an escape they did not need.
- The same replacement string means different things under different patterns.
  This is the real cost and it is accepted knowingly — it buys the removal of a
  silent-deletion path.
- Non-capturing groups `(?:…)` do not enable expansion, since they do not
  increment `captures_len`. That is the correct reading: they express grouping,
  not capture.
- Expansion is applied one reference at a time rather than by handing the whole
  replacement to `Captures::expand`, because that API offers no way to
  distinguish "this group matched nothing" from "this was never a group". `$$`
  keeps its meaning as an escaped literal `$`.
