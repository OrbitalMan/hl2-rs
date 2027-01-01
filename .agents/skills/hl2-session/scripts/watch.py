#!/usr/bin/env python3
"""Forward player chat and critical game events from a running HL2-RS RCON session.

Streaming mode (default, for Monitor tools): sends `agent_status thinking` as soon as a
player message arrives (`Player to Claude #4: ...`, and `Player:` or `Player (chat mode):`), prints it, clears the timer on a remote chat reply, sends
`agent_status waiting` after `--timeout` seconds (default 60) without a reply, and exits
on `AGENT_SESSION_EXIT`.

One-shot mode (`--once` or `WATCH_ONCE=1`): tracks byte offsets in `<session>/watch.cursor`,
sends `agent_status thinking` on the next player message, prints the event, and exits 0.

The player's `say` logs `Player to Claude #4: make this door wider [d1_trainstation_02, func_door 212]
-> <folder>` once the message's snapshot is in that folder. Nothing of it is in the event, whose
second line names the `summary.json` to start from when the message needs it.
"""

import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import sys
import time
from typing import Callable, Iterator, Optional, TextIO

_HERE = Path(__file__).resolve().parent
if str(_HERE) not in sys.path:
    sys.path.insert(0, str(_HERE))

import rcon  # noqa: E402

STAMP = re.compile(r"^\[\s*\d+(?:\.\d+)?\]\s+")
TIMEOUT_STATUS = "waiting"
# The game sends the player's `say` here while a session is active. The watcher renews it, so a
# session that broke off ends by itself. A `--once` watcher is away while the agent works.
RENEW_EVERY = 30.0
RETRY_AFTER = 1.0
RENEWED_SECONDS = 120
AWAY_SECONDS = 1800
# Greedy, so that brackets or an arrow in the text stay in the text.
AGENT_MESSAGE = re.compile(
    r"^Player to (?P<agent>[\w-]+) #(?P<number>\d+): (?P<text>.*) \[(?P<place>[^\]]*)\] -> (?P<folder>.+)$"
)
PLAYER_LINES = ("Player: ", "Player (chat mode): ")
UNSAVED_MESSAGE = re.compile(r"^Player to [\w-]+: .* \(no snapshot: .*\)$")


class SessionLockedError(RuntimeError):
    """Raised when another watcher already holds the session lock."""


