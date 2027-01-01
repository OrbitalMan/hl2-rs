"""Lists the reports the game's `report` command saved, and removes those that are dealt with.

A report that is still there has not been dealt with. `remove` takes only folders of this checkout's
`reports/` that the game made, and in them only the files the game wrote.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys
from typing import Optional

REPO = Path(__file__).resolve().parents[4]
REPORTS = REPO / "reports"
MARKER = ".hl2rs-message"
SUMMARY = "summary.json"
REPORT = "report.md"
# What the game writes (`plugins/hl2-debug/src/messages/store.rs`); a test compares the two.
FILES = (
    SUMMARY, REPORT, "view.png", "ui.png", "geometry.json", "entities.json", "npcs.json", "ui.json",
    "light.txt", "console.log", "terminal.log", "run-state.json", "cvars.json",
)


def made_by_the_game(folder: Path) -> bool:
    return not folder.is_symlink() and folder.is_dir() and (folder / MARKER).is_file()


def read(folder: Path) -> Optional[dict]:
    """A report's summary, which is written last; None while the report is not complete."""
    try:
        summary = json.loads((folder / SUMMARY).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return summary if isinstance(summary, dict) else None


def found(root: Path) -> list[tuple[Path, Optional[dict]]]:
    """Every report, oldest first."""
    if not root.is_dir():
        return []
    reports = [(folder, read(folder)) for folder in root.iterdir() if made_by_the_game(folder)]
    return sorted(reports, key=lambda r: (r[1] or {}).get("unix_time") or r[0].stat().st_mtime)


def line(folder: Path, summary: Optional[dict]) -> str:
    if summary is None:
        return f"{folder.name}  (not complete: the game still writes it, or it stopped)"
    build = summary.get("build") or {}
    commit = (build.get("git_commit") or "unknown")[:12] + ("+" if build.get("git_dirty") else "")
    text = " ".join(str(summary.get("text", "")).split())
    return f"{folder.name}  {summary.get('map') or 'no map'}  {commit}  {text}"


def remove(root: Path, name: str) -> Optional[str]:
    """Removes a report; what stood in the way, if something did."""
    folder = root / name
    if Path(name).name != name or not made_by_the_game(folder):
        return "no report of the game"
    for file in FILES:
        for each in (folder / file, folder / f"{file}.part"):
            each.unlink(missing_ok=True)
    (folder / ".DS_Store").unlink(missing_ok=True)
    others = sorted(each.name for each in folder.iterdir() if each.name != MARKER)
    if others:
        return f"kept, for files the game did not write: {', '.join(others)}"
    (folder / MARKER).unlink()
    folder.rmdir()
    return None


def main(argv: Optional[list[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--reports", type=Path, default=REPORTS, help="The reports folder (default: reports/).")
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("list", help="One line a report, oldest first: folder, map, commit (+ uncommitted), text.")
    removal = commands.add_parser("remove", help="Remove reports that are dealt with.")
    removal.add_argument("names", nargs="+", metavar="FOLDER")
    args = parser.parse_args(argv)
    if args.command == "list":
        reports = found(args.reports)
        print("\n".join(line(*report) for report in reports) or f"No reports in {args.reports}.")
        return 0
    failed = False
    for name in args.names:
        error = remove(args.reports, name)
        print(f"{name}: {error or 'removed'}")
        failed |= error is not None
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
