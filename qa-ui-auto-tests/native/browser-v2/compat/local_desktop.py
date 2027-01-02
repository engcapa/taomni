"""Local desktop checks. Never stages a plugin, opens a public page or changes trust."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
SCRIPTS = ROOT / ".agents/skills/qa-ui-auto/scripts"


def cases(system):
    ids = ["004", "007", "008", "ACCESS-001", "LINK-001", "LINK-MARKDOWN-001"]
    if system == "Windows":
        ids.append("009")
    return sorted("TC-BV2-" + cid for cid in ids)


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def inspect(system):
    translated = False
    if system == "Darwin":
        translated = subprocess.run(["/usr/sbin/sysctl", "-in", "sysctl.proc_translated"],
                                    capture_output=True, text=True).stdout.strip() == "1"
    return dict(system=system, rosetta=translated, commit=git("rev-parse", "HEAD"),
                clean=not git("status", "--porcelain"))


def guard(data, env):
    if data["system"] not in ("Darwin", "Windows") or data["rosetta"]:
        raise ValueError("Use native Windows or macOS, without CPU translation")
    if not data["clean"]:
        raise ValueError("Choose a separate clean checkout")
    for name, value in env.items():
        if value and (name in ("CI", "GITHUB_ACTIONS", "QA_NATIVE_ARTIFACT", "TAOMNI_LOCAL_QA_MODULE_PINS")
                      or name.startswith(("TAOMNI_CEF_", "TAOMNI_QA_BROWSER_", "NEWMOB_", "TAOMNI_RUNNER_"))):
            raise ValueError("Use a fresh terminal without CI, comparison or profile overrides")


def check_receipt(folder, build, system, code):
    from qa_ui_auto.runner_receipt import verify_runner_receipt
    from qa_ui_auto.provenance import input_digest
    path, = folder.glob("run-*/summary.json")
    raw = path.read_bytes()
    result = json.loads(raw)
    receipt = json.loads(path.with_name("runner_receipt.json").read_bytes())
    binding, = (x for x in receipt["artifacts"] if x["path"] == "summary.json")
    ids = cases(system)
    rows = []
    for case in result["cases"]:
        if case["id"] not in ids or case["status"] not in ("passed", "failed", "skipped"):
            raise ValueError("Unexpected native case")
        source, = (ROOT / "qa-ui-auto-tests/cases").glob(case["id"] + "-*.testcase.yaml")
        if case["case_sha256"] != input_digest(source):
            raise ValueError("Stale native case")
        step = (case.get("failure") or {}).get("step_index")
        rows.append(dict(id=case["id"], status=case["status"], digest=case["case_sha256"],
                         failureStep=step if type(step) is int else None))
    native = result["native_identity"]
    if not (result["mode"] == "native" and result["platform"] == system and result["workers"] == 1
            and result["identity_stable"] is True and result["dry_run"] is False
            and result["selection"]["selected"] == ids and sorted(row["id"] for row in rows) == ids
            and all(re.fullmatch("[0-9a-f]{64}", build[key]) for key in ("source_sha256", "binary_sha256"))
            and native["identifier"] == build["identifier"] == "com.taomni.app.qa"
            and native["profile"] == build["profile"] == "release"
            and native["source_sha256"] == build["source_sha256"] == result["identity"]["source_sha256"]
            and native["binary_sha256"] == build["binary_sha256"]
            and receipt["purpose"] == "native-runner" and verify_runner_receipt(receipt)["valid"]
            and binding["bytes"] == len(raw) and binding["sha256"] == "sha256:" + hashlib.sha256(raw).hexdigest()
            and code in (0, 1) and code == result["exit_code"] == receipt["exitCode"]):
        raise ValueError("Inconsistent or stale native report")
    return dict(cases=rows, summaryDigest=binding["sha256"], binaryDigest=build["binary_sha256"],
                sourceDigest=build["source_sha256"], exitCode=code,
                passed=code == 0 and result["totals"]["passed"] == len(ids)
                and all(row["status"] == "passed" for row in rows))


def core(system):
    sys.path.insert(0, str(SCRIPTS))
    from native_build import build_qa, verify_identity
    binary = build_qa(release=True)
    build = verify_identity(binary)
    if build["identifier"] != "com.taomni.app.qa" or build["profile"] != "release":
        raise ValueError("Only a verified QA Release Core may run")
    driver = dict(host="127.0.0.1", port=4444, startup_timeout=60, isolate_app_data=True)
    if system == "Windows":
        driver["native_driver"] = shutil.which("msedgedriver.exe")
        if not driver["native_driver"] or not shutil.which("tauri-driver"):
            raise ValueError("Install matching WebView2 and Tauri drivers")
    parent = ROOT / "qa-ui-auto-report"
    parent.mkdir(exist_ok=True)
    if parent.resolve() != parent:
        raise ValueError("Unexpected report directory")
    folder = Path(tempfile.mkdtemp(prefix="local-core-", dir=parent))
    config = folder / "config.yaml"
    config.write_text(json.dumps(dict(app=dict(mode="native", native_binary=str(binary),
                                              base_url="http://tauri.localhost"),
                                      worker=dict(parallel=1), webdriver=driver,
                                      report=dict(dir=str(folder), keep_runs=0))), encoding="utf-8")
    code = subprocess.run([sys.executable, "-B", "-m", "qa_ui_auto", "run", "--mode", "native",
                           "--config", str(config), "--require-pass", "--filter", ",".join(cases(system))],
                          cwd=ROOT, env=dict(os.environ, PYTHONPATH=str(SCRIPTS))).returncode
    return check_receipt(folder, build, system, code)
