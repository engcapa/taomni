"""Offline unit tests. The staged fixtures are inert bytes and are never installed."""
from __future__ import annotations

import base64
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import stat
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from qa_ui_auto import local_module_signing as signing


ROOT = Path(__file__).resolve().parents[4]
PLUGINS = ROOT / "src-tauri/plugins"
LABEL = b"untrusted comment: Taomni disposable local QA only"
LINUX = "linux-x86_64"


def decode(packet):
    return base64.b64decode(packet, validate=True)


def extras(slug, platform):
    """Representative full staging, including the hostless renderers."""
    assets = {
        "calculator": ["Decimal.js-LICENSE.md"],
        "taoffice-pdf": ["text-detection.onnx", "text-recognition.onnx"],
        "taoffice-word": ["legacy-doc.worker.txt", "legacy-office.worker.txt", "doc-converter_bg.wasm",
                          "doc-converter-NOTICES.txt"],
        "taoffice-ppt": ["legacy-ppt.worker.txt", "legacy-odp.worker.txt", "ppt-converter_bg.wasm",
                         "ppt-converter-NOTICES.txt"],
        "taoffice-visio": ["visio.wasm", "visio-icu.dat", "visio-third-party-notices.txt",
                           "drawio-editor.sandbox.html", "drawio-resources.zip", "LICENSE.diagrams-net.txt"],
        "taoffice-video": ["mediabunny-LICENSE.txt"],
        "taoffice-image": ["heif.wasm", "heif-third-party-notices.txt"],
    }
    renderer = assets.get(slug, [])
    if slug in {"taoffice-word", "taoffice-excel", "taoffice-pdf", "taoffice-ppt"}:
        renderer += ["craft-editor.sandbox.html", "craft-editor.wasm", "Craft-NOTICES.txt"]
    if slug == "screenshot":
        files = runpy.run_path(str(ROOT / "scripts/stage-vnc-frontend.py"))["SCREENSHOT_ASSETS"]
        renderer += ["recorder.js", *(f"screenshot-ocr/{name}" for name in files)]
    yield from (f"frontend/{name}" for name in renderer)
    if slug == "taoffice-project":
        project = runpy.run_path(str(PLUGINS / slug / "packaging/project_source.py"))
        library, _ = project["locked_source"]()
        yield from (f"licenses/mpxj-rs/{name}" for name in (f"{library}.crate", "LICENSE", "RELINK.md"))
    if slug == "taoffice-video":
        media = runpy.run_path(str(PLUGINS / slug / "packaging/runtime.py"))
        yield from media["runtime_files"](platform)
    if slug == "sockscap" and platform == LINUX:
        yield from ("resources/xray/xray", "resources/xray/LICENSE", "resources/linux/taomni-sockscap-trace-launcher")
    if slug == "vnc-client" and platform == "windows-x86_64":
        yield "taomni-vnc-key-helper.exe"
    if slug == "ai-voice-local" and platform == "windows-x86_64":
        yield from ("sherpa-onnx-c-api.dll", "sherpa-onnx-cxx-api.dll", "onnxruntime.dll",
                    "onnxruntime_providers_shared.dll")


