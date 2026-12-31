"""Schedule live DRM reads only after a fresh stable task and fd inventory."""
from copy import deepcopy
import unittest
from unittest.mock import Mock, patch

from review import role_proof as proof


class GraphicsSchedule(unittest.TestCase):
    def test_fresh_rosters_then_exactly_one_full_read(self):
        tree = [[9, 8, 3]]
        sample = dict(roles=[dict(pid=9, start=8, parent=3)])
        trace = []
        point = Mock(driver="i915", render_minor=128)

        def roster(actual):
            self.assertEqual(actual, tree)
            trace.append("poll")
            return ["159"] if len(trace) == 1 else ["160"]

        def read(rows):
            self.assertIs(rows, sample["roles"])
            trace.append("read")
            return point

        with (patch.object(proof, "roster", roster), patch.object(proof.time, "sleep"),
              patch.object(proof.time, "monotonic_ns", side_effect=[10, 100])):
            self.assertIs(proof.capture_drm(tree, sample, read), point)
        self.assertEqual(trace, ["poll"] * 4 + ["read"])
        self.assertEqual(sample["drmRosterPolls"], 4)
        self.assertEqual(sample["drmWindow"], [10, 100])

    def test_never_retry_or_ignore_disappearing_descriptor(self):
        tree = [[9, 8, 3]]
        sample = dict(roles=[dict(pid=9, start=8, parent=3)])
        read = Mock(side_effect=[FileNotFoundError("159"), Mock(driver="i915", render_minor=128)])
        with patch.object(proof, "settle", return_value=3) as settle:
            with self.assertRaises(ValueError):
                proof.capture_drm([[9, 10, 3]], sample, read)
            settle.assert_not_called()
            with self.assertRaises(FileNotFoundError):
                proof.capture_drm(tree, sample, read)
            settle.assert_called_once_with(tree, False)
            read.assert_called_once()
        self.assertNotIn("drmWindow", sample)

    def test_counter_order_tied_to_callback_and_delivery(self):
        samples = [dict(drmRosterPolls=3, drmWindow=[n, n + 1]) for n in (1, 3, 9, 15, 17, 19)]
        events = [5, 6, 7, 11, 12]
        proof.drm_order(samples, events)
        for i, change in [(0, dict(drmRosterPolls=2)), (1, dict(drmWindow=[3, 5])),
                          (2, dict(drmWindow=[6, 8])), (2, dict(drmWindow=[10, 13])),
                          (3, dict(drmWindow=[11, 14])), (4, dict(drmWindow=[18, 17])),
                          (5, dict(drmWindow=[19, True]))]:
            corrupted = deepcopy(samples)
            corrupted[i].update(change)
            with self.subTest(index=i, change=change), self.assertRaises(ValueError):
                proof.drm_order(corrupted, events)
