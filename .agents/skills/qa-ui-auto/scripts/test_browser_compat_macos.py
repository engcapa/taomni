"""Darwin engine identity and ownership of native diagnostic windows."""
from __future__ import annotations

from pathlib import PurePosixPath
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
import uuid

from qa_ui_auto.fixtures.browser_compat import macos_bundle, macos_consent, native_consent as consent
from qa_ui_auto.fixtures.browser_compat.input_macos import Backend
from qa_ui_auto.steps import StepError


class MacBundleTests(unittest.TestCase):
    def setUp(self):
        self.root = PurePosixPath("/test/Library/Application Support/com.taomni.app/data/.cef-runtime-proof")
        self.host, self.browser, self.helper = Mock(pid=800), Mock(pid=801), Mock(pid=802)
        self.browser.parent.return_value = self.host
        self.helper.parent.return_value = self.browser
        self.pending = [self.browser, self.helper]
        for proc in self.pending:
            proc.uids.return_value = Mock(real=501, effective=501)
        self.group = self.enterContext(patch.object(macos_bundle.os, "getpgid", create=True, return_value=801))
        self.enterContext(patch.object(macos_bundle.os, "getuid", create=True, return_value=501))
        self.select(False)

    def select(self, diagnostic):
        self.diagnostic = diagnostic
        app = self.root / ("diagnostic" if diagnostic else "") / "taomni_browser.app"
        self.pin = "--main-bundle-path=" + str(app)
        self.browser.exe.return_value = str(app / "Contents/MacOS/taomni_browser")
        self.app = app

    def image(self, suffix):
        name = "taomni_browser Helper" + suffix
        self.helper.exe.return_value = str(self.app / "Contents/Frameworks" / (name + ".app") / "Contents/MacOS" / name)

    def observe(self, role, *args):
        proc = self.browser if role == "browser" else self.helper
        return macos_bundle.observe(self.root, proc, self.host, self.pending, role, self.diagnostic, args)

    def test_each_role_has_one_bundle_and_an_independent_owner(self):
        for diagnostic in (False, True):
            self.select(diagnostic)
            mode = "diagnostic" if diagnostic else "ordinary"
            self.assertEqual(self.observe("browser"), (dict(bundle=mode, image="main", binding="owner"), self.host))
            self.image("")
            roles = ["network", "storage", "gpu"] + ([] if diagnostic else ["audio", "video"])
            for role in roles:
                self.assertEqual(self.observe(role, self.pin), (
                    dict(bundle=mode, image="normal", binding="main-bundle-path"), self.browser))
            self.image(" (Renderer)")
            self.assertEqual(self.observe("renderer", self.pin), (
                dict(bundle=mode, image="renderer", binding="main-bundle-path"), self.browser))

    def test_an_outer_app_alternate_helper_or_ambiguous_override_never_qualifies(self):
        self.image("")
        for args in [(), ("--main-bundle-path=/test/Library/Application Support/com.taomni.app",),
                     (self.pin + ".other",), (self.pin, self.pin), (self.pin, "--main-bundle-path"),
                     (self.pin, "--framework-dir-path=/alternate"), (self.pin, "--browser-subprocess-path=test")]:
            with self.assertRaises(StepError):
                self.observe("network", *args)
        for role in ("browser", "renderer", "zygote"):
            with self.assertRaises(StepError):
                self.observe(role, self.pin)
        self.image(" (GPU)")
        with self.assertRaises(StepError):
            self.observe("gpu", self.pin)
        self.image("")
        self.select(True)
        with self.assertRaises(StepError):
            self.observe("network", self.pin)
        self.image("")
        with self.assertRaises(StepError):
            self.observe("audio", self.pin)

    def test_changed_parent_group_or_user_fails_and_a_vanished_process_needs_a_new_snapshot(self):
        import psutil
        self.image("")
        self.pending.remove(self.browser)
        with self.assertRaises(StepError):
            self.observe("network", self.pin)
        self.pending.append(self.browser)
        self.browser.parent.return_value = Mock()
        with self.assertRaises(StepError):
            self.observe("network", self.pin)
        self.browser.parent.return_value = self.host
        self.group.return_value = 400
        with self.assertRaises(StepError):
            self.observe("network", self.pin)
        self.group.return_value = 801
        self.helper.uids.return_value.effective = 502
        with self.assertRaises(StepError):
            self.observe("network", self.pin)
        self.helper.uids.return_value.effective = 501
        self.helper.parent.side_effect = [self.browser, self.host]
        with self.assertRaises(StepError):
            self.observe("network", self.pin)
        self.helper.parent.side_effect = None
        self.group.side_effect = ProcessLookupError()
        with self.assertRaises(psutil.NoSuchProcess):
            self.observe("network", self.pin)


