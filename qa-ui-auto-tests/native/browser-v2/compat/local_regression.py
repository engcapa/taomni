"""Run the §6.3 Core and legacy regression set on a disposable Linux seat."""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import sys

from local_session import ROOT, SCRIPTS, execute, require

CORE = (
    "TC-BV2-001", "TC-BV2-004", "TC-BV2-007", "TC-BV2-008", "TC-BV2-009", "TC-BV2-027",
    "TC-BV2-ACCESS-001", "TC-BV2-LINK-MARKDOWN-001", "TC-BV2-OFFLINE-NAV-001",
    "TC-BV2-AGENT-OFF-001", "TC-BV2-LINK-001", "TC-BV2-APP-PROXY-002", "TC-BV2-APP-PROXY-003",
    "TC-FILE-OPEN-009", "TC-FILE-OPEN-010", "TC-UIC-041-core-proxy-editing", "TC-MODULES-019",
)
HISTORICAL = {
    "TC-BV2-UPGRADE-001": "TAOMNI_QA_BROWSER_V0613",
    "TC-BV2-UPGRADE-002": "TAOMNI_QA_BROWSER_PRE_V2",
}
PROTOTYPES = {
    "TC-BV2-010": "TAOMNI_QA_CEF_LINUX",
    "TC-BV2-011": "TAOMNI_QA_CEF_LINUX",
    "TC-BV2-SDK-001": "TAOMNI_QA_CEF_SDK",
}
REGISTERED = (*CORE, *HISTORICAL, *PROTOTYPES)


def environment(ids, env):
    require(ids and len(set(ids)) == len(ids) and set(ids) <= set(REGISTERED),
            "Only unique, registered Native regression IDs may run")
    result = {}
    for cid in ids:
        key = HISTORICAL.get(cid) or PROTOTYPES.get(cid)
        if key:
            require(env.get(key), f"Missing independent input for {cid}")
            result[key] = env[key]
    return result


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--output", type=Path, required=True)
    cli.add_argument("--include", action="append", choices=REGISTERED)
    args = cli.parse_args()
    from campaign import check_scope
    check_scope("core")
    require(sys.platform == "linux" and not os.getenv("GITHUB_ACTIONS") and os.getuid() != 0,
            "This is a local, unprivileged regression runner")
    ids = tuple(args.include or CORE)
    environment(ids, os.environ)
    output = args.output.resolve()
    if set(ids) & HISTORICAL.keys():
        # The historical writer independently requires an owned in-project
        # report. Reject filesystems which cannot protect its temporary data.
        require(output.is_relative_to(ROOT / "qa-ui-auto-report"),
                "Choose a private output under qa-ui-auto-report for historical tests")
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    require(output.stat().st_mode & 0o077 == 0, "Report storage needs private POSIX permissions")
    env = dict(os.environ, PYTHONPATH=str(SCRIPTS), PYTHONDONTWRITEBYTECODE="1")
    subprocess.run([sys.executable, "-B", SCRIPTS / "native_build.py", "--release"],
                   cwd=ROOT, env=env, check=True)
    execute("core", ids, output, env)


if __name__ == "__main__":
    main()
