"""GTK3 reports the base child first even with a visible native site overlay."""
import unittest

import test_browser_x11_target as fixtures


class OverlayLink(unittest.TestCase):
    def setUp(self):
        f = self.f = fixtures.OriginalX11Link()
        f.setUp()
        for role in ("PANEL", "FILLER", "SCROLL_PANE"):
            setattr(f.api.Role, role, role)
        f.window.children.clear()
        self.panel = f.window.add(fixtures.Node("PANEL", bounds=f.bounds))
        self.base = self.panel.add(fixtures.Node("FILLER", bounds=f.bounds))
        fixed = self.panel.add(fixtures.Node("PANEL", bounds=f.bounds))
        self.sites = fixed.add(fixtures.Node("FILLER", bounds=f.bounds))
        self.socket = self.sites.add(fixtures.Node("FILLER"))
        self.scroll = self.socket.add(fixtures.Node("SCROLL_PANE"))
        self.scroll.add(f.doc)
        f.window.next = self.panel
        self.panel.next = self.base

    def test_only_the_original_single_document_and_link_qualify(self):
        self.assertEqual(self.f.observe(), {"state": "exact", "x": 150, "y": 130})
        self.f.doc.next = self.f.doc.add(fixtures.Node("PANEL"))
        self.assertEqual(self.f.observe(), {"state": "occluded"})

    def test_another_layer_or_view_cannot_be_ignored(self):
        for parent in (self.panel, self.sites, self.scroll):
            with self.subTest(parent=parent.role):
                parent.add(fixtures.Node("PANEL"))
                self.assertEqual(self.f.observe(), {"state": "occluded"})
                parent.children.pop()

    def test_changed_slot_hidden_document_and_unrelated_hit_are_rejected(self):
        self.scroll.bounds.x += 1
        self.assertEqual(self.f.observe(), {"state": "occluded"})
        self.scroll.bounds.x -= 1
        self.f.doc.states.clear()
        self.assertEqual(self.f.observe(), {"state": "occluded"})
        self.f.doc.states.add("SHOWING")
        self.panel.next = fixtures.Node("FILLER", bounds=self.f.bounds)
        self.assertEqual(self.f.observe(), {"state": "occluded"})

    def test_embedded_webkit_socket_requires_identical_provider_and_bidirectional_chain(self):
        alias = fixtures.Node("FILLER", pid=72)
        alias.path = self.socket.path = "/org/a11y/webkit/accessible/owned"
        self.scroll.pid = self.socket.pid = 72
        alias.parent = self.sites
        alias.add(self.scroll)
        self.assertEqual(self.f.observe(), {"state": "exact", "x": 150, "y": 130})
        for attr, changed in (("pid", 90), ("parent", self.base), ("path", alias.path+"-other"),
                              ("children", [fixtures.Node("SCROLL_PANE")])):
            with self.subTest(attr=attr):
                previous = getattr(alias, attr)
                setattr(alias, attr, changed)
                self.assertEqual(self.f.observe(), {"state": "occluded"})
                setattr(alias, attr, previous)


class X11WindowQuery(unittest.TestCase):
    def test_transient_bad_window_discards_partial_search_before_proving_ownership(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto import browser_probes as actions
        import sys
        import os
        partial = SimpleNamespace(returncode=1, stdout="41", stderr="BadWindow (X_QueryTree)")
        found = SimpleNamespace(returncode=0, stdout="42")
        owner = SimpleNamespace(returncode=0, stdout=str(os.getpid()))
        with patch.object(actions, "_xdotool", side_effect=[partial, found, owner]) as tool:
            self.assertEqual(actions._owned_window(sys.executable, "Taomni"), ("42", os.getpid()))
            self.assertEqual(tool.call_args_list[0], tool.call_args_list[1])
            self.assertEqual(tool.call_args.args, ("getwindowpid", "42"))

    def test_no_retry_for_other_errors_and_no_unbounded_retry(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto import browser_probes as actions
        for error, count in (("BadWindow (X_QueryTree)", 3), ("BadWindow", 1), ("X_QueryTree", 1)):
            failed = SimpleNamespace(returncode=1, stdout="41", stderr=error)
            with patch.object(actions, "_xdotool", return_value=failed) as tool:
                with self.assertRaises(actions.StepError):
                    actions._owned_window("/absent", "Taomni")
                self.assertEqual(tool.call_count, count)
