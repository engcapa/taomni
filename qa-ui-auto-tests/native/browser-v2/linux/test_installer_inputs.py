"""A valid installer receipt must describe the actual Linux test checkout."""
from __future__ import annotations

from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import probe


class Inputs(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()
        self.here = self.root / "qa"
        for name in (
            ".cargo/config.toml", "package.json", "src/components/viewer/markdown/drawioFrame.js",
            "scripts/opencode-go-protocol-seed.json", "docs-feature/opencode-go-provider/fixtures/data.json",
            "qa-ui-auto-tests/fixtures/taoffice/records.RAR", "qa/probe.py", "qa/notices/receiver.py",
        ):
            self.write(name)
        for name in (
            "Cargo.lock", "Cargo.toml", "build.rs", "tauri.conf.json", "tauri.linux.conf.json",
            "tauri.macos.conf.json", "tauri.windows.conf.json", "src/plugin/verify/cef_linux_qa.rs",
            "src/plugin/verify/cef_linux_qa/admission.rs",
            "src/plugin/verify/cef_linux_qa/faults.rs",
            "src/plugin/verify/cef_linux_qa/replacement.rs",
            "src/plugin/verify.rs", "src/plugin/install.rs", "src/plugin/installation.rs",
            "src/commands/application.rs", "capabilities/updater.json", "crates/taomni-plugin-api/Cargo.toml",
            "crates/taomni-plugin-api/schema/module.schema.json", "crates/taomni-plugin-api/src/lib.rs",
            "vendor/local/src/lib.rs", "proto/input.proto", "thrift/input.thrift", "icons/icon.png",
            "tests/fixtures/backup/previous.taobak", "plugins/mail/module.json", "resources/models.manifest.json",
            "resources/mobile-web/index.html", "resources/mobile-web/assets/entry.js",
            "resources/licenses/notice.txt", "resources/sockscap/linux/README.md",
        ):
            self.write("src-tauri/" + name)

    def write(self, name):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"fixture")
        return path

    def inputs(self):
        with patch.object(probe, "ROOT", self.root), patch.object(probe, "HERE", self.here):
            return probe.source_digests()

    def test_core_and_embedded_inputs_are_bound_without_build_outputs(self):
        original = self.inputs()
        for name in ("src-tauri/target/debug/runner", "src-tauri/gen/schemas/data.json",
                     "qa/notices/__pycache__/test.pyc", "src-tauri/plugins/mail/node_modules/test.js"):
            self.write(name)
        self.assertEqual(original, self.inputs())
        for name in (
            "src-tauri/src/commands/application.rs", "src-tauri/capabilities/updater.json",
            "src-tauri/tauri.linux.conf.json", "src-tauri/resources/mobile-web/assets/entry.js",
            "src-tauri/plugins/mail/module.json", "src-tauri/vendor/local/src/lib.rs",
            "src-tauri/proto/input.proto", "src/components/viewer/markdown/drawioFrame.js",
            "scripts/opencode-go-protocol-seed.json", "qa/notices/receiver.py",
        ):
            with self.subTest(name=name):
                before = self.inputs()
                (self.root / name).write_bytes(b"changed")
                after = self.inputs()
                self.assertEqual({key for key in after if before.get(key) != after[key]}, {name})

    def test_addition_removal_and_redirection(self):
        before = self.inputs()
        new = self.write("src-tauri/src/update/exit_install.rs")
        self.assertNotEqual(before, self.inputs())
        new.unlink()
        self.assertEqual(before, self.inputs())
        new.symlink_to(self.root / "package.json")
        with self.assertRaises(ValueError):
            self.inputs()

    def test_missing_required_installer_is_not_silently_dropped(self):
        (self.root / "src-tauri/src/plugin/verify/cef_linux_qa.rs").unlink()
        with self.assertRaises((OSError, ValueError)):
            self.inputs()

    def test_linked_directory_cannot_hide_sources(self):
        other = self.root / "src-tauri/vendor/local"
        (self.root / "src-tauri/src/hidden").symlink_to(other, target_is_directory=True)
        with self.assertRaises(ValueError):
            self.inputs()
