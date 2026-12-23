"""Read the exact case projection, platform acknowledgement, and (Linux) receiving process independently."""
import json
from pathlib import Path
import platform
import re
from .deadline import budget_time as time
from .html_handoff_receiver import CASE, NAME, ORIGINAL
from .steps import StepError

PREFIX = re.compile(rb"^\[\d{4}-\d{2}-\d{2}\]\[\d{2}:\d{2}:\d{2}\]"
                    rb"\[taomni::qa::external_handoff\]\[INFO\] qa-html-system-handoff (.*)$")
ALLOWED = {"ready", "requested-original", "requested-other", "platform-accepted", "refused", "intercepted"}


def native_phases(profile):
    folder = Path(profile) / "com.taomni.app.qa" / "logs"
    if not folder.is_dir() or folder.resolve() != folder:
        return []
    files = sorted(folder.glob("*.log"), key=lambda p: p.stat().st_mtime_ns)
    phases = []
    if len(files) > 50:
        raise StepError("Unexpected number of isolated QA log files")
    for path in files:
        if path.resolve() != path or not path.is_file() or path.stat().st_size > 32 * 1024 * 1024:
            raise StepError("Unsafe or oversized isolated QA log")
        with path.open("rb") as stream:
            for line in stream:
                # Accept only messages from the real application's logger; never expose source lines.
                if match := PREFIX.fullmatch(line.rstrip(b"\r\n")):
                    phase = match[1].decode("ascii", "replace")
                    phases.append(phase if phase in ALLOWED else "unknown")
                    if len(phases) > 6:
                        return phases
    return phases


def assert_handoff(ctx, expected, *, mode):
    fc = ctx if mode == "browser" else ctx.fixture_context
    if fc.case_id != CASE or expected not in ("cancelled", "confirmed"):
        raise StepError("System handoff observation is fixed to the registered local HTML case")
    confirm = expected == "confirmed"
    until = time.monotonic() + 5
    while True:
        if mode == "browser":
            # Do not coerce a missing projection, wrong target, or duplicate into success.
            actual = ctx.page.evaluate("() => window.__taomniExternalOpens")
            passed = actual == ([ORIGINAL] if confirm else [])
            facts = {"browserProjection": "exact" if passed else "missing-or-mismatch"}
        else:
            profile = fc.values.get("_html_system_profile")
            if not profile:
                raise StepError("No run-owned native system handoff observer")
            phases = native_phases(profile)
            passed = phases == (["ready", "requested-original", "platform-accepted"] if confirm else ["ready"])
            facts = {"application": phases}
            if platform.system() == "Linux":
                record = Path(ctx.case_dir) / NAME
                if record.resolve() != record or not record.is_file() or record.stat().st_size > 128:
                    raise StepError("Missing or invalid isolated Linux receiving-process record")
                data = record.read_bytes()
                received = data == (b"ready\nreceived-original\n" if confirm else b"ready\n")
                passed = passed and received
                facts["linuxRegisteredReceiver"] = "exact" if received else "missing-or-mismatch"
        if passed or time.monotonic() >= until:
            entry = {"schema": "qa.local-html-system-handoff.v1", "expected": expected, "mode": mode,
                     "passed": passed, **facts}
            with (Path(ctx.case_dir) / "html-system-handoff.jsonl").open("a", encoding="utf-8") as f:
                f.write(json.dumps(entry) + "\n")
            if not passed:
                raise StepError(f"System handoff {expected}: no exact {mode} evidence ({facts})")
            return f"verified {expected} system handoff: {mode}"
        time.sleep(0.1)
