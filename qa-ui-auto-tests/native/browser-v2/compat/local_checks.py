"""Run independent local stages and export only bounded, structured results."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

from local_desktop import HERE, ROOT, SCRIPTS, core


def schedule(system):
    yield "media-gates", "03", HERE, ["test_capture_policy"]
    if system == "Darwin":
        yield "darwin-udp-bundle", "02 05", HERE, ["test_macos_bundle"]
        yield "devtools-launch", "06", HERE, ["test_devtools_navigation"]
        yield "appkit-consent", "04 05", SCRIPTS, ["test_browser_compat_macos", "test_browser_compat_macos_trust"]
    else:
        yield "session-pipes", "05 06", HERE, ["test_windows_contracts.LocalPipeTests"]
        yield "chrome-acl-origin", "02 05", HERE, ["test_windows_chrome_install", "test_windows_origin"]
        yield "windows-identity", "04 05 06", SCRIPTS, [
            "test_browser_compat_windows", "test_browser_compat_windows_consent",
            "test_browser_compat_windows_identity", "test_windows_editor_input"]
    yield "media-turn", "03", SCRIPTS, ["test_browser_compat_media", "test_browser_compat_meeting"]
    yield "public-retirement", "02 05", SCRIPTS, ["test_browser_public"]
    yield "renderer", "01 03 06 07", ROOT, []
    yield "native-routing", "02 03 04 05 06 07", ROOT, []


def summarize(row, output):
    # No raw subprocess output, screenshot, command line, env or personal path in the archive.
    row["codes"] = sorted(set(re.findall(r"\b(?:E\d{4}|C\d{4}|LNK\d{4}|ENOENT|ModuleNotFoundError|"
                                         r"TimeoutExpired|FileNotFoundError|AssertionError|ImportError)\b", output)))[:16]
    row["failures"] = re.findall(r"^(?:FAIL|ERROR): (test\w{0,150})\b|^test ([\w:]{1,160}) \.\.\. FAILED$",
                                 output, re.M)
    row["failures"] = [a or b for a, b in row["failures"][:32]]
    if row["id"] == "native-routing":
        counts = re.findall(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", output, re.M)
        row["tests"] = sum(int(n) for group in counts for n in group)
        row["skipped"] = sum(int(group[2]) for group in counts)
    elif row["id"] != "renderer":
        match = re.search(r"^Ran (\d+) tests? in ", output, re.M)
        row["tests"] = int(match[1]) if match else 0
        row["skipped"] = len(re.findall(r" \.\.\. skipped ", output))
    if row["exitCode"] != 0 or not row.get("tests"):
        row["status"] = "blocked" if (not row.get("tests") or "ModuleNotFoundError" in row["codes"]) else "failed"
    else:
        row["status"] = "partial" if row["skipped"] else "passed"


def execute(row, cwd, names, system):
    env = dict(os.environ, PYTHONPATH=str(SCRIPTS), PYTHONUTF8="1", PYTHONDONTWRITEBYTECODE="1")
    with tempfile.TemporaryDirectory() as tmp:
        result = Path(tmp) / "vitest.json"
        if names:
            cmd = [sys.executable, "-B", "-m", "unittest", "-v", *names]
        elif row["id"] == "native-routing":
            feature = "posix-cef-candidate" if system == "Darwin" else "windows-cef-candidate"
            cmd = ["cargo", "test", "--locked", "--manifest-path", "src-tauri/Cargo.toml",
                   "-p", "taomni-browser-routing", "-p", "taomni-plugin-tao-browser",
                   "--features", "taomni-plugin-tao-browser/" + feature, "--lib", "--", "--test-threads=1"]
        else:
            cmd = ["node", "node_modules/vitest/vitest.mjs", "run", "src-tauri/plugins/tao-browser/renderer",
                   "--reporter=json", "--outputFile", str(result)]
        p = subprocess.run(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           encoding="utf-8", errors="replace", timeout=2700)
        row["exitCode"] = p.returncode
        if result.exists() and row["id"] == "renderer":
            data = json.loads(result.read_bytes())
            row.update(tests=int(data["numTotalTests"]), skipped=int(data["numPendingTests"]) + int(data["numTodoTests"]))
        summarize(row, p.stdout)
        if row["status"] == "failed" or row["status"] == "blocked":
            print(p.stdout[-2400:], file=sys.stderr)


def run(report, save, quick):
    system = report["system"]
    plan = list(schedule(system))
    if not quick:
        plan.append(("native-core", "01 05", ROOT, []))
    for key, tasks, cwd, names in plan:
        report["stage"] = key
        row = dict(id=key, tasks=["TASK-C" + v for v in tasks.split()], modules=names, status="blocked")
        report["results"].append(row)
        print(f"[{key}] starting", flush=True)
        start = time.monotonic()
        try:
            if key == "native-core":
                row.update(core(system))
                row["status"] = "passed" if row["passed"] else "failed"
                if not row["passed"] and all(c["status"] != "failed" for c in row["cases"]):
                    row["status"] = "blocked"
            elif key == "media-gates" and system == "Windows" and not shutil.which("cl.exe"):
                row["error"] = "missing-msvc-developer-shell"
            else:
                execute(row, cwd, names, system)
        except Exception as exc:
            row["error"] = type(exc).__name__
            print(str(exc), file=sys.stderr)
        row["seconds"] = round(time.monotonic() - start, 2)
        print(f'[{key}] {row["status"]}', flush=True)
        save()
