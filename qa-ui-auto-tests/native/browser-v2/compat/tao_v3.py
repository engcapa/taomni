"""From a clean Taomni checkout: python /path/to/tao_v3.py [--quick]."""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import uuid
import zipfile

BRANCH = "feat/browser-v3"
COMPAT = Path("qa-ui-auto-tests/native/browser-v2/compat")
CAMPAIGN = "TBV3-DESKTOP-01"


def now():
    return datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")


def git(*args):
    return subprocess.check_output(["git", *args], encoding="utf-8", errors="replace").strip()


def synchronize(report):
    report["stage"] = "locate-checkout"
    os.chdir(git("rev-parse", "--show-toplevel"))
    url = git("remote", "get-url", "origin")
    if not re.fullmatch(r"(?:https://github\.com/|(?:ssh://)?git@github\.com[:/])engcapa/taomni(?:\.git)?/?",
                        url, re.I):
        raise ValueError("Expected the engcapa/taomni origin on GitHub")
    report["stage"] = "clean-checkout"
    if git("status", "--porcelain", "--untracked-files=normal"):
        raise ValueError("Local changes found. Nothing was stashed or overwritten.")
    for state in ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-apply", "rebase-merge", "sequencer"):
        if Path(git("rev-parse", "--git-path", state)).exists():
            raise ValueError("Another Git operation is active")
    report["stage"] = "fetch"
    remote = "refs/remotes/origin/" + BRANCH
    git("fetch", "--no-tags", "origin", "refs/heads/" + BRANCH + ":" + remote)
    report["stage"] = "fast-forward-check"
    if git("branch", "--list", BRANCH):
        git("merge-base", "--is-ancestor", "refs/heads/" + BRANCH, remote)
        git("switch", "--no-overwrite-ignore", BRANCH)
    else:
        git("switch", "--no-overwrite-ignore", "-c", BRANCH, remote)
    report["stage"] = "pull"
    git("-c", "rebase.autoStash=false", "-c", "merge.autoStash=false", "pull",
        "--ff-only", "--no-rebase", "origin", BRANCH)
    head = git("rev-parse", "HEAD")
    if head != git("rev-parse", "FETCH_HEAD") or git("branch", "--show-current") != BRANCH:
        raise ValueError("HEAD does not match the requested remote revision")
    report["commit"] = head


def export(report, folder):
    raw = (json.dumps(report, indent=2, sort_keys=True) + "\n").encode()
    digest = hashlib.sha256(raw).hexdigest()
    path = folder / (report["runId"] + ".zip")
    tmp = path.with_suffix(".partial")
    with zipfile.ZipFile(tmp, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("report.json", raw)
        archive.writestr("SHA256SUMS", digest + "  report.json\n")
    tmp.replace(path)
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--quick", action="store_true", help="Skip the QA Core build and UI test")
    args = parser.parse_args()
    sys.dont_write_bytecode = True
    system = platform.system()
    arch = re.sub("[^a-zA-Z0-9_-]", "", platform.machine())[:24]
    report = dict(campaign=CAMPAIGN, branch=BRANCH, started=now(), system=system,
                  osVersion=platform.mac_ver()[0] if system == "Darwin" else platform.version(),
                  architecture=arch, python=platform.python_version(), mode="quick" if args.quick else "full",
                  status="blocked", stage="platform", results=[], evidence="local-only",
                  launcherSHA256=hashlib.sha256(Path(__file__).read_bytes()).hexdigest())
    folder = Path.home() / "Downloads"
    if not folder.is_dir() or not os.access(folder, os.W_OK):
        folder = Path.home()
    unique = uuid.uuid4().hex[:10]

    def save():
        report["runId"] = "-".join([CAMPAIGN, system, arch, report.get("commit", "preflight")[:12],
                                    report["started"], unique])
        report["updated"] = now()
        path = export(report, folder)
        print(f'[{report["status"]}] ZIP: {path}', flush=True)

    try:
        if system not in ("Windows", "Darwin") or sys.version_info < (3, 10):
            raise ValueError("Run with the project's Python 3.10+ on Windows or macOS")
        if os.getenv("CI") or os.getenv("GITHUB_ACTIONS"):
            raise ValueError("Local use only")
        synchronize(report)
        print(f'{CAMPAIGN} {system} {arch} {report["commit"]}', flush=True)
        report["stage"] = "load-tests"
        sys.path.insert(0, str(COMPAT.resolve()))
        import local_desktop
        import local_checks
        env = local_desktop.inspect(system)
        local_desktop.guard(env, os.environ)
        if env["commit"] != report["commit"] or local_desktop.ROOT != Path.cwd().resolve():
            raise ValueError("Checkout changed")
        report["status"] = "running"
        local_checks.run(report, save, args.quick)
        report["stage"] = "identity"
        if (git("rev-parse", "HEAD") != report["commit"] or git("status", "--porcelain")
                or git("branch", "--show-current") != BRANCH):
            raise ValueError("Checkout changed during validation")
        report["stage"] = "finished"
        states = {r["status"] for r in report["results"]}
        report["status"] = next((s for s in ("failed", "blocked", "partial") if s in states), "passed")
    except (Exception, KeyboardInterrupt) as exc:
        print(f'Blocked at {report["stage"]}: {exc}', file=sys.stderr)
        report.update(status="blocked", error=type(exc).__name__)
    finally:
        report["finished"] = now()
        save()
    return 0 if report["status"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
