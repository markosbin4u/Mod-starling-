#!/usr/bin/env python3
"""Publish CI step diagnostics as GitHub Actions annotations and keep the exit code.

Usage:
    if <cmd> >"$LOG" 2>&1; then rc=0; else rc=$?; fi
    cat "$LOG"
    python3 tools/ci_annotate.py "$LOG" "$rc"

Successful runs emit a compact `::notice::` (test counts / cross-check matches).
Failed runs emit a `::error::` annotation with the first compiler/test failure
snippet, linking `--> path:line:col` when Cargo/rustc provides one. This also
makes diagnostics readable through the public Check Runs annotations API without
downloading raw log archives.
"""

from __future__ import annotations

import os
import re
import sys
from pathlib import Path

SUCCESS_PREFIXES = ("running ", "test result:", "match:", "Ran ", "OK", "clean", "OK:")
FAILURE_RE = re.compile(
    r"(?m)^(?:error(?:\[[^\]]+\])?:|---- .* stdout ----|thread '.*' panicked|Traceback |AssertionError|FAILED |failures:|error:)"
)
LOCATION_RE = re.compile(r"(?m)^\s*-->\s+([^\s:]+):(\d+):(\d+)")
ANSI_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")


def escape_command(value: str) -> str:
    return value.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def escape_property(value: str) -> str:
    return escape_command(value).replace(":", "%3A").replace(",", "%2C")


def annotation_for(log: str, rc: int, workspace: Path | None = None) -> str:
    log = ANSI_RE.sub("", log)
    if rc == 0:
        keep = [line for line in log.splitlines() if line.startswith(SUCCESS_PREFIXES)]
        body = " | ".join(keep) or "step passed"
        return "::notice::" + escape_command(body[:3500])

    match = FAILURE_RE.search(log)
    snippet = log[match.start() : match.start() + 4500] if match else log[-4500:]
    loc = LOCATION_RE.search(snippet) or LOCATION_RE.search(log)
    props = ""
    if loc:
        rel = loc.group(1)
        if workspace is not None:
            candidate = (workspace / rel).resolve()
            try:
                rel = candidate.relative_to(workspace.resolve()).as_posix()
            except ValueError:
                pass
        props = f" file={escape_property(rel)},line={loc.group(2)},col={loc.group(3)}"
    return f"::error{props}::" + escape_command(snippet)


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print("usage: ci_annotate.py <log-file> <exit-code>", file=sys.stderr)
        return 2
    log_path = Path(argv[1])
    rc = int(argv[2])
    log = log_path.read_text(encoding="utf-8", errors="replace") if log_path.is_file() else ""
    ws_raw = os.environ.get("GITHUB_WORKSPACE")
    workspace = Path(ws_raw) if ws_raw else None
    print(annotation_for(log, rc, workspace))
    return rc


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
