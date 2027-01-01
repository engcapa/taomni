"""Read-only Windows Core build comparison. Never starts either desktop.

These are checks on the two supplied images and a specific QA package. They
do not sign artifacts, authenticate the builder or qualify a public release.
"""
import argparse
from hashlib import file_digest, sha256
import json
import mmap
from pathlib import Path
import re
import subprocess

from bundle_identity import FORBIDDEN, payload


ROOT = Path(__file__).resolve().parents[4]


def require(value, reason):
    if not value:
        raise ValueError(reason)


def digest(path):
    with path.open("rb") as source:
        return file_digest(source, "sha256").hexdigest()


def pin_fields(record):
    base = record["workbench"]
    ports = [record[name] for name in ("site", "tls", "reject", "proxy")]
    require(len(set(ports)) == 4 and all(type(v) is int and 1024 <= v <= 65535 for v in ports),
            "Invalid workbench ports")
    require(re.fullmatch(r"[a-f0-9]{64}", base["sha256"])
            and re.fullmatch(r"[A-Za-z0-9+/=]{32,512}", base["public"]), "Invalid QA signer or digest")
    return [base["sha256"], base["public"], *map(str, ports)]


def compare_images(production, qa, record, updater):
    fields = pin_fields(record)
    require(updater and updater != fields[1], "Separate updater and QA identities required")
    require(qa.find(":".join(fields).encode("ascii")) >= 0, "QA control does not match the package")
    for image in (production, qa):
        require(image.find(updater.encode("ascii")) >= 0, "Embedded updater public key missing")
    for marker in fields[:2]:
        for encoding in ("ascii", "utf-16-le"):
            require(production.find(marker.encode(encoding)) < 0, "Disposable QA identity in Core build")


def dependencies(report):
    names = {line.strip().lower() for line in report.splitlines()
             if re.fullmatch(rb"(?i)[a-z0-9_.+-]+\.dll", line.strip())}
    require(b"kernel32.dll" in names, "No usable Windows dependency listing")
    require(not names.intersection(name.encode() for name in FORBIDDEN), "CEF dependency in Core")
    return sha256(b"\n".join(sorted(names))).hexdigest()


def updater_key(config, windows):
    require(config["identifier"] == "com.taomni.app"
            and config["bundle"]["createUpdaterArtifacts"] is True, "Unexpected release configuration")
    require("identifier" not in windows and "updater" not in windows.get("plugins", {})
            and "createUpdaterArtifacts" not in windows.get("bundle", {}),
            "Review the Windows signing override")
    return config["plugins"]["updater"]["pubkey"]


def inspect(production, qa, package, dumpbin):
    from product_stage import unsigned

    config = ROOT / "src-tauri/tauri.conf.json"
    overlay = ROOT / "src-tauri/tauri.windows.conf.json"
    key = updater_key(json.loads(config.read_bytes()), json.loads(overlay.read_bytes()))
    profile = json.loads(qa.with_name(qa.name + ".qa-identity.json").read_bytes())
    require(profile["identifier"] == "com.taomni.app.qa" and profile["profile"] == "release"
            and profile["binary_sha256"] == digest(qa), "Unverified QA reference")
    require(production != qa and not production.with_name(production.name + ".qa-identity.json").exists(),
            "Expected a separate production build")
    record = json.loads((package / "receipt.json").read_bytes())
    for name in ("workbench", "upgrade"):
        artifact = package / (name + ".taomni-plugin")
        require(artifact.stat().st_size == record[name]["bytes"]
                and digest(artifact) == record[name]["sha256"], "Changed package")
    require(not any((production.parent / name).exists() for name in FORBIDDEN),
            "Unexpected runtime next to Core")
    unsigned(production)
    with production.open("rb") as left, qa.open("rb") as right:
        with mmap.mmap(left.fileno(), 0, access=mmap.ACCESS_READ) as app, \
                mmap.mmap(right.fileno(), 0, access=mmap.ACCESS_READ) as control:
            compare_images(app, control, record, key)
    report = subprocess.run([dumpbin, "/NOLOGO", "/DEPENDENTS", production],
                            capture_output=True, timeout=30, check=True)
    return {"production": digest(production), "qa": profile["binary_sha256"],
            "workbench": record["workbench"]["sha256"], "upgrade": record["upgrade"]["sha256"],
            "dependencies": dependencies(report.stdout), "config": digest(config), "windows": digest(overlay)}


def installer_payloads(production, verified, msi, nsis):
    """Only check the release image already compared with the isolated QA control.

    A matched payload proves neither an updater signature nor a successful
    installation. Never substitute this check for either release requirement.
    """
    require(msi and nsis and msi != nsis and not msi.is_relative_to(nsis)
            and not nsis.is_relative_to(msi), "Two independent installer roots required")
    original = production.read_bytes()
    require(sha256(original).hexdigest() == verified["production"]
            and verified["production"] != verified["qa"], "Different production image")
    return {kind: payload(original, root, kind) for kind, root in (("msi", msi), ("nsis", nsis))}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    for key in ("production", "qa", "package", "dumpbin"):
        parser.add_argument(key, type=Path)
    parser.add_argument("--msi", type=Path, help="Extracted production MSI directory, requires --nsis")
    parser.add_argument("--nsis", type=Path, help="Extracted production NSIS directory, requires --msi")
    parsed = parser.parse_args()
    sources = (parsed.production, parsed.qa, parsed.package, parsed.dumpbin)
    result = inspect(*(path.resolve(strict=True) for path in sources))
    if parsed.msi or parsed.nsis:
        result["payloads"] = installer_payloads(parsed.production, result, parsed.msi, parsed.nsis)
    print(json.dumps(result, sort_keys=True))
