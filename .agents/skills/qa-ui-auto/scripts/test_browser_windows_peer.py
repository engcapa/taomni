"""Installed browser stream ownership and bounded cleanup of failed QA sessions."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import Mock, patch

import psutil

from qa_ui_auto.fixtures import browser_windows_network as network
from qa_ui_auto.fixtures import browser_windows_peer as peer
from qa_ui_auto.fixtures import browser_windows_workbench as workbench


class InstalledBrowserPeer(TestCase):
    def test_both_endpoints_single_process_and_exact_image_are_required(self):
        local, remote = ("127.0.0.1", 58180), ("127.0.0.1", 58642)
        connection = Mock()
        connection.getsockname.return_value = local
        connection.getpeername.return_value = remote
        def row(pid=os.getpid(), address=remote, state=psutil.CONN_ESTABLISHED):
            return SimpleNamespace(pid=pid, laddr=address, raddr=local, status=state)

        image = Path(__file__).resolve(strict=True)
        with patch.object(psutil, "net_connections") as table, patch.object(psutil, "Process") as process:
            process.return_value.exe.return_value = str(image)
            process.return_value.is_running.return_value = True
            table.return_value = [row()]
            self.assertTrue(peer.owns_connection(connection, image))
            self.assertTrue(peer.owns_connection(connection, fixture=True))
            self.assertFalse(peer.owns_connection(connection, image, fixture=True))
            self.assertFalse(peer.owns_connection(connection, image.with_name("other")))
            process.return_value.is_running.return_value = False
            self.assertFalse(peer.owns_connection(connection, image))
            process.return_value.is_running.return_value = True
            for rows in ([], [row(pid=None)], [row(), row()], [row(address=local)], [row(state="CLOSED")]):
                table.return_value = rows
                self.assertFalse(peer.owns_connection(connection, image))
            table.return_value = [row(pid=os.getpid() + 1)]
            self.assertFalse(peer.owns_connection(connection, fixture=True))
            table.side_effect = psutil.AccessDenied()
            self.assertFalse(peer.owns_connection(connection, image))

    def test_stream_totals_include_each_connect_and_its_fixture_origin(self):
        record = SimpleNamespace(expected=["trusted", "trusted-result", "connect", "tunneled",
                                           "connect", "tunneled-result"])
        for module, tunnel in ((6, 0), (3, 3), (2, 2), (4, 3), (4, 2)):
            record.module_connections, record.tunnel_connections = module, tunnel
            self.assertEqual(network.verified_connections(record), (module, tunnel) == (4, 2))

    def test_installed_tabs_share_one_lease_and_restart_needs_a_new_one(self):
        with TemporaryDirectory() as root:
            marker = Path(root) / ".cef-owner"
            marker.write_bytes(b"a" * 36)
            server = SimpleNamespace(initial_lease=None)
            workbench.verify_active_lease(marker, server, "first")
            workbench.verify_active_lease(marker, server, "second")
            with self.assertRaises(workbench.StepError):
                workbench.verify_active_lease(marker, server, "reopened")
            marker.rename(Path(root) / "old")
            marker.write_bytes(b"b" * 36)
            with self.assertRaises(workbench.StepError):
                workbench.verify_active_lease(marker, server, "restored")
            workbench.verify_active_lease(marker, server, "reopened")
            marker.write_bytes(b"")
            with self.assertRaises(workbench.StepError):
                workbench.verify_active_lease(marker, server, "reopened")

    def test_failure_waits_for_the_ui_and_does_not_delete_a_lease(self):
        with TemporaryDirectory() as root, patch.object(workbench.time, "sleep"):
            marker = Path(root) / ".cef-owner"
            owner = SimpleNamespace(workbench_marker=marker)
            session = Mock()
            self.assertEqual(workbench.close_after_failure(owner, session)["status"], "no-lease")
            session.execute.assert_not_called()
            marker.touch()
            session.execute.return_value = None
            self.assertEqual(workbench.close_after_failure(owner, session)["status"], "unverified-window")
            self.assertTrue(marker.exists())
            scripts = []
            def reply(script):
                scripts.append(script)
                self.assertIn("http://tauri.localhost", script)
                self.assertIn("bv2-workbench", script)
                self.assertIn("关闭标签", script)
                if len(scripts) == 4:
                    marker.unlink()  # Simulate successful retirement by the host.
                tabs, surfaces, clicked = [(2, 2, True), (2, 2, False), (1, 1, True),
                                           (1, 0, False)][len(scripts) - 1]
                return {"tabs": tabs, "surfaces": surfaces, "clicked": clicked}

            session.execute.side_effect = reply
            self.assertEqual(workbench.close_after_failure(owner, session), {"status": "released", "requested": 2})
            for script, previous in zip(scripts, (3, 2, 2, 1), strict=True):
                self.assertIn(f"tabs < {previous}", script)

    def test_a_stale_marker_is_reported_when_the_window_does_not_close(self):
        with TemporaryDirectory() as root, patch.object(workbench.time, "sleep"):
            marker = Path(root) / ".cef-owner"
            marker.touch()
            session = Mock()
            session.execute.return_value = {"tabs": 1, "surfaces": 1, "clicked": True}
            with patch.object(workbench.time, "monotonic", side_effect=[0, 1, 23]):
                report = workbench.close_after_failure(SimpleNamespace(workbench_marker=marker), session)
            self.assertEqual(report, {"status": "unconfirmed", "requested": 1})
            self.assertTrue(marker.exists())
