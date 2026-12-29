"""Hosted opt-in only. Never install, import, launch or terminate a distribution."""

import json
import os
from pathlib import Path
import subprocess
import sys


TEST = "native_windows_wsl_distributions_match_the_preinstalled_fixture_and_are_never_replayed"
CATALOG = r"Software\Microsoft\Windows\CurrentVersion\Lxss"


def registered() -> list[str]:
    import winreg

    names = []
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, CATALOG) as root:
        count = winreg.QueryInfoKey(root)[0]
        if not 1 <= count <= 64:
            raise RuntimeError("Expected a bounded, nonempty disposable WSL inventory")
        for index in range(count):
            with winreg.OpenKey(root, winreg.EnumKey(root, index)) as entry:
                name, kind = winreg.QueryValueEx(entry, "DistributionName")
                if kind != winreg.REG_SZ or not name or name in names:
                    raise RuntimeError("Invalid disposable distribution registration")
                names.append(name)
    return sorted(names)


def decode(output: bytes) -> list[str]:
    if output.startswith(b"\xff\xfe") or b"\0" in output:
        text = output.decode("utf-16-le").removeprefix("\ufeff")
    else:
        text = output.decode("utf-8-sig")
    return sorted(line for line in text.splitlines() if line)


def query(*flags: str) -> list[str]:
    exe = Path(os.environ["SystemRoot"]) / "System32" / "wsl.exe"
    result = subprocess.run(
        [str(exe), "--list", *flags, "--quiet"],
        timeout=30, check=True, capture_output=True, stdin=subprocess.DEVNULL,
    )
    if result.stderr or len(result.stdout) > 65536:
        raise RuntimeError("WSL returned diagnostics or excessive output")
    return decode(result.stdout)


def snapshot() -> tuple[list[str], list[str]]:
    expected = registered()
    if expected != query():
        raise RuntimeError("WSL and the current user's registrations disagree")
    running = query("--running")
    if not set(running).issubset(expected):
        raise RuntimeError("Unexpected running distribution")
    return expected, running


def main() -> None:
    if sys.platform != "win32" or os.getenv("RUNNER_OS") != "Windows" or os.getenv("GITHUB_ACTIONS") != "true":
        raise SystemExit("Requires a hosted disposable Windows environment")
    before = snapshot()
    if len(before[0]) == len(before[1]):
        raise RuntimeError("The fixture must contain a stopped distribution")
    try:
        result = subprocess.run(
            ["cargo", "test", "--locked", "--lib", TEST, "--", "--ignored", "--test-threads=1"],
            check=True, timeout=600, capture_output=True,
            env={**os.environ, "TAOMNI_QA_WSL_EXPECTED": json.dumps(before[0])},
        )
        output = result.stdout.decode("utf-8", errors="replace")
        if output.count(f"::{TEST} ... ok") != 1 or "test result: ok. 1 passed; 0 failed; 0 ignored" not in output:
            raise RuntimeError("The WSL fixture did not run exactly once")
        print(output)
    finally:
        if snapshot() != before:
            raise RuntimeError("WSL registrations or the running set changed")
    print(f"Matched {len(before[0])} WSL registrations and unchanged running set on {os.environ['GITHUB_SHA']}")


if __name__ == "__main__":
    main()
