"""Check a disposable comparison release against the desktop's compiled input.

The runner never installs by writing an active pointer. The installed fixtures
copy a pristine, Core-verified installation. The two release cases provide
archives only and use the desktop's normal signed offline installation form.
"""
from __future__ import annotations

import base64
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import subprocess

from native_build import QA_APP_ID, ROOT, verify_identity
from tauri_webdriver import native_binary
from ...provenance import digest_file, source_identity
from ...steps import StepError
from ..backup_policy import isolated_data_root

NAME = "taomni-plugin-tao-browser"
HOST = NAME + (".exe" if os.name == "nt" else "")
VERSION = {"current": "0.2.0", "upgrade": "0.2.1", "legacy": "0.1.0"}
V2 = "09d56900f503533c19b44feb0efe2f4d77de9b02"
PINS = {"current": "TAOMNI_CEF_COMPAT_PIN", "upgrade": "TAOMNI_CEF_COMPAT_UPGRADE_PIN",
        "legacy": "TAOMNI_CEF_COMPAT_LEGACY_PIN"}
ARCHIVE = "browser.taomni-plugin"


def check(condition, reason):
    if not condition:
        raise StepError(reason)


def ordinary(file: Path):
    info = file.lstat()
    check(file.resolve(strict=True) == file and stat.S_ISREG(info.st_mode) and info.st_nlink == 1
          and not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
          "Expected a single ordinary QA file")
    return info


def read(path: Path, limit=2_000_000) -> bytes:
    check(ordinary(path).st_size <= limit, "Unbounded QA metadata")
    return path.read_bytes()


def obj(path: Path):
    result = json.loads(read(path))
    check(isinstance(result, dict), "Expected a QA metadata object")
    return result


def stage() -> Path:
    raw = os.environ.get("TAOMNI_QA_BROWSER_COMPAT_STAGE", "")
    directory = Path(raw)
    check(directory.is_absolute() and re.fullmatch("bv3-[a-f0-9]{32}", directory.name)
          and directory.resolve(strict=True) == directory and directory.is_dir(),
          "Expected a new disposable signed comparison directory")
    return directory


def target():
    system, machine = platform.system(), platform.machine().lower()
    result = {("Linux", "x86_64"): "linux-x86_64", ("Windows", "amd64"): "windows-x86_64",
              ("Darwin", "arm64"): "darwin-aarch64", ("Darwin", "x86_64"): "darwin-x86_64"}.get((system, machine))
    check(result, "No signed comparison package for this CPU and OS")
    return result


def stock_desktop(case, runtime):
    return (case in ("TC-BV2-COMPAT-020", "TC-BV2-COMPAT-033", "TC-BV2-COMPAT-034", "TC-BV2-COMPAT-035")
            or case == "TC-BV2-COMPAT-010" and runtime == "linux-x86_64"
            or case == "TC-BV2-PUBLIC-004" and runtime in ("windows-x86_64", "darwin-x86_64", "darwin-aarch64"))


def authenticate(file: Path, signature: str, public: str, digest: str, version: str):
    # This independent comparison binds the original inputs. The desktop
    # separately verifies the signed comment against its private snapshot.
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

    ordinary(file)
    check(digest_file(file) == digest, "QA archive digest differs from its pin")
    encoded = base64.b64decode(public, validate=True).splitlines()
    lines = signature.splitlines()
    comment = f"id={NAME} version={version} platform={target()} coreApiVersion=1 sha256={digest}"
    check(len(lines) == 4 and len(encoded) == 2 and lines[2] == "trusted comment: " + comment,
          "Wrong platform, version or metadata in QA signature")
    key = base64.b64decode(encoded[1], validate=True)
    signed = base64.b64decode(lines[1], validate=True)
    check(len(key) == 42 and len(signed) == 74 and key[:2] == b"Ed" and signed[:2] == b"ED"
          and key[2:10] == signed[2:10], "Wrong comparison signature identity")
    verifier = Ed25519PublicKey.from_public_bytes(key[10:])
    with file.open("rb") as stream:
        verifier.verify(signed[10:], hashlib.file_digest(stream, "blake2b").digest())
    verifier.verify(base64.b64decode(lines[3], validate=True), signed[10:] + comment.encode("ascii"))