@contextmanager
def acquire_lock(lock_path: Path) -> Iterator[None]:
    lock_path.parent.mkdir(parents=True, exist_ok=True)
    fh = lock_path.open("a+b")
    locked = False
    try:
        if os.name == "nt":
            import msvcrt

            fh.seek(0, os.SEEK_END)
            if fh.tell() == 0:
                fh.write(b"\x00")
                fh.flush()
            fh.seek(0)
            try:
                msvcrt.locking(fh.fileno(), msvcrt.LK_NBLCK, 1)
                locked = True
            except OSError as error:
                raise SessionLockedError("The session already has a watcher") from error
        else:
            import fcntl

            try:
                fcntl.flock(fh.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                locked = True
            except BlockingIOError as error:
                raise SessionLockedError("The session already has a watcher") from error
        yield
    finally:
        if locked:
            try:
                if os.name == "nt":
                    import msvcrt

                    fh.seek(0)
                    msvcrt.locking(fh.fileno(), msvcrt.LK_UNLCK, 1)
                else:
                    import fcntl

                    fcntl.flock(fh.fileno(), fcntl.LOCK_UN)
            except OSError:
                pass
        fh.close()


def send_command(session: Path, command: str) -> Optional[str]:
    """The game's answer, or None when it gave none."""
    has_credentials = (session / "port").is_file() and (session / "rcon_password").is_file()
    env = {} if has_credentials or rcon.live_session_pid(session) is not None else os.environ
    try:
        port = rcon.read_port(session_dir=session, env=env)
        password = rcon.read_password(session_dir=session, env=env, allow_legacy_fallback=env is os.environ)
        return rcon.exec_command(
            command,
            host=rcon.read_host(env=env),
            port=port,
            password=password,
            timeout=3.0,
        )
    except (OSError, ValueError, RuntimeError):
        return None


def renew_session(session: Path, seconds: int) -> bool:
    """Tells the game that the session goes on for `seconds`; False when it did not answer."""
    # A restarted game has forgotten the name of the greeting.
    try:
        name = (session / "agent_name").read_text(encoding="utf-8").strip()
    except OSError:
        name = ""
    return send_command(session, f"agent_session {seconds} {name}".rstrip()) is not None


class Renewal:
    """Renews the session while its watcher runs."""

    def __init__(self, session: Path, renew: Optional[Callable[[Path, int], bool]],
                 monotonic: Callable[[], float] = time.monotonic) -> None:
        self.session, self.renew, self.monotonic = session, renew, monotonic
        self.due = monotonic()

    def tick(self) -> None:
        if self.renew is not None and self.monotonic() >= self.due:
            renewed = self.renew(self.session, RENEWED_SECONDS)
            self.due = self.monotonic() + (RENEW_EVERY if renewed else RETRY_AFTER)

    def restarted(self) -> None:
        """The new game knows of no session: ask until it answers."""
        self.due = self.monotonic()

    def away(self) -> None:
        if self.renew is not None:
            self.renew(self.session, AWAY_SECONDS)


def send_notice(session: Path, status: str) -> bool:
    output = send_command(session, f"agent_status {status}")
    if output is None or output.strip():
        print("AGENT_STATUS_FAILED: the game did not confirm the notice", flush=True)
        return False
    return True


def session_log_paths(session: Path) -> list[str]:
    paths: list[str] = []
    con_file = session / "console_log_path"
    if con_file.is_file():
        con_path = con_file.read_text(encoding="utf-8", errors="replace").strip()
        if con_path:
            paths.append(con_path)
    paths.append(str(session / "game.log"))
    return paths


def agent_message(line: str) -> Optional[dict[str, str]]:
    """A message line's agent, number, text, place and folder."""
    match = AGENT_MESSAGE.match(STAMP.sub("", line.rstrip("\r\n")))
    return match.groupdict() if match else None


def player_event(line: str) -> str:
    """What is printed for a player's message: the line, and where its snapshot starts."""
    message = agent_message(line)
    if message is None:
        return line + "\n"
    return f"{line}\n  snapshot: {Path(message['folder']) / 'summary.json'}\n"


def classify_line(line: str) -> Optional[str]:
    text = STAMP.sub("", line.rstrip("\r\n"))
    if text.startswith(PLAYER_LINES) or AGENT_MESSAGE.match(text) or UNSAVED_MESSAGE.match(text):
        return "player"
    if text.startswith("AGENT_SESSION_EXIT"):
        return "exit"
    if text.startswith("AGENT_SESSION_RESTART"):
        return "restart"
    if text.startswith("AGENT_SESSION_") or "panicked" in text or "ERROR" in text:
        return "alert"
    if re.match(r"[A-Za-z][A-Za-z0-9_-]{0,31}: ", text):
        return "console"
    return None


def process_is_alive(pid: int) -> bool:
    if os.name == "nt":
        from ctypes import WinDLL, wintypes

        kernel = WinDLL("kernel32", use_last_error=True)
        kernel.OpenProcess.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
        kernel.OpenProcess.restype = wintypes.HANDLE
        kernel.WaitForSingleObject.argtypes = (wintypes.HANDLE, wintypes.DWORD)
        kernel.WaitForSingleObject.restype = wintypes.DWORD
        kernel.CloseHandle.argtypes = (wintypes.HANDLE,)
        handle = kernel.OpenProcess(0x00100000, False, pid)  # SYNCHRONIZE
        if not handle:
            return False
        try:
            return kernel.WaitForSingleObject(handle, 0) == 258  # WAIT_TIMEOUT
        finally:
            kernel.CloseHandle(handle)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        pass
    return True


def attached_game_closed(session: Path) -> Callable[[], bool]:
    pid = rcon.live_session_pid(session)
    next_check = 0.0

    def closed() -> bool:
        nonlocal next_check
        if pid is None or time.monotonic() < next_check:
            return False
        next_check = time.monotonic() + 1.0
        return not (session / "pid").is_file() or not process_is_alive(pid)

    return closed


def remove_detached_watch_state(session: Path) -> None:
    if rcon.live_session_pid(session) is None or (session / "pid").exists():
        return
    for filename in ("watch.lock", "watch.cursor"):
        try:
            (session / filename).unlink(missing_ok=True)
        except OSError:
            pass
    try:
        session.rmdir()
    except OSError:
        pass


def init_eof_cursors(paths: list[str]) -> dict[str, int]:
    cursors: dict[str, int] = {}
    for p in paths:
        path = Path(p)
        cursors[p] = path.stat().st_size if path.exists() else 0
    return cursors


def load_cursors(cursor_file: Path, paths: list[str]) -> dict[str, int]:
    if cursor_file.exists():
        try:
            saved = json.loads(cursor_file.read_text(encoding="utf-8"))
            if isinstance(saved, dict):
                result: dict[str, int] = {}
                for p in paths:
                    if p in saved:
                        result[p] = int(saved[p])
                    else:
                        path = Path(p)
                        result[p] = path.stat().st_size if path.exists() else 0
                return result
        except (OSError, ValueError):
            pass
    return init_eof_cursors(paths)


def save_cursors(cursor_file: Path, cursors: dict[str, int]) -> None:
    tmp = cursor_file.with_name(f".{cursor_file.name}.tmp")
    tmp.write_text(json.dumps(cursors), encoding="utf-8")
    tmp.replace(cursor_file)


def read_complete_lines(paths: list[str], cursors: dict[str, int]) -> list[str]:
    lines: list[str] = []
    for p in paths:
        path = Path(p)
        if not path.exists():
            continue
        try:
            size = path.stat().st_size
        except OSError:
            continue
        pos = cursors.get(p, 0)
        if size < pos:
            pos = 0
        if size == pos:
            continue
        try:
            with path.open("rb") as fh:
                fh.seek(pos)
                while True:
                    raw = fh.readline()
                    if not raw or not raw.endswith(b"\n"):
                        break
                    pos = fh.tell()
                    cursors[p] = pos
                    lines.append(raw.decode("utf-8", errors="replace").rstrip("\r\n"))
        except OSError:
            continue
    return lines


def watch_once(
    session: Path,
    paths: list[str],
    send: Callable[[Path, str], bool] = send_notice,
    poll_interval: float = 0.15,
    out: Optional[TextIO] = None,
    renew: Optional[Callable[[Path, int], bool]] = None,
) -> int:
    stream = sys.stdout if out is None else out
    renewal = Renewal(session, renew)
    cursor_file = session / "watch.cursor"
    cursors = load_cursors(cursor_file, paths)
    save_cursors(cursor_file, cursors)
    print("WATCH_READY", file=sys.stderr, flush=True)
    closed = attached_game_closed(session)
    while True:
        renewal.tick()
        updated = False
        for p in paths:
            path = Path(p)
            if not path.exists():
                continue
            try:
                size = path.stat().st_size
            except OSError:
                continue
            pos = cursors.get(p, 0)
            if size < pos:
                pos = 0
                cursors[p] = 0
                updated = True
            if size == pos:
                continue
            try:
                with path.open("rb") as fh:
                    fh.seek(pos)
                    while True:
                        raw = fh.readline()
                        if not raw or not raw.endswith(b"\n"):
                            break
                        pos = fh.tell()
                        cursors[p] = pos
                        updated = True
                        line = raw.decode("utf-8", errors="replace").rstrip("\r\n")
                        kind = classify_line(line)
                        if kind == "player":
                            save_cursors(cursor_file, cursors)
                            renewal.away()
                            send(session, "thinking")
                            stream.write(player_event(line))
                            stream.flush()
                            return 0
                        if kind in ("exit", "restart", "alert"):
                            if kind == "alert":
                                renewal.away()
                            save_cursors(cursor_file, cursors)
                            stream.write(line + "\n")
                            stream.flush()
                            return 0
            except OSError:
                continue
        if updated:
            save_cursors(cursor_file, cursors)
        if closed():
            print("AGENT_SESSION_EXIT attached game stopped", file=stream, flush=True)
            return 0
        time.sleep(poll_interval)


def watch_stream(
    session: Path,
    paths: list[str],
    timeout: float = 60.0,
    send: Callable[[Path, str], bool] = send_notice,
    poll_interval: float = 0.15,
    monotonic: Callable[[], float] = time.monotonic,
    sleep: Callable[[float], None] = time.sleep,
    out: Optional[TextIO] = None,
    renew: Optional[Callable[[Path, int], bool]] = None,
) -> int:
    stream = sys.stdout if out is None else out
    renewal = Renewal(session, renew, monotonic)
    cursors = init_eof_cursors(paths)
    print("WATCH_READY", file=sys.stderr, flush=True)
    closed = attached_game_closed(session)
    deadline: Optional[float] = None
    while True:
        renewal.tick()
        for line in read_complete_lines(paths, cursors):
            kind = classify_line(line)
            if kind == "player":
                send(session, "thinking")
                stream.write(player_event(line))
                stream.flush()
                deadline = monotonic() + timeout
            elif kind == "console":
                deadline = None
            elif kind in ("exit", "restart", "alert"):
                stream.write(line + "\n")
                stream.flush()
                if kind in ("exit", "restart"):
                    deadline = None
                    renewal.restarted()
                if kind == "exit":
                    return 0
        if deadline is not None and monotonic() >= deadline:
            send(session, TIMEOUT_STATUS)
            deadline = None
        if closed():
            print("AGENT_SESSION_EXIT attached game stopped", file=stream, flush=True)
            return 0
        sleep(poll_interval)


def parse_args(argv: Optional[list[str]] = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Watch HL2-RS session logs for player chat and alerts.")
    parser.add_argument(
        "session_pos",
        nargs="?",
        type=Path,
        default=None,
        help="Optional session directory (defaults to --session, SESSION env, or <temp>/hl2rs-agent-session).",
    )
    parser.add_argument("--session", type=Path, default=None, help="Session directory path.")
    parser.add_argument(
        "--once",
        action="store_true",
        help="Exit after the next event using persistent byte-offset cursors.",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=60.0,
        help="Seconds before sending `agent_status waiting` in streaming mode (default: 60).",
    )
    parser.add_argument(
        "--poll",
        type=float,
        default=0.15,
        help="Log polling interval in seconds (default: 0.15).",
    )
    return parser.parse_args(argv)


def main(argv: Optional[list[str]] = None) -> int:
    args = parse_args(argv)
    session = args.session or args.session_pos or rcon.default_session_dir()
    if not session.is_dir():
        print(f"watch: session directory does not exist: {session}", file=sys.stderr)
        return 1
    attached = rcon.live_session_pid(session) is not None
    if attached and not (session / "pid").exists():
        print("watch: the attached game has stopped", file=sys.stderr)
        return 1
    once = args.once or os.environ.get("WATCH_ONCE") == "1"
    held_lock = False
    try:
        with acquire_lock(session / "watch.lock"):
            held_lock = True
            if attached and not (session / "pid").exists():
                print("watch: the attached game has stopped", file=sys.stderr)
                return 1
            paths = session_log_paths(session)
            if once:
                return watch_once(session, paths, poll_interval=args.poll, renew=renew_session)
            return watch_stream(
                session,
                paths,
                timeout=args.timeout,
                poll_interval=args.poll,
                renew=renew_session,
            )
    except SessionLockedError as error:
        print(str(error), file=sys.stderr)
        return 1
    finally:
        if held_lock:
            remove_detached_watch_state(session)


if __name__ == "__main__":
    sys.exit(main())
