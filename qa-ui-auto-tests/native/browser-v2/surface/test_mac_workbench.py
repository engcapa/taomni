"""macOS controller contracts. No CEF, GUI events or platform keys."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

from hosted_blank import mac_image, manifest
from mac_exit import HelperExits
from mac_observer import MacOwner, RecordedSocket, options_valid, validate_sample
from mac_workbench import verify


class MacWorkbenchTests(unittest.TestCase):
    @patch("hosted_blank.inventory")
    @patch("hosted_blank.subprocess.run")
    def test_each_app_uses_foundation_xml_before_signing(self, run, inventory):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "surface/taomni_cef_qa.app/Contents/Frameworks/Helper.app").mkdir(parents=True)
            _, binary = mac_image(root, "macosx64")
            app = binary.parents[2]
            commands = [call.args[0] for call in run.call_args_list]
            for bundle in (app, app / "Contents/Frameworks/Helper.app"):
                index, = [i for i, command in enumerate(commands)
                          if "--sign" in command and command[-1] == bundle]
                self.assertEqual(commands[index - 1], [
                    "/usr/bin/plutil", "-convert", "xml1", bundle / "Contents/Info.plist"])

    def test_heartbeat_observes_fork_before_its_launch_record(self):
        owner = Mock(report={"events": []}, identities={}, binary=Path("/qa"))
        helper = {"role": "renderer"}
        owner.exits.helpers = {42: helper}
        rows = {42: b"taomni_cef_qa Helper --type=renderer"}
        owner.commands.return_value = rows
        active = dict(probe=0, sandbox=1, writeDenied=1, birthUs=12, internet=0)
        owner.sample.side_effect = [{**active, "sandbox": 0}, active]
        self.assertEqual(MacOwner.subscribe(owner), rows)
        self.assertEqual(helper["initial"], active)
        self.assertEqual(owner.identities, {42: 12})
        owner.commands.side_effect = [{43: b"unknown"}, {}]
        with self.assertRaisesRegex(ValueError, "untracked"):
            MacOwner.subscribe(owner)

    def test_enrollment_query_must_finish_before_blank(self):
        owner = Mock(report={"events": []}, identities={}, binary=Path("/qa"))
        owner.exits.helpers = {}
        query = {43: b"/usr/bin/profiles status -type enrollment"}
        owner.commands.side_effect = [query, {43: b"(profiles)"}, {}]
        self.assertEqual(MacOwner.subscribe(owner), {})
        self.assertIn(43, owner.report["enrollmentQueries"])
        owner.report["events"].append("blank")
        owner.commands.side_effect = [query, {}]
        with self.assertRaisesRegex(ValueError, "untracked"):
            MacOwner.subscribe(owner)

    def test_only_kernel_confirmed_renderer_retirement_can_restart_a_census(self):
        owner = Mock(report={})
        renderer = dict(role="renderer", initial={"birthUs": 12}, waitStatus=0)
        owner.exits.helpers = {10: renderer}
        row = dict(internet=0, probe=1)
        zombie = b"(taomni_cef_qa Helper (Renderer))"
        for code in (None, -9, 1):
            renderer["returncode"] = code
            with self.assertRaisesRegex(ValueError, "unconfirmed"):
                MacOwner.confirm_retirement(owner, 10, zombie, row)
        renderer["returncode"] = 0
        for argv, sample in [(b"--type=renderer --no-sandbox", row), (zombie, {**row, "internet": 1})]:
            with self.assertRaisesRegex(ValueError, "invalid live"):
                MacOwner.confirm_retirement(owner, 10, argv, sample)
        MacOwner.confirm_retirement(owner, 10, zombie, row)
        self.assertEqual(owner.report["retirements"][0]["pid"], 10)
        owner.census.side_effect = [None, "complete"]
        self.assertEqual(MacOwner.observe(owner), "complete")
        self.assertEqual(owner.census.call_count, 2)

    def test_incremental_sdk_copy_cannot_sign_recursively_linked_framework(self):
        with tempfile.TemporaryDirectory() as temp:
            tree = Path(temp).resolve()
            (tree / "Versions/A/Libraries").mkdir(parents=True)
            try:
                (tree / "Versions/Current").symlink_to("A", target_is_directory=True)
            except OSError as error:
                if getattr(error, "winerror", None) == 1314:
                    self.skipTest("real framework symlinks require POSIX or Windows developer mode")
                raise
            (tree / "Libraries").symlink_to("Versions/A/Libraries", target_is_directory=True)
            self.assertIn(b"Versions/A/Libraries", manifest(tree))
            # BSD ln -sf A Current follows Current the second time.
            (tree / "Versions/A/A").symlink_to("A", target_is_directory=True)
            with self.assertRaises((OSError, RuntimeError)):
                manifest(tree)

    def test_manifest_propagates_a_loop_error_before_signing(self):
        # Exercise the strict resolution contract even on hosts unable to
        # construct the real macOS framework links above.
        with tempfile.TemporaryDirectory() as temp:
            tree = Path(temp).resolve()
            (tree / "Current").mkdir()
            with patch.object(Path, "resolve", side_effect=RuntimeError("loop")) as resolve:
                with self.assertRaisesRegex(RuntimeError, "loop"):
                    manifest(tree)
                resolve.assert_called_once_with(strict=True)

    def test_changed_manifest_is_rejected_before_launch(self):
        with tempfile.TemporaryDirectory() as temp:
            stage = Path(temp).resolve()
            (stage / "image").mkdir()
            file = stage / "image/test"
            file.write_text("changed")
            with self.assertRaisesRegex(ValueError, "tree changed"):
                verify(stage, file, "0" * 64)

    def test_role_and_sandbox_must_match_actual_process(self):
        gpu = b"taomni_cef_qa Helper --type=gpu-process"
        service = b"--type=utility --utility-sub-type=network.mojom.NetworkService "
        self.assertTrue(options_valid(gpu, "gpu"))
        self.assertTrue(options_valid(service + b"--service-sandbox-type=network", "network"))
        for args, role in [(gpu, "renderer"), (gpu + b" --no-sandbox", "gpu"),
                           (gpu + b" --disable-gpu-sandbox=true", "gpu"),
                           (gpu + b" --remote-debugging-port=0", "gpu"),
                           (gpu + b" --type=gpu-process", "gpu"),
                           (service + b"--service-sandbox-type=none", "network"),
                           (service + b"--service-sandbox-type=network", "storage")]:
            self.assertFalse(options_valid(args, role))

    def test_missing_seatbelt_denial_or_incomplete_scan_is_not_offline_evidence(self):
        good = dict(probe=0, sandbox=1, writeDenied=1, birthUs=1000, internet=0)
        validate_sample(good, helper=True)
        for changes in (dict(probe=4), dict(birthUs=0), dict(internet=1), dict(sandbox=0),
                        dict(sandbox=-1), dict(writeDenied=0), dict(writeDenied=-1)):
            with self.assertRaises(ValueError):
                validate_sample({**good, **changes}, helper=True)
        with self.assertRaises(ValueError):
            validate_sample(good, helper=False)

    @patch("mac_exit.select.kqueue", create=True)
    @patch("mac_exit.select.kevent", create=True)
    def test_repeated_observations_do_not_rearm_an_exit_or_erase_its_identity(self, event, queue):
        with patch.multiple("mac_exit.select", create=True, KQ_FILTER_PROC=1, KQ_EV_ADD=2,
                            KQ_EV_ONESHOT=3, KQ_NOTE_EXIT=4):
            watcher = HelperExits(22, {})
            rows = [(23, b"taomni_cef_qa Helper --type=gpu-process")]
            watcher.snapshot(rows)
            watcher.helpers[23]["initial"] = {"birthUs": 100}
            watcher.snapshot(rows)
            event.assert_called_once()
            queue.return_value.control.assert_called_once()
            self.assertEqual(watcher.helpers[23]["initial"], {"birthUs": 100})

    def test_partial_records_preserve_order_across_reads(self):
        owner = Mock(report={"events": [], "eventMs": []})
        owner.ms.side_effect = [100, 200, 300, 400]
        stream = Mock()
        trace = RecordedSocket(stream, owner)
        stream.recv.side_effect = [b"launch ren", b"derer\nblank\nclos", b"ed\nshutdown\n"]
        trace.recv(4096)
        owner.subscribe.assert_not_called()
        trace.recv(4096)
        owner.subscribe.assert_called_once()
        owner.observe.assert_called_once()
        trace.recv(4096)
        self.assertEqual(owner.report["events"], ["launch renderer", "blank", "closed", "shutdown"])
        self.assertEqual(owner.report["eventMs"], [100, 200, 300, 400])


if __name__ == "__main__":
    unittest.main()
