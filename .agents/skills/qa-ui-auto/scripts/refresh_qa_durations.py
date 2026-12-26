#!/usr/bin/env python3
"""Refresh sharding weights from passed cases in executed runner summaries."""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path
import re
import statistics
import tempfile
import zipfile

from qa_ui_auto.linux_profiles import DEFAULT_LINUX_PROFILE, LINUX_PROFILES

PLATFORM_KEYS = {"Linux": "linux", "Windows": "windows", "Darwin": "macos", "macOS": "macos", "Mac": "macos"}
ENTRY = re.compile(
    r"(?:qa-)?((?:windows|macos|linux(?:-ubuntu-[\d.]+-\w+)?)-(?:browser|native)"
    r"(?:-dual-display)?(?:-signed-mail)?)(?:-shard-\d+)?(?:-[a-f0-9]{32})?"
)


def summary_documents(paths: list[Path]):
    for path in paths:
        if not path.exists():
            raise FileNotFoundError(path)
        if path.is_dir():
            yield from summary_documents(sorted(path.rglob("summary.json")))
            yield from summary_documents(sorted(path.rglob("*.zip")))
        elif path.suffix.lower() == ".zip":
            try:
                with zipfile.ZipFile(path) as archive:
                    for name in archive.namelist():
                        if Path(name).name == "summary.json":
                            yield Path(path.with_suffix(""), name), json.loads(archive.read(name).decode("utf-8-sig"))
            except (zipfile.BadZipFile, ValueError) as exc:
                raise ValueError(f"Invalid report archive {path}: {exc}") from exc
        elif path.name == "summary.json":
            yield path, _load_json(path)
        else:
            raise ValueError(f"Unsupported report: {path}")


def _load_json(path: Path):
    try:
        return json.loads(path.read_text(encoding="utf-8-sig"))
    except ValueError as exc:
        raise ValueError(f"Invalid JSON in {path}: {exc}") from exc


def group_id(path: Path, document: dict, platform: str, mode: str) -> str:
    # Collected report directories and raw artifact ZIP names contain the entry ID.
    # Use the manifest's logical group when it is present alongside the reports.
    group = None
    for parent in path.parents:
        if match := ENTRY.fullmatch(parent.name):
            group = match[1]
            selection = parent.parent / "selection.json"
            if selection.is_file():
                for item in _load_json(selection)["entries"]:
                    if item["id"] == parent.name:
                        group = item["group_id"]
                        break
            break
    base = f"{platform}-{mode}"
    desktop = document.get("desktop_identity") or {}
    if platform == "linux" and mode == "native" and desktop:
        profile = desktop.get("profile")
        if profile not in LINUX_PROFILES:
            raise ValueError(f"Unknown Linux desktop profile in {path}: {profile}")
        if profile != DEFAULT_LINUX_PROFILE:
            base = f"linux-{profile}-native"
        if desktop.get("display_server") == "Xorg dummy":
            base += "-dual-display"
    if group:
        if not group.startswith(platform + "-") or f"-{mode}" not in group:
            raise ValueError(f"Report combination differs from shard {path}")
        if desktop and group.removesuffix("-signed-mail") != base:
            raise ValueError(f"Desktop differs from shard {path}")
        return group
    if platform == "linux" and mode == "native" and not desktop and document.get("runner_image"):
        raise ValueError(f"Hosted Linux summary lacks a desktop or shard identity: {path}")
    return base


def collect_durations(paths: list[Path]) -> tuple[dict[str, dict[str, list[float]]], int]:
    entries: dict[str, dict[str, list[float]]] = {}
    runs = 0
    for path, document in summary_documents(paths):
        if not isinstance(document, dict) or document.get("dry_run") is not False:
            continue
        platform = PLATFORM_KEYS.get(document.get("platform"))
        mode = document.get("mode")
        cases = document.get("cases")
        if not platform or mode not in ("browser", "native") or not isinstance(cases, list):
            continue
        group = group_id(path, document, platform, mode)
        contributed = False
        for case in cases:
            if not isinstance(case, dict) or case.get("status") != "passed":
                continue
            duration = case.get("duration_sec")
            cid = case.get("id")
            if (not isinstance(cid, str) or not cid.strip() or not isinstance(duration, (int, float))
                    or isinstance(duration, bool) or not math.isfinite(duration) or duration <= 0):
                continue
            entries.setdefault(group, {}).setdefault(cid, []).append(float(duration))
            contributed = True
        runs += int(contributed)
    return entries, runs


def merge_durations(existing: dict, measured: dict[str, dict[str, list[float]]]) -> dict:
    output = {name: dict(values) for name, values in existing.get("entries", {}).items()}
    for name, cases in measured.items():
        target = output.setdefault(name, {})
        for cid, samples in cases.items():
            target[cid] = max(0.01, round(statistics.median(samples), 2))
    return {**existing, "entries": output}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reports", type=Path, nargs="+", required=True,
                        help="summary.json files, report directories or artifact zips")
    parser.add_argument("--output", type=Path, default=Path("qa-ui-auto-tests/ci/durations.json"))
    args = parser.parse_args(argv)
    try:
        existing = _load_json(args.output) if args.output.exists() else {"entries": {}}
        measured, runs = collect_durations(args.reports)
        if not measured:
            parser.error("no valid passed case durations in executed summary.json reports")
        document = merge_durations(existing, measured)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", dir=args.output.parent, encoding="utf-8",
                                         newline="\n", delete=False) as stream:
            temp = Path(stream.name)
        try:
            temp.write_text(json.dumps(document, indent=2, ensure_ascii=False, allow_nan=False) + "\n",
                            encoding="utf-8", newline="\n")
            temp.replace(args.output)
        finally:
            temp.unlink(missing_ok=True)
    except (OSError, ValueError) as exc:
        parser.error(str(exc))
    updated = sum(len(cases) for cases in measured.values())
    print(f"updated {updated} case weights across {len(measured)} combinations from {runs} runs")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
