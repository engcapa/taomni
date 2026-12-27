"""A delayed original provider may publish its controlled link; no lookup dispatches input."""
import json
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qa_ui_auto import browser_x11_atspi as host, browser_x11_target as caller
from qa_ui_auto.steps import StepError
import test_browser_x11_target as original


class Publication(unittest.TestCase):
    def setUp(self):
        self.f=original.OriginalX11Link();self.f.setUp()
        self.args=dict(pid=71,title='Owned',bounds=self.f.bounds,anchor=self.f.ident)

    def wait(self, advance):
        return host.observe_publication(self.f.api,self.args,advance,now=lambda:0.)

    def test_late_owned_document_and_late_exact_id_have_no_input_or_broader_search(self):
        f=self.f
        f.window.children.clear()
        steps=[]
        def tick(_):
            steps.append(1)
            if len(steps)==1:
                f.window.add(f.doc);f.link.ident='unpublished'
            else:f.link.ident=f.ident
        q=self.wait(tick)
        self.assertEqual((q['state'],q['x'],q['y']),('exact',150,130))
        self.assertEqual(q['publication'],{'first':'web-document-absent','last':'exact','reads':3})
        self.assertEqual(len(steps),2)

    def test_permanently_missing_link_records_bounded_reason_not_coordinates(self):
        self.f.link.ident='unpublished';ticks=[]
        q=self.wait(lambda _:ticks.append(1))
        self.assertEqual(q,{'state':'not-exposed','publication':{'first':'fixed-link-absent','last':'fixed-link-absent','reads':4}})
        self.assertEqual(len(ticks),3)

    def test_ambiguity_occlusion_and_absent_original_owner_do_not_turn_into_wait_or_input(self):
        fail=lambda _:self.fail('not permitted to seek another owner')
        self.f.doc.add(original.Node('LINK',ident=self.f.ident));self.assertEqual(self.wait(fail),{'state':'ambiguous'})
        self.f.doc.children.pop();self.f.doc.next=self.f.doc.add(original.Node('PANEL'));self.assertEqual(self.wait(fail),{'state':'occluded'})
        self.f.window.states.discard('ACTIVE');self.assertEqual(self.wait(fail)['publication']['first'],'active-window-absent')
        self.f.desktop.children.clear();self.assertEqual(self.wait(fail)['publication']['first'],'owned-app-absent')

    def test_lost_owner_or_replaced_preexisting_document_is_a_hard_refusal(self):
        self.f.link.ident='unpublished'
        def replace_window(_):
            self.f.app.children.clear()
        self.assertEqual(self.wait(replace_window),{'state':'unusable'})
        self.setUp();self.f.link.ident='unpublished'
        def replace_document(_):
            self.f.window.children.clear()
            self.f.window.add(original.Node('DOCUMENT_WEB')).add(original.Node('LINK',ident=self.f.ident))
        self.assertEqual(self.wait(replace_document),{'state':'unusable'})

    def test_only_fixed_bounded_diagnostics_reach_the_case_receipt(self):
        bounds={'x':0,'y':0,'width':300,'height':300}
        def read(payload,audit):
            stub=SimpleNamespace(returncode=0,stdout=json.dumps(payload).encode('ascii'))
            with patch.object(caller.subprocess,'run',return_value=stub):
                return caller.lookup(71,'Owned',bounds,self.f.ident,audit=audit)
        base={'state':'not-exposed','publication':{'first':'web-document-absent','last':'fixed-link-absent','reads':3}}
        audit={};self.assertEqual(read(base,audit),('not-exposed',None));self.assertEqual(audit['native_anchor_publication'],base['publication'])
        for q in ({**base,'x':1},{'state':'not-exposed','publication':None},
                  {**base,'publication':{**base['publication'],'reads':1}},{**base,'publication':{**base['publication'],'reads':True}},
                  {**base,'publication':{**base['publication'],'last':'exact'}},
                  {**base,'publication':{**base['publication'],'first':'untrusted-text'}},
                  {**base,'publication':{**base['publication'],'reads':5}}):
            with self.assertRaises(StepError):read(q,{})
