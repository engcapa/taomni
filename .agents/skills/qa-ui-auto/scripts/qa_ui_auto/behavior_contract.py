"""Validate authored behavior-to-step mappings and attach actual execution evidence.

This checks traceability, not completeness of the requirements or visual quality.
Draft contracts are deliberately distinguishable from reviewed contracts.
"""
from __future__ import annotations

from typing import Any

import argparse
from functools import lru_cache
import re
import json
from pathlib import Path

import yaml


def is_check(step: dict) -> bool:
    verb, args = next(iter(step.items()))
    if verb == "module_upgrade_probe":
        return isinstance(args, dict) and args.get("phase") in {
            "preflight", "pending", "repeat", "after-first-install", "vnc-retained",
            "rdp-pins-retained", "rdp-sessions-retained", "rdp-legacy-restore-applied", "legacy-restore-applied",
        }
    if verb == "module_execution_probe":
        return isinstance(args, dict) and args.get("phase") in {"rejected", "recovered"}
    if verb == "module_marketplace_probe":
        return isinstance(args, dict) and args.get("phase") in {
            "no-download", "downloaded", "installed", "rejected", "legacy-installed", "legacy-uninstalled",
            "new-available", "new-dismissed", "legacy-new-available", "old-enabled", "updated-disabled", "old-disabled",
            "updated-enabled", "failed-update", "rolled-back-enabled", "removed-before-update",
        }
    if verb == "module_download_probe":
        return isinstance(args, dict) and args.get("phase") in {"advance-background", "cancelled", "recovered", "proxy-failed", "completed", "forgotten"}
    if verb == "module_restore_probe":
        return isinstance(args, dict) and args.get("phase") in {"running-archive", "disabled-archive", "retained-archive", "reject-password", "staged", "restored", "restart-persisted", "ui-restored"}
    if verb in {"native_confirm_restore_relaunch", "native_confirm_mfa_upgrade_relaunch"}:
        return True  # One UI click plus independent process/isolation/reattachment checks.
    if verb == "module_live_backup_probe":
        return isinstance(args, dict) and args.get("phase") in {"first-archive", "second-archive", "after-restart"}
    if verb == "module_backup_probe":
        return isinstance(args, dict) and args.get("phase") in {"disabled-archive", "retained-archive", "unchanged"}
    if verb == "module_signed_probe":
        return isinstance(args, dict) and args.get("phase") in {"installed", "enabled", "disabled", "invalid", "uninstalled", "retained", "installed-data", "deleted"}
    if verb == "viewer_raster":
        return isinstance(args, dict) and args.get("action") == "clipboard"
    if verb == "file_clipboard":
        return args.get("action") == "assert"
    if verb == "craft_toolbar_open_command":
        return args.get("action") == "assert"
    if verb == "system_file_paste":
        return True  # Real action plus independent exact target byte/tree check.
    if verb in {"tao_real_provider_scenarios", "tao_real_provider_documents", "tao_real_provider_expanded"}:
        return True  # UI actions plus native completion/context/draft/Stop oracles.
    if verb == "terminal_rendering_probe":
        return True
    if verb == "linux_workspace_html_read":
        return args in ("pending", "release", "settled")
    if verb == "measure_workspace_file_open":
        return True
    if verb == "native_menu":
        return "enabled" in args or "checked" in args
    if verb.startswith("assert_") or verb in {"craft_ribbon_menu", "drawio_geometry", "wait_for", "native_editor_performance", "native_save_reader_lock", "native_terminal_burst", "mobile_service_probe", "mobile_browser_probe", "parity005_wait_pending"}:
        return True
    if verb == "eval_readonly":
        return args.get("expect_truthy", True) or "contains" in args
    if verb == "save_race_trace":
        return any(args.get(k) for k in (
            "expect_contains", "expect_events", "require_ack_hashes", "require_settled_kind"))
    if verb == "parity005_trace":
        return any(key in args for key in ("fetch", "resolve", "pending"))
    if verb == "parity005_native_trace":
        return "phase" in args
    if verb in {"parity008_trace", "parity009_trace"}:
        return bool(args)
    if verb in {"mail_multi_instance_probe", "servers_multi_instance_probe", "mail_storage_assert", "mail_performance_probe", "mail_server_assert_list_matches", "mail_server_assert_sync_transport", "mail_server_assert_mutations", "mail_server_assert_folder_count", "mail_server_assert_idle_clients",
                "mail_server_assert_smtp_contains", "mail_server_assert_caldav_contains"}:
        return True
    if verb == "parity007_trace":
        return any(key in args for key in ("requests", "resolves", "symbols", "prepares", "renames", "pending"))
    if verb == "parity007_java_oracle":
        return bool(args.get("expected"))
    if verb == "native_screenshot_scenario":
        return bool(args.get("scenario"))
    if verb == "native_window_drag":
        return bool(args.get("dx") or args.get("dy"))
    if verb == "rdp_probe":
        # A foreground probe asserts its exit code and report expectations.
        return not args.get("background") and ("expect" in args or "expect_exit" in args)
    if verb == "rdp_probe_wait":
        return "expect" in args or "expect_exit" in args
    if verb == "rdp_canvas_assert":
        return bool(args.get("points"))
    if verb == "host_copy_file":
        return bool(args.get("expect"))
    if verb == "host_mstsc":
        return args.get("action") == "capture" and bool(args.get("expect_pattern"))
    if verb == "host_clipboard":
        return args.get("action") in {"assert", "quiet"}
    return False