class Package:
    def __init__(self, owner, *, release: bool, require_pair=False, workbench=False):
        self.stage = stage()
        self.profile = isolated_data_root(owner)
        self.home = self.profile / "plugins/tao-browser"
        self.release = release
        self.owner = owner
        check(not os.path.lexists(self.home) and self.home.resolve() == self.home,
              "Expected a clean application profile with no browser installation")
        record = self.record = obj(self.stage / "receipt.json")
        self.binary = native_binary(owner.cfg).resolve(strict=True)
        identity = verify_identity(self.binary)
        env = identity["build_inputs"]["environment"]
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
        check(identity["identifier"] == QA_APP_ID and identity["profile"] == "release"
              and identity["source_sha256"] == source_identity(ROOT)
              and record["schema"] == 3 and record["platform"] == target()
              and record["source"] == head and not env.get("TAOMNI_CEF_WORKBENCH_PIN")
              and record.get("mediaSource", False) is (owner.case_id in (
                  "TC-BV2-COMPAT-005", "TC-BV2-COMPAT-018", "TC-BV2-COMPAT-026", "TC-BV2-COMPAT-027"))
              and record.get("mediaDesktopNetwork", False) is (os.name == "nt" and record.get("mediaSource", False))
              and (not record.get("mediaDesktopNetwork") or (
                  not record["dock"] and not record.get("failureProbes") and not workbench
                  and not {"stockDesktop", "upgrade", "legacy", "namespaceSdk", "relayDesktop"}.intersection(record)))
              and record.get("relayDesktop", False) is (owner.case_id == "TC-BV2-COMPAT-019")
              and record.get("stockDesktop", False) is stock_desktop(owner.case_id, target())
              and (not record.get("stockDesktop") or (
                  not record["dock"] and not record.get("failureProbes") and not workbench
                  and not {"upgrade", "legacy", "namespaceSdk", "relayDesktop"}.intersection(record)))
              and (not record.get("relayDesktop") or (
                  target().startswith(("linux-", "darwin-")) and not record["dock"]
                  and not record.get("failureProbes") and not workbench
                  and not {"upgrade", "legacy", "namespaceSdk"}.intersection(record)))
              and ("ports" in record) == workbench and not (release and workbench)
              and (not record.get("failureProbes") or not (workbench or release or record["dock"])),
              "QA source, desktop or platform does not match this comparison")
        self.descriptor = dict(source=head, platform=target(), coreSha256=identity["binary_sha256"],
                               coreVersion=json.loads((ROOT / "package.json").read_bytes())["version"],
                               relayDesktop=record.get("relayDesktop", False),
                               stockDesktop=record.get("stockDesktop", False),
                               mediaDesktopNetwork=record.get("mediaDesktopNetwork", False),
                               mediaSource=record.get("mediaSource", False),
                               dock=record["dock"], failureProbes=record.get("failureProbes", False), input="archive" if release else "installed",
                               namespaceSdk=record.get("namespaceSdk"),
                               signature="ephemeral comparison", versions={})
        if "namespaceSdk" in record:
            sdk = record["namespaceSdk"]
            check(target() == "linux-x86_64" and not os.getenv("GITHUB_ACTIONS")
                  and set(sdk) == {"sha256", "policy", "graphics"}
                  and sdk["graphics"] in ("iris", "software-compositor")
                  and all(re.fullmatch("[a-f0-9]{64}", sdk[key]) for key in ("sha256", "policy"))
                  and sdk["policy"] == digest_file(ROOT / "qa-ui-auto-tests/native/browser-v2/compat/linux-sdk-policy.json")
                  and ((owner.case_id in ("TC-BV2-COMPAT-006", "TC-BV2-COMPAT-007")) ==
                       (os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC") == "1")),
                  "Unattributed or unsupported Linux namespace package")
        migration = owner.case_id == "TC-BV2-COMPAT-001"
        self.active = "current"
        self.versions = ["current", "upgrade"] if release or require_pair else ["current"]
        if migration:
            self.descriptor["input"] = "archive"
            check(require_pair, "The migration fixture needs both new engine versions")
            if os.name == "nt":
                check(record.get("legacy", {}).get("source") == V2,
                      "A Windows migration requires the frozen 0.1.0 baseline")
                check(all(record["legacy"][k] != record["current"][k]
                          for k in ("host", "frontend", "index", "sha256")),
                      "The legacy and current package are not distinct")
                self.descriptor["migrationSource"] = V2
                self.versions.append("legacy")
            else:
                check("legacy" not in record and not env.get(PINS["legacy"]),
                      "No unreviewed migration package is accepted on this platform")
                self.descriptor["migrationGap"] = "no-v2-package-for-" + target()
        for name in self.versions:
            entry = record[name]
            index_path = self.stage / ("legacy-index.json" if name == "legacy" else "cef-index.json")
            directory = self.stage / name
            pin = read(directory / "pin", 2048).decode("ascii").strip()
            parts = pin.split(":")
            check(len(parts) == 6 and pin == entry["pin"] == env.get(PINS[name])
                  and entry["version"] == VERSION[name]
                  and parts[:4] == [target(), VERSION[name], entry["sha256"], entry["index"]]
                  and digest_file(index_path) == entry["index"],
                  "The desktop is not pinned to this exact CEF inventory")
            archive = directory / ARCHIVE
            signature = read(directory / "browser.minisig", 4096).decode("ascii").strip()
            authenticate(archive, signature, parts[-1], entry["sha256"], entry["version"])
            self.descriptor["versions"][name] = {k: entry[k] for k in ("version", "sha256", "index", "host", "frontend")}
            if release or require_pair:
                owner.values["compat_" + name] = str(archive)
                owner.values["compat_" + name + "_signature"] = signature
        proof = obj(self.stage / "install_signed_engine.json")
        check(proof["source"] == head and proof["platform"] == target()
              and proof["case"] == "plugin::verify::compat::qa::install_signed_engine"
              and proof["versions"] == [VERSION["current"], record["current"]["sha256"]]
              and re.fullmatch("[a-f0-9]{64}", proof["stdoutSha256"]),
              "Missing Core signature, tamper rejection and installation comparison")
        if "upgrade" in self.versions:
            pair = obj(self.stage / "verify_upgrade_and_retained_uninstall.json")
            check(pair["source"] == head and pair["platform"] == target()
                  and pair["case"] == "plugin::verify::compat::qa::verify_upgrade_and_retained_uninstall"
                  and pair["versions"] == [record[key]["sha256"] for key in ("current", "upgrade")]
                  and record["current"]["host"] != record["upgrade"]["host"]
                  and re.fullmatch("[a-f0-9]{64}", pair["stdoutSha256"]),
                  "Missing independent Core version-pair verification")
        if not (release or migration):
            self.copy()
        self.marker = self.home / "data/.cef-owner"
        owner.workbench_marker = self.marker

    def copy(self):
        source = self.stage / "installed" / QA_APP_ID / "plugins/tao-browser"
        check(source.resolve(strict=True) == source
              and {p.name for p in source.iterdir()} == {"active.json", "versions"}
              and [p.name for p in (source / "versions").iterdir()] == [VERSION["current"]],
              "Refusing a snapshot with mutable data or another version")
        for file in source.rglob("*"):
            check(file.resolve() == file and not file.is_symlink(), "Indirect installed member")
            if not file.is_dir():
                ordinary(file)
        shutil.copytree(source, self.home)
        self.installed("current", None)

    def directory(self, name):
        return self.home / "versions" / VERSION[name]

    def installed(self, name, previous):
        pointer = obj(self.home / "active.json")
        check(pointer["activeVersion"] == VERSION[name]
              and pointer.get("previousVersion") == VERSION.get(previous), "Unexpected active or previous browser version")
        current = self.directory(name)
        item = self.record[name]
        manifest = obj(current / "module.json")
        check(manifest["id"] == NAME and manifest["version"] == VERSION[name]
              and manifest["platforms"] == [target()] and manifest["entry"]["host"] == HOST
              and set(manifest["permissions"]) == {"fs.dataDir", "network.egress"}
              and manifest["backupPaths"] == ["plugins/tao-browser/data/preferences.json"],
              "Installed permissions, platform, version or portable data changed")
        for key, path in [("sha256", ".taomni-trust/package.taomni-plugin"), ("index", "cef-index.json"),
                          ("host", HOST), ("frontend", "frontend/index.js")]:
            file = current / path
            ordinary(file)
            check(digest_file(file) == item[key], f"Installed {key} does not match the verified package")
        signature = read(current / ".taomni-trust/signature.minisig", 4096).strip()
        check(signature == read(self.stage / name / "browser.minisig", 4096).strip(),
              "Changed detached signature in the retained proof")
        return dict(version=VERSION[name], previous=VERSION.get(previous), permissions=manifest["permissions"],
                    package=item["sha256"], index=item["index"])

    def preferences(self):
        return self.home / "data/preferences.json"

    def policy(self):
        return self.home / "data/local-policy-v1.json"
