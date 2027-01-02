"""A comparison browser failure may retain categories, never raw browser diagnostics."""
from io import BytesIO
from types import SimpleNamespace
from unittest import TestCase
from unittest.mock import patch

from qa_ui_auto.fixtures.browser_compat import chrome_startup as startup


class ChromeFailureEvidence(TestCase):
    def test_controlled_launch_errors_are_redacted_even_with_executable_paths_and_urls(self):
        collector = startup.Startup()
        collector.drain(BytesIO(
            b"Sandbox cannot access executable D:/sensitive/chrome.exe\n"
            b"Network service crashed or was terminated, confidential process details\n"
            b"GPU process launch failed: error_code=4321\n"
            b"URL https://sensitive.invalid/x net_error -138 net_error -385\n"))
        self.assertEqual(collector.categories, {
            "sandboxExecutable", "networkServiceGone", "gpuLaunch", "networkAccessDenied", "localNetworkChecks"})

    def test_bounded_classification_has_no_free_text_or_network_addresses(self):
        collector = startup.Startup()
        collector.drain(BytesIO(
            b"URL https://private.invalid/secret net_error -202\n"
            b"client@internal net_error=-200 net_error: -107\n"
            b"net_error -105 net_error -105 net_error -5555 127.0.0.1\n"
            b"unrecognized net_error -20277\n"
            b"GPU process isn't usable. Goodbye.\n"))
        proc = SimpleNamespace(poll=lambda: 37)
        lab = SimpleNamespace(access=SimpleNamespace(reference_hello=3), count=lambda key: 0)
        self.assertEqual(collector.failed(proc, lab, "chrome-h3"),
                         dict(categories=["authority", "dns", "gpu", "hostname", "other", "tlsProtocol"],
                              requests=0, exit=True, tlsHello=3))

    @patch.object(startup.subprocess, "Popen")
    def test_preserves_network_flags_and_drains_only_the_selected_ephemeral_process(self, spawn):
        args = ["test.exe", "--no-proxy-server", "https://fixture.example.org"]
        for observe in (False, True):
            spawn.return_value.stderr = BytesIO(b"net_error -130\n") if observe else None
            proc, collector = startup.launch(args, observe=observe, env={}, folder="disposable")
            collector.finish()
            self.assertEqual(collector.categories, {"proxy"} if observe else set())
            self.assertEqual(spawn.call_args.args[0], [args[0], "--enable-logging=stderr", *args[1:]]
                             if observe else args)
            self.assertEqual(spawn.call_args.kwargs["stderr"],
                             startup.subprocess.PIPE if observe else startup.subprocess.DEVNULL)
            self.assertEqual(len(args), 3)
            if observe:
                self.assertTrue(proc.stderr.closed)
                self.assertFalse(collector.worker.is_alive())
