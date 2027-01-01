"""Bounded local receipt reads shared by offline Windows QA reviewers."""
from __future__ import annotations

from hashlib import sha256
import json
import math
from pathlib import Path
import re
import stat

from candidate import require
from source_evidence import regular_file, unique_object

INVALID = (AttributeError, IndexError, KeyError, OverflowError, TypeError, ValueError)
READ_ERRORS = (*INVALID, OSError, RecursionError, RuntimeError)
MAX_RECEIPT = 8 * 1024**2


def check_directory(path: Path) -> None:
    require(path.is_absolute() and not path.drive.startswith("\\") and ".." not in path.parts,
            "expected a local QA directory")
    for part in (*reversed(path.parents), path):
        info = part.lstat()
        require(stat.S_ISDIR(info.st_mode) and not getattr(info, "st_file_attributes", 0)
                & stat.FILE_ATTRIBUTE_REPARSE_POINT, "redirected QA directory")


def read_bytes(path: Path, report: dict) -> bytes:
    require(regular_file(path).st_size <= MAX_RECEIPT, "oversized receipt")
    with path.open("rb") as stream:
        data = stream.read(MAX_RECEIPT + 1)
    require(len(data) <= MAX_RECEIPT, "oversized receipt")
    report["sha256"][path.name] = sha256(data).hexdigest()
    return data


def finite(text: str) -> float:
    number = float(text)
    require(math.isfinite(number), "non-finite receipt number")
    return number


def read_receipt(path: Path, report: dict) -> dict:
    try:
        try:
            path.with_suffix(".partial").lstat()
            report["issues"].append(path.stem + ".partial")
        except FileNotFoundError:
            pass
        data = json.loads(read_bytes(path, report), object_pairs_hook=unique_object,
                          parse_float=finite, parse_constant=finite)
        require(isinstance(data, dict), "expected receipt object")
        return data
    except FileNotFoundError:
        report["issues"].append(path.name + ":missing")
    except READ_ERRORS:
        report["issues"].append(path.name + ":invalid")
    return {}


def digest(value) -> bool:
    return isinstance(value, str) and bool(re.fullmatch("[a-f0-9]{64}", value))


def check_package(package: dict, run: dict, *, legacy: bool = False) -> None:
    # Two early receipts predate the phase field. Only their independently
    # pinned historical profiles opt in. Never synthesize a finalized state.
    finalized = ("phase" not in package and "temporaryName" not in package) if legacy else (
        package.get("phase") == "finalized"
    )
    require(package["platform"] == "windows-x86_64" and package["qaOnly"] is True
            and package["candidate"] == run["buildReceiptSha256"]
            and digest(run["archiveSha256"]) and package["archive"]["sha256"] == run["archiveSha256"]
            and type(package["archive"]["bytes"]) is int and package["archive"]["bytes"] > 0
            and finalized and package["reopened"] is True
            and package["removed"] is True and package["cleaned"] is True
            and package["negativeControls"] == {"damagedImage": "80096010",
                                                 "differentIdentity": "Unexpected QA code-signing identity"},
            "incomplete or mismatched package receipt")


def flag(record: dict, key: str) -> bool | None:
    value = record.get(key) if isinstance(record, dict) else None
    return value if type(value) is bool else None
