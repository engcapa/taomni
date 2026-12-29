"""Read only the case-owned artifacts required by the 01G Markdown review."""
from __future__ import annotations

import hashlib
import json
import math
from pathlib import Path, PureWindowsPath
import re
import stat

from check_legacy_qa import digest, require
from qa_ui_auto.behavior_contract import execution_contract
from qa_ui_auto.runner_receipt import verify_runner_receipt

CASE = "TC-BV2-LINK-MARKDOWN-001"
MIB = 1024 * 1024
ORIGIN_LOG = "browser-site.jsonl"
RECEIVER_LOG = "browser-system-urls.log"
PUBLIC = "https://example.test/"


def read(path: Path, limit: int) -> bytes:
    """Read a fixed path only. Manifest and receipt paths are never opened."""
    entry = path.lstat()
    require(stat.S_ISREG(entry.st_mode) and entry.st_size <= limit and path.resolve() == path,
            "expected a regular report file within the size limit")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    require(len(data) == entry.st_size, "artifact size changed during review")
    return data


def file_index(receipt: dict) -> dict:
    try:
        verified = verify_runner_receipt(receipt)
    except (KeyError, AttributeError, TypeError, ValueError, OverflowError):
        raise ValueError("malformed runner receipt") from None
    require(verified.get("valid") is True, "runner receipt verification failed")
    index = {}
    for artifact in receipt["artifacts"]:
        path = PureWindowsPath(artifact["path"])
        require(not path.anchor and ".." not in path.parts and path not in index,
                "ambiguous runner artifact path")
        index[path] = artifact
    return index


def artifact(root: Path, index: dict, name: str, limit: int = MIB) -> bytes:
    data = read(root / name, limit)
    registered = index.get(PureWindowsPath(name))
    require(registered is not None and registered["bytes"] == len(data)
            and registered["sha256"] == "sha256:" + hashlib.sha256(data).hexdigest(),
            "required report artifact is absent or differs from the runner receipt")
    return data


def verify_result(summary: dict, receipt: dict, frozen: dict, case: dict, identity: dict) -> str:
    mode = summary["mode"]
    require(mode in ("browser", "native") and summary["platform"] == "Windows"
            and summary["dry_run"] is False and summary["identity_stable"] is True,
            "expected a stable Windows execution")
    require(summary["identity"] == identity and all(
        re.fullmatch("[0-9a-f]{64}", identity[key]) for key in ("source_sha256", "runner_sha256")
    ), "source or runner has changed since execution")
    require(receipt["purpose"] == f"{mode}-runner" and receipt["exitCode"] == summary["exit_code"]
            and receipt["startedAt"] == summary["started_at"] and receipt["finishedAt"] == summary["finished_at"],
            "receipt and summary describe different executions")
    if mode == "native":
        app = summary["native_identity"]
        require(app["identifier"] == "com.taomni.app.qa" and app["profile"] == "release"
                and app["source_sha256"] == identity["source_sha256"]
                and re.fullmatch("[0-9a-f]{64}", app["binary_sha256"]),
                "expected an isolated release QA binary built from the tested source")
    results = [row for row in summary["cases"] if row["id"] == CASE]
    require(summary["selection"]["selected"].count(CASE) == len(results) == 1,
            "case must be selected and executed exactly once")
    result = results[0]
    require(result["status"] == "passed" and not result.get("fixtures_skipped")
            and not result.get("failure") and not result.get("skipped_reason")
            and result["case_sha256"] == frozen["sha256"],
            "case failed, skipped a fixture or has changed")
    timings = result["step_timings"]
    require(len(timings) == result["step_count"] == len(case["steps"]), "missing step receipts")
    for i, (row, step) in enumerate(zip(timings, case["steps"], strict=True), 1):
        elapsed = row["duration_sec"]
        require(row["index"] == i and row["verb"] == next(iter(step)) and row["status"] == "passed"
                and type(elapsed) in (int, float) and math.isfinite(elapsed) and elapsed >= 0,
                f"unexpected receipt for Core step {i}")
    expected = execution_contract(case["verification"], result, dry_run=False)
    require(digest(result["verification"]) == digest(expected)
            and all(row["status"] == "passed" for row in expected["requirements"]),
            "incomplete case requirements or checkpoint evidence")
    return mode


