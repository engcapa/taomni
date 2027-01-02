"""Keep recovery codes and pairing QR images out of QA failure artifacts."""
from contextlib import suppress
import json
from pathlib import Path


PRIVATE_CASES = frozenset({
    "TC-STORAGE-001", "TC-STORAGE-002", "TC-STORAGE-003", "TC-STORAGE-004", "TC-STORAGE-005",
    "TC-STORAGE-006", "TC-STORAGE-007", "TC-STORAGE-008", "TC-STORAGE-009",
    "TC-STORAGE-010", "TC-STORAGE-011", "TC-STORAGE-012", "TC-STORAGE-013", "TC-STORAGE-014",
    "TC-STORAGE-015", "TC-STORAGE-016", "TC-STORAGE-017",
    "TC-SYNC-009", "TC-UIC-DLG-storage-join-browser", "TC-UIC-DLG-storage-space-browser",
    "TC-UIC-DLG-storage-editor-browser",
})


def failure(index, verb):
    # A WebDriver exception or Playwright locator log can include the selected
    # DOM, even if the step itself doesn't read or compare any secret.
    return {"step_index": index, "verb": verb, "args": None, "artifacts": {},
            "message": "Storage security check failed. Sensitive diagnostics withheld."}


def _verification_alert(previous):
    """Classify known public UI messages without copying any WebDriver text."""
    selector = '[data-testid="storage-security-dialog"] [role="alert"]'
    expected = "Incorrect master password"
    if previous.get("verb") != "assert_text" or previous.get("args") != {
        "selector": selector, "contains": expected,
    }:
        return None
    alerts = {
        "AUTH_EXPIRED": "Local verification expired. Return to this window and verify your master password again.",
        "VAULT_LOCKED": "Unlock the vault first.",
        "STORAGE_BUSY": "Another storage task is running. Try again later.",
        "LOCAL_IO": "Check local file permissions and free space.",
        "EMPTY_ALERT": "",
    }
    for code, text in alerts.items():
        if previous.get("message") == (
            f"assert_text failed: {selector!r} did not contain {expected!r}; last text={text!r}"
        ):
            return code
    return None


def native_console(session, case_dir: Path):
    if case_dir.name in PRIVATE_CASES:
        return
    console = []
    with suppress(Exception):
        console = session.console_entries()
    (case_dir / "console.json").write_text(
        json.dumps(console[-500:], ensure_ascii=False, indent=1), encoding="utf-8",
    )


def native_diagnostics(case_dir: Path, report_root: Path, result: dict):
    if case_dir.name not in PRIVATE_CASES:
        from .native_diagnostics import collect
        collect(case_dir, report_root, failed=result["status"] == "failed")
        return
    if result.get("failure"):
        previous = result["failure"]
        result["failure"] = failure(previous.get("step_index"), previous.get("verb"))
        if case_dir.name == "TC-STORAGE-010" and (code := _verification_alert(previous)):
            result["failure"]["message"] += f" Alert category: {code}."
    if "session_cleanup_error" in result:
        result["session_cleanup_error"] = "Session cleanup failed"
    for error in result.get("fixture_cleanup_errors", []):
        error.pop("message", None)