class LocalModuleSigning(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch.dict(os.environ, {}, clear=True))
        self.enterContext(patch.object(signing.host, "system", return_value="Linux"))
        self.enterContext(patch.object(signing.host, "machine", return_value="x86_64"))

    def stage(self, slug="hello-plugin", platform=LINUX):
        temp = self.enterContext(tempfile.TemporaryDirectory(prefix="taomni-qa-local-"))
        root = Path(temp).resolve()
        payload = root / "unsigned-module"
        payload.mkdir(mode=0o700)
        manifest = json.loads((PLUGINS / slug / "module.json").read_text(encoding="utf-8"))
        if manifest["entry"].get("host") and platform.startswith("windows-"):
            manifest["entry"]["host"] += ".exe"
        (payload / "module.json").write_text(json.dumps(manifest), encoding="utf-8")
        files = [manifest["entry"].get(key) for key in ("host", "frontend")]
        if slug == "hello-plugin":
            shutil.copytree(PLUGINS / slug / "frontend", payload / "frontend")
        for name in [*files, *extras(slug, platform)]:
            if not name or (payload / name).exists():
                continue
            path = payload / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"inert fixture")
        (root / "inputs").mkdir(mode=0o700)
        (root / "inputs" / slug).mkdir(mode=0o700)
        return payload, root / "inputs" / slug / manifest["version"], manifest

    def check_package(self, payload, output, manifest, platform=LINUX):
        pin = signing.make_input(payload, output, platform)
        slug, version = manifest["slug"], manifest["version"]
        archive = output / f"taomni-plugin-{slug}-{version}-{platform}.taomni-plugin"
        sidecar = output / f"{archive.name}.minisig"
        self.assertEqual(set(output.iterdir()), {archive, sidecar})
        if os.name == "posix":
            for path, mode in ((output, 0o700), (archive, 0o600), (sidecar, 0o600)):
                self.assertEqual(stat.S_IMODE(path.stat().st_mode), mode)
        data = archive.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        self.assertEqual(pin, dict(slug=slug, version=version, platform=platform,
                                   sha256=digest, publicKey=pin["publicKey"]))
        label, encoded_key = decode(pin["publicKey"]).splitlines()
        header, encoded_packet, comment, outer = sidecar.read_bytes().splitlines()
        self.assertEqual(label, LABEL)
        self.assertEqual(header, LABEL)
        self.assertEqual(comment, (f"trusted comment: scope=local-qa id=taomni-plugin-{slug} "
                                   f"version={version} platform={platform} coreApiVersion=1 sha256={digest}").encode())
        public, packet = decode(encoded_key), decode(encoded_packet)
        self.assertEqual((public[:2], packet[:2], len(public), len(packet)), (b"Ed", b"ED", 42, 74))
        self.assertEqual(public[2:10], packet[2:10])
        key = Ed25519PublicKey.from_public_bytes(public[10:])
        signature = packet[10:]
        domain = b"taomni.local-qa.module.v1\x00"
        key.verify(signature, hashlib.blake2b(domain + data).digest())
        key.verify(decode(outer), signature + comment.removeprefix(b"trusted comment: "))
        with self.assertRaises(InvalidSignature):
            key.verify(signature, hashlib.blake2b(data).digest())
        with self.assertRaises(InvalidSignature):
            key.verify(signature, hashlib.blake2b(domain + data + b"x").digest())
        with self.assertRaises(InvalidSignature):
            key.verify(decode(outer), signature + comment.removeprefix(b"trusted comment: scope=local-qa "))
        with zipfile.ZipFile(archive) as package:
            names = sorted(p.relative_to(payload).as_posix() for p in payload.rglob("*") if p.is_file())
            self.assertEqual(package.namelist(), [*names, "SHA256SUMS"])
            expected = []
            for name in names:
                actual = package.read(name)
                self.assertEqual(actual, (payload / name).read_bytes())
                executable = bool((package.getinfo(name).external_attr >> 16) & 0o111)
                self.assertEqual(executable, name == manifest["entry"].get("host"))
                expected.append(f"{hashlib.sha256(actual).hexdigest()}  {name}\n")
            self.assertEqual(package.read("SHA256SUMS"), "".join(expected).encode())
        return pin

    def test_all_registered_ordinary_modules_including_frontend_only(self):
        slugs = {p.parent.name for p in PLUGINS.glob("*/module.json")} - {"tao-browser"}
        self.assertEqual(signing.SLUGS, slugs)
        for slug in sorted(slugs):
            with self.subTest(slug=slug):
                self.check_package(*self.stage(slug))

    def test_cross_platform_names_require_the_matching_native_target(self):
        for system, machine, platform, slug in (
            ("Windows", "AMD64", "windows-x86_64", "vnc-client"),
            ("Windows", "AMD64", "windows-x86_64", "ai-voice-local"),
            ("Windows", "ARM64", "windows-aarch64", "calculator"),
            ("Darwin", "arm64", "darwin-aarch64", "taoffice-image"),
            ("Darwin", "x86_64", "darwin-x86_64", "hello-plugin"),
            ("Linux", "aarch64", "linux-aarch64", "mail"),
        ):
            with self.subTest(platform=platform, slug=slug):
                payload, output, manifest = self.stage(slug, platform)
                with self.assertRaises(ValueError):
                    signing.make_input(payload, output, platform)
                with patch.object(signing.host, "system", return_value=system), \
                        patch.object(signing.host, "machine", return_value=machine):
                    self.check_package(payload, output, manifest, platform)

    def test_every_invocation_has_a_fresh_key_and_never_overwrites(self):
        a = self.stage()
        first = self.check_package(*a)
        with self.assertRaises(ValueError):
            signing.make_input(a[0], a[1], LINUX)
        second = self.check_package(*self.stage())
        self.assertEqual(first["sha256"], second["sha256"])
        self.assertNotEqual(first["publicKey"], second["publicKey"])

    def reject(self, payload, output):
        with self.assertRaises((OSError, ValueError)):
            signing.make_input(payload, output, LINUX)
        self.assertFalse(output.exists())

    def test_rejects_release_ci_or_other_verification_inputs(self):
        payload, output, _ = self.stage()
        for name in ("CI", "GITHUB_ACTIONS", "GITHUB_WORKFLOW", "RELEASE_TAG", "TAOMNI_RELEASE",
                     "TAURI_SIGNING_PRIVATE_KEY", "TAURI_PRIVATE_KEY", "MINISIGN_SECRET_KEY",
                     "CARGO_FEATURE_QA_RELEASE_TRUST_GATES", "TAOMNI_LOCAL_QA_MODULE_PINS",
                     "TAOMNI_CEF_QA_PUBLIC", "TAOMNI_CEF_RUNTIME_PIN"):
            with self.subTest(name=name), patch.dict(os.environ, {name: "forbidden"}):
                self.reject(payload, output)
        with patch.dict(os.environ, PROFILE="release"):
            self.reject(payload, output)

    def test_rejects_foreign_dedicated_or_modified_manifests(self):
        payload, output, _ = self.stage("tao-browser")
        self.reject(payload, output)
        for changes in ({"slug": "not-a-module"}, {"id": "taomni-plugin-calculator"}, {"version": "0.0.9"},
                        {"coreApiVersion": "2"}, {"permissions": ["capture.screen"]}, {"extra": "data"}):
            payload, output, manifest = self.stage()
            (payload / "module.json").write_text(json.dumps({**manifest, **changes}))
            self.reject(payload, output)
        payload, output, manifest = self.stage()
        manifest["entry"]["protocol"] = True
        (payload / "module.json").write_text(json.dumps(manifest))
        self.reject(payload, output)
        payload, output, _ = self.stage()
        path = payload / "module.json"
        path.write_text('{"slug":"hello-plugin",' + path.read_text()[1:])
        self.reject(payload, output)

    def test_refuses_unsafe_entries_incomplete_staging_and_signed_payloads(self):
        for name in ("SHA256SUMS", "already.taomni-plugin", "already.minisig", "Module.json",
                     "provenance.json", ".taomni-trust", "frontend/extra-script.js"):
            payload, output, _ = self.stage("mfa")
            (payload / name).write_bytes(b"unexpected")
            self.reject(payload, output)
        for name in ("taomni-hello-plugin", "frontend/index.js", "frontend/messages.js"):
            payload, output, _ = self.stage()
            (payload / name).unlink()
            self.reject(payload, output)

    @unittest.skipUnless(os.name == "posix", "POSIX link and mode operations")
    def test_refuses_links_and_nonprivate_directories(self):
        payload, output, _ = self.stage()
        target = payload / "frontend/index.js"
        target.unlink()
        target.symlink_to(PLUGINS / "hello-plugin/frontend/index.js")
        self.reject(payload, output)
        payload, output, _ = self.stage()
        os.link(payload / "module.json", payload / "alias")
        self.reject(payload, output)
        payload, output, _ = self.stage()
        indirect = payload.parent / "other"
        indirect.symlink_to(payload, target_is_directory=True)
        self.reject(indirect, output)
        output.parent.chmod(0o755)
        self.reject(payload, output)
        payload, output, _ = self.stage()
        output.symlink_to(payload.parent / "missing")
        self.reject(payload, output)

    def test_only_fresh_bound_private_dirs_and_no_partial_output(self):
        payload, output, _ = self.stage()
        for bad in (output.with_name("0.0.1"), output.parents[2] / "com.taomni.app", output.parent / "../bad"):
            self.reject(payload, bad)
        with patch.object(signing, "_sign", side_effect=RuntimeError("synthetic signing failure")):
            with self.assertRaises(RuntimeError):
                signing.make_input(payload, output, LINUX)
        self.assertFalse(os.path.lexists(output))
