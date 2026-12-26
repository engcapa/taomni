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
