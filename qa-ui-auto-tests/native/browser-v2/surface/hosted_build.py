"""Compile and link the candidate. Only explicit blank diagnostics launch CEF."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile
from urllib.parse import quote

from bundle_inventory import inventory, inspect_binary
from sdk import VERSION, PINS, extract

SURFACE = Path(__file__).resolve().parent
HOSTS = {
    "linux64": ("Linux", "x86_64"),
    "macosarm64": ("Darwin", "arm64"),
    "macosx64": ("Darwin", "x86_64"),
}


def fetch(directory: Path, sdk: str) -> Path:
    name = f"cef_binary_{VERSION}_{sdk}_minimal.tar.bz2"
    url = "https://cef-builds.spotifycdn.com/" + quote(name, safe="")
    subprocess.run([
        "curl", "--fail", "--show-error", "--silent", "--proto", "=https",
        "--max-filesize", str(PINS[sdk][0]), "--max-time", "420",
        "--retry", "2", "--output", directory / name, url,
    ], check=True)
    return extract(directory, sdk, directory / "verified", headers=False)


def build(source: Path, target: Path, flags: list[str], test: str | None = None):
    subprocess.run(["cmake", "-S", source, "-B", target,
                    "-DCMAKE_BUILD_TYPE=Release", *flags], check=True)
    subprocess.run(["cmake", "--build", target, "--parallel", "3"], check=True)
    if test:
        subprocess.run(["ctest", "--test-dir", target, "--no-tests=error",
                        "--output-on-failure", "-R", f"^{test}$"], check=True)


def check_blank(root: Path, cef: Path, sdk: str, record: dict) -> bool:
    from hosted_blank import run
    from mac_graphics import AngleUnavailable, blockers

    try:
        run(root, cef, sdk, record)
    except AngleUnavailable:
        # Keep a device limitation distinct from a completed lifecycle and
        # from every build, codesign, readback or runtime failure.
        if (sdk not in {"macosx64", "macosarm64"} or record["system"] != "Darwin"
                or record["graphics"] != "angle" or record["cefLaunched"] is not False
                or "blank" in record or "blankRuns" in record):
            raise
        reasons = record["metal"]["blockers"]
        if not reasons or reasons != blockers(record["metal"]) or "metal-readback" in reasons:
            raise
        record["macosAngle"] = {"status": "unavailable", "blocksRelease": False,
                                "reasons": reasons}
        message = f"macOS ANGLE unavailable on {sdk} ({', '.join(reasons)}). Validation skipped, release unaffected."
        print("::warning title=macOS ANGLE unavailable::" + message)
        if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
            with Path(summary).open("a", encoding="utf8") as stream:
                print(message, file=stream)
        return False
    record["completed"].append("blank_lifecycle")
    return True


def main(sdk: str):
    if os.environ.get("GITHUB_ACTIONS") != "true":
        raise RuntimeError("hosted build only")
    temp = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    output = temp / "browser-build-results"
    output.mkdir()
    record = {
        "head": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
        "image": os.environ.get("ImageVersion"), "sdk": sdk, "version": VERSION,
        "expectedSha256": PINS[sdk][1], "passed": False, "cefLaunched": False,
        "system": platform.system(), "machine": platform.machine(), "completed": [],
    }
    try:
        if (record["system"], record["machine"]) != HOSTS[sdk]:
            raise RuntimeError("runner does not match candidate")
        with tempfile.TemporaryDirectory(dir=temp) as scratch:
            root = Path(scratch)
            build(SURFACE.parent / "transport", root / "pipes", [], "browser_transport")
            record["completed"].append("browser_transport")
            cef = fetch(root, sdk)
            record["completed"].append("verified_sdk")
            flags = [f"-DCEF_ROOT={cef}"]
            blank = os.environ.get("QA_BLANK") == "1"
            cpu = os.environ.get("QA_CPU") == "1"
            if cpu:
                if sdk not in {"linux64", "macosx64"} or not blank:
                    raise RuntimeError("CPU comparison requires the x64 blank probe")
                flags.append("-DTAO_CPU_BLANK=ON")
            record["graphics"] = "cpu-blank" if cpu else "angle"
            if blank:
                flags.append("-DTAO_BLANK_ONLY=ON")
            if sdk != "linux64":
                flags.append(f"-DCMAKE_OSX_ARCHITECTURES={platform.machine()}")
            build(SURFACE, root / "surface", [*flags, "-DUSE_SANDBOX=ON", "-DTAO_CHECK_ENGINE_LINK=ON"],
                  "surface_commands")
            library = "libtao_engine_check.so" if sdk == "linux64" else "libtao_engine_check.dylib"
            probe = root / "surface/link-check" / library
            record["engineLinkSha256"] = inspect_binary(probe, sdk, library=True)
            record["completed"].extend(["tao_browser_page", "tao_engine_check"])
            record["completed"].append("surface_commands")
            record["executables"] = inventory(root / "surface", sdk)
            record["completed"].append("native_inventory")
            if blank and not check_blank(root, cef, sdk, record):
                return
        record["passed"] = True
    finally:
        (output / "build.json").write_text(json.dumps(record, indent=2), encoding="utf8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sdk", choices=sorted(PINS))
    main(parser.parse_args().sdk)
