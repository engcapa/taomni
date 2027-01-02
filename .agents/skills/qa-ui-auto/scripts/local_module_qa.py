#!/usr/bin/env python3
"""Build a local modular QA Core bound to unsigned, staged module payloads."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

import native_build as build
from qa_ui_auto.fixtures.module_signed_archive import platform_key
from qa_ui_auto.local_module_environment import PINS, require_local
from tauri_webdriver import native_isolation_env

FEATURE = "local-qa-module-trust"


def paired_environment(pins):
    require_local(os.environ)
    if not pins or len({p["slug"] for p in pins}) != len(pins):
        raise ValueError("Select one current version per module")
    target = platform_key()
    if any(p["platform"] != target or p["slug"] == "tao-browser" for p in pins):
        raise ValueError("Use native payloads and the separate browser engine campaign")
    return {**os.environ, PINS: json.dumps(pins, separators=(",", ":"), sort_keys=True)}


def package_payload(payload, root):
    from qa_ui_auto.local_module_signing import make_input
    manifest = json.loads((payload / "module.json").read_bytes())
    slug = manifest["id"].removeprefix("taomni-plugin-")
    version = manifest["version"]
    if not re.fullmatch("[a-z0-9]+(?:-[a-z0-9]+)*", slug) or not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Invalid module identifier or version")
    if slug == "tao-browser":
        raise ValueError("Tao Browser requires its engine inventory and comparison campaign")
    destination = root / "inputs" / slug
    destination.mkdir(mode=0o700)
    folder = destination / version
    pin = make_input(payload, folder, platform_key())
    archive, = folder.glob("*.taomni-plugin")
    signature = archive.with_name(archive.name + ".minisig")
    if not signature.is_file() or pin["slug"] != slug or pin["version"] != version:
        raise ValueError("The staged payload does not match the QA package")
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != pin["sha256"]:
            raise ValueError("The QA archive changed after packaging")
    return pin, archive


def check_core(binary, pins):
    record = build.verify_identity(binary)
    if (record.get("identifier") != build.QA_APP_ID or record.get("profile") != "release"
            or FEATURE not in record["tauri_features"]
            or record["build_inputs"]["environment"].get(PINS) != pins
            or record["source_sha256"] != build.source_identity(build.ROOT)):
        raise ValueError("Missing or stale local QA Core. Refusing to launch")
    return record["binary_sha256"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--payload", action="append", required=True, type=Path,
                        help="Unsigned platform payload directory. Repeat for other modules")
    parser.add_argument("--open", action="store_true", help="Launch the paired desktop in an empty session")
    args = parser.parse_args()
    require_local(os.environ)
    if hasattr(os, "geteuid") and os.geteuid() == 0:
        parser.error("Run local QA as an unprivileged user")
    os.umask(0o077)
    root = Path(tempfile.mkdtemp(prefix="taomni-qa-local-")).resolve(strict=True)
    print("Private local QA directory", root, flush=True)
    (root / "inputs").mkdir(mode=0o700)
    pairs = [package_payload(p.absolute(), root) for p in args.payload]
    pins = [pin for pin, _ in pairs]
    env = paired_environment(pins)
    os.environ[PINS] = env[PINS]
    try:
        binary = build.build_qa(release=True, modular_release=True, rdp_probe=False)
        expected = build.build_inputs(release=True, modular_release=True, rdp_probe=False)
        if not build.check_build(release=True, inputs=expected)["reusable"]:
            raise ValueError("QA Core build inputs changed")
    finally:
        del os.environ[PINS]
    digest = check_core(binary, env[PINS])
    receipt = {"purpose": "local-qa-build-only", "identifier": build.QA_APP_ID,
               "head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=build.ROOT, text=True).strip(),
               "binarySha256": digest, "packages": pins}
    (root / "local-qa.json").write_text(json.dumps(receipt, indent=2), encoding="utf-8")
    for _, archive in pairs:
        print("Local QA offline input", archive)
    print("Paired build verified. Core must still verify the package during offline installation.")
    if args.open:
        session = root / "session"
        session.mkdir(mode=0o700)
        desktop = {**os.environ, **native_isolation_env(session)}
        if check_core(binary, env[PINS]) != digest:
            raise ValueError("QA Core changed before launch")
        subprocess.run([str(binary)], cwd=build.ROOT, env=desktop, check=True)


if __name__ == "__main__":
    main()
