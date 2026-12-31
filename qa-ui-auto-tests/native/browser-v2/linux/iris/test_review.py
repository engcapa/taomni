"""An OSR interval must advance at each paint on the original device."""
from dataclasses import replace
import unittest

from review import linux_graphics, work


class PaintWork(unittest.TestCase):
    def test_each_resize_needs_a_strict_increment_on_one_client(self):
        points = [linux_graphics.Graphics(32, 1234, 128, "i915", 10, value) for value in (100, 120, 180, 210)]
        self.assertEqual(work(points), 90)
        for i in range(4):
            with self.assertRaises(ValueError):
                work(points[:i] + points[i + 1:])
            for changed in (dict(pid=33), dict(start=1235), dict(client=11), dict(driver="xe"),
                            dict(render_minor=129), dict(engine_ns=0), dict(engine_ns=True)):
                with self.subTest(index=i, change=changed), self.assertRaises(ValueError):
                    work(points[:i] + [replace(points[i], **changed)] + points[i + 1:])
            if i:
                with self.assertRaises(ValueError):
                    work(points[:i] + [points[i-1]] + points[i+1:])
