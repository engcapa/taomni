"""The inert loader matrix must distinguish file grants, access and Windows status."""
from copy import deepcopy
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

if sys.platform == "win32":
    from candidate import file_digest
    from loader_check import IMAGE, MARKER, configure_access, copy_pair, execute, verify_controls
    from sandbox_access import package_access, token_evidence


@unittest.skipUnless(sys.platform == "win32", "Windows only")
class LoaderTests(unittest.TestCase):
    def setUp(self):
        self.hashes = {IMAGE: "a" * 64, MARKER: "b" * 64}
        self.runs = []
        for mode in ("container", "lpac"):
            for access, exe, dll, code in (
                ("both", True, True, "0x00000000"),
                ("exe-only", True, False, "0xC0000022"),
                ("directory-only", False, False, "0xC0000022"),
                ("no-tree", False, False, "0xC0000135"),
            ):
                sid = f"S-1-15-2-1-2-3-4-5-6-{len(self.runs)}"
                lpac = mode == "lpac"
                file_rx = {IMAGE: exe, MARKER: dll}
                process = {"role": "loader-control", "exitCode": int(code, 16)}
                child = {
                    **process, "pid": 2, "containerSid": sid, "appContainer": True,
                    "expectedContainer": True, "integrityRid": 4096, "lpac": lpac,
                    "packageAccess": {"allApplications": not lpac, "restrictedApplications": True, "lpac": lpac},
                    "primaryRx": {".": access != "no-tree", **file_rx},
                    "firstMs": 1.1, "sampleMs": 1.2, "exitMs": 2.1,
                    "startupThread": {"ms": 1.5, "state": "no-thread-token"},
                }
                empty = {"registered": False, "folder": False}
                self.runs.append({
                    "mode": mode, "access": access, "fileRx": file_rx, "directoryRx": access != "no-tree",
                    "exitCode": code, "expectedNetworkSid": sid, "postHashes": self.hashes.copy(),
                    "createResult": "0x00000000", "cleaned": True, "remainingAfterCleanup": [],
                    "ownerPid": 1, "jobTimeline": {"processes": [
                        {**process, "pid": 1, "appContainer": False}, child,
                    ]},
                    "appContainerLifecycle": {
                        "before": empty.copy(), "afterCleanup": empty.copy(), "restored": True,
                        "beforeProcess": {"registered": True, "folder": True},
                        "afterExit": {"registered": True, "folder": True}, "removeResult": "0x00000000",
                    },
                })

    def test_install_comparison_distinguishes_the_two_lpac_children_and_low_reader(self):
        from loader_check import verify_install_controls

        runs = []
        for mode in ("lpac", "install"):
            for access in ("no-tree", "both", "install"):
                loaded = access == "both" or access == mode == "install"
                row = deepcopy(self.runs[4 if loaded else 7])
                row.update(mode=mode, access=access,
                           expectedNetworkSid=f"S-1-15-2-1-2-3-4-5-6-{len(runs)}")
                child = row["jobTimeline"]["processes"][1]
                child.update(containerSid=row["expectedNetworkSid"],
                             installCapability=mode == "install")
                row["controlReaders"] = {
                    "normal": {".": True, IMAGE: True, MARKER: True},
                    "low": {name: access != "both" for name in (".", IMAGE, MARKER)},
                }
                runs.append(row)
        verify_install_controls(self.hashes, runs)
        for index, change in [
            (1, {"controlReaders": {}}), (3, {"cleaned": False}),
            (2, {"exitCode": "0x00000000"}), (5, {"directoryRx": False}),
        ]:
            invalid = deepcopy(runs)
            invalid[index].update(change)
            with self.assertRaises(ValueError):
                verify_install_controls(self.hashes, invalid)
        for index in (0, 1, 2, 3, 4, 5):
            for field in ("reader", "capability"):
                invalid = deepcopy(runs)
                if field == "reader":
                    low = invalid[index]["controlReaders"]["low"]
                    low[MARKER] = not low[MARKER]
                else:
                    del invalid[index]["jobTimeline"]["processes"][1]["installCapability"]
                with self.assertRaises(ValueError):
                    verify_install_controls(self.hashes, invalid)
        with self.assertRaises(ValueError):
            verify_install_controls(self.hashes, runs[:-1])
        with self.assertRaises(ValueError):
            verify_controls(self.hashes, runs)

    def test_install_acl_is_exclusive_to_the_unmodified_inert_pair(self):
        from loader_install import grant_control_files

        with tempfile.TemporaryDirectory() as directory:
            runtime = Path(directory).resolve()
            for name in (IMAGE, MARKER):
                (runtime / name).write_bytes(name.encode())
            hashes = {name: file_digest(runtime / name) for name in (IMAGE, MARKER)}
            with patch("loader_install.subprocess.run") as apply:
                with self.assertRaises(ValueError):
                    grant_control_files(runtime, hashes)
                with patch("loader_install.validate_runtime"):
                    extra = runtime / "libcef.dll"
                    extra.touch()
                    with self.assertRaisesRegex(ValueError, "exactly"):
                        grant_control_files(runtime, hashes)
                    extra.unlink()
                    with self.assertRaisesRegex(ValueError, "bytes changed"):
                        grant_control_files(runtime, {**hashes, MARKER: "a" * 64})
                    with self.assertRaisesRegex(ValueError, "capability access"):
                        grant_control_files(runtime, hashes)
                    self.assertEqual(apply.call_count, 1)
                    self.assertEqual(apply.call_args.args[0][1], str(runtime))
                    self.assertTrue(all(rule.endswith(":(OI)(CI)(RX)")
                                        for rule in apply.call_args.args[0][3:]))

    def test_opt_in_cannot_change_the_original_loader_modes(self):
        with patch("loader_check.disposable_root") as create:
            for mode, access, extra in (("install", "both", False),
                                        ("lpac", "install", False),
                                        ("container", "both", True),
                                        ("lpac", "exe-only", True)):
                with self.assertRaisesRegex(ValueError, "unexpected control mode"):
                    execute(self.hashes, mode, access, {}, compare_install=extra)
            create.assert_not_called()

    def test_exact_contents_and_output_exclusion(self):
        with patch("loader_check.disposable_root") as create, self.assertRaises(ValueError):
            execute({**self.hashes, IMAGE: "../../other"}, "container", "both", {})
        create.assert_not_called()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory).resolve()
            build, runtime = root / "loader-build", root / "runtime"
            build.mkdir()
            runtime.mkdir()
            for name in [IMAGE, MARKER]:
                (build / name).write_bytes(name.encode())
            hashes = {name: file_digest(build / name) for name in [IMAGE, MARKER]}
            with patch("loader_check.WORK", root):
                for invalid in ({**hashes, "other.dll": hashes[MARKER]}, {IMAGE: hashes[IMAGE]},
                                {**hashes, IMAGE: hashes[MARKER]}, {**hashes, IMAGE: None}):
                    with self.assertRaises(ValueError):
                        copy_pair(runtime, invalid)
                copy_pair(runtime, hashes)
                with self.assertRaises(FileExistsError):
                    copy_pair(runtime, hashes)
                self.assertEqual(hashes, {p.name: file_digest(p) for p in runtime.iterdir()})
                with patch("loader_check.subprocess.run") as change, self.assertRaises(ValueError):
                    configure_access(runtime, hashes, "both")
                change.assert_not_called()

    def test_exact_matrix_and_cleanup_required(self):
        verify_controls(self.hashes, self.runs)
        for bad in [self.runs[:-1], self.runs[::-1], [*self.runs[:-1], self.runs[0]]]:
            with self.assertRaises(ValueError):
                verify_controls(self.hashes, bad)
        for change in [
            {"cleaned": False}, {"remainingAfterCleanup": [12]}, {"expectedNetworkSid": "other"},
            {"directoryRx": False}, {"fileRx": {IMAGE: True, MARKER: False}}, {"postHashes": {}},
            {"exitCode": "0x72000005"}, {"exitCode": "0xC0000022"}, {"createResult": "0x80070005"},
        ]:
            runs = deepcopy(self.runs)
            runs[0].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                verify_controls(self.hashes, runs)
        for key in ["removeResult", "restored", "before", "beforeProcess", "afterExit", "afterCleanup"]:
            runs = deepcopy(self.runs)
            del runs[3]["appContainerLifecycle"][key]
            with self.assertRaises(ValueError):
                verify_controls(self.hashes, runs)

    def test_access_denied_missing_dll_and_untrusted_parent_exit_are_distinct(self):
        for index in [1, 2, 3, 5, 6, 7]:
            runs = deepcopy(self.runs)
            runs[index]["exitCode"] = "0xC0000135" if index % 4 != 3 else "0xC0000022"
            with self.assertRaisesRegex(ValueError, "unexpected loader result"):
                verify_controls(self.hashes, runs)
        for change in [{"lpac": True}, {"expectedContainer": False}, {"exitCode": 0},
                       {"containerSid": "elsewhere"}, {"primaryRx": {}}, {"integrityRid": 8192}]:
            runs = deepcopy(self.runs)
            runs[1]["jobTimeline"]["processes"][1].update(change)
            with self.assertRaises(ValueError):
                verify_controls(self.hashes, runs)

    def test_the_control_requires_the_expected_thread_observation_before_exit(self):
        for state in (None, {}, {"state": "gone", "ms": 1.8},
                      {"state": "unavailable", "error": "PermissionError", "ms": 1.9},
                      {"state": "sampled", "rx": {".": True}, "ms": 1.9},
                      {"state": "no-thread-token", "ms": 1.0},
                      {"state": "no-thread-token", "ms": 2.5},
                      {"state": "no-thread-token", "ms": float("nan")}):
            runs = deepcopy(self.runs)
            runs[-1]["jobTimeline"]["processes"][1]["startupThread"] = state
            with self.subTest(state=state), self.assertRaisesRegex(ValueError, "thread sample"):
                verify_controls(self.hashes, runs)

    def test_missing_or_conflicting_lpac_signals_never_imply_isolation(self):
        sid = self.runs[0]["expectedNetworkSid"]
        with patch("sandbox_access.identification"), patch("sandbox_access.group_read") as read:
            for answers in ([True], [False, False], [False, True, False, False]):
                read.side_effect = answers
                with self.assertRaises(ValueError):
                    package_access(10, sid)
        for answer in [PermissionError("private"), {"lpac": False}]:
            observed = {"integrityRid": 4096, "appContainer": True, "containerSid": sid, "lpac": True}
            with patch("sandbox_access.inspect_process_token", return_value=observed), \
                    patch("sandbox_access.package_access", side_effect=[answer]):
                result = token_evidence(10)
            self.assertIn("lpacProbeError", result)
            self.assertNotIn("lpac", result)
            self.assertNotIn("private", str(result))
            self.assertEqual(result["integrityRid"], 4096)


if __name__ == "__main__":
    unittest.main()
