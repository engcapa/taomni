"""A busy device or retained counter alone cannot attest to CEF work."""
from dataclasses import replace
import unittest

from linux_graphics import Graphics, measured_work


class WorkInterval(unittest.TestCase):
    def setUp(self):
        self.first = Graphics(234, 22, 128, "i915", 7, 900)
        self.last = replace(self.first, engine_ns=950)

    def test_render_time_is_a_delta_with_idle_subintervals_allowed(self):
        for middle in (self.first, self.last):
            self.assertEqual(measured_work([self.first, middle, self.last]), 50)

    def test_stale_or_discontinuous_evidence_is_rejected(self):
        for bad in ([], [self.first, self.last], [self.first] * 3, [self.first] * 4,
                    [self.first, None, self.last]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                measured_work(bad)
        for field, value in (("pid", 235), ("start", 23), ("driver", "xe"), ("render_minor", 129),
                             ("client", 8), ("engine_ns", 899), ("engine_ns", 951)):
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                measured_work([self.first, replace(self.first, **{field: value}), self.last])


class FixedClients(unittest.TestCase):
    def test_idle_and_missing_gpu_are_rejected(self):
        from linux_graphics import fixed_sample, parse
        raw = "drm-driver: i915\ndrm-client-id: 2\ndrm-engine-render: 0 ns\n"
        with self.assertRaises(ValueError):
            parse(3, 8, 128, raw)
        gpu = dict(role="gpu-process", pidInit=True)
        for roles in ([], [gpu, gpu], [dict(role="gpu-process", pidInit=False)]):
            with self.assertRaises(ValueError):
                fixed_sample(roles)

    def test_descriptor_close_is_not_a_negative_device_observation(self):
        import tempfile
        from pathlib import Path
        from unittest.mock import patch
        import linux_graphics as graphics
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp) / "9/fd"
            directory.mkdir(parents=True)
            (directory / "4").symlink_to("/dev/null")
            gpu = dict(role="gpu-process", pidInit=True, pid=9, start=101)
            with (patch.object(graphics, "Path", return_value=Path(tmp)),
                  patch.object(graphics, "process_start", return_value=101),
                  patch.object(graphics, "sample", return_value="ok") as sample):
                self.assertEqual(graphics.fixed_sample([gpu]), "ok")
                (directory / "5").symlink_to(directory / "gone")
                with self.assertRaises(FileNotFoundError):
                    graphics.fixed_sample([gpu])
                self.assertEqual(sample.call_count, 1)
