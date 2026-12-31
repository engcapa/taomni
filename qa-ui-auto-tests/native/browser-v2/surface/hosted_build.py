"""Compile the candidate and link the QA surface. Never launch a CEF binary."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import tempfile
from urllib.parse import quote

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


def inventory(target: Path, sdk: str) -> dict[str, str]:
    name = "taomni_cef_qa"
    if sdk == "linux64":
        paths = list(target.rglob(name))
        if len(paths) != 1:
            raise ValueError("expected one Linux surface")
    else:
        apps = list(target.rglob(name + ".app"))
        if len(apps) != 1:
            raise ValueError("expected one QA app")
        contents = apps[0] / "Contents"
        paths = [contents / "MacOS" / name]
        frameworks = contents / "Frameworks"
        paths.append(frameworks / "Chromium Embedded Framework.framework/Chromium Embedded Framework")
        for suffix in ["", " (Alerts)", " (GPU)", " (Plugin)", " (Renderer)"]:
            helper = name + " Helper" + suffix
            paths.append(frameworks / (helper + ".app") / "Contents/MacOS" / helper)
    result = {}
    for path in paths:
        if not path.resolve(strict=True).is_relative_to(target) or not os.access(path, os.X_OK):
            raise ValueError("missing executable or unexpected bundle link")
        with path.open("rb") as source:
            result[str(path.relative_to(target))] = hashlib.file_digest(source, "sha256").hexdigest()
    return result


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
            if sdk != "linux64":
                flags.append(f"-DCMAKE_OSX_ARCHITECTURES={platform.machine()}")
            build(SURFACE, root / "surface", [*flags, "-DUSE_SANDBOX=ON", "-DTAO_CHECK_ENGINE_LINK=ON"],
                  "surface_commands")
            library = "libtao_engine_check.so" if sdk == "linux64" else "libtao_engine_check.dylib"
            with (root / "surface" / library).open("rb") as source:
                record["engineLinkSha256"] = hashlib.file_digest(source, "sha256").hexdigest()
            record["completed"].extend(["tao_browser_page", "tao_engine_check"])
            record["completed"].append("surface_commands")
            record["executables"] = inventory(root / "surface", sdk)
        record["passed"] = True
    finally:
        (output / "build.json").write_text(json.dumps(record, indent=2), encoding="utf8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sdk", choices=sorted(PINS))
    main(parser.parse_args().sdk)
