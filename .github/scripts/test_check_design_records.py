"""Tests for check-design-records.py. Run: python3 -m unittest discover -s .github/scripts"""
import importlib.util
import unittest
from pathlib import Path

_SPEC = importlib.util.spec_from_file_location(
    "check_design_records", Path(__file__).parent / "check-design-records.py"
)
check = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(check)


class CheckDesignRecords(unittest.TestCase):
    def test_user_docs_pass(self):
        self.assertEqual(
            check.misplaced(["docs/content/using-kimun/wiki.md", "docs/config.toml"]), []
        )

    def test_records_under_docs_fail(self):
        paths = [
            "docs/specs/x.md",
            "docs/superpowers/plans/y.md",
            "docs/content/adr/0001-a.md",
            "docs/content/2026-01-01-thing-design.md",
            "docs/content/2026-01-01-thing-plan.md",
        ]
        self.assertEqual(check.misplaced(paths), paths)

    def test_records_in_design_are_ignored(self):
        self.assertEqual(
            check.misplaced(["design/specs/x-design.md", "design/plans/y-plan.md"]), []
        )


if __name__ == "__main__":
    unittest.main()
