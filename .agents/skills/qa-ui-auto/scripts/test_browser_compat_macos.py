"""Accessibility and Quartz must agree before activating a diagnostic owner."""
from __future__ import annotations

import unittest
from unittest.mock import Mock, patch
import uuid

from qa_ui_auto.fixtures.browser_compat import native_consent as consent
from qa_ui_auto.fixtures.browser_compat.input_macos import Backend
from qa_ui_auto.steps import StepError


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
