"""Binding and freshness contracts for the CPU-only desktop comparison."""
from copy import deepcopy
from pathlib import Path
import unittest

import review_seats
import review_sdk
import sdk_bundle
import sdk_seats as seats
from nested_display import bindings
from test_sdk import observed
from weston_build import HEADER


def live(backend):
    keys = ("weston", "Xvfb") + (("Xwayland",) if backend == "xwayland" else ())
    peers = {name: dict(sha256="a" * 64, pid=index, start=400, namespacePid=index - 5, socketInode=index + 5)
             for index, name in enumerate(keys, 20)}
    display = dict(backend=backend, seat="Xvfb", renderer="pixman", interfacesSha256="b" * 64, peers=peers)
    seat = dict(owner=dict(pid=110, local=11, start=450), display=display,
                points=[dict(monotonicNs=n * 1000, width=960, height=600) for n in range(1, 4)])
    if backend == "wayland":
        seat["observer"] = dict(compositorPid=20, compositorStart=400, readySeq=3,
                                tool=dict(module="c" * 64, client="d" * 64, header=HEADER))
        for seq, point in enumerate(seat["points"], 8):
            point.update(seq=seq, object=20)
    return dict(observed("close"), seat=seat, activation=sdk_bundle.initial_pointer(sdk_bundle.CPU),
                desktopReadPixels=True)


class Seats(unittest.TestCase):
    def test_exclusive_display_capabilities(self):
        base = Path("/tmp/taomni-nested-ct94_4")
        for backend, other in (("wayland", "xwayland"), ("xwayland", "wayland")):
            args = bindings(base, backend)
            mounts, env = seats.display_arguments(backend, args)
            self.assertNotIn("QA_CHILD_SCREEN", env)
            self.assertNotIn("/opt/auth", mounts)
            self.assertNotIn("/opt/screen", mounts)
            self.assertEqual(env["GDK_BACKEND"], "x11" if backend == "xwayland" else "wayland")
            for bad in (args + args, args + bindings(base, other), bindings(base, other),
                        bindings(Path("/home/qa"), backend), args + ["--share-net"]):
                with self.assertRaises(ValueError):
                    seats.display_arguments(backend, bad)

    def test_require_current_native_main_surface_and_process(self):
        point = dict(pid=91, local=4, start=5, roots=1, main=1, outputs=1, seq=8, object=123,
                     width=960, bufferWidth=960, height=600, bufferHeight=600, monotonicNs=100)
        seats.sample(point, 91, 4, 5, 200)
        for key in set(point) - {"seq"}:
            with self.assertRaises(ValueError, msg=key):
                seats.sample(dict(point, **{key: 0 if key != "monotonicNs" else 201}), 91, 4, 5, 200)
        with self.assertRaises(ValueError):
            seats.sample(point, 91, 4, 5, 100 + seats.MAX_AGE)

    def test_independent_seat_and_lifecycle_scopes(self):
        for mode in seats.BACKENDS:
            row = live(mode)
            review_seats.desktop(row, mode)
            review_sdk.evidence(row, sdk_bundle.CPU, platform=True)
            with self.assertRaises(ValueError):
                review_sdk.evidence(row, sdk_bundle.CPU)
            for key in ("monotonicNs", "height", "width") + (("seq", "object") if mode == "wayland" else ()):
                changed = deepcopy(row)
                changed["seat"]["points"][1][key] = 1
                with self.assertRaises(ValueError):
                    review_seats.desktop(changed, mode)
            wrong = deepcopy(row)
            wrong["seat"]["display"]["peers"]["weston"]["pid"] = 110
            with self.assertRaises(ValueError):
                review_seats.desktop(wrong, mode)
            with self.assertRaises(ValueError):
                review_seats.desktop(row, "wayland" if mode == "xwayland" else "xwayland")
