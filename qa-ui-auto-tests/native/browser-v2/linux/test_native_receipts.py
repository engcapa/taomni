"""A valid installation does not grant an engine launch or cover a missing run."""
from __future__ import annotations

from copy import deepcopy
import unittest

from native_receipts import ENGINE, PACKAGE, assess_engine, selection, verify_owner


PINS = ",".join(f"{kind}=cef-{kind}@{digit * 64}"
                for kind, digit in zip(("matrix", "replacement", "faults"), "abc"))


def sample(layout):
    def process(role, pid, parent, images):
        return dict(role=role, pid=pid, parent=parent, start=100 + pid, imageKnown=True,
                    mappedExpectedCef=True, runtimeImages=images)
    host = layout == "host"
    roles = [process("browser", 5, 4 if host else 3, ["taomni_cef_qa", "libcef.so"])]
    if host:
        roles.append(process("supervisor", 4, 3, ["taomni_cef_host_qa"]))
    return dict(topology=layout, onlyLoopback=True, owner=4 if host else 5, controller=3,
                samples=[{"roles": deepcopy(roles)} for _ in range(3)])


class NativeReceipts(unittest.TestCase):
    def test_require_distinct_pinned_reports_and_no_path_arguments(self):
        self.assertEqual(set(selection(PACKAGE, PINS)), {"matrix", "faults", "replacement"})
        matrix = PINS.split(",")[0]
        self.assertEqual(selection(ENGINE, PINS), selection(ENGINE, matrix))
        for case, pins in (
            (ENGINE, matrix.replace("cef-matrix", "../cef-matrix")),
            (ENGINE, matrix + "\n"), (ENGINE, matrix + "," + matrix),
            (ENGINE, matrix.replace("a" * 64, "0" * 63)),
            (PACKAGE, matrix), (PACKAGE, PINS.replace("cef-faults", "cef-matrix")),
            (PACKAGE, PINS.replace("b" * 64, "c" * 64)), ("unrelated", PINS),
        ):
            with self.subTest(case=case, pins=pins), self.assertRaises(ValueError):
                selection(case, pins)

    def test_real_browser_and_host_images_require_stable_owners(self):
        for layout in ("direct", "host"):
            verify_owner(sample(layout), layout)
            for change in ({"start": 99}, {"parent": 7}, {"imageKnown": False},
                           {"runtimeImages": ["taomni_cef_qa"]}, {"mappedExpectedCef": False}):
                row = sample(layout)
                row["samples"][1]["roles"][0].update(change)
                with self.subTest(layout=layout, change=change), self.assertRaises(ValueError):
                    verify_owner(row, layout)
            for change in ({"onlyLoopback": False}, {"owner": 7}, {"controller": 1},
                           {"samples": sample(layout)["samples"][:2]}):
                with self.assertRaises(ValueError):
                    verify_owner({**sample(layout), **change}, layout)
        row = sample("host")
        row["samples"][0]["roles"][1]["runtimeImages"].append("libcef.so")
        with self.assertRaises(ValueError):
            verify_owner(row, "host")

    def test_consistent_refusal_and_missing_disruption_never_count_as_launch(self):
        controls = {prefix + layout: [] for prefix in ("", "xwayland-", "wayland-")
                    for layout in ("direct", "host")}
        record = dict(controls=controls, failedDisruptions=[])
        self.assertTrue(assess_engine(record)["passed"])
        for key in controls:
            refused = {**record, "controls": {**controls, key: ["unknown-blank"]}}
            self.assertFalse(assess_engine(refused)["passed"])
        self.assertFalse(assess_engine({**record, "failedDisruptions": ["host-owner-loss"]})["passed"])
        del controls["wayland-host"]
        with self.assertRaises(ValueError):
            assess_engine(record)