@lru_cache(maxsize=1)
def standard_ids() -> set[str]:
    standard = Path(__file__).resolve().parents[5] / "docs-feature/ui-standard/UI-STANDARD.md"
    ids = re.findall(r"^\| (UI-[A-Z0-9]+-[0-9]{2}[a-z]?) \|", standard.read_text(encoding="utf-8"), re.M)
    if not ids or len(set(ids)) != len(ids):
        raise ValueError("UI-STANDARD must define unique rule IDs in the first table column")
    return set(ids)


def validate_contract(doc: dict, *, require_review: bool = False) -> list[str]:
    contract = doc.get("verification")
    if not contract:
        return ["missing verification contract"] if require_review or doc.get("ui_standard") else []
    errors = []
    declared = set(doc.get("ui_standard", []))
    mapped = {rule for req in contract["requirements"] for rule in req.get("ui_standard", [])}
    if declared != mapped:
        errors.append("ui_standard must equal the union of requirement rule IDs")
    if declared or mapped:
        unknown = (declared | mapped) - standard_ids()
        if unknown:
            errors.append(f"unknown UI-STANDARD rules: {sorted(unknown)}")
    steps = doc["steps"]
    if require_review and contract["review"] != "reviewed":
        errors.append("verification contract still needs semantic review")
    ids = set()
    for req in contract["requirements"]:
        prefix = req["id"]
        if prefix in ids:
            errors.append(f"duplicate requirement {prefix}")
        ids.add(prefix)
        refs = req["actions"] + req["results"] + [c["step"] for c in req["checkpoints"]]
        if any(i < 1 or i > len(steps) for i in refs):
            errors.append(f"{prefix}: step reference outside 1..{len(steps)}")
            continue
        checkpoints = {c["step"] for c in req["checkpoints"]}
        for i in checkpoints | set(req["results"]):
            if not is_check(steps[i - 1]):
                errors.append(f"{prefix}: step {i} is not an asserting observation")
        if not set(req["results"]) <= checkpoints:
            errors.append(f"{prefix}: results must name explained checkpoints")
        if req["actions"] and max(req["results"]) <= max(req["actions"]):
            errors.append(f"{prefix}: no result after the last claimed action")
    return errors


def execution_contract(contract: dict, result: dict, *, dry_run: bool) -> dict:
    executed = {s["index"]: s.get("status", "unknown") for s in result.get("step_timings", [])}
    requirements = []
    for req in contract.get("requirements", []):
        refs = sorted(set(req["actions"] + [c["step"] for c in req["checkpoints"]]))
        evidence = [{"step": i, "status": "unrun" if dry_run else executed.get(i, "unrun")} for i in refs]
        statuses = {e["status"] for e in evidence}
        status = "passed" if statuses == {"passed"} else "failed" if "failed" in statuses else "unrun"
        requirements.append({"id": req["id"], "requirement": req["requirement"],
                             "ui_standard": req.get("ui_standard", []), "results": req["results"],
                             "status": status, "evidence": evidence})
    return {"review": contract.get("review", "missing"), "requirements": requirements,
            "visual": contract.get("visual", []), "native": contract.get("native", []),
            "note": "Boundary checklists are not execution passes; screenshots require visual review."}


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cases", type=Path, default=Path("qa-ui-auto-tests/cases"))
    parser.add_argument("--gate", action="store_true", help="require reviewed contracts for every selected case")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    from .testcase import validate_doc
    rows = []
    for path in sorted(args.cases.rglob("*.testcase.yaml")):
        doc = yaml.safe_load(path.read_text(encoding="utf-8"))
        errors = validate_doc(doc, source=str(path))
        if not errors:
            errors = validate_contract(doc, require_review=True)
        rows.append({"id": doc.get("id"), "path": str(path), "errors": errors})
    errors = sum(bool(row["errors"]) for row in rows)
    report = {"total": len(rows), "reviewed": len(rows) - errors, "gaps": errors, "cases": rows}
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    else:
        print(f"Behavior contracts: {len(rows) - errors}/{len(rows)} reviewed; {errors} gaps")
        for row in rows:
            for error in row["errors"]:
                print(f"  {row['id']}: {error}")
    return int(args.gate and (errors > 0 or not rows))


if __name__ == "__main__":
    raise SystemExit(main())
