"""Only an accessible root-owned DRM node in the original lab host can be pinned."""
from contextlib import ExitStack
import os
from pathlib import Path
import stat
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build
import linux_drm
import runtime


@unittest.skipUnless(sys.platform == "linux", "Linux DRM ownership")
class SnapshotTest(unittest.TestCase):
    def setUp(self):
        self.node = dict(st_dev=6, st_ino=859, st_rdev=os.makedev(226, 128),
                         st_mode=stat.S_IFCHR | 0o660, st_ctime_ns=1234567890, st_uid=0)
        self.pin = "6:859:57984:8624:1234567890"

    def snapshot(self, *, uid=1000, euid=1000, env=None, initial=None, changed=None,
                 access=True, mapping="0 0 4294967295", overflow="65534"):
        with ExitStack() as stack:
            stack.enter_context(patch.dict(os.environ, env or {}, clear=True))
            stack.enter_context(patch.object(os, "getuid", return_value=uid))
            stack.enter_context(patch.object(os, "geteuid", return_value=euid))
            stack.enter_context(patch.object(Path, "read_text", side_effect=[mapping, overflow]))
            stack.enter_context(patch.object(os, "access", return_value=access))
            first = SimpleNamespace(**{**self.node, **(initial or {})})
            last = SimpleNamespace(**{**self.node, **(changed or {})})
            nodes = iter([first, last])

            def lstat(path):
                if path == Path("/dev/dri/renderD128"):
                    return next(nodes)
                raise FileNotFoundError

            stack.enter_context(patch.object(Path, "lstat", new=lstat))
            return linux_drm.snapshot()

    def test_initial_non_root_builder_can_pin_a_root_owned_render_node(self):
        self.assertEqual(self.snapshot(), self.pin)
        self.assertEqual(self.snapshot(env={"TAOMNI_LOCAL_DRM": "untrusted"}), self.pin)
        with patch.object(Path, "lstat", side_effect=PermissionError):
            self.assertEqual(linux_drm.snapshot(), "")

    def test_denies_invalid_or_unreadable_map_ci_and_ambiguous_builders(self):
        for inputs in (dict(uid=0, euid=0), dict(uid=65534, euid=65534), dict(euid=0),
                       dict(mapping=PermissionError()), dict(overflow=FileNotFoundError()),
                       dict(mapping="1000 1000 1"), dict(mapping="0 1000 1"), dict(overflow="1000"),
                       dict(env={"GITHUB_ACTIONS": "true"}), dict(env={"CI": "true"}),
                       dict(access=False)):
            with self.subTest(inputs=inputs):
                self.assertEqual(self.snapshot(**inputs), "")

    def test_nonroot_non_drm_and_swapped_entries_cannot_supply_evidence(self):
        for changes in (dict(st_uid=1000), dict(st_uid=65534), dict(st_ino=0),
                        dict(st_mode=stat.S_IFLNK | 0o777), dict(st_mode=stat.S_IFREG | 0o600),
                        dict(st_rdev=os.makedev(1, 128)), dict(st_rdev=os.makedev(226, 129))):
            with self.subTest(changes=changes):
                self.assertEqual(self.snapshot(initial=changes), "")
        for field, value in self.node.items():
            with self.subTest(replaced=field):
                self.assertEqual(self.snapshot(changed={field: value + 1}), "")


@unittest.skipUnless(sys.platform == "linux", "Linux stock package")
class BuildTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.pin = "6:859:57984:8624:1234567890"
        (self.root / "release").mkdir()
        (self.root / "release" / build.HOST).touch()

    def test_no_environment_or_stale_snapshot_can_supply_a_host_proof(self):
        with patch.dict(os.environ, {"TAOMNI_LOCAL_DRM": "ambient"}, clear=True), \
                patch.object(build, "drm_snapshot", return_value=self.pin), \
                patch.object(build.subprocess, "run") as command:
            for flags in ({}, {"namespace": True}, {"relay": True}, {"stock": True}):
                build.compile_host(self.root, self.root, "pin", workbench=False, **flags)
                self.assertNotIn("TAOMNI_LOCAL_DRM", command.call_args.kwargs["env"])
            build.compile_host(self.root, self.root, "pin", workbench=False, stock=True, local_drm=self.pin)
            self.assertEqual(command.call_args.kwargs["env"]["TAOMNI_LOCAL_DRM"], self.pin)
            command.reset_mock()
            for flags in (dict(stock=True, local_drm=self.pin + "1"), dict(local_drm=self.pin),
                          dict(stock=True, namespace=True, local_drm=self.pin)):
                with self.assertRaises(ValueError):
                    build.compile_host(self.root, self.root, "pin", workbench=False, **flags)
            command.assert_not_called()

    def test_pinned_client_revalidates_before_downloading_or_compiling(self):
        with patch.object(runtime, "current", return_value="linux-x86_64"), \
                patch.object(linux_drm, "snapshot", return_value=self.pin), \
                patch.object(runtime, "download") as download, \
                patch.object(runtime.vendor, "extract", return_value=self.root / "sdk"), \
                patch.object(runtime, "compile_client") as compile_client, \
                patch.object(runtime.posix_runtime, "inventory", return_value=(b"{}", {})):
            for flags in (dict(stock=True, local_drm=self.pin + "1"), dict(local_drm=self.pin),
                          dict(stock=True, media=True, local_drm=self.pin),
                          dict(stock=True, relay=True, local_drm=self.pin)):
                with self.assertRaises(ValueError):
                    runtime.prepare(self.root, self.root / "invalid", False, **flags)
            download.assert_not_called()
            compile_client.assert_not_called()
            runtime.prepare(self.root, self.root / "stock", False, stock=True, local_drm=self.pin)
            self.assertIn("-DTAO_LOCAL_DRM=" + self.pin, compile_client.call_args.args[2])
            runtime.prepare(self.root, self.root / "default", False)
            self.assertIn("-DTAO_LOCAL_DRM=", compile_client.call_args.args[2])

    def test_package_uses_a_single_snapshot_for_both_compilers(self):
        with patch.object(build, "drm_snapshot", return_value=self.pin) as snapshot, \
                patch.object(build, "clean_source", return_value="commit"), \
                patch.object(build, "prepare", return_value=(b"{}", {})) as client, \
                patch.object(build, "inventory", return_value=(b"{}", "hash")), \
                patch.object(build, "compile_host") as host, patch.object(build.subprocess, "run"), \
                patch.object(build, "package", return_value={"sha256": "fake"}), patch.object(build, "Signer"):
            for i, stock in enumerate((False, True)):
                build.build(self.root / ("bv3-" + str(i) * 32), self.root / f"scratch-{i}",
                            self.root / "cache", self.root / "target", dock=False, upgrade=False,
                            ports=None, assemble_only=True, stock=stock)
                for compiler in (client, host):
                    self.assertEqual(compiler.call_args.kwargs["stock"], stock)
                    self.assertEqual(compiler.call_args.kwargs["local_drm"], self.pin if stock else "")
            snapshot.assert_called_once_with()