class MacOwnerTests(unittest.TestCase):
    def setUp(self):
        self.port = port = Backend.__new__(Backend)
        self.main = consent.Window(12, 101, "Taomni")
        self.detached = consent.Window(17, 101, "Tao Browser")
        self.dialog = consent.Window(18, 101, "")
        self.ordered = [self.main, self.detached]
        port.windows = lambda: [(w.handle, w.pid, w.title) for w in self.ordered]
        self.elements = {
            "app": dict(AXWindows=["main", "module"], AXFocusedWindow="main"),
            "main": dict(AXTitle="Taomni", AXRole="AXWindow", AXPosition=(2, 100), AXSize=(800, 600),
                         AXChildren=["web"]),
            "module": dict(AXTitle="Tao Browser", AXRole="AXWindow", AXPosition=(7, 93), AXSize=(860, 600),
                           AXChildren=["web"]),
            "web": dict(AXRole="AXGroup"),
            "dialog": dict(AXRole="AXSheet", AXPosition=(112, 93), AXSize=(420, 245), AXParent="module"),
        }
        self.bounds = {12: (2, 100, 800, 600), 17: (7, 93, 860, 600), 18: (112, 93, 420, 245)}
        port.rect = lambda window: self.bounds[window.handle]
        port.ax = ax = Mock()
        ax.AXIsProcessTrusted.return_value = True
        ax.AXUIElementGetPid.return_value = (0, 101)
        ax.AXUIElementCreateApplication.return_value = "app"
        ax.AXValueGetValue.side_effect = lambda v, *_: (True, v)
        ax.AXUIElementCopyAttributeValue.side_effect = lambda e, k, _: (0, self.elements[e].get(k))
        port.ns = ns = Mock()
        self.workspace = ns.NSWorkspace.sharedWorkspace.return_value
        self.workspace.frontmostApplication.return_value.processIdentifier.return_value = 101
        self.running = ns.NSRunningApplication.runningApplicationWithProcessIdentifier_.return_value
        self.running.activateWithOptions_.return_value = True
        self.loop = ns.NSRunLoop.currentRunLoop.return_value

    def test_second_core_window_is_raised_by_exact_identity_and_both_focus_facts(self):
        def raise_module(element, action):
            self.assertEqual((element, action), ("module", "AXRaise"))
            self.elements["app"]["AXFocusedWindow"] = "module"
            self.ordered.reverse()
            return 0
        self.port.ax.AXUIElementPerformAction.side_effect = raise_module
        self.port.activate(self.detached)
        self.port.confirm_owner(self.detached)
        self.assertTrue(self.loop.runUntilDate_.called)
        self.running.activateWithOptions_.assert_called_once()
        self.port.ax.AXUIElementPerformAction.assert_called_once()
        self.elements["app"]["AXFocusedWindow"] = "main"
        with self.assertRaises(StepError):
            self.port.confirm_owner(self.detached)
        self.elements["app"]["AXFocusedWindow"] = "module"
        self.workspace.frontmostApplication.return_value.processIdentifier.return_value = 102
        with self.assertRaises(StepError):
            self.port.confirm_owner(self.detached)

    def test_accessibility_denied_ambiguous_or_substituted_window_is_never_activated(self):
        def refused():
            with self.assertRaises(StepError):
                self.port.activate(self.detached)
            self.running.activateWithOptions_.assert_not_called()
            self.port.ax.AXUIElementPerformAction.assert_not_called()
        self.port.ax.AXIsProcessTrusted.return_value = False
        refused()
        self.port.ax.AXIsProcessTrusted.return_value = True
        self.ordered.append(consent.Window(19, 101, self.detached.title))
        refused()
        self.ordered.pop()
        self.elements["app"]["AXWindows"].append("module")
        refused()
        self.elements["app"]["AXWindows"].pop()
        self.port.ax.AXUIElementGetPid.return_value = (0, 103)
        refused()
        self.port.ax.AXUIElementGetPid.return_value = (0, 101)
        self.bounds[17] = self.bounds[12]
        refused()

    @patch.object(consent, "SYSTEM_NAME", "Darwin")
    def test_only_foreground_sheet_on_exact_parent_with_matching_geometry_can_receive_input(self):
        self.ordered.insert(0, self.dialog)
        self.elements["module"]["AXChildren"].append("dialog")
        self.assertTrue(consent.is_sheet(self.port, self.dialog, self.detached))
        self.assertFalse(consent.is_sheet(self.port, self.dialog, self.main))
        self.assertFalse(consent.is_sheet(self.port, consent.Window(18, 99, ""), self.detached))
        with self.assertRaises(StepError):
            self.port.confirm_owner(self.detached, focused=False)
        self.elements["module"]["AXChildren"].append("dialog")
        self.assertFalse(consent.is_sheet(self.port, self.dialog, self.detached))
        self.elements["module"]["AXChildren"].pop()
        self.bounds[18] = self.bounds[17]
        self.assertFalse(consent.is_sheet(self.port, self.dialog, self.detached))

    def test_missing_children_and_conflicting_or_forged_parent_are_rejected(self):
        self.elements["module"]["AXSheets"] = ["dialog"]
        with self.assertRaisesRegex(StepError, "Conflicting"):
            self.port.sheets("module")
        self.elements["module"]["AXChildren"].append("dialog")
        self.assertEqual(self.port.sheets("module"), ["dialog"])
        self.elements["dialog"]["AXParent"] = "main"
        with self.assertRaisesRegex(StepError, "parent"):
            self.port.sheets("module")
        del self.elements["module"]["AXChildren"]
        with self.assertRaisesRegex(StepError, "tree"):
            self.port.sheets("module")

    @patch.object(consent, "SYSTEM_NAME", "Darwin")
    def test_binding_uses_tauri_label_and_keeps_the_previously_owned_detached_window_pinned(self):
        case, ctx = Mock(), Mock()
        case.lab.rows = []
        case.detached = None
        session = "plugin-" + str(uuid.uuid4())
        state = dict(hash="#plugin=" + session, label="plugin-" + session,
                     main=False, detached=True, title="Tao Browser")
        ctx.session.execute.return_value = state
        case.input.select.return_value = self.detached
        case.input.port = self.port
        self.ordered.reverse()
        self.elements["app"]["AXFocusedWindow"] = "module"
        with patch.object(consent, "discover", return_value=(Mock(pid=101), Mock())), \
                patch.object(consent, "authorized"), patch.object(consent, "runtime_roots"):
            case.detached = consent.owner(case, ctx).handle
            title = case.input.select.call_args.args[1]
            self.assertTrue(title("Tao Browser"))
            self.assertFalse(title("Taomni"))
            ctx.session.execute.return_value = dict(state, label="main")
            with self.assertRaises(StepError):
                consent.owner(case, ctx)
            ctx.session.execute.return_value = dict(hash="", label="main", main=True, detached=False, title="Taomni")
            case.input.select.return_value = self.main
            self.ordered.reverse()
            self.elements["app"]["AXFocusedWindow"] = "main"
            self.assertEqual(consent.bind(case, ctx)["openQuestions"], 0)
            case.input.ensure.assert_called_once_with(self.detached, focused=False)
            self.elements["module"]["AXChildren"].append("dialog")
            with self.assertRaises(StepError):
                consent.bind(case, ctx)

    def question(self, *, final=False, identity="Default", fixed=False):
        self.ordered[:] = [self.dialog, self.detached, self.main]
        self.elements["module"]["AXChildren"] = ["web", "dialog"]
        self.elements["dialog"].update(AXChildren=["body"], AXCancelButton="cancel")
        self.elements["body"] = dict(AXRole="AXGroup", AXParent="dialog",
                                     AXChildren=["heading", "message", "cancel", "danger"])
        heading = "Confirm unsandboxed diagnostics" if final else "Start Tao Browser"
        intro = macos_consent.WARNING if final else f"Identity  \u2068{identity}\u2069\n{macos_consent.NORMAL}"
        route = "Fixed proxy" if fixed else "Direct"
        self.elements["heading"] = dict(AXRole="AXStaticText", AXParent="body", AXValue=heading,
                                        AXPosition=(124, 104), AXSize=(380, 20))
        self.elements["message"] = dict(AXRole="AXStaticText", AXParent="body",
                                        AXValue=f"{intro}\n\nWeb route  {route}\n{macos_consent.ROUTE}",
                                        AXPosition=(124, 126), AXSize=(380, 126))
        danger = "Disable sandbox for this session" if final else "Start unsandboxed diagnostics"
        for name, title, x in [("cancel", "Cancel", 120), ("ordinary", "Start with sandbox", 240),
                               ("danger", danger, 362)]:
            self.elements[name] = dict(AXRole="AXButton", AXParent="body", AXTitle=title, AXEnabled=True,
                                       AXPosition=(x, 278), AXSize=(108, 36))
        if not final:
            self.elements["body"]["AXChildren"].append("ordinary")
        device = Mock(port=self.port)
        self.port.ax.AXUIElementCopyElementAtPosition.side_effect = lambda _, x, y, out: (
            0, {174: "cancel", 294: "ordinary", 415: "danger", 416: "danger"}[x])
        return device

    def test_appkit_sheet_requires_exact_identity_route_stage_and_native_button(self):
        for action, fixed, name, expected in [
            ("decline", False, "Default", "cancel"), ("cancel-start", False, "Private", "cancel"),
            ("ordinary", True, "Atlas", "ordinary"), ("choose-off", False, "Default", "danger"),
            ("cancel-final", False, None, "cancel"), ("expire", False, None, "cancel"),
            ("confirm-off", False, None, "danger"), ("close-parent", False, None, "cancel"),
        ]:
            with self.subTest(action=action):
                device = self.question(final=name is None, identity=name, fixed=fixed)
                args = device, self.dialog, self.detached, action, fixed
                question = macos_consent.locate(*args)
                self.assertEqual(question.button, expected)
                self.assertEqual(question.point, ({"cancel": 62, "ordinary": 182, "danger": 304}[expected], 203))
                macos_consent.confirm(*args, question)
                self.assertIsNone(macos_consent._observe(device, self.dialog, self.detached, action, not fixed))
        self.port.ax.AXUIElementPerformAction.assert_not_called()

    def test_appkit_rejects_missing_warning_wrong_owner_and_changed_or_covered_buttons(self):
        for name, changes in [
            ("message", {"AXValue": "Disable the Chromium sandbox just this once?"}),
            ("message", {"AXRole": "AXWebArea"}), ("message", {"AXHidden": True}),
            ("danger", {"AXParent": "main"}), ("danger", {"AXEnabled": False}),
            ("danger", {"AXPosition": (710, 300)}), ("danger", {"AXTitle": "Cancel"}),
            ("dialog", {"AXCancelButton": "danger"}), ("dialog", {"AXChildren": ["body", "body"]}),
            ("danger", {"AXPosition": (361, 278)}), ("danger", {"AXPosition": (120, 278)}),
        ]:
            with self.subTest(changes=changes):
                device = self.question(final=True)
                args = device, self.dialog, self.detached, "confirm-off", False
                question = macos_consent.locate(*args)
                self.elements[name].update(changes)
                with self.assertRaises(StepError):
                    macos_consent.confirm(*args, question)
        device = self.question(final=True)
        args = device, self.dialog, self.detached, "confirm-off", False
        question = macos_consent.locate(*args)
        self.port.ax.AXUIElementCopyElementAtPosition.side_effect = lambda *_: (0, "cancel")
        with self.assertRaisesRegex(StepError, "occluded"):
            macos_consent.confirm(*args, question)
        self.port.ax.AXUIElementPerformAction.assert_not_called()

    def test_changed_identity_is_rejected_without_disclosing_the_observed_text(self):
        device = self.question(identity="hidden-example")
        def expired(read, reason, *_):
            self.assertIsNone(read())
            raise StepError(reason)
        with patch.object(macos_consent, "until", side_effect=expired):
            with self.assertRaisesRegex(StepError, "identity") as error:
                macos_consent.locate(device, self.dialog, self.detached, "ordinary", False)
        self.assertNotIn("hidden-example", str(error.exception))

    @patch.object(consent, "SYSTEM_NAME", "Darwin")
    def test_physical_action_after_recheck_and_no_input_if_target_changes(self):
        for action in ["ordinary", "decline", "confirm-off"]:
            with self.subTest(action=action):
                device = self.question(final=action == "confirm-off")
                device.pinned = {self.detached.handle: Mock(pid=101)}
                case = SimpleNamespace(parent=self.detached, input=device, answers=[], at_start=0, before={},
                                       lab=Mock(rows=[]), package=Mock())
                device.button.side_effect = device.key.side_effect = lambda *_: self.ordered.pop(0)
                with patch.object(consent, "discover", return_value=(Mock(pid=101), Mock())), \
                        patch.object(consent, "authorized") as authorized, \
                        patch.object(consent, "runtime_roots", return_value={}):
                    consent.answer(case, action)
                authorized.assert_called_once_with(case)
                if action == "decline":
                    device.key.assert_called_once_with(self.dialog, "Escape")
                    device.button.assert_not_called()
                else:
                    device.button.assert_called_once_with(self.dialog, 182 if action == "ordinary" else 304, 203)
                    device.key.assert_not_called()
                self.assertEqual(case.answers, [action])
                device.text.assert_not_called()
        device = self.question(final=True)
        device.pinned = {self.detached.handle: Mock(pid=101)}
        case = SimpleNamespace(parent=self.detached, input=device, answers=[], at_start=0, before={},
                               lab=Mock(rows=[]), package=Mock())

        def replace_control(_):
            self.elements["danger"]["AXEnabled"] = False
            return {}

        with patch.object(consent, "discover", return_value=(Mock(pid=101), Mock())), \
                patch.object(consent, "authorized"), patch.object(consent, "runtime_roots", side_effect=replace_control):
            with self.assertRaises(StepError):
                consent.answer(case, "confirm-off")
        device.button.assert_not_called()
        device.key.assert_not_called()
        self.assertEqual(case.answers, [])
