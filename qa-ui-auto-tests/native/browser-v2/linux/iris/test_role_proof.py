"""Small Linux-only controls for the pre-display role and first-paint checks."""
from copy import deepcopy
import unittest
from unittest.mock import patch

from review import matrix, role_proof as proof


def example(label):
    browser = label == "browser"
    storage = label == "storage"
    mode = 0 if browser else 2
    flags = [] if not storage else ["--use-angle"]
    return dict(role=label, pid=3, parent=2, start=4, uidMatches=True, gidMatches=True,
                controlVariable=browser, inheritedControl=browser, inheritedInternal=False,
                channelsCloseOnExec=True, channelEnds=["entry"] if browser else [], fdCount=5,
                serviceSandbox="utility" if storage else "", loaderOverride=False, brokerHint="",
                argumentCount=1 if browser else 12, argumentFormat="argv" if browser else "title",
                unsafeSwitches=flags, unsafeOption=storage, displayProbeCommand=False,
                displayNetworkCommand=False, softwareDriverRequested=False, noNewPrivileges=True,
                imageKnown=True, mappedExpectedCef=True, runtimeImages=proof.CORE.copy(),
                namespaceGroups=dict(pid=mode, net=mode, user=mode), pidDepth=1 if browser else 3,
                privatePid=not browser, privateUser=not browser, privateNet=not browser,
                pidInit=not browser, identityScope="controller" if browser else "single",
                capabilitySet="none", capable=False, seccomp=mode, filters=mode,
                traffic=dict.fromkeys(proof.offline_traffic.FIELDS, 0),
                threads=dict(total=1, observed=1, stable=True, matchedLeader=True,
                             differentNamespaces=0, privileged=0, filters=[[mode, mode, 1]]))


