"""Offline evidence contracts for two supervised, signed desktop comparisons."""
from __future__ import annotations

from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.behavior_contract import validate_contract
from qa_ui_auto.fixtures.browser_compat import engine_lifetime as life, graphics as gl, resilience as tabs
from qa_ui_auto.fixtures.browser_compat.lab import Lab
from qa_ui_auto.steps import StepError


def proof(adapter="d3d11", turn=0):
    return [dict(version=i + 1, adapter=adapter, center=[*rgb, 255], corner=[32, 64, 96, 255])
            for i, rgb in enumerate(gl.INK[turn])]


def gpu(children, adapter=None):
    tree = SimpleNamespace(children=[SimpleNamespace(cmdline=Mock(return_value=fields), pid=i, create_time=lambda: 1)
                                    for i, fields in enumerate(children, 1)])
    with patch.object(gl.monitor, "alive", return_value=True), patch.object(gl.monitor, "LINUX", False), \
            patch.object(gl.platform, "system", return_value="Windows"):
        return gl.gpu(tree, adapter)


class GraphicsProofTests(unittest.TestCase):
    def test_registration_order_native_modes_and_terminal_receipts(self):
        for number, module in [(20, gl), (30, tabs)]:
            file, = (ROOT / "qa-ui-auto-tests/cases").glob(f"TC-BV2-COMPAT-{number:03}-*.testcase.yaml")
            doc = yaml.safe_load(file.read_bytes())
            self.assertEqual(validate_contract(doc, require_review=True), [])
            phases = tuple(("!" if key == "browser_compat_action" else "") + value
                           for step in doc["steps"] for key, value in step.items()
                           if key in ("assert_browser_compat", "browser_compat_action"))
            self.assertEqual(phases, module.plan(number))
            self.assertEqual(phases[-4:], ("before-close", "closed", "receipts", "stopped"))
            self.assertEqual(doc["steps"][-1], {"assert_no_runtime_errors": None})
            self.assertEqual(doc["modes"], ["native"])
            self.assertEqual(set(doc["native_platforms"]), {"Windows", "macOS", "Linux"})
            with self.assertRaises(StepError):
                module.plan(999)

    def test_real_context_types_shaders_and_readback_are_required_on_each_draw(self):
        html = Path(gl.__file__).with_name("graphics.html").read_text(encoding="utf-8")
        for marker in ["WebGLRenderingContext", "WebGL2RenderingContext", "COMPILE_STATUS", "LINK_STATUS",
                       "getError()", "gl.drawArrays", "gl.readPixels", "UNMASKED_RENDERER_WEBGL", "event.isTrusted"]:
            self.assertIn(marker, html)
        for system, choices in gl.ADAPTERS.items():
            for adapter in choices:
                for turn in (0, 1):
                    self.assertEqual(gl.verify(proof(adapter, turn), turn, system), adapter)
        for adapter in ("swiftshader", "unknown", "llvmpipe", "metal", "forbidden", "egl", None):
            with self.subTest(adapter=adapter), self.assertRaises(StepError):
                gl.verify(proof(adapter), 0, "Windows")
        for system in ("Darwin", "Linux"):
            with self.assertRaises(StepError):
                gl.verify(proof("warp"), 0, system)

    def test_blank_reordered_repeated_or_cross_adapter_pixels_fail(self):
        for invalid in (None, [], proof()[:1], proof() * 2, proof()[::-1], proof(turn=1)):
            with self.subTest(data=invalid), self.assertRaises(StepError):
                gl.verify(invalid, 0, "Windows")
        for key, value in [("version", True), ("version", 1), ("adapter", "warp"),
                           ("corner", [0, 0, 0, 255]), ("center", [233, 137, 42, 0]),
                           ("center", [233, 137, 42, 255.0]), ("center", [233, 137, True, 255]),
                           ("rawDevice", "sensitive data")]:
            invalid = proof()
            invalid[1][key] = value
            with self.subTest(key=key, value=value), self.assertRaises(StepError):
                gl.verify(invalid, 0, "Windows")
        with self.assertRaises(StepError):
            gl.verify(proof(), 2, "Windows")

    def test_only_one_approved_running_gpu_may_back_the_visible_page(self):
        args = ["--type=gpu-process", "--use-gl=angle", "--use-angle=d3d11"]
        self.assertEqual(gpu([args]), (1, 1))
        for invalid in [[], [args, args], [args[:-1]], [args[1:]]]:
            with self.assertRaises(StepError):
                gpu(invalid)
        for flag in ["--ignore-gpu-blocklist", "--use-angle=d3d11", "--use-angle=swiftshader",
                     "--no-sandbox", "--disable-3d-apis", "--enable-unsafe-swiftshader",
                     "--disable-gpu-sandbox", "--disable-webgl2", "--use-gl=disabled"]:
            with self.subTest(flag=flag), self.assertRaises(StepError):
                gpu([args + [flag]])

    def test_only_matching_d3d11_software_webgl_may_use_the_warp_selector(self):
        args = ["--type=gpu-process", "--use-gl=angle", "--use-angle=d3d11-warp-webgl"]
        self.assertEqual(gpu([args], "warp"), (1, 1))
        for adapter in ("virtual", "d3d11", "swiftshader", None):
            with self.subTest(adapter=adapter), self.assertRaises(StepError):
                gpu([args], adapter)
        for flag in ("--disable-d3d11-warp", "--disable-software-rasterizer", "--no-sandbox",
                     "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--use-angle=d3d11"):
            with self.subTest(flag=flag), self.assertRaises(StepError):
                gpu([args + [flag]], "warp")
        for backend in ("warp", "d3d11-warp", "d3d11-warp-webgl-unsafe", "swiftshader-webgl"):
            with self.subTest(backend=backend), self.assertRaises(StepError):
                gpu([args[:-1] + ["--use-angle=" + backend]], "warp")

    def test_pixels_use_visible_canvas_readback_separately_from_site_receipts(self):
        ctx = Mock()
        ctx.session.execute.return_value = [list(row["center"]) for row in proof()]
        self.assertTrue(gl.pixels(ctx, 0))
        self.assertFalse(gl.pixels(ctx, 1))
        ctx.session.execute.return_value = [[0, 0, 0, 255], [233, 137, 42, 255]]
        self.assertFalse(gl.pixels(ctx, 0))


