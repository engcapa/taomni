"""Verify original per-shard results and distinguish execution from strict case success."""
from __future__ import annotations

from collections import Counter
import hashlib
import json
from pathlib import Path
import re

from . import module_profile
from .ci_sharding import execution_workers, validate_partition
from .runner_receipt import verify_runner_receipt


def selection_digest(manifest: dict) -> str:
    return hashlib.sha256(json.dumps(manifest, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def validate_runner(entry: dict, summary: dict) -> None:
    image = summary.get("runner_image")
    if (not isinstance(image, dict) or image.get("label") != entry["runner"]
            or image.get("architecture") != entry["arch"]
            or type(summary.get("workers")) is not int or summary["workers"] != execution_workers(entry)
            or (entry["mode"] == "native" and summary["workers"] != 1)):
        raise ValueError("runner label, architecture or workers differ from selection")


def validate_native(manifest: dict, entry: dict, summary: dict, build: dict) -> str:
    builds = [b for b in manifest["builds"] if b["id"] == entry["build_id"]]
    if (len(builds) != 1 or builds[0]["arch"] != entry["arch"]
            or builds[0]["platform_key"] != entry["platform_key"]):
        raise ValueError("missing or mismatched selected native build")
    identity = summary.get("native_identity") or {}
    if (identity.get("identifier") != "com.taomni.app.qa"
            or identity.get("source_sha256") != manifest["identity"]["source_sha256"]
            or identity.get("profile") != builds[0]["profile"]
            or not re.fullmatch(r"[0-9a-f]{64}", identity.get("binary_sha256", ""))
            or any(identity[k] != build.get(k) for k in ("identifier", "source_sha256", "profile", "binary_sha256"))):
        raise ValueError("native binary identity differs from build/source/profile")
    if entry.get("desktop"):
        desktop = summary.get("desktop_identity", {})
        if desktop.get("ready") is not True or any(
                desktop.get(key) != value for key, value in entry["desktop"].items()):
            raise ValueError("native desktop profile/session differs from selection")
    return identity["binary_sha256"]


def complete_outcome(outcome: dict, codes: list[int]) -> bool:
    """A supervisor exit of zero alone cannot certify an interrupted case process."""
    code = outcome.get("runner_exit_code")
    if (outcome.get("stage") != "complete" or type(code) is not int or code not in (0, 1)
            or codes != [code]):
        return False
    case_code = outcome.get("case_result_exit_code", 0)
    return type(case_code) is int and case_code == code


def aggregate(manifest: dict, root: Path) -> dict:
    plan_digest = selection_digest(manifest)
    if "groups" in manifest:
        validate_partition(manifest["groups"], manifest["entries"])
    entries, failures = [], []
    build_hashes = {}
    for entry in manifest["entries"]:
        entry_root = root / entry["id"]
        group_id = entry.get("group_id", entry["id"])
        seen, totals = set(), Counter()
        errors = []
        codes = []
        summaries = sorted(entry_root.rglob("run-*/summary.json"))
        for path in summaries:
            try:
                raw = path.read_bytes()
                summary = json.loads(raw)
                receipt = json.loads(path.with_name("runner_receipt.json").read_text(encoding="utf-8"))
                if not verify_runner_receipt(receipt).get("valid"):
                    raise ValueError("invalid runner receipt")
                digest = "sha256:" + hashlib.sha256(raw).hexdigest()
                bindings = [a for a in receipt["artifacts"] if a.get("path") == "summary.json"]
                if (len(bindings) != 1 or bindings[0].get("sha256") != digest
                        or bindings[0].get("bytes") != len(raw)):
                    raise ValueError("receipt does not bind summary")
                if receipt.get("purpose") != entry["mode"] + "-runner":
                    raise ValueError("receipt mode differs")
                if (type(receipt.get("exitCode")) is not int or type(summary["exit_code"]) is not int
                        or receipt["exitCode"] != summary["exit_code"]):
                    raise ValueError("receipt exit code differs")
                if (summary.get("dry_run") is not False or not summary.get("identity_stable")
                        or summary.get("identity") != manifest["identity"]):
                    raise ValueError("stale, unstable or dry-run evidence")
                platforms = {"macOS", "Darwin"} if entry["platform"] == "macOS" else {entry["platform"]}
                if summary["mode"] != entry["mode"] or summary["platform"] not in platforms:
                    raise ValueError("wrong platform/mode")
                validate_runner(entry, summary)
                codes.append(summary["exit_code"])
                if entry["mode"] == "native":
                    build = json.loads((entry_root / "build-identity.json").read_text(encoding="utf-8"))
                    binary = validate_native(manifest, entry, summary, build)
                    if build_hashes.setdefault(entry["build_id"], binary) != binary:
                        raise ValueError("shards used different binaries for the same build")
                ids = [c["id"] for c in summary["cases"]]
                counts = Counter(c["status"] for c in summary["cases"])
                expected_totals = {"total": len(ids), **{k: counts[k] for k in ("passed", "failed", "skipped")}}
                if summary.get("totals") != expected_totals or set(counts) - {"passed", "failed", "skipped"}:
                    raise ValueError("summary totals/statuses disagree with case results")
                if len(ids) != len(set(ids)):
                    raise ValueError("duplicate case IDs inside summary")
                if seen.intersection(ids) or set(ids) != set(summary["selection"]["selected"]):
                    raise ValueError("duplicate/mismatched case results")
                if not set(ids).issubset(entry["selected_ids"]):
                    raise ValueError("unplanned case results")
                for case in summary["cases"]:
                    cid = case["id"]
                    if case.get("case_sha256") != entry["case_digests"][cid]:
                        raise ValueError(f"case identity mismatch: {cid}")
                    if manifest.get("module_profile"):
                        module_profile.verify_receipt(manifest["module_profile"], entry["mode"], case.get("module_profile"))
                    totals[case["status"]] += 1
                    if case["status"] != "passed":
                        message = (case.get("failure") or {}).get("message") or case.get("fixtures_skipped") or case["status"]
                        failures.append({"entry": entry["id"], "group_id": group_id, "case": cid, "message": message[:2500]})
                seen.update(ids)
            except (KeyError, ValueError, OSError, TypeError, AttributeError) as exc:
                errors.append(f"{path.relative_to(root)}: {exc}")
        if seen != set(entry["selected_ids"]):
            errors.append(f"missing results: {sorted(set(entry['selected_ids'])-seen)}")
        attachment_error = entry_root / "archive-error.txt"
        if attachment_error.is_file():
            errors.append(attachment_error.read_text(encoding="utf-8").strip())
        outcome = entry_root / "ci-outcome.json"
        try:
            actual = json.loads(outcome.read_text(encoding="utf-8"))
            if actual.get("head") != manifest["head"] or actual.get("entry") != entry["id"]:
                errors.append("execution head/entry differs")
            if (actual.get("selection_sha256") != plan_digest
                    or actual.get("run_id") != manifest.get("run_id")
                    or actual.get("attempt") != manifest.get("attempt")):
                errors.append("execution selection/run identity differs")
            if type(actual.get("exit_code")) is not int or actual["exit_code"] != 0:
                errors.append(str(actual.get("error") or "execution failed"))
            elif not errors and not complete_outcome(actual, codes):
                errors.append("execution incomplete or runner exit code differs from receipt")
            elif not errors and codes != [int(totals["failed"] > 0)]:
                # The hosted command does not use --require-pass. A skip on
                # its own is a strict case gap but has a normal zero exit.
                errors.append("hosted runner exit code disagrees with recorded case results")
        except (OSError, ValueError, TypeError, AttributeError):
            errors.append("missing execution outcome (build/setup/cancellation)")
        failures.extend({"entry": entry["id"], "group_id": group_id, "case": "infrastructure", "message": e[:2500]} for e in errors)
        entries.append({"id": entry["id"], "group_id": group_id, "selected": len(entry["selected_ids"]),
                        "linux_profile": entry.get("linux_profile", ""), "desktop": entry.get("desktop", {}),
                        "counts": dict(totals), "errors": errors})
    groups = {}
    for entry in entries:
        group = groups.setdefault(entry["group_id"], {"id": entry["group_id"], "selected": 0,
                                  "counts": Counter(), "errors": [], "shards": []})
        group["selected"] += entry["selected"]
        group["counts"].update(entry["counts"])
        group["errors"].extend(entry["errors"])
        group["shards"].append(entry["id"])
    infrastructure_errors = [
        {"entry": entry["id"], "message": error}
        for entry in entries
        for error in entry["errors"]
    ]
    return {"head": manifest["head"], "run_id": manifest.get("run_id"), "attempt": manifest.get("attempt"),
            "entries": entries, "groups": list(groups.values()), "build_hashes": build_hashes, "failures": failures,
            **({"paired_selection": manifest["paired_selection"]} if "paired_selection" in manifest else {}),
            "gaps": manifest["gaps"], "nightly": manifest.get("nightly"),
            "not_applicable": manifest.get("not_applicable", []),
            "unreviewed": manifest["unreviewed"],
            # `passed` remains a strict all-cases signal for consumers that
            # need it. `report_ok` is the workflow gate: case failures are
            # report content, while missing/invalid execution evidence is not.
            "passed": not failures,
            "report_ok": not infrastructure_errors,
            "infrastructure_errors": infrastructure_errors}
