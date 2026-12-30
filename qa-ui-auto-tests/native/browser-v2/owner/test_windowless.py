"""A windowless buffer cannot stand in for an X window, or vice versa."""
from __future__ import annotations

import os
from pathlib import Path
import tempfile
import unittest

import build_owner
import broker_scope
import run_owner
import service_view
import windowless_frame
from test_service_view import sample


class Windowless(unittest.TestCase):
    def test_desktop_reads_only_fixed_size_white_file(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder).resolve() / "frame"
            raw = b"\xff" * windowless_frame.BYTES
            for bad in (b"", raw[:-1], raw + b" ", raw[:-1] + b"\xfe", b"\0" + raw[1:]):
                path.write_bytes(bad)
                path.chmod(0o600)
                with self.assertRaises(ValueError):
                    windowless_frame.read_frame(path)
            path.write_bytes(raw)
            self.assertEqual(windowless_frame.read_frame(path), raw)
            path.chmod(0o640)
            with self.assertRaises(ValueError):
                windowless_frame.read_frame(path)
            path.chmod(0o600)
            alias = path.with_name("alias")
            alias.symlink_to(path)
            with self.assertRaises(ValueError):
                windowless_frame.read_frame(alias)
            alias.unlink()
            os.link(path, alias)
            with self.assertRaises(ValueError):
                windowless_frame.read_frame(path)

    def test_reject_crossed_receipts_or_dimensions(self):
        frame = windowless_frame.proof(b"\xff" * windowless_frame.BYTES, 11, run_owner.blank_image())
        rows = [dict(roles=[dict(role="browser", pid=11, start=4)]) for _ in range(3)]
        data = dict(mode="windowless", desktopBlank=frame, samples=rows)
        run_owner.require_surface(data)
        for mode in ("direct", "display-blank", "host-display-blank"):
            with self.assertRaises(ValueError):
                run_owner.require_surface({**data, "mode": mode})
        for mutation in ({"xid": 1}, {"owner": 12}, {"width": 800.0}, {"height": 501},
                         {"format": "RGBA8"}, {"sourceSha256": frame["sha256"]}):
            with self.assertRaises(ValueError):
                run_owner.require_surface({**data, "desktopBlank": {**frame, **mutation}})

    def test_guardian_requires_driver_and_matching_mode(self):
        rows = sample()["roles"]
        for role in service_view.SERVICES:
            with self.assertRaises(ValueError):
                service_view.chain(rows, role, 3, 1, windowless=True)
        for row in (rows[0], rows[1], rows[3], rows[4]):
            row.update(unsafeSwitches=[], displayProbeCommand=False, displayNetworkCommand=False)
        gpu = rows[1]
        gpu.update(gpuFailureFatal=True, softwareDriverRequested=True,
                   runtimeImages=["libcef.so", "libvk_swiftshader.so", "libvulkan.so.1", "taomni_cef_qa"])
        for role in service_view.SERVICES:
            broker_scope.pair(rows, role, 3, 1, guarded=True, windowless=True)
            with self.assertRaises(ValueError):
                service_view.chain(rows, role, 3, 1)
        for change in (dict(gpuFailureFatal=False), dict(softwareDriverRequested=False),
                       dict(runtimeImages=["libcef.so", "taomni_cef_qa"])):
            with self.assertRaises(ValueError):
                service_view.chain([rows[0], {**gpu, **change}, *rows[2:]],
                                   "gpu-process", 3, 1, windowless=True)


if __name__ == "__main__":
    unittest.main()
