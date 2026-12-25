"""A point can identify the original document, never the link or an action by itself."""
import json
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch

import test_browser_x11_target as original
from qa_ui_auto import browser_x11_atspi as host, browser_x11_target as client
from qa_ui_auto.steps import StepError


class OriginalSlotDocument(unittest.TestCase):
    def setUp(self):
        self.f = original.OriginalX11Link()
        self.f.setUp()
        f = self.f
        # Owned embedded provider is missing from GetChildren but returns a
        # real child -> document -> original frame reference at the nominal point.
        f.window.children.clear()
        f.doc.bounds = NS(x=100, y=100, width=450, height=320)
        self.scope = [100,100,450,320,120,130]
        self.data = dict(pid=71, title="Owned", bounds=f.bounds, anchor=f.ident, originalSlotPoint=self.scope)
        self.reads = []
        def hit(node, x, y, coords):
            self.reads.append((x, y))
            return node.next
        f.api.Component.get_accessible_at_point = hit

    def observe(self):
        return host.observe_publication(self.f.api, self.data, lambda _: None, now=lambda: 0.)

    def test_original_point_resolves_only_document_and_exact_link_is_measured_separately(self):
        r = self.observe()
        self.assertEqual(r, {"state":"exact","x":150,"y":130,"originalSlotDocument":True,
            "publication":{"first":"web-document-absent","last":"exact","reads":4}})
        self.assertEqual(set(self.reads), {(120,130),(150,130)})
        self.assertEqual(self.f.doc.query_count, 1)

    def test_point_hits_text_but_is_not_used_as_an_id_match(self):
        f = self.f
        text = f.link.add(original.Node("TEXT"))
        f.window.next = text
        self.assertEqual(self.observe()["state"], "exact")
        f.link.ident = "some-other-link"
        r = self.observe()
        self.assertEqual(r["state"], "not-exposed")
        self.assertNotIn("x", r)

    def test_document_with_shell_geometry_or_invisible_or_missing_is_not_accepted(self):
        f = self.f
        for change in ["full-shell","hidden","missing"]:
            with self.subTest(change=change):
                self.setUp();f=self.f
                if change == "full-shell": f.doc.bounds = f.window.bounds
                if change == "hidden": f.doc.states.clear()
                if change == "missing": f.window.next = None
                r = self.observe()
                self.assertEqual(r["state"], "not-exposed")
                self.assertNotIn("x", r)

    def test_foreign_nested_duplicate_or_obscured_are_never_authority(self):
        for problem in ["foreign","nested","duplicate","occluded","outside"]:
            with self.subTest(problem=problem):
                self.setUp(); f = self.f
                if problem == "foreign": f.doc.parent = original.Node("FRAME", name="Other")
                if problem == "nested":
                    inner = f.doc.add(original.Node("DOCUMENT_WEB")); f.window.next = inner
                if problem == "duplicate": f.doc.add(original.Node("LINK", ident=f.ident))
                if problem == "occluded": f.doc.next = f.doc.add(original.Node("PANEL"))
                if problem == "outside": f.link.bounds.y = 430
                r = self.observe()
                self.assertIn(r["state"], ("unusable", "ambiguous", "occluded"))
                self.assertNotIn("x", r)

    def test_enumerable_original_bypasses_second_path_and_out_of_scope_never_authorizes(self):
        self.f.window.add(self.f.doc)
        r = self.observe()
        self.assertEqual(r["state"], "exact")
        self.assertNotIn("originalSlotDocument", r)
        self.assertEqual(self.reads, [(150,130),(150,130)])
        self.setUp();self.scope[4] = self.scope[0]-1
        self.assertEqual(self.observe()["state"], "unusable")
        self.assertEqual(self.reads, [])

    def test_caller_requires_both_fourth_original_observation_and_in_slot_coordinates(self):
        geometry = dict(zip(("x","y","width","height"), self.f.bounds))
        original_reply = self.observe()
        for change, valid in [({},True),({"x":99},False),({"originalSlotDocument":1},False),
                              ({"publication":{"first":"exact","last":"exact","reads":1}},False)]:
            reply = {**original_reply, **change}
            with patch.object(client.subprocess,"run",return_value=NS(returncode=0,stdout=json.dumps(reply).encode())):
                audit = {}
                if valid:
                    self.assertEqual(client.lookup(71,"Owned",geometry,self.f.ident,audit=audit,slot_point=self.scope),
                                     ("exact",(150,130)))
                    self.assertTrue(audit["native_anchor_original_slot_document"])
                else:
                    with self.assertRaises(StepError):
                        client.lookup(71,"Owned",geometry,self.f.ident,audit=audit,slot_point=self.scope)
            self.assertTrue(valid or not audit)

    def test_trusted_slot_projection_rejects_an_uncontrolled_or_partial_slot(self):
        g = {"x":319,"y":111,"width":1280,"height":800}
        v = {"width":1280,"height":800}
        s = {"x":43,"y":79,"width":1230,"height":693}
        self.assertEqual(client.original_slot_point("671-03",g,v,s,498,362),[362,190,1230,693,498,362])
        self.assertIsNone(client.original_slot_point("671-04",g,v,s,498,362))
        self.assertIsNone(client.original_slot_point("671-03",g,v,{**s,"height":800},498,362))
