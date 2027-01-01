"""Unit tests for the /hl2-reports skill: listing and removing the game's reports."""

from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import re
import sys
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[2]
SKILL = REPO / ".agents" / "skills" / "hl2-reports"
sys.path.insert(0, str(SKILL / "scripts"))

import reports  # noqa: E402


def make(root: Path, name: str, unix: float, text: str = "the door sticks") -> Path:
    folder = root / name
    folder.mkdir(parents=True)
    (folder / reports.MARKER).touch()
    (folder / "view.png").write_bytes(b"png")
    (folder / reports.SUMMARY).write_text(json.dumps({
        "text": text, "unix_time": unix, "map": "d1_canals_06",
        "build": {"git_commit": "0123456789abcdef", "git_dirty": True},
    }), encoding="utf-8")
    return folder


def run(root: Path, *args: str) -> tuple[int, str]:
    out = io.StringIO()
    with redirect_stdout(out):
        code = reports.main(["--reports", str(root), *args])
    return code, out.getvalue()


class TestReports(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "reports"

    def test_reports_are_listed_oldest_first(self):
        self.assertEqual(run(self.root, "list"), (0, f"No reports in {self.root}.\n"))
        # By the clock, not by the name, which starts with the day.
        make(self.root, "02.01.27-10.00.00.000", 200.0, "two\nlines")
        make(self.root, "31.12.26-10.00.00.000", 100.0)
        (self.root / "mine").mkdir()
        code, text = run(self.root, "list")
        self.assertEqual(code, 0)
        self.assertEqual(text.splitlines(), [
            "31.12.26-10.00.00.000  d1_canals_06  0123456789ab+  the door sticks",
            "02.01.27-10.00.00.000  d1_canals_06  0123456789ab+  two lines",
        ])

    def test_one_that_is_still_written_says_so(self):
        (make(self.root, "a", 1.0) / reports.SUMMARY).unlink()
        self.assertIn("a  (not complete", run(self.root, "list")[1])

    def test_only_reports_of_the_game_are_removed(self):
        done = make(self.root, "done", 1.0)
        noted = make(self.root, "noted", 2.0)
        (noted / "notes.txt").write_text("mine", encoding="utf-8")
        mine = self.root / "mine"
        mine.mkdir()
        (mine / reports.SUMMARY).write_text("{}", encoding="utf-8")
        outside = make(self.root.parent, "outside", 3.0)
        code, text = run(self.root, "remove", "done", "noted", "mine", "../outside", "..", ".")
        self.assertEqual(code, 1)
        self.assertIn("done: removed", text)
        self.assertIn("notes.txt", text)
        self.assertFalse(done.exists())
        self.assertTrue((noted / "notes.txt").is_file())
        self.assertTrue((mine / reports.SUMMARY).is_file())
        self.assertTrue((outside / reports.SUMMARY).is_file())
        make(self.root, "done", 1.0)
        self.assertEqual(run(self.root, "remove", "done"), (0, "done: removed\n"))

    def test_the_files_are_those_the_game_writes(self):
        store = (REPO / "plugins/hl2-debug/src/messages/store.rs").read_text(encoding="utf-8")
        names = dict(re.findall(r'const ([A-Z_]+): &str = "([^"]+)";', store))
        self.assertEqual(names.pop("MARKER"), reports.MARKER)
        for other in ("PART", "COMMANDS_FILE"):
            names.pop(other)
        self.assertEqual(set(names.values()), set(reports.FILES))

    def test_the_skill_names_what_exists(self):
        text = (SKILL / "SKILL.md").read_text(encoding="utf-8")
        stub = (REPO / ".claude/skills/hl2-reports/SKILL.md").read_text(encoding="utf-8")
        self.assertEqual(text.split("---")[1], stub.split("---")[1])
        self.assertIn(".agents/skills/hl2-reports/SKILL.md", stub)
        for backlog in re.findall(r"`([a-z-]+\.md)`", text):
            if backlog != "report.md":
                self.assertTrue((REPO / "docs/backlogs" / backlog).is_file(), backlog)


if __name__ == "__main__":
    unittest.main()
