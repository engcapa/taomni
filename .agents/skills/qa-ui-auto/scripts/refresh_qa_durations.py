#!/usr/bin/env python3
"""Refresh the QA sharding duration baseline from executed runner summaries."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import statistics
import zipfile

PLATFORM_KEYS = {"Linux": "linux", "Windows": "windows", "Darwin": "macos", "macOS": "macos", "Mac": "macos"}
ENTRY_SUFFIXES = {"browser": "browser", "native": "native"}


def summary_documents(paths: list[Path]):
    """Yield parsed summary.json documents from files, directories and zip artifacts."""
    for path in paths:
        if not path.exists():
            continue
        if path.is_dir():
            for child in sorted(path.rglob("summary.json")):
                yield _load_json(child)
            for child in sorted(path.rglob("*.zip")):
                yield from zip_summaries(child)
        elif path.suffix.lower() == ".zip":
            yield from zip_summaries(path)
        elif path.name == "summary.json":
            yield _load_json(path)


def zip_summaries(path: Path):
    with zipfile.ZipFile(path) as archive:
        for name in archive.namelist():
            if name.endswith("/summary.json") or name == "summary.json":
                yield json.loads(archive.read(name).decode("utf-8-sig"))


def _load_json(path: Path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def collect_durations(paths: list[Path]) -> tuple[dict[str, dict[str, list[float]]], int]:
    entries: dict[str, dict[str, list[float]]] = {}
    runs = 0
    for document in summary_documents(paths):
        if not isinstance(document, dict) or document.get("dry_run") is not False:
            continue
        platform = PLATFORM_KEYS.get(str(document.get("platform", "")))
        mode = ENTRY_SUFFIXES.get(str(document.get("mode", "")))
        cases = document.get("cases")
        if not platform or not mode or not isinstance(cases, list):
            continue
        runs += 1
        target = entries.setdefault(f"{platform}-{mode}", {})
        for case in cases:
            if not isinstance(case, dict) or case.get("status") != "passed":
                continue
            duration = case.get("duration_sec")
            if not isinstance(duration, (int, float)) or isinstance(duration, bool) or duration <= 0:
                continue
            target.setdefault(str(case["id"]), []).append(float(duration))
    return entries, runs


def merge_durations(existing: dict, measured: dict[str, dict[str, list[float]]],
                    entries: dict[str, dict[str, float]] | None = None) -> dict:
    result = dict(existing)
    output_entries = {name: dict(values) for name, values in (entries or result.get("entries", {})).items()}
    for name, cases in measured.items():
        target = output_entries.setdefault(name, {})
        for cid, samples in cases.items():
            target[cid] = round(statistics.median(samples), 2)
    result["entries"] = output_entries
    return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reports", type=Path, nargs="+", required=True,
                        help="summary.json files, report directories or artifact zips")
    parser.add_argument("--output", type=Path, default=Path("qa-ui-auto-tests/ci/durations.json"))
    args = parser.parse_args(argv)
    existing = _load_json(args.output) if args.output.exists() else {"entries": {}}
    measured, runs = collect_durations(args.reports)
    if not measured:
        parser.error("no executed summary.json documents found")
    document = merge_durations(existing, measured)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("w", encoding="utf-8", newline="\n") as stream:
        stream.write(json.dumps(document, indent=2, ensure_ascii=False) + "\n")
    updated = sum(len(cases) for cases in measured.values())
    print(f"updated {updated} case weights across {len(measured)} combinations from {runs} runs")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
