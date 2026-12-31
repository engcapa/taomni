"""Preserve Windows supervisor failures independently of optional diagnostics."""
from __future__ import annotations

from contextlib import contextmanager
import json
from pathlib import Path

from job_timeline import error_kind
from package_qa import guarded_cleanup
from source_evidence import SourceEvidence


def failures(error: BaseException) -> list[str]:
    if isinstance(error, BaseExceptionGroup):
        return [text for cause in error.exceptions for text in failures(cause)]
    # Supervisor checks use ValueError with reviewed messages. OS and library
    # exceptions can carry command lines or absolute paths. Keep their kind.
    if type(error) is ValueError or (type(error) is TimeoutError and str(error).startswith("CEF ")):
        text = str(error)
        if len(text) <= 200 and text.isprintable() and not any(c in text for c in "/\\"):
            return [text]
    return [error_kind(error)]


@contextmanager
def engine_receipt(output: Path, mode: str, archive: str, sources: SourceEvidence):
    output.mkdir()
    record = {**sources.pins(), "mode": mode, "archiveSha256": archive,
              "phase": "runtime-access", "events": [], "passed": False}

    def persist():
        partial = output / "engine.partial"
        with partial.open("x", encoding="utf-8") as stream:
            json.dump(record, stream, indent=2)
        partial.replace(output / "engine.json")

    with guarded_cleanup("engine and receipt write failed", persist):
        try:
            yield record
        except BaseException as error:
            record["passed"] = False
            record["failures"] = failures(error)
            record["error"] = record["failures"][0]
            print("Observation failed", record["phase"], record["error"], flush=True)
            raise


def copy_logs(cwd: Path, runtime: Path, output: Path, root: Path) -> None:
    for log in [cwd / "cef.log", runtime / "debug.log", runtime / "cef.log"]:
        if log.is_file() and log.resolve() == log and log.stat().st_size < 1024**2:
            text = log.read_text("utf-8", errors="replace")
            name = "misplaced-cef.log" if log == runtime / "cef.log" else log.name
            (output / name).write_text(text.replace(str(root), "<qa>"), "utf-8")
