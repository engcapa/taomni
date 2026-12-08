import hashlib
import os
from pathlib import Path
import shutil
import stat
import struct
import subprocess
import tempfile
import unittest

from linux_appimage import inventory, liblzma_version, repack, squashfs_offset


class RuntimeBoundaryTests(unittest.TestCase):
    def test_rejects_non_elf_and_truncated_payloads(self):
        with tempfile.TemporaryDirectory() as directory:
            image = Path(directory) / "sample.AppImage"
            image.write_bytes(b"not a runtime")
            with self.assertRaisesRegex(ValueError, "ELF"):
                squashfs_offset(image)
            image.write_bytes(b"\x7fELF" + b"\0" * 64 + b"hsqs")
            with self.assertRaisesRegex(ValueError, "bounded"):
                squashfs_offset(image)

    def test_liblzma_version_comes_from_the_build_identity(self):
        identity = "clang version 19\nxz-5.8.5-r0\nxz-dev-5.8.5-r0\n"
        self.assertEqual(liblzma_version(identity), "5.8.5")
        with self.assertRaisesRegex(ValueError, "liblzma"):
            liblzma_version("xz-dev-5.8.5-r0\n")

    def test_dockerfile_does_not_pin_the_rotating_xz_patch_version(self):
        dockerfile = Path(__file__).resolve().parent / "appimage-runtime" / "Dockerfile"
        text = dockerfile.read_text(encoding="utf-8")
        self.assertNotIn("xz=", text)
        for package in ("xz", "xz-dev", "xz-static"):
            self.assertIn(package, text)


class SquashfsFixture:
    def fixture(self, directory):
        root = Path(directory) / "tree"
        binary = root / "usr/bin/taomni"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"independent fixture bytes\n" * 1000)
        binary.chmod(0o755)
        (root / "Upper.txt").write_bytes(b"upper")
        (root / "upper.txt").write_bytes(b"lower")
        (root / "shortcut").symlink_to("usr/bin/taomni")
        app_run = root / "AppRun"
        app_run.write_text('#!/bin/sh\nprintf "runtime-entry:%s\\n" "$1"\n')
        app_run.chmod(0o755)
        payload = Path(directory) / "fixture.squashfs"
        subprocess.run(["mksquashfs", str(root), str(payload), "-noappend", "-processors", "1", "-no-progress"],
                       check=True, stdout=subprocess.DEVNULL)
        image = Path(directory) / "sample.AppImage"
        prefix = b"\x7fELF" + b"independent runtime fixture" + b"\0" * 2048
        image.write_bytes(prefix + payload.read_bytes())
        image.chmod(0o755)
        return image, prefix


@unittest.skipUnless(shutil.which("unsquashfs") and shutil.which("mksquashfs"), "SquashFS tools required")
class RepackTests(SquashfsFixture, unittest.TestCase):
    def test_preserves_runtime_case_sensitive_files_modes_and_symlinks(self):
        with tempfile.TemporaryDirectory() as directory:
            image, prefix = self.fixture(directory)
            result = repack(image)
            self.assertTrue(result["payloadUnchanged"])
            self.assertEqual(image.read_bytes()[:len(prefix)], prefix)
            self.assertEqual(result["sha256"], hashlib.sha256(image.read_bytes()).hexdigest())
            self.assertEqual(stat.S_IMODE(image.stat().st_mode), 0o755)
            self.assertEqual(result["compression"], "xz")

    def test_oversize_repack_does_not_replace_the_original(self):
        with tempfile.TemporaryDirectory() as directory:
            image, prefix = self.fixture(directory)
            original = image.read_bytes()
            with self.assertRaisesRegex(ValueError, "limit"):
                repack(image, limit=len(prefix))
            self.assertEqual(image.read_bytes(), original)
            self.assertFalse(list(image.parent.glob("taomni-appimage-*")))


@unittest.skipUnless(os.environ.get("TAOMNI_APPIMAGE_RUNTIME_FIXTURE"), "Built static runtime required")
class EmbeddedRuntimeTests(SquashfsFixture, unittest.TestCase):
    def test_runtime_decodes_xz_and_reproduces_the_payload(self):
        with tempfile.TemporaryDirectory() as directory:
            image, _ = self.fixture(directory)
            runtime = Path(os.environ["TAOMNI_APPIMAGE_RUNTIME_FIXTURE"])
            result = repack(image, runtime=runtime)
            self.assertEqual(result["runtimeSha256"], hashlib.sha256(runtime.read_bytes()).hexdigest())
            self.assertTrue(result["runtimeExtraction"]["payloadVerified"])
            self.assertEqual(result["runtimeExtraction"]["entries"], result["payloadEntries"])
            launched = subprocess.run([str(image), "--appimage-extract-and-run", "accepted"],
                                      capture_output=True, text=True, timeout=30, check=True)
            self.assertEqual(launched.stdout.strip(), "runtime-entry:accepted")

    @unittest.skipUnless(os.environ.get("TAOMNI_APPIMAGE_BASE_FIXTURE"), "Original bundled runtime required")
    def test_incompatible_decoder_cannot_replace_the_original(self):
        with tempfile.TemporaryDirectory() as directory:
            image, _ = self.fixture(directory)
            original = image.read_bytes()
            bundled = Path(os.environ["TAOMNI_APPIMAGE_BASE_FIXTURE"])
            runtime = Path(directory) / "unsupported-runtime"
            with bundled.open("rb") as stream:
                runtime.write_bytes(stream.read(squashfs_offset(bundled)))
            with self.assertRaises(subprocess.CalledProcessError):
                repack(image, runtime=runtime)
            self.assertEqual(image.read_bytes(), original)
            self.assertFalse(list(image.parent.glob("taomni-appimage-*")))
