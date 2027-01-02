"""Project only typed, bounded, comparison-host Windows admission receipts."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re

from .package import check, read

SOCKET_VETO = frozenset({"socket-browser-v4", "socket-browser-v6", "socket-service-v4", "socket-service-v6"})
IMAGE_VETO = frozenset("""
child-job child-path child-file renderer-exit media-exit storage-exit required-exit unverified-exit renderer-churn
""".split())
STAGES = SOCKET_VETO | IMAGE_VETO | frozenset("""
entry inventory copy copy-integrity container ownership profile route spawn bootstrap
wfp-engine wfp-rules wfp-commit intent verify-boundary job gpu-intent child-image
child-command network-token gpu-token child-token required-children sockets
gpu-modules gpu-warp gpu-swiftshader gpu-missing-d3d11
""".split())
FIELDS = {"schema", "stage", "diagnostic", "admitted", "elapsedMs", "childMask", "line", "win32", "wfp", "timeout"}
WATCH_STAGES = SOCKET_VETO | IMAGE_VETO | frozenset("""
watch-control verify-boundary job child-image child-command network-token gpu-token
child-token required-children sockets gpu-modules gpu-warp gpu-swiftshader
gpu-missing-d3d11 renderer-settle renderer-missing renderer-rescan renderer-unannounced
exit-code exit-ack exit-census exit-intents exit-ownership exit-dictionaries exit-container exit-files
""".split())
WATCH_KINDS = frozenset({"timeout", "closed", "system", "refused"})
TOKEN_QUERIES = frozenset("""
query-error query-handle query-user query-account query-label query-integrity
query-elevation query-statistics query-session query-container query-ui-access
""".split())
TOKEN_KINDS = TOKEN_QUERIES | frozenset("""
elevated-medium unelevated-high other-integrity noninteractive no-logon
service container ui-access restricted not-reproduced
""".split())
UUID_RECEIPT = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\.json")


def project(raw):
    row = json.loads(raw)
    check(isinstance(row, dict) and set(row) == FIELDS
          and type(row["stage"]) is str and row["stage"] in STAGES
          and all(type(row[k]) is bool for k in ("diagnostic", "admitted", "timeout"))
          and all(type(row[k]) is int for k in ("schema", "elapsedMs", "childMask", "line", "wfp"))
          and row["schema"] == 1 and 0 <= row["elapsedMs"] <= 86_400_000
          and 0 <= row["childMask"] <= 63 and 0 <= row["line"] < 2**32 and 0 <= row["wfp"] < 2**32
          and (row["win32"] is None or type(row["win32"]) is int and -(2**31) <= row["win32"] < 2**31)
          and (not row["admitted"] or row["stage"] not in SOCKET_VETO
               and not row["timeout"] and row["win32"] is None),
          "Invalid Windows admission evidence")
    return row


def project_watch(raw):
    row = json.loads(raw)
    check(isinstance(row, dict) and set(row) == {"schema", "stage", "kind", "line"}
          and type(row["schema"]) is int and row["schema"] == 1
          and type(row["stage"]) is str and row["stage"] in WATCH_STAGES
          and type(row["kind"]) is str and row["kind"] in WATCH_KINDS
          and type(row["line"]) is int and 0 <= row["line"] < 2**32,
          "Invalid Windows watch evidence")
    return row


def collect(home: Path):
    return _collect(home / "data/.qa-browser-metrics", project)


def watch_failures(home: Path):
    return _collect(home / "data/.qa-browser-watch", project_watch)


def project_token(raw):
    row = json.loads(raw)
    check(isinstance(row, dict) and set(row) == {"schema", "reasons"}
          and type(row["schema"]) is int and row["schema"] == 1
          and isinstance(row["reasons"], list) and 1 <= len(row["reasons"]) <= 7
          and all(type(code) is str and code in TOKEN_KINDS for code in row["reasons"]),
          "Invalid Windows token evidence")
    codes = set(row["reasons"])
    check(len(codes) == len(row["reasons"])
          and len(codes & {"elevated-medium", "unelevated-high", "other-integrity"}) <= 1
          and (len(codes) == 1 or not codes & (TOKEN_QUERIES | {"not-reproduced"})),
          "Ambiguous Windows token evidence")
    return row


def token_denials(home: Path):
    return _collect(home / "data/.qa-browser-token", project_token)


def _collect(base: Path, parse):
    if not os.path.lexists(base):
        return []
    check(base.is_dir() and base.resolve(strict=True) == base, "Unowned Windows admission evidence")
    files = sorted(base.iterdir())
    check(len(files) <= 256, "Excessive Windows admission evidence")
    records = []
    for path in files:
        # Live writers atomically publish named .json files from NamedTempFile.
        if re.fullmatch(r"\.tmp[A-Za-z0-9]{6}", path.name):
            continue
        check(UUID_RECEIPT.fullmatch(path.name), "Unrecognized Windows admission evidence")
        records.append(parse(read(path, 1024)))
    return records
