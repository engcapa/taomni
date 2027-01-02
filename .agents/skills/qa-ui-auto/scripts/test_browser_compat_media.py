"""Content, gesture, device-source and replay contracts for the two media comparisons."""
from __future__ import annotations

import asyncio
import importlib.util
import io
import json
import math
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.behavior_contract import validate_contract
from qa_ui_auto.fixtures.browser_compat import media_clip, media_playback as media
from qa_ui_auto.steps import StepError


class MediaEvidenceTests(unittest.TestCase):
    def test_linux_deferred_metrics_require_the_same_live_document_and_engine(self):
        tree = SimpleNamespace(host=1, roots=[2], executions=("a",), proof=Mock(return_value={}))
        page = dict(mount="initial", document=3)
        case = SimpleNamespace(package=object(), active=tree,
                               media=SimpleNamespace(healthy=Mock(), ready_at=100,
                                                     origin_page=("initial", 3)))
        with (patch.object(media, "time") as clock,
              patch.object(media, "sample", return_value=tree) as sample,
              patch.object(media, "painted", return_value=page),
              patch.object(media, "indicators") as indicators):
            clock.monotonic.side_effect = [228.75, 229.75, 230, 230.1]
            ctx = object()
            self.assertEqual(media.verify_delayed_metrics(case, ctx),
                             {"ageSeconds": 130, "process": {}})
            self.assertEqual([args[0][0] for args in clock.sleep.call_args_list], [1, .25])
            indicators.assert_called_once_with(ctx, {})
            clock.monotonic.side_effect = None
            clock.monotonic.return_value = 300
            for key, value in (("host", 0), ("roots", [4]), ("executions", ("b",))):
                sample.return_value = SimpleNamespace(**{**vars(tree), key: value})
                with self.subTest(key=key), self.assertRaises(StepError):
                    media.verify_delayed_metrics(case, ctx)
            sample.return_value = tree
            for key in ("document", "mount"):
                with patch.dict(page, {key: "replaced"}), self.assertRaises(StepError):
                    media.verify_delayed_metrics(case, ctx)

    def test_ordered_scenarios_and_permission_barriers(self):
        for number in (17, 18):
            path, = (ROOT / "qa-ui-auto-tests/cases").glob(f"TC-BV2-COMPAT-{number:03}-*.testcase.yaml")
            doc = yaml.safe_load(path.read_bytes())
            self.assertEqual(validate_contract(doc, require_review=True), [])
            operations = [(key, value) for step in doc["steps"] for key, value in step.items()]
            self.assertEqual(media.plan(number), tuple(("!" if k == "browser_compat_action" else "") + v
                             for k, v in operations if k in ("assert_browser_compat", "browser_compat_action")))
            clicks = [v for k, v in operations if k == "click"]
            choices = [v for v in clicks if "bv2-media-" in v]
            one = '[data-testid="bv2-media-once"]'
            deny = '[data-testid="bv2-media-deny"]'
            self.assertEqual(choices, [] if number == 17 else [one, deny, one, one, one, one])
            self.assertEqual(doc["modes"], ["native"])
            self.assertEqual(operations[-1], ("assert_no_runtime_errors", None))

    def test_fake_sources_are_disallowed_in_the_ordinary_package_and_required_for_recording(self):
        for n, source, dock in ((17, True, False), (18, False, False), (18, True, True)):
            case = SimpleNamespace(number=n, package=SimpleNamespace(record={"mediaSource": source, "dock": dock}))
            with self.assertRaises(StepError):
                media.prepare(case)
        for result in ({"chunks": 1, "synthetic": True}, {"chunks": 2, "synthetic": False},
                       {"chunks": 2, "synthetic": True, "raw": "private"}, {"ignored": True}):
            for event in ("recording", "renewed"):
                with self.assertRaises(StepError):
                    media.validate(event, result)
        media.validate("recording", {"chunks": 3, "synthetic": True})

    def test_device_absence_requires_not_found_and_independent_empty_enumeration(self):
        empty = {"reason": "NotFoundError", "present": False, "blocked": False}
        blocked = dict(empty, reason="NotAllowedError", present=True)
        result = media.probe_outcome(empty, False)
        self.assertEqual(result["physicalCapture"], {"status": "ignored", "reason": "no-input-device"})
        self.assertEqual(media.probe_outcome(blocked, True)["result"], "explicit-site-refusal")
        self.assertEqual(media.probe_outcome(dict(blocked, blocked=True), False)["result"],
                         "permission-already-denied")
        for proof, question in [(empty, True), (dict(empty, present=True), False), (blocked, False),
                                (dict(empty, reason="AbortError"), False)]:
            with self.assertRaises(StepError):
                media.probe_outcome(proof, question)
        for value in ("NotReadableError", "AbortError", "OverconstrainedError", "SecurityError"):
            with self.assertRaises(StepError):
                media.validate("microphone", dict(empty, reason=value))

    def test_decode_checks_are_independently_required(self):
        for event, limits in (("vp8", media.PLAY), ("vp9", media.PLAY), ("replayed", media.REPLAY)):
            good = {k: (lo+hi)//2 for k, (lo, hi) in limits.items()}
            media.validate(event, good)
            for key, (lo, hi) in limits.items():
                for value in (True, lo-1, hi+1):
                    with self.subTest(event=event, field=key, value=value), self.assertRaises(StepError):
                        media.validate(event, dict(good, **{key: value}))
                with self.assertRaises(StepError):
                    media.validate(event, {k: v for k, v in good.items() if k != key})

    def test_ordinary_probe_cannot_accept_or_dismiss_another_site(self):
        lab = Mock()
        lab.access.origin.return_value = "https://site.invalid:99"
        state = Mock(synthetic=False, prompts={}, received={})
        case = SimpleNamespace(lab=lab, media=state, input=Mock())
        with patch.object(media, "device_prompt", return_value={"device": "Microphone", "origins": [lab.access.origin()]}):
            with self.assertRaises(StepError):
                media.click(case, None, "probe-camera")
        case.input.key.assert_not_called()
        with patch.object(media, "device_prompt", return_value={"device": "Camera", "origins": [lab.access.origin()]}):
            result = media.click(case, None, "probe-camera")
        self.assertFalse(result["allowed"])
        case.input.key.assert_called_once_with(case.input.page.return_value, "Escape")

    def test_surface_must_present_two_distinct_non_black_decoded_fields(self):
        self.assertTrue(media.presented("red", 1, {"frame": 2, "red": 1000, "blue": 0}))
        self.assertTrue(media.presented("blue", 2, {"frame": 3, "red": 0, "blue": 120}))
        for sample in (None, {"frame": 2, "blue": 1000, "red": 0}, {"frame": 3, "blue": 0, "red": 0},
                       {"frame": 4, "blue": 800, "red": 800}, {"frame": 5, "blue": 5, "red": 2000}):
            self.assertFalse(media.presented("blue", 2, sample))

    @unittest.skipUnless(importlib.util.find_spec("aiohttp"), "requires controlled native HTTP dependencies")
    def test_document_waits_for_native_frame_observer_and_rejects_replayed_fields(self):
        async def run():
            origin = "https://site.invalid:883"
            lab = SimpleNamespace(access=SimpleNamespace(origin=lambda: origin), extensions={},
                                  healthy=lambda: None, seen=lambda *_: 0, rows=[], loop=asyncio.get_running_loop())
            with patch.object(media, "webm", return_value=b"only testing barrier sequencing"):
                case = media.Media(SimpleNamespace(number=17, lab=lab))
            driver = Mock()
            driver.session.execute.side_effect = [
                {"frame": 1, "red": 200, "blue": 0},
                {"frame": 2, "red": 0, "blue": 300}
            ]

            async def field(name):
                request = SimpleNamespace(method="POST", secure=True, query_string="", headers={"Origin": origin},
                                          content_length=len(name), read=AsyncMock(return_value=name.encode()))
                return await case.field(request, "direct")
            with self.assertRaises(StepError):
                await field("vp8-blue")
            observed = asyncio.create_task(asyncio.to_thread(case.confirm_frames, driver, "vp8"))
            for name in ("vp8-red", "vp8-blue"):
                result = await asyncio.wait_for(field(name), timeout=3)
                self.assertEqual(result.status, 204)
            self.assertEqual(set(await observed), {"vp8-red", "vp8-blue"})
            self.assertEqual(case.last_frame, 2)
            with self.assertRaises(StepError):
                await field("vp8-red")
        asyncio.run(run())

    def test_range_requests_include_real_seek_offsets(self):
        for request, expected in ((None, (200, 0, 100)), ("bytes=0-", (206, 0, 100)),
                                  ("bytes=10-30", (206, 10, 31)), ("bytes=-10", (206, 90, 100)),
                                  ("bytes=75-1234", (206, 75, 100))):
            self.assertEqual(media_clip.select_range(100, request), expected)
        for request in ("bytes=-", "bytes=100-", "bytes=13-9", "bytes=1-2,7-8", "bytes=-0", "0"):
            self.assertEqual(media_clip.select_range(100, request), (416, 0, 0))

    @unittest.skipUnless(importlib.util.find_spec("aiohttp"), "requires controlled native HTTP dependencies")
    def test_recording_results_reject_replay_proxy_and_unowned_payloads(self):
        origin = "https://site.invalid:883"
        lab = SimpleNamespace(access=SimpleNamespace(origin=lambda: origin), extensions={})
        media_case = media.Media(SimpleNamespace(number=18, lab=lab))
        self.assertEqual(set(lab.extensions), {"media", "media-event"})

        def submit(event, sender=origin, route="direct", **extra):
            raw = json.dumps({"event": event, **extra}).encode()
            request = SimpleNamespace(method="POST", secure=True, query_string="", headers={"Origin": sender},
                                      content_type="application/json", content_length=len(raw),
                                      read=AsyncMock(return_value=raw))
            return asyncio.run(media_case.record(request, route))
        for event, fields in (("renewed", {}), ("denied", {"sender": "https://different.invalid"}),
                              ("denied", {"route": "proxy"}), ("denied", {"private": "forbidden"}),
                              ("denied", {"raw": "X"*1024})):
            with self.assertRaises(StepError):
                submit(event, **fields)
        self.assertEqual(submit("denied").status, 204)
        with self.assertRaises(StepError):
            submit("denied")
        self.assertEqual(media_case.received, {"denied": {}})

    @unittest.skipUnless(importlib.util.find_spec("av"), "requires the controlled native PyAV dependency")
    def test_webm_decodes_independent_video_fields_and_non_silent_opus(self):
        import av
        for codec in ("vp8", "vp9"):
            payload = media_clip.webm(codec)
            with av.open(io.BytesIO(payload)) as container:
                self.assertEqual([s.name for s in container.streams], [codec, "opus"])
                frames = list(container.decode(video=0))
                self.assertEqual(len(frames), 80)
                self.assertEqual((frames[0].width, frames[0].height), (192, 112))
                self.assertGreater(frames[-1].time, 3.9)
                self.assertLess(frames[0].time, .05)
                first, last = (bytes(f.reformat(format="rgb24").planes[0]) for f in (frames[0], frames[-1]))
                self.assertGreater(first[0]-first[2], 130)
                self.assertGreater(last[2]-last[0], 130)
                self.assertNotEqual(bytes(frames[0].planes[0]), bytes(frames[8].planes[0]))
            with av.open(io.BytesIO(payload)) as container:
                audio = list(container.decode(audio=0))
                self.assertGreater(sum(f.samples for f in audio), 190000)
                sample = audio[30]
                self.assertEqual(sample.sample_rate, 48000)
                signal = list(memoryview(sample.planes[0]).cast("f")[:sample.samples])
                # A decoded calibration tone must be present, not just a container track.
                def power(hz):
                    return abs(sum(x * math.cos(2*math.pi*hz*n/48000) for n, x in enumerate(signal))) + \
                        abs(sum(x * math.sin(2*math.pi*hz*n/48000) for n, x in enumerate(signal)))
                self.assertGreater(power(1200), max(5, 10 * power(700)))


if __name__ == "__main__":
    unittest.main()
