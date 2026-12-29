"""Check one completed local Native run before admitting its two Save artifacts."""

from dataclasses import dataclass
from hashlib import sha256
from pathlib import Path

from portable import CASE, CSV_NAME, JSON_NAME, document, require, validate_csv, validate_json


@dataclass(frozen=True)
class Export:
    path: Path
    body: bytes
    digest: str


def regular(path, directory):
    return path.resolve() == path and path.is_relative_to(directory) and path.is_file()


def artifact(directory, receipts, path, limit):
    require(regular(path, directory), "Unexpected artifact path")
    key = path.relative_to(directory).as_posix()
    record = receipts.get(key)
    require(record and path.stat().st_size == record["bytes"] <= limit, "Unrecorded artifact size")
    body = path.read_bytes()
    digest = sha256(body).hexdigest()
    require(record["sha256"] == "sha256:" + digest, "Artifact changed after execution")
    return Export(path, body, digest)


def saved_files(directory, receipts, binary):
    history = artifact(directory, receipts, directory / CASE / "native-file-dialogs.jsonl", 32768)
    actions = [document(line) for line in history.body.splitlines()]
    require(len(actions) == 3, "Expected exactly three Save dialogs")
    specs = [
        (15, "cancel", JSON_NAME, "export-taomni-sessions"),
        (20, "choose", JSON_NAME, "export-taomni-sessions"),
        (26, "choose", CSV_NAME, "export-sessions-as-csv"),
    ]
    result = []
    for row, (step, action, name, trigger) in zip(actions, specs, strict=True):
        require(row["passed"] is True and row["kind"] == "save" and row["action"] == action
                and row["title"] == "Save as" and row["step_index"] == step and row["application"] == str(binary)
                and row["transport"] == "X11 OS keyboard" and row["pid"] == actions[0]["pid"] > 0
                and row["trigger"] == f'[data-testid="context-menu-item-{trigger}"]',
                "Unexpected Save action, owner or transport")
        path = Path(row["path"])
        base = directory / "platform-workspaces"
        require(path.name == name and path.parent.parent.parent == base
                and path.parent.parent.name.startswith(CASE + "-")
                and path.parent.name.startswith("file-open-")
                and path.parent == Path(actions[0]["path"]).parent,
                "Unexpected Save destination")
        if action == "choose":
            result.append(artifact(directory, receipts, path, 4096))
    validate_json(result[0].body)
    validate_csv(result[1].body)
    return history, result


def verify_summary(summary, binary, build, identity, case_digest):
    require(summary["platform"] == "Linux" and summary["mode"] == "native"
            and summary["dry_run"] is False and summary["identity_stable"] is True
            and summary["identity"] == identity
            and summary["selection"] == {"requested": [CASE], "selected": [CASE], "not_selected": []}
            and summary["exit_code"] == 0
            and summary["totals"] == {"total": 1, "passed": 1, "failed": 0, "skipped": 0},
            "Expected a current, isolated Linux Native pass")
    case, = summary["cases"]
    require(case["id"] == CASE and case["status"] == "passed" and case["step_count"] == 49
            and not case["fixtures_skipped"] and not case["failure"]
            and case["case_sha256"] == case_digest, "Mismatched case")
    stamp = summary["native_identity"]
    require(stamp["binary"] == str(binary) and build["profile"] == "release"
            and build["identifier"] == "com.taomni.app.qa"
            and build["source_sha256"] == identity["source_sha256"]
            and all(stamp[k] == build[k] for k in ("identifier", "binary_sha256", "profile", "source_sha256")),
            "Expected the original QA release")


def checked_exports(root, directory):
    # Import the project's identity checks only in the outer runner.
    from native_build import qa_binary, verify_identity
    from qa_ui_auto.provenance import execution_identity, input_digest
    from qa_ui_auto.runner_receipt import verify_runner_receipt

    report = root / "qa-ui-auto-report"
    require(directory.is_absolute() and directory.resolve() == directory
            and directory.is_relative_to(report) and directory.name.startswith("run-"),
            "Use a run folder under qa-ui-auto-report")
    path = directory / "runner_receipt.json"
    require(regular(path, directory) and path.stat().st_size < 1024 * 1024, "Missing runner receipt")
    raw = path.read_bytes()
    receipt = document(raw)
    require(verify_runner_receipt(receipt)["valid"] and receipt["purpose"] == "native-runner"
            and receipt["exitCode"] == 0 and receipt["receiptId"] == "receipt-" + directory.name,
            "Invalid Native receipt")
    records = {record["path"]: record for record in receipt["artifacts"]}
    require(len(records) == len(receipt["artifacts"]), "Duplicate artifact")
    summary = artifact(directory, records, directory / "summary.json", 1024 * 1024)
    binary = qa_binary(release=True)
    build = verify_identity(binary)
    yaml, = (root / "qa-ui-auto-tests/cases").glob(CASE + "-*.testcase.yaml")
    case_digest = input_digest(yaml)
    identity = execution_identity(root)
    verify_summary(document(summary.body), binary, build, identity, case_digest)
    history, files = saved_files(directory, records, binary)
    record = {
        "run": directory.name,
        "runnerReceipt": sha256(raw).hexdigest(),
        "summary": summary.digest,
        "identity": identity,
        "case": case_digest,
        "binary": build["binary_sha256"],
        "dialogs": history.digest,
        "inputs": {x.path.name: x.digest for x in files},
    }
    return binary, files, record
