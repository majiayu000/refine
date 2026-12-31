#!/usr/bin/env python3
"""Weekly LLM command backed by the Cursor agent CLI.

Install as ~/.refine/bin/weekly-llm (chmod +x) to route the weekly job's
ingest and insights through Cursor instead of the API provider. Reads the
prompt on stdin and prints the answer on stdout.

The agent runs read-only (--mode ask) in an empty directory so it cannot touch
any project files. Its stream of events is watched: a call that produces no
event for REFINE_CURSOR_IDLE_SECONDS (default 120) is treated as hung and
killed, while a long answer that keeps streaming is allowed to finish.
The wrapper and agent share an isolated process group so timeout and
cancellation of the Rust command channel terminate the entire group.
"""

import json
import os
import queue
import signal
import subprocess
import sys
import threading
from typing import NoReturn

HOME = os.path.expanduser("~")
CURSOR_BIN = os.environ.get("REFINE_CURSOR_BIN", os.path.join(HOME, ".local/bin/cr"))
WORKDIR = os.environ.get("REFINE_CURSOR_WORKDIR", os.path.join(HOME, ".refine/cursor-llm-workdir"))


def main() -> int:
    try:
        idle_seconds = float(os.environ.get("REFINE_CURSOR_IDLE_SECONDS", "120"))
    except ValueError:
        idle_seconds = 0.0
    # Queue.get uses the platform lock timeout. Reject unusable values before
    # starting the agent, including NaN, infinity and finite overflow.
    if not 0 < idle_seconds <= threading.TIMEOUT_MAX:
        print("REFINE_CURSOR_IDLE_SECONDS must be positive, finite and within the platform timeout limit", file=sys.stderr)
        return 2

    prompt = sys.stdin.read()
    # The Rust command channel already makes us the group leader. Standalone
    # invocation needs the same isolation before any group-wide cleanup.
    if os.getpgrp() != os.getpid():
        os.setpgrp()
    os.makedirs(WORKDIR, exist_ok=True)
    args = [CURSOR_BIN, "-p", "--trust", "--mode", "ask", "--output-format", "stream-json"]
    if os.environ.get("REFINE_CURSOR_MODEL"):
        args += ["--model", os.environ["REFINE_CURSOR_MODEL"]]
    args.append(prompt)
    proc = subprocess.Popen(
        args,
        cwd=WORKDIR,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )

    # Diagnostics are best-effort. Keep draining the pipe if a child emits
    # bytes outside the locale encoding; stdout answers are still strict.
    proc.stderr.reconfigure(errors="replace")

    events: "queue.Queue[str | None]" = queue.Queue()
    stderr_tail: list[str] = []

    def read_stdout() -> None:
        for line in proc.stdout:
            events.put(line)
        events.put(None)

    def read_stderr() -> None:
        for line in proc.stderr:
            stderr_tail.append(line)
            del stderr_tail[:-20]

    threading.Thread(target=read_stdout, daemon=True).start()
    threading.Thread(target=read_stderr, daemon=True).start()

    def kill_idle_group() -> NoReturn:
        print(f"cursor agent idle for {idle_seconds:g}s; killed as hung", file=sys.stderr, flush=True)
        os.killpg(os.getpgrp(), signal.SIGKILL)
        raise SystemExit(1)  # Defensive fallback if the signal has not arrived yet.

    result = None
    while True:
        try:
            line = events.get(timeout=idle_seconds)
        except queue.Empty:
            kill_idle_group()
        if line is None:
            break
        if result is not None:
            continue
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(event, dict) and event.get("type") == "result":
            # The result is provisional until the agent exits successfully.
            # Keep consuming the stream so post-result activity still resets the idle timer.
            result = event

    # stdout can close before the agent exits. The idle limit still applies.
    try:
        rc = proc.wait(timeout=idle_seconds)
    except subprocess.TimeoutExpired:
        kill_idle_group()

    if result is not None and (result.get("is_error") or result.get("subtype") != "success"):
        print(f"cursor agent error: {result.get('result') or result}", file=sys.stderr)
        return 1
    if rc != 0:
        sys.stderr.write("".join(stderr_tail))
        print(f"cursor agent exited with status {rc}", file=sys.stderr)
        return rc
    if result is None:
        sys.stderr.write("".join(stderr_tail) or "cursor agent exited without a result\n")
        return 1
    answer = result.get("result")
    if not isinstance(answer, str) or not answer.strip():
        print("cursor agent returned no non-empty text answer", file=sys.stderr)
        return 1
    print(answer)
    return 0


if __name__ == "__main__":
    sys.exit(main())
