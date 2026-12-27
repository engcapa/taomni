"""WebKitGTK's AT-SPI root does not implement point hit-testing; the document does."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch

import yaml

from qa_ui_auto import browser_probes as commands, browser_x11_atspi as observer, browser_x11_target as client
from qa_ui_auto.fixtures import browser_site, gtk_link_observation
from qa_ui_auto.steps import StepError
import test_browser_x11_target as original
from test_browser_x11_target import Node


class OriginalWebKitSocket(unittest.TestCase):
    def setUp(self):
        self.fixture = f = original.OriginalX11Link()
        f.setUp()
        self.slot = [100, 100, 450, 320]
        self.point = [120, 130]
        self.final = [150, 130]
        self.socket = f.window.add(Node("FILLER", bounds=self.slot, visible=False))
        f.window.children.clear()  # the old enumeration hasn't published this subtree
        self.doc = self.socket.add(f.doc)
        f.doc.bounds = NS(**dict(zip(("x", "y", "width", "height"), self.slot)))
        f.window.next = self.socket
        f.api.Role.FILLER = "FILLER"
        self.hits = []
        self.counts = []
        self.indexes = []
        self.other = None
        self.get_count = self.socket.get_child_count
        self.get_index = self.socket.get_child_at_index
        self.socket.get_child_count = lambda: (self.counts.append(True), self.get_count())[1]
        self.socket.get_child_at_index = lambda i: (self.indexes.append(i), self.get_index(i))[1]

        def hit(node, x, y, _):
            self.hits.append((node, x, y))
            if node == self.socket:
                return None  # WebKitGTK's root has no GetAccessibleAtPoint result
            if self.other is not None and node == f.window and [x, y] == self.final:
                return self.other
            return node.next

        f.api.Component.get_accessible_at_point = hit
        self.data = dict(pid=71, title="Owned", bounds=f.bounds, anchor=f.ident,
                         originalSlotPoint=[*self.slot, *self.point], socketChild=True)

    def lookup(self):
        return observer.observe_publication(self.fixture.api, self.data, lambda _: None, now=lambda: 0.)

    def test_two_independent_hits_require_the_same_original_socket_and_actual_link(self):
        reply = self.lookup()
        self.assertEqual(reply, {"state": "exact", "x": 150, "y": 130, "originalSlotDocument": True, "socketChild": True,
                         "publication": {"first": "web-document-absent", "last": "exact", "reads": 4}})
        self.assertEqual(self.counts, [True, True])
        self.assertEqual(self.indexes, [0, 0])
        self.assertIn((self.fixture.window, *self.point), self.hits)
        self.assertIn((self.fixture.window, *self.final), self.hits)
        self.assertIn((self.doc, *self.final), self.hits)
        self.assertFalse(any(node == self.socket for node, _, _ in self.hits))

    def test_provider_reported_occlusion_at_the_real_link_center_is_not_a_click(self):
        self.doc.next = self.doc.add(Node("PANEL"))
        r = self.lookup()
        self.assertEqual(r, {"state": "occluded"})

    def test_window_occlusion_at_real_center_is_not_bypassed(self):
        self.other = self.fixture.window.add(Node("PANEL"))
        self.fixture.window.children.clear()
        r = self.lookup()
        self.assertEqual(r, {"state": "occluded"})
        self.assertFalse(any(node == self.doc for node, _, _ in self.hits))

    def test_never_try_an_index_without_one_reported_child_or_search_nearby(self):
        for count in [0, 2, 10_000, -1, True]:
            with self.subTest(count=count):
                self.setUp()
                self.get_count = lambda: count
                r = self.lookup()
                self.assertNotIn("x", r)
                self.assertEqual(self.indexes, [])
                self.assertFalse(any([x, y] != self.point for _, x, y in self.hits))

    def test_slot_or_child_identity_and_visibility_must_still_match(self):
        for change in ["container-bounds", "document-bounds", "hidden", "foreign", "other-role", "changed-on-final"]:
            with self.subTest(change=change):
                self.setUp()
                if change == "container-bounds":
                    self.socket.bounds.width += 1
                elif change == "document-bounds":
                    self.doc.bounds.width -= 1
                elif change == "hidden":
                    self.doc.states.clear()
                elif change == "foreign":
                    self.doc.parent = Node("FRAME", name="Other")
                elif change == "other-role":
                    self.doc.role = "PANEL"
                elif change == "changed-on-final":
                    replacement = Node("DOCUMENT_WEB", bounds=self.slot)
                    replacement.parent = self.socket
                    self.get_index = lambda _: self.doc if len(self.indexes) == 1 else replacement
                r = self.lookup()
                self.assertNotIn("x", r)
                self.assertNotEqual(r["state"], "exact")

    def test_no_extra_read_for_an_enumerated_native_document_or_an_uncontrolled_point(self):
        self.data.pop("socketChild")
        self.assertEqual(self.lookup()["state"], "not-exposed")
        self.assertEqual(self.counts, [])
        self.setUp()
        self.data.pop("originalSlotPoint")
        self.assertEqual(self.lookup()["state"], "not-exposed")
        self.assertEqual(self.counts, [])
        self.setUp()
        self.fixture.window.add(self.doc)
        self.fixture.window.next = self.doc
        self.assertEqual(self.lookup()["state"], "exact")
        self.assertEqual(self.counts, [])

    def test_cyclic_provider_reply_cannot_repeat_the_slot_read(self):
        self.doc.next = self.socket
        self.assertEqual(self.lookup(), {"state": "occluded"})
        self.assertEqual(self.counts, [True, True])
        self.assertEqual(self.indexes, [0, 0])

    def test_wire_cannot_claim_a_socket_without_exact_original_scope(self):
        reply = self.lookup()
        g = dict(zip(("x", "y", "width", "height"), self.fixture.bounds))
        for change, permitted, anchor in [({}, False, self.fixture.ident),
                                           ({}, True, "671-04"),
                                           ({"socketChild":1}, True, self.fixture.ident),
                                           ({"originalSlotDocument":False}, True, self.fixture.ident),
                                           ({"publication":{"first":"exact","last":"exact","reads":1}},
                                            True, self.fixture.ident)]:
            audit = {}
            raw = json.dumps({**reply, **change},separators=(",", ":")).encode("ascii")
            with patch.object(client.subprocess, "run", return_value=NS(returncode=0,stdout=raw)):
                with self.assertRaises(StepError):
                    client.lookup(71, "Owned", g, anchor, audit=audit,
                                  slot_point=self.data["originalSlotPoint"], socket_child=permitted)
            self.assertFalse(audit)

    def test_only_the_six_owned_original_fixture_targets_can_request_the_extra_read(self):
        origin = "http://127.0.0.1:34567"
        for cid,family in gtk_link_observation.FAMILIES.items():
            p,t = gtk_link_observation.ORIGINAL_LINKS[family]
            ctx = NS(case_id=cid)
            env = {}
            gtk_link_observation.arm(ctx, origin, native=True, system="Linux", env=env, private=lambda _:True)
            self.assertTrue(gtk_link_observation.original_socket_case(ctx,origin,p,t,env))
            self.assertFalse(gtk_link_observation.original_socket_case(ctx,origin,p,"unrelated",env))
            self.assertFalse(gtk_link_observation.original_socket_case(ctx,origin+"/",p,t,env))
            ctx.case_id="TC-BROWSER-016"
            self.assertFalse(gtk_link_observation.original_socket_case(ctx,origin,p,t,env))
            ctx.case_id=cid
            gtk_link_observation.disarm(ctx,env)
            self.assertFalse(gtk_link_observation.original_socket_case(ctx,origin,p,t,env))

    def run_original_command(self, change=""):
        # Use the real native case step, fixture setup, runner, two serialized
        # observations and receipt writer. Only the unavailable desktop/provider
        # and the hosted-job validation are substituted.
        cid = "TC-BROWSER-007"
        case = yaml.safe_load(next(Path("qa-ui-auto-tests/cases").glob(cid+"-*")).read_text())
        action = next(row["browser_site_click"] for row in case["steps"] if "browser_site_click" in row)
        calls, pointer, inputs = [], [0, 0], []
        with tempfile.TemporaryDirectory() as td, ExitStack() as stack:
            env = stack.enter_context(patch.dict(os.environ, {"DISPLAY": ":97", "GDK_BACKEND": "x11"}))
            env.pop(gtk_link_observation.ENV, None)
            stack.enter_context(patch("ci_jammy_accessibility.private_wrapper", return_value=True))
            stack.enter_context(patch.object(browser_site.platform_workspace_root, "setup"))
            stack.enter_context(patch.object(browser_site.platform_workspace_root, "teardown"))
            ctx = NS(case_id=cid, case_dir=Path(td), cfg={"app": {"mode":"native"}}, fixtures=(), values={}, env={})
            browser_site.setup(ctx)
            stack.callback(browser_site.teardown, ctx)
            origin = ctx.values["browser_site_origin"]
            state = {"address":origin+"/", "phase":"ready", "status":"ready", "tabId":"original-local-control",
                     "slot":{"x":50,"y":20,"width":450,"height":320}, "viewport":{"width":700,"height":500}}
            ctx.session = NS(application="controlled-app", execute=lambda _:state)
            stack.enter_context(patch("native_pointer_buttons._native_window", return_value={"title":"Owned"}))
            stack.enter_context(patch.object(commands, "_owned_window", return_value=("7",71)))
            geometry=dict(zip(("x","y","width","height"), self.fixture.bounds))
            stack.enter_context(patch.object(commands, "_window_geometry", return_value=geometry))

            def read_helper(argv, **kwargs):
                self.assertEqual(argv[:2], ["/usr/bin/python3", "-I"])
                data=json.loads(kwargs["input"]); inputs.append(data)
                if change=="occluded-before-click" and len(inputs)==2:
                    self.doc.next=self.doc.add(Node("PANEL"))
                reply=observer.observe_publication(self.fixture.api, data, lambda _:None, now=lambda:0.)
                return NS(returncode=0,stdout=json.dumps(reply,separators=(",",":")).encode("ascii"))

            def physical(*args):
                calls.append(args); stdout=""
                if args[0]=="getactivewindow":
                    stdout="7"
                if args[0]=="mousemove":
                    pointer[:]=map(int,args[1:])
                if args[0]=="getmouselocation":
                    stdout=f"X={pointer[0]}\nY={pointer[1]}\n"
                    if change=="ownership-ended":
                        gtk_link_observation.disarm(ctx)
                return NS(returncode=0,stdout=stdout,stderr="")

            stack.enter_context(patch.object(client.subprocess,"run",side_effect=read_helper))
            stack.enter_context(patch.object(commands,"_xdotool",side_effect=physical))
            if change:
                with self.assertRaises(StepError):
                    commands.browser_site_click_native(ctx,action)
            else:
                commands.browser_site_click_native(ctx,action)
            receipt=json.loads((Path(td)/"browser-site-clicks.jsonl").read_text())
        return receipt, calls, inputs

    def test_original_authored_command_rechecks_the_same_scoped_socket_and_sends_one_physical_command(self):
        receipt,calls,inputs=self.run_original_command()
        self.assertTrue(receipt["passed"] and receipt["dispatched"] and receipt["native_anchor_original_socket_child"])
        self.assertEqual(receipt["native_anchor_publication"],{"first":"web-document-absent","last":"exact","reads":4})
        self.assertEqual(receipt["root_point"],{"x":150,"y":130})
        self.assertEqual(len(inputs),2)
        self.assertEqual(inputs[0],inputs[1])
        self.assertTrue(inputs[0]["socketChild"])
        self.assertEqual([c for c in calls if c[0]=="click"],[("click","1")])

    def test_original_authored_command_rejects_lost_owner_or_occlusion_at_last_check_without_clicking(self):
        for change,n in [("ownership-ended",1),("occluded-before-click",2)]:
            with self.subTest(change=change):
                self.setUp()
                receipt,calls,inputs=self.run_original_command(change)
                self.assertFalse(receipt["passed"] or receipt["dispatched"])
                self.assertEqual(len(inputs),n)
                self.assertFalse(any(c[0]=="click" for c in calls))


if __name__ == "__main__":
    unittest.main()
