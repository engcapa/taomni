"""Checks for a signed upgrade, one rollback and a fresh desktop per version."""
from __future__ import annotations

from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest

import review_sdk
import review_upgrade as review
import run_sdk
import run_upgrade
import sdk_bundle as bundle
from runtime_image import CLIENT, HOST
from test_sdk import observed


def receipt():
    first, next_pin = bundle.DISPLAY, bundle.CPU
    since = 1_900_000_000
    until = since + run_upgrade.WINDOW
    doc = dict(schema=run_upgrade.SCHEMA, complete=True, cleanup=True, sandboxGatePassed=False,
               fixtureReleased=False, sdk=run_sdk.sdk_sources(), stages=[],
               linked="f" * 64, profileState="e" * 64, window=dict(before=since - 1, after=since + 1, until=until))
    for version, key, char in ((first, "base", "a"), (next_pin, "update", "b")):
        doc[key] = dict(version=version.version, sha256=version.archive, bytes=version.size,
                        envelopeSha256=char * 64)
    for label, pin, char, limit in (("original", first, "a", None), ("upgraded", next_pin, "b", until),
                                     ("restored", first, "a", until)):
        bound = bundle.identity(pin, char * 64, limit)
        doc["stages"].append(dict(stage=label, runtime="linux-" + pin.archive[:20], bound=bound,
                                  desktop=dict(owner=doc["linked"], inventory=pin.inventory,
                                               inventories=[first.inventory, next_pin.inventory]),
                                  retained=True, launch=dict(activation=bound["pointer"], profileState=doc["profileState"])))
    return doc


class Upgrade(unittest.TestCase):
    def test_wrong_history_and_replayed_desktop_activations(self):
        data = receipt()
        self.assertEqual(len(review.transitions(data)), 3)
        for key, value in (("before", 1_900_000_001), ("after", 1_899_999_999), ("until", True),
                           ("until", 1_900_000_001 + run_upgrade.WINDOW)):
            altered = deepcopy(data)
            altered["window"][key] = value
            with self.assertRaises(ValueError):
                review.transitions(altered)
        for n in range(3):
            for key in ("runtime", "bound", "stage", "launch"):
                altered = deepcopy(data)
                altered["stages"][n][key] = data["stages"][(n + 1) % 3][key]
                if key == "runtime" and n == 2:
                    continue  # Restoring the reviewed original runtime is required.
                with self.assertRaises(ValueError):
                    review.transitions(altered)
        for flag in ("sandboxGatePassed", "fixtureReleased"):
            with self.assertRaises(ValueError):
                review.transitions({**data, flag: True})

    def test_cold_switch_never_relinks_the_desktop(self):
        data = receipt()
        for n in range(3):
            stage = data["stages"][n]
            pin = bundle.CPU if n == 1 else bundle.DISPLAY
            until = data["window"]["until"] if n else None
            stamp = stage["bound"]["pointer"]
            message = run_sdk.switch_request(stage["stage"], pin, until, stamp)
            self.assertEqual(message, b"switch/sdk/" + bytes([n]) + (until or 0).to_bytes(8, "big"))
            for label, alternative, expiry, pointer in (
                ("close", pin, until, stamp),
                (stage["stage"], bundle.OFFSCREEN, until, stamp),
                (stage["stage"], pin, until, "a" * 64),
                (stage["stage"], pin, data["window"]["until"] + 1, stamp),
            ):
                with self.assertRaises(ValueError):
                    run_sdk.switch_request(label, alternative, expiry, pointer)
            crossed = deepcopy(data)
            crossed["stages"][n]["launch"]["profileState"] = "b" * 64
            with self.assertRaises(ValueError):
                review.transitions(crossed)
            for field, value in (("owner", "d" * 64), ("inventories", []), ("archives", "unbound")):
                altered = deepcopy(data)
                altered["stages"][n]["desktop"][field] = value
                with self.assertRaises(ValueError):
                    review.transitions(altered)

    def test_wrong_sdk_mode_or_expiry(self):
        for pin in bundle.DISPLAY, bundle.CPU:
            row = dict(observed("close"), activation=bundle.pointer(pin, 200),
                       desktopReadPixels=pin == bundle.CPU)
            review_sdk.evidence(row, pin, until=200)
            for expiry in (None, 201, False, -1, 2**64):
                with self.assertRaises(ValueError):
                    review_sdk.evidence(row, pin, until=expiry)
        with self.assertRaises(ValueError):
            bundle.activation(bundle.OFFSCREEN, 200)

    def test_read_exact_activation_created_during_upgrade(self):
        with tempfile.TemporaryDirectory() as folder:
            class Module:
                module = Path(folder)
            path = Module.module / "active.json"
            until = 5000 + run_upgrade.WINDOW
            for pin, offset in ((bundle.CPU, 0), (bundle.CPU, 1), (bundle.DISPLAY, 0)):
                path.write_text(json.dumps(bundle.activation(pin, until + offset)))
                if offset == 0 and pin == bundle.CPU:
                    self.assertEqual(run_upgrade.deadline(Module, 4999, 5000), until)
                else:
                    with self.assertRaises(ValueError):
                        run_upgrade.deadline(Module, 4999, 5000)

    def test_only_both_executables_may_differ(self):
        first = {HOST: "host", CLIENT: "client", "libcef.so": "cef"}
        second = {HOST: "next-host", CLIENT: "next-client", "libcef.so": "cef"}
        self.assertTrue(run_upgrade.changed(first, second))
        for bad in (first, {**second, HOST: first[HOST]}, {**second, CLIENT: first[CLIENT]},
                    {**second, "libcef.so": "other"}, {**second, "extra": "other"}):
            self.assertFalse(run_upgrade.changed(first, bad))


if __name__ == "__main__":
    unittest.main()