class GraphicsFailureTests(unittest.IsolatedAsyncioTestCase):
    def fixture(self, number=20, *, route="direct", bridge=True):
        lab = object.__new__(Lab)
        lab.rows = [{"task": "graphics", "route": route}]
        lab.paths = {"graphics"}
        lab.errors = []
        lab.notifications = [("graphics", "bridge-absent")] if bridge else []
        lab.channels = set()
        lab.token = "owned"
        lab.proxies = SimpleNamespace(routes={("client", 14): route}, connects=[])
        case = lab.case = SimpleNamespace(number=number, lab=lab, package=object(), record=Mock(),
                                          graphics_fault=None, proofs=[proof(), proof(turn=1)])
        return case

    async def marker(self, case, name):
        transport = Mock()
        transport.get_extra_info.side_effect = lambda key: ("client", 14) if key == "peername" else ("server", 15)
        request = SimpleNamespace(method="POST", secure=False, headers={}, transport=transport,
                                  match_info={"task": "mark", "token": "owned"},
                                  read=AsyncMock(return_value=("graphics.failed." + name).encode("ascii")))
        return (await case.lab.handle(request)).status

    async def test_every_stage_preserves_the_original_failing_marker_and_failure_result(self):
        for stage in gl.PAGE_FAILURES:
            with self.subTest(stage=stage), patch.object(gl.monitor, "census", return_value=None):
                case = self.fixture(bridge=stage != "bridge")
                self.assertEqual(await self.marker(case, stage), 204)
                self.assertEqual(case.lab.summary()["events"]["failed"], 1)
                with self.assertRaisesRegex(StepError, "real WebGL shader or device check"):
                    gl.run(case, None, "graphics-ready")
                case.record.assert_called_once_with("graphics-failure", {
                    "draw": "initial", "stage": stage, "gpuSelection": "unverified"})
                with self.assertRaises(StepError):
                    gl.run(case, None, "stopped")

    async def test_marker_cannot_leak_values_cross_cases_or_overwrite_an_earlier_failure(self):
        secret = "private-GPU-description"
        for case, name in ((self.fixture(), secret), (self.fixture(), "context-3"),
                           (self.fixture(), "draw-2." + secret), (self.fixture(34), "link-1"),
                           (self.fixture(route="http"), "link-2"), (self.fixture(bridge=False), "readback-1"),
                           (self.fixture(), "bridge")):
            with self.subTest(stage=name):
                self.assertEqual(await self.marker(case, name), 500)
                self.assertIsNone(case.graphics_fault)
                self.assertNotIn(secret, repr((case.lab.summary(), case.lab.errors)))
                with self.assertRaises(StepError):
                    case.lab.healthy()
        case = self.fixture()
        self.assertEqual(await self.marker(case, "adapter-2"), 204)
        self.assertEqual(await self.marker(case, "context-1"), 500)
        self.assertEqual(case.graphics_fault, "adapter-2")
        self.assertEqual(case.lab.seen("graphics", "failed"), 1)
        case = self.fixture()
        case.graphics_fault = "pixel-proof"
        self.assertEqual(await self.marker(case, "receipt"), 204)
        self.assertEqual(case.graphics_fault, "pixel-proof")

    async def test_repaint_failure_keeps_only_a_closed_set_of_observed_gpu_selectors(self):
        for flags, expected in ((["--use-gl=disabled"], "disabled"),
                                (["--use-gl=angle", "--use-angle=metal"], "metal"),
                                (["--use-gl=angle", "--use-angle=gl-egl"], "egl"),
                                (["--use-gl=angle", "--use-angle=d3d11"], "d3d11"),
                                (["--use-gl=angle", "--use-angle=d3d11-warp-webgl"], "warp"),
                                (["--use-gl=angle", "--use-angle=private-GPU-description"], "other"),
                                (["--use-gl=disabled", "--use-angle=metal"], "other"),
                                (["--use-gl=disabled", "--use-gl=disabled"], "other")):
            owned = SimpleNamespace(children=[Mock()])
            case = self.fixture()
            self.assertEqual(await self.marker(case, "draw-2"), 204)
            sample = [("private-process-key", ["--type=gpu-process", *flags])]
            with (self.subTest(expected=expected), patch.object(gl.monitor, "census", return_value=owned),
                  patch.object(gl, "gpu_processes", return_value=sample), self.assertRaises(StepError)):
                gl.run(case, None, "graphics-repainted")
            case.record.assert_called_once_with("graphics-failure", {
                "draw": "repaint", "stage": "draw-2", "gpuSelection": expected})

    async def test_unavailable_observer_does_not_mask_the_original_canvas_failure(self):
        case = self.fixture()
        case.lab.notifications.append(("graphics", "ready"))
        with (patch.object(gl, "painted", return_value={}),
              patch.object(gl.monitor, "census", side_effect=StepError("private process information")),
              patch.object(gl, "pixels", side_effect=StepError("invalid canvas")),
              self.assertRaisesRegex(StepError, "invalid canvas")):
            gl.run(case, None, "graphics-ready")
        case.record.assert_called_once_with("graphics-failure", {
            "draw": "initial", "stage": "visible-pixels", "gpuSelection": "unverified"})


