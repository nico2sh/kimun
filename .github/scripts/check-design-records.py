#!/usr/bin/env python3
"""Fail when a design record lands in the user docs.

`docs/` is the user documentation site. ADRs, specs and plans belong in
`design/` (see CLAUDE.md, "Design records"). This check lists the tracked
files under `docs/` and fails on any that looks like a design record: a file
inside an `adr`, `specs`, `plans` or `superpowers` folder, or a file named
like a spec (`*-design.md`) or a plan (`*-plan.md`).
"""

import subprocess
import sys

RECORD_FOLDERS = {"adr", "specs", "plans", "superpowers"}
RECORD_SUFFIXES = ("-design.md", "-plan.md")


def misplaced(paths):
    found = []
    for path in paths:
        parts = path.split("/")
        if not parts or parts[0] != "docs":
            continue
        if RECORD_FOLDERS.intersection(parts[1:-1]) or parts[-1].endswith(RECORD_SUFFIXES):
            found.append(path)
    return found


def main():
    tracked = subprocess.run(
        ["git", "ls-files", "docs"], capture_output=True, text=True, check=True
    ).stdout.splitlines()
    found = misplaced(tracked)
    if found:
        print("Design records belong in design/, not in docs/ (see CLAUDE.md):")
        for path in found:
            print(f"  {path}")
        return 1
    print("no design records under docs/")
    return 0


if __name__ == "__main__":
    sys.exit(main())
