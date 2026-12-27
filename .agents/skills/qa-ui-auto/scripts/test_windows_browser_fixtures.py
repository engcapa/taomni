"""Windows compatibility still requires an owned server and pinned package."""
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch
import json
import os

from qa_ui_auto import browser_mail as mail
from qa_ui_auto.fixtures import browser_route_origin as origin


class WindowsBrowserFixtures(TestCase):
    @patch.dict(os.environ, {"GITHUB_ACTIONS": "false", "RUNNER_ENVIRONMENT": "local"})
    def test_release_rejects_wrong_platform_consumer_or_bytes(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            receipt = mail.WINDOWS_RECEIPT
            (root / "provenance.json").write_text(json.dumps(receipt))
            (root / receipt["archive"]).write_bytes(b"other package")
            with self.assertRaisesRegex(RuntimeError, "digest"):
                mail.release_input(root, mail.CASE, "windows-x86_64")
            for case, target in [(mail.CASE, mail.PLATFORM), ("TC-MODULES-101", "windows-x86_64")]:
                with self.assertRaisesRegex(RuntimeError, "compatibility"):
                    mail.release_input(root, case, target)
            for env in ({"GITHUB_ACTIONS": "true"}, {"RUNNER_ENVIRONMENT": "github-hosted"}):
                with patch.dict(os.environ, env), self.assertRaisesRegex(RuntimeError, "compatibility"):
                    mail.release_input(root, mail.CASE, "windows-x86_64")

    @patch.object(origin.platform, "system", return_value="Windows")
    def test_only_owned_ordinary_origin_is_mapped_and_previous_environment_restored(self, _):
        ctx = SimpleNamespace(case_id="TC-BROWSER-006")
        sock = SimpleNamespace(getsockname=lambda: ("127.0.0.1", 45239))
        servers = SimpleNamespace(servers=[SimpleNamespace(socket=sock)], origin="http://127.0.0.1:45239")
        with patch.dict(os.environ, {origin.PORT_KEY: "previous"}):
            origin.configure_origin(ctx, servers)
            self.assertEqual(servers.origin, "http://browser.taomni.test:45239")
            self.assertEqual(os.environ[origin.PORT_KEY], "45239")
            origin.restore_origin(ctx)
            self.assertEqual(os.environ[origin.PORT_KEY], "previous")
            for case in ("057", "064", "069"):
                ctx.case_id = "TC-BROWSER-" + case
                servers.origin = "http://127.0.0.1:45239"
                origin.configure_origin(ctx, servers)
                self.assertEqual(servers.origin, "http://127.0.0.1:45239")
                self.assertEqual(os.environ[origin.PORT_KEY], "previous")

    def test_other_interfaces_and_privileged_ports_rejected(self):
        for address in [("0.0.0.0", 45239), ("127.0.0.1", 80)]:
            server = SimpleNamespace(socket=SimpleNamespace(getsockname=lambda: address))
            with self.assertRaises(RuntimeError):
                origin.map_windows_fixture(SimpleNamespace(), server)

    def test_download_barrier_aborts_on_shutdown(self):
        from threading import Event
        from unittest.mock import Mock
        from qa_ui_auto.fixtures.browser_slow_transfer import DownloadBarrier

        servers = SimpleNamespace(record=Mock(), stopping=Event())
        servers.stopping.set()
        barrier = DownloadBarrier()
        self.assertFalse(barrier.hold(servers, 1024))
        self.assertTrue(barrier.aborted.is_set())
        self.assertFalse(barrier.released.is_set())

    @patch("qa_ui_auto.browser_download_conflict.platform.system", return_value="Linux")
    def test_managed_download_still_uses_pause_and_resume(self, _):
        from qa_ui_auto.browser_download_conflict import transfer_barrier
        ctx = SimpleNamespace(fixture_context=SimpleNamespace(case_id="TC-BROWSER-052"))
        with patch("qa_ui_auto.native_steps.run_native_step") as run:
            for phase in ["ready", "hold", "held", "release", "published"]:
                transfer_barrier(ctx, phase)
        self.assertEqual([c.args[1:] for c in run.call_args_list], [
            ("wait_for", '[data-testid="browser-download-pause"]:not([disabled])'),
            ("click", '[data-testid="browser-download-pause"]'),
            ("wait_for", '[data-testid="browser-download-task"][data-state="paused"]'),
            ("click", '[data-testid="browser-download-resume"]'),
            ("wait_for", '[data-testid="browser-download-task"][data-state="completed"]'),
        ])