class Roles(unittest.TestCase):
    def test_no_role_may_publish_after_a_privilege_or_traffic_change(self):
        for role in ("browser", "storage", "renderer"):
            row = example(role)
            proof.row_policy(row, role, False)
            for change in (dict(capable=True, capabilitySet="sys-admin"), dict(noNewPrivileges=False),
                           dict(loaderOverride=True), dict(mappedExpectedCef=False),
                           dict(runtimeImages=proof.CORE + ["libvk_swiftshader.so"]),
                           dict(traffic=row["traffic"] | {"rxBytes": 1}), dict(traffic=None),
                           dict(unsafeSwitches=["--no-sandbox"]), dict(unsafeOption=role != "storage"),
                           dict(serviceSandbox="none"), dict(privateUser=role == "browser"),
                           dict(threads=row["threads"] | {"stable": False}), dict(inheritedInternal=True)):
                with self.subTest(role=role, keys=change.keys()), self.assertRaises(ValueError):
                    proof.row_policy(row | change, role, False)

    @patch.object(proof.sandbox, "identity", return_value=(4, 2, "S"))
    @patch.object(proof.control_channels, "descriptors")
    def test_only_verified_broker_channel_and_null_streams_may_remain(self, descriptors, _identity):
        rows = [dict(pid=pid, start=4, parent=2, brokerHint="broker", fdCount=4) for pid in (7, 9)]
        good = [(str(number), "/dev/null") for number in range(3)] + [("6", "socket:[99]")]
        descriptors.return_value = good
        self.assertEqual(proof.broker_descriptors(rows), [7, 9])
        for change in [good + [("9", "/proc")], good[1:], good[:-1] + [("7", "/dev/dri/renderD128")],
                       [("0", "/work/cef.log")] + good[1:], good[:2] + [("2", "socket:[98]"), good[-1]]]:
            descriptors.return_value = change
            with self.assertRaises(ValueError):
                proof.broker_descriptors(rows)
        descriptors.return_value = good
        with self.assertRaises(ValueError):
            proof.broker_descriptors(rows[:1])
        extended = [row | dict(fdCount=5) for row in rows]
        descriptors.return_value = good + [("9", "/dev/null")]
        self.assertEqual(proof.broker_descriptors(extended), [7, 9])
        for unexpected in ("/proc", "/work/cef.log", "/dev/dri/renderD128", "socket:[42]"):
            descriptors.return_value = good + [("9", unexpected)]
            with self.assertRaises(ValueError):
                proof.broker_descriptors(extended)

    @patch.object(proof.time, "sleep")
    def test_deferred_renderer_may_arrive_but_no_replacements(self, _sleep):
        complete = {i: (i*3, 2, "S") for i in range(3, 16)}
        pending = dict(complete)
        del pending[15]
        data = {}
        proof.await_tree(iter([pending, complete, complete]).__next__, data)
        rows = [dict(pid=i, start=i*3, parent=2) for i in complete]
        proof.startup_tree(data, rows)
        self.assertEqual(data["startupCounts"], [12, 13])
        for replacement in [(900, 2, "S"), (9, 3, "S"), (9, 2, "Z")]:
            with self.assertRaises(ValueError):
                proof.await_tree(iter([pending, complete | {3: replacement}]).__next__, {})
        with self.assertRaises(ValueError):
            proof.startup_tree(data, rows[1:])
        with self.assertRaises(ValueError):
            proof.startup_tree(data | dict(startupCounts=[12, 11, 13]), rows)

    @patch.object(proof.time, "sleep")
    def test_wait_for_deferred_threads_before_one_census(self, _sleep):
        with patch.object(proof, "roster", side_effect=[1, 1, 2] + [3] * 9):
            self.assertEqual(proof.settle([], True), 12)
        with patch.object(proof, "roster", side_effect=[1, 2, 2, 2]):
            self.assertEqual(proof.settle([], False), 4)
        with patch.object(proof, "roster", side_effect=range(40)), self.assertRaises(ValueError):
            proof.settle([], False)
        with patch.object(proof, "roster", side_effect=[1, FileNotFoundError(), 1, 1]) as roster:
            with self.assertRaises(FileNotFoundError):
                proof.settle([], False)
            self.assertEqual(roster.call_count, 2)
        with patch.object(proof.sandbox, "processes", return_value={3: (9, 2, "S")}), self.assertRaises(ValueError):
            proof.roster([[3, 8, 2]])

    def test_sealing_must_apply_to_every_browser_thread_before_external_frames(self):
        initial = example("browser")
        proof.browser_policy(initial, 3, 0, True)
        sealed = initial | dict(seccomp=2, filters=1, threads=initial["threads"] | dict(filters=[[2, 1, 1]]))
        proof.browser_policy(sealed, 3, 0, False)
        for wrong in (initial, sealed | dict(pid=7), sealed | dict(filters=True),
                      sealed | dict(threads=sealed["threads"] | dict(total=2, observed=2,
                                                                  filters=[[2, 1, 1], [0, 0, 1]]))):
            with self.assertRaises(ValueError):
                proof.browser_policy(wrong, 3, 0, False)
        with self.assertRaises(ValueError):
            proof.browser_policy(sealed, 3, 0, True)

    def test_first_callback_requires_lock_then_explicit_frame(self):
        start = ["bootstrap " + matrix.hosted_blank.VERSION, *matrix.START]
        tail = matrix.TAIL
        matrix.check_events(start + tail)
        for events in (start + ["paint-held"] + tail, start + ["premature-paint"] + tail,
                       start + tail[1:], start + tail[1:2] + tail[:1] + tail[2:],
                       start[:-1] + tail, start + tail[:1] + tail[2:]):
            with self.assertRaises(ValueError):
                matrix.check_events(events)

    def test_first_frame_needs_its_own_work_and_completed_retirement(self):
        driver = {"libgallium-25.2.8.so": "g", "libEGL_mesa.so.0.0.0": "e"}
        snap = dict(roles=[example("browser")], driverImages=driver, verifiedServicePeers=["gpu-process", "network"],
                    blockers=["zygote:seccomp"], gaps=[], zygoteRetired=True, drm={"engine_ns": 10})
        data = dict(topology="direct", control=dict(topology="direct", owner=2, entry=3, browser=3, pairs=1,
                                                    authenticated=True, exited=True),
                    exit=0, errorSites=[], handshake=True, unchanged=True, remainingBeforeCleanup=0,
                    remainingAfterCleanup=0, exitBeforeCleanup=0, forcedCleanup=False,
                    documentReleased=False, releaseEligible=False, seatClosed=True, windowClosed=True,
                    nativeFrame={"sha256": "a"}, frameSha256="a", engineDeltaNs=3,
                    events=["bootstrap " + matrix.hosted_blank.VERSION, *matrix.START, *matrix.TAIL],
                    samples=[snap] * 3, driver=driver,
                    before=snap | dict(blockers=["zygote:seccomp", "zygote:sys-admin"]),
                    sealed=snap, firstPaint=snap | dict(drm={"engine_ns": 12}),
                    firstFrameDeltaNs=2, frameOrder=[1, 2, 3, 4, 5])
        matrix.check(data)
        for change in (dict(failure="failed"), dict(frameWithheld=True), dict(rejectedAt="paint-held"),
                       dict(exit=False), dict(remainingAfterCleanup=False), dict(engineDeltaNs=True),
                       dict(errorSites=["gpu_process_host.cc:1042"]), dict(firstFrameDeltaNs=0), dict(firstFrameDeltaNs=3),
                       dict(frameOrder=[1, 2, 3, 5, 4]), dict(frameOrder=[1, 2, 3, 3, 4]),
                       dict(firstPaint=snap), dict(sealed=snap | dict(zygoteRetired=False)),
                       dict(firstPaint=data["before"])):
            with self.assertRaises(ValueError):
                matrix.check(deepcopy(data) | change)
