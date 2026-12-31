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
    def test_idle_monitor_never_counts_as_work(self):
        from linux_graphics import fixed_clients, parse
        raw = "drm-driver: i915\ndrm-client-id: 2\ndrm-engine-render: 0 ns\n"
        with self.assertRaises(ValueError):
            parse(3, 8, 128, raw)
        idle = parse(3, 8, 128, raw, include_idle=True)
        active = replace(idle, engine_ns=1200, client=1)
        self.assertEqual(fixed_clients({active, idle}), (active, 2))
        for change in [dict(driver="xe"), dict(client=1), dict(engine_ns=1), dict(pid=11),
                       dict(start=10), dict(render_minor=129), dict(client=-1)]:
            with self.assertRaises(ValueError):
                fixed_clients({active, replace(idle, **change)})
        for bad in ({idle}, {active}, {active, idle, replace(idle, client=45)}):
            with self.assertRaises(ValueError):
                fixed_clients(bad)
