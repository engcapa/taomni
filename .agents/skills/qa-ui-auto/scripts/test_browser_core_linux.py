"""Linux Core retirement requires positive WebKit and live ownership evidence."""
from __future__ import annotations

import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from qa_ui_auto import browser_core_linux as linux
from qa_ui_auto.browser_core_contract import retired_commands
from qa_ui_auto.steps import StepError
from native_build import ROOT, QA_APP_ID
from tauri_webdriver import native_isolation_env
from qa_ui_auto.fixtures import browser_core_only as fixture


WEBKIT = "libwebkit2gtk-4.1.so.0"
CHILDREN = ("WebKitNetworkProcess", "WebKitWebProcess")


def children(*names):
    return [Mock(exe=Mock(return_value="/usr/lib/" + name)) for name in names]


class LinuxCore(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name).resolve() / "taomni"
        self.path.write_bytes(b"\x7fELFcore_document_policy")
        self.names = retired_commands(ROOT)
        self.sha = linux.digest_file(self.path)
        self.session = SimpleNamespace(application=self.path, transport="tauri-driver",
                                       capture_linux_owner=Mock(return_value={120: "490"}))

    def test_linux_identity_and_run_owned_xdg_root_precede_legacy_marker(self):
        root = self.path.parent
        owner = SimpleNamespace(cfg={"app": {"mode": "native"}}, report_root=root)
        scope = fixture.Scope("native", root / fixture.CASE, self.names, "tauri://localhost")
        record = {"binary": str(self.path), "identifier": QA_APP_ID, "profile": "release",
                  "platform": "Linux", "binary_sha256": self.sha, "source_sha256": "f" * 64}
        (root / "native-isolation.json").write_text(json.dumps(record), encoding="utf-8")
        with patch.object(fixture.platform, "system", return_value="Linux"), \
             patch.object(fixture, "source_identity", return_value="f" * 64), \
             patch.object(fixture, "verify_identity") as identity, \
             patch.object(fixture, "inspect_linux_package", return_value={}) as inspect:
            env = native_isolation_env(root)
            marker = Path(env["XDG_DATA_HOME"]) / QA_APP_ID / "browser" / "private" / fixture.MARKER
            identity.return_value = {**record, "platform": "Windows"}
            with self.assertRaises(StepError):
                fixture.candidate(owner, scope)
            inspect.assert_not_called()
            identity.return_value = record
            with patch.dict(os.environ, {**env, "XDG_DATA_HOME": str(root)}), \
                 self.assertRaisesRegex(RuntimeError, "isolation"):
                fixture.candidate(owner, scope)
            self.assertFalse(marker.exists())
            with patch.dict(os.environ, env):
                report = fixture.candidate(owner, scope)
                self.assertEqual(report["retainedSha256"], fixture.retained_marker(owner))
                self.assertEqual(marker.read_bytes(), fixture.RETAINED)
                self.assertEqual(scope.system, "Linux")
                self.assertEqual(scope.binary, self.path)
                inspect.assert_called_with(self.path, self.names)

    def test_unsupported_owner_or_mismatched_origin_stops_before_reading_receipt(self):
        scope = fixture.Scope("native", self.path.parent, self.names, "http://tauri.localhost")
        for system in ("Darwin", "Linux", "other"):
            with self.subTest(system=system), patch.object(fixture.platform, "system", return_value=system):
                with self.assertRaisesRegex(StepError, "platform-specific"):
                    fixture.candidate(None, scope)

    def test_dynamic_table_requires_webkit_and_rejects_cef(self):
        with patch.object(linux.subprocess, "run") as readelf:
            entry = f"  (NEEDED) Shared library: [{WEBKIT}]"
            for table in ("", "missing", "(NEEDED) [libgtk.so]", entry + "\n(NEEDED) [libcef.so.1]"):
                readelf.return_value.stdout = table
                with self.subTest(table=table), self.assertRaises(StepError):
                    linux.inspect_linux_package(self.path, self.names)
            readelf.return_value.stdout = entry
            report = linux.inspect_linux_package(self.path, self.names)
            self.assertEqual(report["neededCount"], 1)
            self.assertFalse(report["directCef"])
            for name in ("chrome-sandbox", "libcef.so.158", "cef_subprocess", "resources.pak"):
                path = self.path.parent / name
                path.touch()
                with self.subTest(name=name), self.assertRaisesRegex(StepError, "CEF"):
                    linux.inspect_linux_package(self.path, self.names)
                path.unlink()

    def test_non_elf_and_retired_handler_fail_before_readelf(self):
        with patch.object(linux.subprocess, "run") as readelf:
            for content in (b"MZcore_document_policy", b"\x7fELFunknown",
                            b"\x7fELFcore_web_link\0browser_transfer_pending"):
                self.path.write_bytes(content)
                with self.assertRaises(StepError):
                    linux.inspect_linux_package(self.path, self.names)
            readelf.assert_not_called()

    def test_reject_unknown_driver_missing_owner_or_wrong_binary(self):
        with self.assertRaisesRegex(StepError, "differs"):
            linux.observe_linux_core(self.session, "0" * 64)
        self.session.capture_linux_owner.assert_not_called()
        self.session.transport = "other"
        with self.assertRaisesRegex(StepError, "ownership"):
            linux.observe_linux_core(self.session, self.sha)
        self.session.transport = "tauri-driver"
        del self.session.capture_linux_owner
        with self.assertRaisesRegex(StepError, "ownership"):
            linux.observe_linux_core(self.session, self.sha)

    def test_only_owned_listeners_are_compared_without_exporting_addresses(self):
        import psutil

        with patch.object(linux, "owned_application_pid", return_value=120), \
             patch("psutil.Process") as process, patch.object(linux.os.path, "samefile", return_value=True):
            app = process.return_value
            app.children.return_value = children(*CHILDREN)
            app.memory_maps.return_value = [SimpleNamespace(path="/app/taomni"),
                                            SimpleNamespace(path="/lib/" + WEBKIT)]
            app.net_connections.return_value = [
                SimpleNamespace(status=psutil.CONN_ESTABLISHED, laddr=None),
                SimpleNamespace(status=psutil.CONN_LISTEN, laddr=SimpleNamespace(ip="::1", port=41921)),
            ]
            linux.observe_linux_core(self.session, self.sha)
            app.net_connections.assert_not_called()
            listeners = set()
            evidence = linux.observe_linux_core(self.session, self.sha, listeners=listeners)
            app.net_connections.assert_called_once_with(kind="tcp")
            self.assertEqual(listeners, {("::1", 41921)})
            self.assertNotIn("41921", json.dumps(evidence))
            app.net_connections.side_effect = psutil.AccessDenied(120)
            with self.assertRaises(psutil.AccessDenied):
                linux.observe_linux_core(self.session, self.sha, listeners=set())

    def test_real_owner_and_positive_controls_are_needed_in_both_snapshots(self):
        with patch.object(linux, "owned_application_pid", return_value=120), \
             patch("psutil.Process") as process, patch.object(linux.os.path, "samefile", return_value=True):
            app = process.return_value
            valid = children(*CHILDREN)
            app.children.return_value = valid
            app.memory_maps.return_value = [SimpleNamespace(path="/app/taomni"),
                                            SimpleNamespace(path="/lib/" + WEBKIT)]
            evidence = linux.observe_linux_core(self.session, self.sha)
            self.assertEqual(evidence["created"], "490")
            self.assertEqual((evidence["childrenBefore"], evidence["childrenAfter"]), (2, 2))
            for tree in ([], children(CHILDREN[0]), children(*CHILDREN, "cef_subprocess")):
                for pair in ((tree, valid), (valid, tree)):
                    app.children.side_effect = pair
                    with self.assertRaises(StepError):
                        linux.observe_linux_core(self.session, self.sha)
            app.children.side_effect = None
            app.memory_maps.return_value.append(SimpleNamespace(path="/lib/libcef.so"))
            with self.assertRaisesRegex(StepError, "CEF"):
                linux.observe_linux_core(self.session, self.sha)
            app.memory_maps.return_value.pop()
            self.session.capture_linux_owner.side_effect = [{120: "490"}, {120: "491"}]
            with self.assertRaisesRegex(StepError, "changed"):
                linux.observe_linux_core(self.session, self.sha)


if __name__ == "__main__":
    unittest.main()
