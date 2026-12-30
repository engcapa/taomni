"""A windowless buffer cannot stand in for an X window, or vice versa."""
from __future__ import annotations

import os
from pathlib import Path
from unittest.mock import patch
import tempfile
import unittest

import build_owner
import broker_scope
import run_owner
import service_view
import windowless_frame
from test_service_view import sample


class Windowless(unittest.TestCase):
    def test_failure_diagnostics_are_bounded_labels(self):
        with tempfile.TemporaryFile() as stream:
            stream.write(b"Invalid ozone platform: private\n" * 3)
            stream.write(b"CEF windowless session refused\n" + b" " * 131072)
            stream.write(b"Missing X server\n")
            stream.flush()
            at = stream.tell()
            self.assertEqual(windowless_frame.failure_kinds(stream), ["session", "invalid-ozone"])
            self.assertEqual(stream.tell(), at)
        self.assertEqual(windowless_frame.failure_kinds(stream), ["unavailable"])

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

    def test_exactly_one_matching_readonly_marker_for_each_mode(self):
        for mode, marker in windowless_frame.MARKERS.items():
            with patch.dict(os.environ, {}, clear=True), \
                    patch("os.path.lexists", side_effect=lambda p: p == marker), \
                    patch("os.statvfs") as info:
                info.return_value.f_flag = os.ST_RDONLY
                windowless_frame.isolated(mode)
                windowless_frame.isolated()
                for other in set(windowless_frame.MARKERS) - {mode}:
                    with self.assertRaises(ValueError):
                        windowless_frame.isolated(other)
                info.return_value.f_flag = 0
                with self.assertRaises(ValueError):
                    windowless_frame.isolated(mode)
        for paths in ([], list(windowless_frame.MARKERS.values())):
            with patch("os.path.lexists", side_effect=paths.__contains__), self.assertRaises(ValueError):
                windowless_frame.isolated()

    def test_cpu_rendering_keeps_the_display_process_checks_but_requires_osr_pixels(self):
        data = dict(samples=[sample() for _ in range(3)], mode="cpu-view", baseline={"filters": 1})
        self.assertTrue(service_view.checked(data, 3))
        with self.assertRaises(ValueError):
            service_view.checked(data | {"mode": "windowless"}, 3)
        data["samples"][1]["roles"][1]["displayProbeCommand"] = False
        with self.assertRaises(ValueError):
            service_view.checked(data, 3)
        frame = windowless_frame.proof(b"\xff" * windowless_frame.BYTES, 11, run_owner.blank_image())
        rows = [dict(roles=[dict(role="browser", pid=11, start=4)]) for _ in range(3)]
        view = dict(mode="cpu-view", desktopBlank=frame, samples=rows)
        run_owner.require_surface(view)
        with self.assertRaises(ValueError):
            run_owner.require_surface(view | {"desktopBlank": frame | {"xid": 4}})

    def test_guardian_requires_driver_and_matching_mode(self):
        rows = sample()["roles"]
        for role in service_view.SERVICES:
            with self.assertRaises(ValueError):
                service_view.chain(rows, role, 3, 1, angle=True)
        for row in (rows[0], rows[1], rows[3], rows[4]):
            row.update(unsafeSwitches=[], displayProbeCommand=False, displayNetworkCommand=False)
        gpu = rows[1]
        gpu.update(gpuFailureFatal=True, softwareDriverRequested=True,
                   runtimeImages=["libcef.so", "libvk_swiftshader.so", "libvulkan.so.1", "taomni_cef_qa"])
        for role in service_view.SERVICES:
            broker_scope.pair(rows, role, 3, 1, guarded=True, angle=True)
            with self.assertRaises(ValueError):
                service_view.chain(rows, role, 3, 1)
        history = [dict(pid=r["pid"], start=r["start"], parent=r["parent"],
                        firstMs=10, lastMs=30, roleHint=r["role"] if r["pidInit"] else "unknown")
                   for r in rows]
        info = dict(mode="windowless", history={"processes": history}, baseline={"filters": 1},
                    timeline=[dict(ms=12, event="blank")],
                    samples=[dict(sample(), roles=rows, ms=ms) for ms in (25, 35, 45)],
                    serviceStart=dict(ms=20, services=service_view.started(history, 3, 20)))
        self.assertTrue(service_view.checked(info, 3))
        service_view.check_start(info, 3)
        with self.assertRaises(ValueError):
            service_view.check_start(info | {"mode": "display-blank"}, 3)
        for change in (dict(gpuFailureFatal=False), dict(softwareDriverRequested=False),
                       dict(runtimeImages=["libcef.so", "taomni_cef_qa"])):
            bad = [rows[0], {**gpu, **change}, *rows[2:]]
            with self.assertRaises(ValueError):
                service_view.check_start(info | {"samples": [dict(sample(), roles=bad, ms=25)]}, 3)
            with self.assertRaises(ValueError):
                service_view.chain([rows[0], {**gpu, **change}, *rows[2:]],
                                   "gpu-process", 3, 1, angle=True)


if __name__ == "__main__":
    unittest.main()