class RendererOwnershipTests(unittest.TestCase):
    def test_namespace_guardians_are_verified_but_not_counted_as_second_services(self):
        commands = [[], ["--type=renderer"], ["--type=gpu-process"],
                    ["--type=utility", "--utility-sub-type=network.mojom.NetworkService"]]
        tree = SimpleNamespace(children=[SimpleNamespace(pid=i, args=args)
                                         for i, args in enumerate([*commands, *commands[2:]], 1)])

        def verified(proc, args, kind):
            self.assertEqual(args, proc.args)
            return kind + "-guard" if proc.pid > 4 else kind

        with patch.object(life.monitor, "LINUX", True), \
                patch.object(life.monitor, "alive", return_value=True), \
                patch.object(life.monitor, "process_key", side_effect=lambda p: (p.pid, 1)), \
                patch.object(life.posix_metrics, "arguments", side_effect=lambda p: p.args), \
                patch.object(life.posix_metrics, "private_role", side_effect=verified) as private:
            self.assertEqual(life.group(tree), {(1, 1): "browser", (2, 1): "renderer",
                                                (3, 1): "gpu", (4, 1): "network"})
            self.assertEqual(private.call_count, 4)
            private.side_effect = lambda proc, args, kind: kind
            with self.assertRaises(StepError):
                life.group(tree)
            private.side_effect = StepError("Service ownership mismatch")
            with self.assertRaisesRegex(StepError, "ownership mismatch"):
                life.group(tree)

    def test_reuse_preserves_the_original_services_and_reentry_requires_new_ones(self):
        def sample(group, renderer):
            members = [SimpleNamespace(pid=n, birth=group, live=True, kind=role)
                       for n, role in enumerate(("browser", "gpu", "network"), 13)]
            members.append(SimpleNamespace(pid=renderer, birth=group, live=True, kind="renderer"))
            return SimpleNamespace(children=members)
        case = SimpleNamespace()
        first, later = sample(1, 20), sample(1, 21)
        with patch.object(life, "role", side_effect=lambda p: p.kind), \
                patch.object(life.monitor, "alive", side_effect=lambda p: p.live), \
                patch.object(life.monitor, "process_key", side_effect=lambda p: (p.pid, p.birth)):
            binding = life.hold(case, first, fresh=True)
            self.assertEqual(binding["serviceBinding"], life.hold(case, later)["serviceBinding"])
            for idx in range(3):
                changed = sample(1, 22)
                changed.children[idx].birth = 3
                with self.assertRaises(StepError):
                    life.hold(case, changed)
            for proc in later.children:
                proc.live = False
            # The renderer captured before the second tab remains accounted for.
            with self.assertRaises(StepError):
                life.drained(case)
            with self.assertRaises(StepError):
                life.hold(case, sample(2, 20), fresh=True)
            first.children[-1].live = False
            self.assertEqual(life.drained(case), {"reapedChildren": 5})
            with self.assertRaises(StepError):
                life.hold(case, sample(1, 20), fresh=True)
            fresh = life.hold(case, sample(2, 20), fresh=True)
            self.assertNotEqual(binding["serviceBinding"], fresh["serviceBinding"])

    def test_only_the_new_verified_renderer_is_eligible(self):
        original = {(10, 1): "browser", (11, 1): "network", (12, 1): "gpu",
                    (13, 1): "renderer", (14, 1): "renderer"}
        active = {**original, (15, 1): "renderer"}
        self.assertEqual(tabs.candidate(original, active), (15, 1))
        for changed in [original, {**active, (16, 1): "renderer"}, {**active, (15, 1): "browser"},
                        {**active, (12, 1): "renderer"}]:
            with self.assertRaises(StepError):
                tabs.candidate(original, changed)
        for key in original:
            replaced = deepcopy(active)
            replaced[(key[0], 2)] = replaced.pop(key)
            with self.assertRaises(StepError):
                tabs.candidate(original, replaced)

    def test_cannot_target_a_different_case_replay_or_early_stage(self):
        case = SimpleNamespace(number=30, owner=SimpleNamespace(case_id="TC-BV2-COMPAT-030"),
                               visits=dict(cove=1, dunes=1, ridge=2, peak=2, summit=0))
        for key, value in [("number", 1), ("owner", SimpleNamespace(case_id="TC-BV2-COMPAT-020")),
                           ("visits", {}), ("lost", object())]:
            changed = deepcopy(case)
            setattr(changed, key, value)
            with patch.object(tabs, "continuity") as observe, self.assertRaises(StepError):
                tabs.interrupt(changed, None)
            observe.assert_not_called()

    def test_distinct_local_history_receipts_preserve_the_same_documents(self):
        self.assertEqual(tabs.document("ridge").count('href="peak"'), 1)
        self.assertTrue(all('href="peak"' not in tabs.document(key) for key in tabs.PAGES if key != "ridge"))
        lab = Mock(rows=[])
        lab.count.return_value = 1
        lab.seen.side_effect = lambda key, event: int(event in ("ready", "bridge-absent"))
        case = SimpleNamespace(lab=lab, visits={"cove": 1})
        tabs.network(case)
        lab.count.return_value = 2
        with self.assertRaises(StepError):
            tabs.network(case)
        lab.count.return_value = 1
        lab.seen.side_effect = lambda key, event: int(event in ("ready", "bridge-absent", "network"))
        with self.assertRaises(StepError):
            tabs.network(case)


if __name__ == "__main__":
    unittest.main()
