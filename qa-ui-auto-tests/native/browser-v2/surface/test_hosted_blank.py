"""Protocol regression tests without a CEF process."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

from blank_peer import cleanup, diagnostic_sites, handshake, observe
from hosted_blank import identify_service, manifest, service_key, sign


class BlankTests(unittest.TestCase):
    def test_service_lookup_only_accepts_sdk_mojo_names(self):
        lib = self.root / "fake"
        lib.write_bytes(b"\0demo.mojom.Test\0bad/path.mojom.Test\0")
        self.assertEqual(identify_service(lib, service_key(b"demo.mojom.Test")), "demo.mojom.Test")
        self.assertEqual(identify_service(lib, service_key(b"bad/path.mojom.Test")), "unknown")
        self.assertEqual(identify_service(lib, 0), "unknown")

    def test_sanitized_diagnostics(self):
        self.assertEqual(diagnostic_sites(b"[123:ERROR:gpu/a.cc(123)] /private/profile\n"
                                          b"[1:FATAL:app.mm:43] secret"), ["a.cc:123", "app.mm:43"])

    def test_restarted_service_retains_both_intents_and_never_releases(self):
        for role in ("gpu", "network"):
            with self.subTest(role=role):
                intent = "launch " + role
                self.stream.recv.side_effect = [
                    f"bootstrap v\n{intent}\nlaunch storage\n".encode(),
                    f"{intent}\n".encode(),
                ]
                record = {}
                with self.assertRaisesRegex(ValueError, "repeated child"):
                    handshake(self.stream, self.root, "v", record)
                self.assertEqual(record["events"], ["bootstrap v", intent, "launch storage", intent])
                self.stream.sendall.assert_not_called()

    def test_rejection_cannot_release_frame(self):
        self.stream.recv.side_effect = [b"bootstrap v\nrefused unsandboxed\nrefused network\n"]
        record = {}
        with self.assertRaisesRegex(ValueError, "refused child"):
            handshake(self.stream, self.root, "v", record)
        self.assertEqual(record["events"][-2:], ["refused unsandboxed", "refused network"])
        self.stream.sendall.assert_not_called()

    @unittest.skipUnless(hasattr(__import__("os"), "getuid"), "POSIX runner")
    def test_failed_exec_closes_both_endpoints(self):
        with TemporaryDirectory() as scratch:
            root = Path(scratch)
            with patch("blank_peer.subprocess.Popen", side_effect=FileNotFoundError), self.assertRaises(FileNotFoundError):
                observe(root / "missing", root, "v", {})

    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.frame = self.root / "view.bgra"
        self.frame.write_bytes(b"\xff" * 1600000)
        self.stream = Mock()

    @patch("blank_peer.sys.platform", "linux")
    def test_blank_heartbeat_and_shutdown_never_send_documents(self):
        self.stream.recv.side_effect = [b"boot", b"strap v\nlaunch gpu\nlaunch network\nlaunch renderer\n",
                                       b"created\nloaded-blank\nview-size 800 500\nblank\n",
                                       *[b"heartbeat\n"] * 3, b"closed\nshutdown\n"]
        record = {}
        audit = Mock(return_value={"blockers":["zygote:seccomp"]})
        handshake(self.stream, self.root, "v", record, audit)
        audit.assert_called_once_with()
        self.assertEqual(record["sandbox"]["blockers"], ["zygote:seccomp"])
        self.assertEqual(record["whitePixels"], 400000)
        self.assertEqual([c.args[0] for c in self.stream.sendall.call_args_list],
                         [b"H" + bytes(12)] * 3 + [b"Q" + bytes(12)])

    def test_reject_wrong_paint_release_and_duplicate_service(self):
        for events in [b"launch network\nlaunch network\n", b"released\n", b"closed\n", b"blank\n"]:
            self.frame.write_bytes(b"\0" * 1600000)
            self.stream.recv.side_effect = [b"bootstrap v\n" + events, b""]
            with self.assertRaises(ValueError):
                handshake(self.stream, self.root, "v", {})
        self.stream.sendall.assert_not_called()

    def test_key_removed_even_on_sign_failure(self):
        image = self.root / "image"
        image.mkdir()
        item = image / "child"
        item.write_bytes(b"example")
        original = manifest(image)
        item.write_bytes(b"replacement")
        self.assertNotEqual(original, manifest(image))
        key = self.root / "once.pem"
        key.write_bytes(b"fixture")
        with patch("hosted_blank.subprocess.run", side_effect=OSError()), self.assertRaises(OSError):
            sign(self.root, image)
        self.assertFalse(key.exists())

    @patch("blank_peer.sys.platform", "darwin")
    @patch("blank_peer.subprocess.check_output", return_value=b"  1 0 1 system\n 42 1 42 other\n")
    @patch("blank_peer.os.killpg", create=True)
    def test_mac_does_not_signal_an_empty_group(self, killpg, ps):
        child = Mock(pid=919, returncode=0)
        report = {}
        self.assertTrue(cleanup(child, report))
        killpg.assert_not_called()
        self.assertFalse(report["forcedTermination"])
        self.assertEqual(report["remainingPids"], [])

    @patch("blank_peer.sys.platform", "darwin")
    @patch("blank_peer.signal.SIGKILL", 9, create=True)  # Windows has no POSIX kill signal.
    @patch("blank_peer.subprocess.check_output", side_effect=[b"  919 42 919 browser\n", b""])
    @patch("blank_peer.os.killpg", create=True)
    def test_mac_timeout_still_reaps_and_reports_forced_termination(self, killpg, ps):
        import signal
        child = Mock(pid=919, returncode=None)
        report = {}
        self.assertTrue(cleanup(child, report))
        killpg.assert_called_once_with(919, signal.SIGKILL)
        self.assertTrue(report["forcedTermination"])

    def test_lost_shutdown_receipt_cannot_pass(self):
        self.stream.recv.side_effect = [
            b"bootstrap v\nlaunch gpu\nlaunch network\nlaunch renderer\n",
            b"created\nloaded-blank\nview-size 800 500\nblank\n",
            b"heartbeat\nheartbeat\nheartbeat\nclosed\nloop-ended\n", b"",
        ]
        with patch("blank_peer.sys.platform", "darwin"), self.assertRaisesRegex(ValueError, "channel closed early"):
            handshake(self.stream, self.root, "v", {})

    @patch("blank_peer.sys.platform", "darwin")
    @patch("blank_peer.time.sleep")
    def test_mac_shutdown_requires_loop_end_once(self, sleep):
        for tail, error in [(b"shutdown\n", "missing loop end"),
                            (b"loop-ended\nloop-ended\nshutdown\n", "duplicate shutdown"),
                            (b"loop-ended\nshutdown\n", None)]:
            self.frame.write_bytes(b"\xff" * 1600000)
            self.stream.recv.side_effect = [
                b"bootstrap v\nlaunch gpu\nlaunch network\nlaunch renderer\n",
                b"created\nloaded-blank\nview-size 800 500\nblank\n",
                b"heartbeat\nheartbeat\nheartbeat\nclosed\n" + tail,
            ]
            report = {}
            if error:
                with self.assertRaisesRegex(ValueError, error):
                    handshake(self.stream, self.root, "v", report)
            else:
                handshake(self.stream, self.root, "v", report)
                self.assertGreaterEqual(report["shutdownMs"], 0)

    @patch("mac_exit.select.kqueue", create=True)
    def test_helper_exit_does_not_replace_browser_status(self, kqueue):
        from mac_exit import HelperExits, NOTE_EXITSTATUS
        report = {"exitBeforeCleanup": 2}
        helpers = HelperExits(123, report)
        helpers.helpers[124] = {"role": "renderer"}
        kqueue.return_value.control.return_value = [Mock(ident=124, data=0, fflags=NOTE_EXITSTATUS)]
        helpers.finish()
        helpers.verify(["launch renderer"])
        self.assertEqual(report["helpers"][124]["returncode"], 0)
        self.assertEqual(report["exitBeforeCleanup"], 2)
        with self.assertRaisesRegex(ValueError, "incomplete Helper"):
            helpers.verify(["launch renderer", "launch gpu"])
        for code in (2, -9, None):
            helpers.helpers[124]["returncode"] = code
            with self.assertRaisesRegex(ValueError, "abnormal Helper"):
                helpers.verify(["launch renderer"])

    @patch("hosted_blank.sys.platform", "darwin")
    @patch.dict("os.environ", GITHUB_ACTIONS="true", QA_BLANK="1", QA_MAC_SHUTDOWN="1")
    @patch("hosted_blank.os.getuid", return_value=501, create=True)
    @patch("mac_graphics.preflight")
    @patch("hosted_blank.subprocess.run")
    @patch("hosted_blank.mac_postflight")
    @patch("hosted_blank.observe")
    @patch("hosted_blank.sign")
    @patch("hosted_blank.mac_image")
    def test_shutdown_series_checks_each_fresh_profile_and_stops_on_failure(
            self, image, signature, observe, postflight, codesign, preflight, uid):
        import hashlib
        from hosted_blank import run

        tree = self.root / "image"
        tree.mkdir()
        binary = tree / "test.app/Contents/MacOS/test"
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b"test")
        image.return_value = tree, binary
        signature.return_value = hashlib.sha256(manifest(tree)).hexdigest()
        for fail in (False, True):
            root = self.root / str(fail)
            root.mkdir()
            record = {"cefLaunched": False, "graphics": "angle"}
            observe.reset_mock()
            codesign.reset_mock()
            observe.side_effect = [None, ValueError("nonzero exit") if fail else None, None]
            if fail:
                with self.assertRaisesRegex(ValueError, "nonzero exit"):
                    run(root, None, "macosarm64", record)
            else:
                run(root, None, "macosarm64", record)
            count = 2 if fail else 3
            self.assertEqual(len(record["blankRuns"]), count)
            self.assertEqual(len({call.args[1] for call in observe.call_args_list}), count)
            self.assertEqual(codesign.call_count, count)
            for item in record["blankRuns"]:
                self.assertTrue(item["postflightCodeSignature"] and item["unchanged"])
        self.assertEqual(preflight.call_count, 2)

    @patch("hosted_blank.sys.platform", "darwin")
    @patch.dict("os.environ", GITHUB_ACTIONS="true", QA_BLANK="1", QA_MAC_SHUTDOWN="0")
    @patch("hosted_blank.os.getuid", return_value=501, create=True)
    @patch("hosted_blank.mac_image", return_value=(None, None))
    @patch("hosted_blank.sign")
    @patch("mac_graphics.preflight", side_effect=ValueError("angle-mac2"))
    @patch("hosted_blank.observe")
    def test_unsupported_metal_never_launches_or_retries_on_cpu(self, observe, preflight, *mocks):
        from hosted_blank import run

        record = {"cefLaunched": False, "graphics": "angle", "passed": False}
        with self.assertRaisesRegex(ValueError, "angle-mac2"):
            run(self.root, None, "macosx64", record)
        observe.assert_not_called()
        self.assertFalse(record["cefLaunched"] or record["passed"])
        self.assertNotIn("blank", record)
        self.assertEqual(record["graphics"], "angle")

    @patch("hosted_blank.observe")
    def test_intel_work_is_checked_after_exit_and_cpu_does_not_supply_it(self, observe):
        from hosted_blank import mac_observe
        from mac_graphics import sample_intel
        from sdk import VERSION

        report = {"helpers": {807: {"role": "gpu", "returncode": 0}}, "exitBeforeCleanup": 0}
        mac_observe(None, self.root, report, None)
        observe.assert_called_once_with(None, self.root, VERSION, report)
        self.assertNotIn("intelHardwareVerified", report)
        with self.assertRaisesRegex(ValueError, "missing Intel GPU work"):
            mac_observe(None, self.root, report, {"kind": "intel", "hypervisor": True})
        self.assertIs(observe.call_args.kwargs["mac_gpu"], sample_intel)
        self.assertFalse(report["intelHardwareVerified"])
        self.assertEqual(report["exitBeforeCleanup"], 0)
