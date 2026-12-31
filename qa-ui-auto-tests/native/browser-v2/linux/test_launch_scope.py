"""A PID namespace count must not stand in for parent and teardown evidence."""
from copy import deepcopy
import unittest

import launch_scope
from receipt_replay import verify_harness


def controls():
    row = {"privatePid": 2, "privateNet": 3, "privateUser": 3, "innerInit": 2,
           "lateDepth": 1, "outerParentMatches": 3, "ownerExit": 0, "killed": 3,
           "refusedBeforeExec": 0}
    return {"loopbackControl": {"rxBytes": 29, "txBytes": 29, "txPackets": 1, "rxPackets": 1, "other": 0},
            "launchScopeControl": {"exit": row, "loss": dict(row, ownerExit=-9),
                                   "beforeGuard": dict(row, ownerExit=-9, killed=0, refusedBeforeExec=3)}}


class InertScope(unittest.TestCase):
    def test_require_all_three_parent_scenarios_and_external_traffic_control(self):
        valid = controls()
        verify_harness(valid)
        for key in valid:
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_harness({k: v for k, v in valid.items() if k != key})
        labels = valid["launchScopeControl"]
        self.assertTrue(launch_scope.valid(labels))
        for mode in labels:
            altered = labels.copy()
            del altered[mode]
            self.assertFalse(launch_scope.valid(altered))
        self.assertFalse(launch_scope.valid({**labels, "owner": 5}))

    def test_missing_or_aliased_numeric_evidence_is_invalid(self):
        valid = controls()
        for mode, row in valid["launchScopeControl"].items():
            for key, value in row.items():
                for replacement in (value + 1, float(value), bool(value), None):
                    with self.subTest(mode=mode, key=key, replacement=replacement):
                        altered = deepcopy(valid)
                        altered["launchScopeControl"][mode][key] = replacement
                        with self.assertRaises(ValueError):
                            verify_harness(altered)

    def test_cannot_substitute_killed_children_for_pre_registration_refusals(self):
        valid = controls()
        scopes = valid["launchScopeControl"]
        scopes["beforeGuard"] = scopes["loss"]
        with self.assertRaisesRegex(ValueError, "process creation"):
            verify_harness(valid)

    def test_reject_metadata_outside_the_bounded_summary(self):
        for invalid in (None, 1, [], {"loss": 1}, {"exit": None, "loss": {}, "beforeGuard": {}}):
            self.assertFalse(launch_scope.valid(invalid))
        scopes = controls()["launchScopeControl"]
        scopes["exit"]["pid"] = 1
        self.assertFalse(launch_scope.valid(scopes))
