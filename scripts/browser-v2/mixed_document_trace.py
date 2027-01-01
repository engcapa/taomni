"""Optional, offline diagnostics for tab ID and grant-generation transitions.

These tab observations supplement the runner's case, file and identity checks.
They cannot establish that any case passed or that a particular build ran.
"""
from __future__ import annotations

import json
from pathlib import Path
import re
import stat

from check_legacy_qa import digest, require
from qa_ui_auto.browser_tab_observations import _check


def read_trace(folder: Path) -> list[dict]:
    """Read one fixed, regular file. Never follow paths taken from a record."""
    path = folder / "browser-tab-snapshots.jsonl"
    entry = path.lstat()
    require(folder.resolve().name == folder.name and path.resolve() == folder.resolve() / path.name
            and stat.S_ISREG(entry.st_mode) and 0 < entry.st_size <= 2 * 1024 * 1024,
            "missing or invalid tab observation file")
    with path.open("rb") as stream:
        body = stream.read(entry.st_size + 1)
    require(len(body) == entry.st_size, "tab observations changed during review")
    return [json.loads(line) for line in body.splitlines()]


def check_versions(versions: dict, window: str, tab: dict) -> bool:
    """A pending reference must advance on transfer and explicit reopen."""
    state = tab["dataset"]
    doc = tab["id"]
    phase = tab["phase"]
    require(isinstance(doc, str) and doc and state["tabId"] == doc
            and tab["kind"] == state["kind"] == "local" and state["testid"] == "html-document-tab"
            and state["active"] == ("true" if tab["active"] else "false")
            and state["phase"] == phase and phase in ("ready", "pending")
            and re.fullmatch("[1-9][0-9]{0,15}", state["generation"]),
            "inconsistent local document projection")
    generation = int(state["generation"])
    require(state["dirty"] in ("false", "true") and (phase != "pending" or state["dirty"] == "false"),
            "pending document acquired a draft")
    transition = False
    if previous := versions.get(doc):
        prior_window, prior_phase, prior_generation, prior_name = previous
        require(tab["title"] == prior_name and generation >= prior_generation,
                "same document regressed or changed title")
        transition = (window, phase) != (prior_window, prior_phase)
        if transition:
            require(generation > prior_generation, "stale grant after transfer or explicit reopen")
            require(window == prior_window or phase == "pending", "window acquired an active file implicitly")
        elif phase == "pending":
            require(generation == prior_generation, "pending reference changed without an open")
    versions[doc] = (window, phase, generation, tab["title"])
    return transition


def analyze(case: dict, rows: list[dict]) -> dict:
    expected = [(i, verb, args) for i, step in enumerate(case["steps"], 1)
                for verb, args in step.items() if verb in ("record_browser_tabs", "assert_browser_tabs")]
    require(len(rows) == len(expected) > 0, "incomplete document snapshot sequence")
    mode = rows[0]["mode"]
    require(mode in case["modes"], "unexpected runner mode")
    prior, versions, windows = {}, {}, set()
    advances = 0
    for (index, verb, args), row in zip(expected, rows, strict=True):
        label = args.get("label")
        require(row["verb"] == verb and row["mode"] == mode and row.get("label") == label,
                f"unexpected snapshot at step {index}")
        surface = row["surface"]
        window = surface["windowId"]
        require(isinstance(window, str) and surface["workspace"] is True
                and surface["detached"] is bool(window)
                and surface["windowKind"] == ("detached" if window else "main"),
                f"incorrect window identity at step {index}")
        if window:
            windows.add(window)
        tabs = row["tabs"]
        require(1 <= len(tabs) <= 3 and len({t["id"] for t in tabs}) == len(tabs)
                and sum(t["active"] is True for t in tabs) == 1,
                f"missing or duplicate document at step {index}")
        if verb == "assert_browser_tabs":
            require(row["passed"] is True and digest(row["args"]) == digest(args)
                    and not _check(row, args, prior), f"tab assertions differ at step {index}")
        for tab in tabs:
            advances += check_versions(versions, window, tab)
        if label:
            prior[label] = tabs

    if "keyboard-report" in prior:
        first, second = prior["keyboard-report"], prior["three-local"]
        require(not windows and [t["title"] for t in second] == ["report.html", "next.html", "batch.html"],
                "unexpected batch file order")
        for key, expected_dirty in (
            ("escape", ["true"]), ("cancel", ["true"]), ("before-others", ["true"] * 3),
            ("cancelled-others", ["false", "true", "true"]), ("third-only", ["true"]),
        ):
            require([t["dataset"]["dirty"] for t in prior[key]] == expected_dirty,
                    "wrong file retained a dirty marker")
    else:
        first, second = prior["local-main"], prior["local-group"]
        # One move then close. Four single-file transitions for the neighbor
        # round trip. The pair then moves out, returns and opens individually.
        require(len(windows) == 3 and advances == 1 + 4 + 2 * 3,
                "unexpected window reuse or grant transitions")
        require([t["title"] for t in prior["r3-files"]] == ["report.html", "batch.html"],
                "unexpected transfer order")
    require(first[0]["id"] != second[0]["id"], "a closed document ID was reused")
    return {
        "case": case["id"], "mode": mode, "snapshots": len(rows),
        "detached_windows": len(windows), "grant_transitions": advances,
        "scope": "Tab trace only. Verify execution receipts, source and file observations separately.",
    }