def validate_site(site: dict, mode: str, origin_log: bytes, receiver_log: bytes) -> None:
    match = re.fullmatch(r"http://127\.0\.0\.1:([1-9][0-9]{3,4})", site["origin"])
    require(site["schema"] == "qa.browser-site.v2" and site["mode"] == mode
            and match and 1024 <= int(match[1]) <= 65535
            and re.fullmatch("[0-9a-f]{32}", site["nonce"])
            and set(site["proxies"]) == {"app", "custom", "system"},
            "unexpected loopback fixture")
    server, receiver = (PureWindowsPath(site[key]) for key in ("serverLog", "systemUrlLog"))
    require(server.parts[-2:] == (CASE, ORIGIN_LOG) and receiver.parts[-2:] == (CASE, RECEIVER_LOG)
            and server.parent == receiver.parent and ".." not in server.parts,
            "the fixture logs belong to different cases")
    require(origin_log == b"", "unexpected traffic in the case-owned origin or proxy log")
    # Browser verifies its renderer receipt in a pinned, read-only step. A real
    # native delivery there, or an arbitrary additional Native URL, must fail.
    expected = [PUBLIC] * 6 + [site["origin"] + "/b"] * 2 + [PUBLIC + "from-local"]
    if mode == "browser":
        require(receiver_log == b"", "Browser mode unexpectedly invoked the native receiver")
    else:
        require(receiver_log.decode("utf8").replace("\r\n", "\n") == "".join(url + "\n" for url in expected),
                "unexpected system receiver URL, count or order")


def verify_document(case: dict, mode: str, snapshots: list, files: dict, observations: list) -> None:
    expected = [next(iter(row.items())) for row in case["steps"]
                if "record_browser_tabs" in row or "assert_browser_tabs" in row]
    require(len(snapshots) == len(expected) == 6, "missing or extra document snapshots")
    owner = None
    for row, (verb, args) in zip(snapshots, expected, strict=True):
        surface = row["surface"]
        require(row["verb"] == verb and row["label"] == args["label"] and row["mode"] == mode
                and surface["detached"] is False and len(row["tabs"]) == 1,
                "unexpected document surface or snapshot")
        if verb == "assert_browser_tabs":
            require(row["passed"] is True and digest(row["args"]) == digest(args),
                    "incorrect local tab evidence")
        tab = row["tabs"][0]
        current = (surface["windowId"], tab["id"])
        require(tab["kind"] == "local" and tab["phase"] == "ready" and tab["active"] is True
                and "browser-link.html" in tab["title"] and isinstance(tab["id"], str) and tab["id"]
                and (owner is None or owner == current), "the local owner changed or was not ready")
        owner = current

    filename = "browser-link.html"
    require(files["mode"] == mode and files["schema"] == "qa.file-open-fixture.v1"
            and all(re.fullmatch("[0-9a-f]{64}", files["files"][key])
                    for key in ("table.md", "browser-link.md", filename)),
            "expected the controlled Explorer fixtures")
    require(len(observations) == sum("assert_file_open_bytes" in row for row in case["steps"]) == 2,
            "missing local byte comparisons")
    for row in observations:
        sample = row["samples"][-1]
        require(row["mode"] == mode and row["passed"] is True
                and PureWindowsPath(row["path"]) == PureWindowsPath(files["root"]) / filename
                and sample["exists"] is True and sample["size"] > 0
                and sample["sha256"] == files["files"][filename],
                "the original document bytes were not retained")


def review(root: Path, frozen: dict, case: dict, identity: dict) -> dict:
    root = root.resolve(strict=True)
    receipt = json.loads(read(root / "runner_receipt.json", 16 * MIB))
    index = file_index(receipt)
    summary = json.loads(artifact(root, index, "summary.json", 64 * MIB))
    mode = verify_result(summary, receipt, frozen, case, identity)

    def content(filename: str) -> bytes:
        return artifact(root, index, CASE + "/" + filename)

    def records(filename: str) -> list:
        return [json.loads(line) for line in content(filename).splitlines()]

    validate_site(json.loads(content("browser-site-fixture.json")), mode,
                  content(ORIGIN_LOG), content(RECEIVER_LOG))
    verify_document(case, mode, records("browser-tab-snapshots.jsonl"),
                    json.loads(content("file-open-fixture.json")),
                    records("file-open-byte-observations.jsonl"))
    return {
        "case": CASE, "mode": mode, "steps": len(case["steps"]),
        "receiver": "browser-recorder" if mode == "browser" else "isolated-system-log",
        "deliveries": 9, "loopback_log_bytes": 0, "document_owners": 1,
        "run_exit_code": summary["exit_code"],
        "scope": "Supplemental case review only. An empty fixture log covers this loopback listener only.",
    }
