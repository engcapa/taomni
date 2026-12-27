"""The X11 helper can only measure a specific link inside the original active QA window."""
import json
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch

from qa_ui_auto import browser_x11_atspi as probe, browser_x11_target as target
from qa_ui_auto.fixtures.browser_pages import native_anchor_id
from qa_ui_auto.steps import StepError


class Node:
    def __init__(self, role, *, pid=0, name=None, ident=None, visible=True, active=False, bounds=(110, 120, 80, 20)):
        self.role, self.pid, self.name, self.ident = role, pid, name, ident
        self.children, self.parent, self.next = [], None, None
        self.states = {key for key, on in [('ACTIVE', active), ('SHOWING', visible)] if on}
        self.bounds = NS(**dict(zip(('x','y','width','height'), bounds)))
    def add(self, child):
        self.children.append(child); child.parent = self; return child
    def get_child_count(self): return len(self.children)
    def get_child_at_index(self, i): return self.children[i]
    def get_process_id(self): return self.pid
    def get_role(self): return self.role
    def get_state_set(self): return NS(contains=self.states.__contains__)
    def get_name(self):
        assert self.role == 'FRAME'  # no remote page text/name reads
        return self.name
    def get_accessible_id(self):
        assert self.role == 'LINK'
        # Native WebKitGTK exposes its numeric AX object ID here, not the HTML id.
        return '177'
    def get_collection_iface(self):
        assert self.role == 'DOCUMENT_WEB'
        return self if getattr(self, 'collection_enabled', True) else None
    def get_matches(self, rule, sort_by, count, traverse):
        # Simulate the native server-side matcher, not a bulk attribute read.
        assert list(rule) == ['id'] and sort_by == 'CANONICAL' and count == 2 and traverse is True
        self.query_count = getattr(self, 'query_count', 0) + 1
        if hasattr(self, 'broken_matches'):
            return self.broken_matches
        todo = list(self.children); found = []
        while todo and len(found) < count:
            n = todo.pop(0)
            if n.role == 'LINK' and isinstance(n.ident, str) and n.ident.lower() == rule['id'].lower():
                found.append(n)
            todo.extend(n.children)
        return found
    def get_attributes(self):
        raise AssertionError('page attributes must not be fetched')
    def get_parent(self): return self.parent


class OriginalX11Link(unittest.TestCase):
    def setUp(self):
        self.desktop = Node('DESKTOP')
        self.app = self.desktop.add(Node('APPLICATION', pid=71))
        self.window = self.app.add(Node('FRAME', active=True, name='Owned', bounds=(50, 80, 700, 500)))
        self.doc = self.window.add(Node('DOCUMENT_WEB'))
        self.ident = native_anchor_id('/', 'download')
        self.assertTrue(self.ident)
        self.link = self.doc.add(Node('LINK', ident=self.ident))
        self.window.next = self.doc; self.doc.next = self.link
        self.api = NS(get_desktop=lambda _:self.desktop, StateType=NS(ACTIVE='ACTIVE', SHOWING='SHOWING'),
                      Role=NS(FRAME='FRAME',WINDOW='WINDOW',DOCUMENT_WEB='DOCUMENT_WEB',LINK='LINK'),
                      CoordType=NS(SCREEN='SCREEN'), StateSet=NS(new=lambda values: tuple(values)), MatchRule=NS(new=self.rule),
                      CollectionMatchType=NS(ALL='ALL'), CollectionSortOrder=NS(CANONICAL='CANONICAL'),
                      Component=NS(get_extents=lambda node,c: node.bounds,
                                   get_accessible_at_point=lambda node,x,y,c:node.next))
        self.bounds = [50,80,700,500]
    def rule(self, states, state_mode, attributes, attribute_mode, roles, role_mode, interfaces, interface_mode, invert):
        # Jammy libatspi 2.44 GI annotates both collections as non-null.
        # Empty filters are neutral; None fails during argument marshalling
        # before the provider can receive the original document query.
        if states is None or interfaces is None:
            raise TypeError("older GI requires non-null empty filters")
        self.assertEqual((states, attributes, roles, interfaces, invert), ((), {'id':self.ident}, ['LINK'], [], False))
        self.assertEqual((state_mode,attribute_mode,role_mode,interface_mode), ('ALL',)*4)
        return attributes

    def observe(self):
        return probe.observe(self.api, 71, 'Owned', self.bounds, self.ident)

    def test_original_or_deepest_hit_is_measured_and_never_invoked(self):
        self.assertEqual(self.observe(), {'state':'exact','x':150,'y':130})
        self.doc.next = self.link.add(Node('TEXT'))
        self.assertEqual(self.observe(), {'state':'exact','x':150,'y':130})

    def test_repeated_matching_id_is_ambiguous_and_other_window_or_process_cannot_supply_it(self):
        self.doc.add(Node('LINK', ident=self.ident))
        self.assertEqual(self.observe(), {'state':'ambiguous'})
        self.doc.children.clear()
        other = self.desktop.add(Node('APPLICATION', pid=72)).add(Node('FRAME',active=True,name='Owned'))
        other.add(Node('DOCUMENT_WEB')).add(Node('LINK',ident=self.ident))
        self.app.add(Node('FRAME',active=False,name='Owned')).add(Node('DOCUMENT_WEB')).add(Node('LINK',ident=self.ident))
        self.assertEqual(self.observe(), {'state':'not-exposed'})

    def test_untrusted_or_hidden_or_obscured_link_never_yields_a_coordinate(self):
        self.doc.next = self.doc.add(Node('PANEL'))
        self.assertEqual(self.observe(), {'state':'occluded'})
        self.link.states.clear()
        self.assertEqual(self.observe(), {'state':'unusable'})
        self.link.states.add('SHOWING'); self.link.bounds.x = 99999
        self.assertEqual(self.observe(), {'state':'unusable'})
        self.assertEqual(probe.observe(self.api,71,'Owned',self.bounds,'arbitrary-id'), {'state':'unusable'})

    def test_real_webkit_object_id_is_not_the_html_id_and_no_link_attributes_are_read(self):
        self.assertEqual(self.link.get_accessible_id(), '177')
        self.assertEqual(self.observe(), {'state':'exact','x':150,'y':130})
        self.assertEqual(self.doc.query_count, 1)
        self.link.ident = 'different-html-id'
        self.link.get_accessible_id = lambda:self.ident
        self.assertEqual(self.observe(), {'state':'not-exposed'})

    def test_no_collection_is_absence_not_an_exact_geometry(self):
        self.doc.collection_enabled = False
        self.assertEqual(self.observe(), {'state':'not-exposed'})
        self.assertFalse(hasattr(self.doc, 'query_count'))

    def test_wrong_role_detached_or_outside_collection_result_is_never_a_target(self):
        other = self.window.add(Node('PANEL')).add(Node('LINK', ident=self.ident))
        for result in (Node('LINK', ident=self.ident), self.doc.add(Node('TEXT')), other):
            with self.subTest(role=result.role):
                self.doc.broken_matches = [result]
                self.assertNotIn('x', self.observe())
                self.assertEqual(self.observe()['state'], 'unusable')

    def test_embedded_duplicate_result_is_one_node_but_distinct_documents_cannot_be_substituted(self):
        nested = self.doc.add(Node('DOCUMENT_WEB'))
        self.doc.children.remove(self.link); nested.add(self.link); self.doc.next = self.link
        self.assertEqual(self.observe(), {'state':'exact','x':150,'y':130})
        duplicate = self.window.add(Node('DOCUMENT_WEB')).add(Node('LINK', ident=self.ident))
        self.assertNotEqual(self.link, duplicate)
        self.assertEqual(self.observe(), {'state':'ambiguous'})

    def test_each_authored_static_marker_is_case_independent_and_observable(self):
        from qa_ui_auto.fixtures.browser_pages import TARGET_RECTS
        markers = {(page, target): native_anchor_id(page, target)
                   for page, targets in TARGET_RECTS.items() for target in targets}
        self.assertIsNotNone(markers["/new-window", "same"])
        self.assertIsNotNone(markers["/download-account", "download-sign-in"])
        self.assertIsNone(markers["/new-window", "timer"])
        for pair, marker in markers.items():
            if marker is None:
                continue
            with self.subTest(pair=pair):
                # WebKitGTK matches Collection attribute values without ASCII
                # case sensitivity. Digit-only groups cannot alias a case variant.
                self.assertRegex(marker, r"^[0-9]+-[0-9]+$")
                self.ident = self.link.ident = marker
                self.assertEqual(self.observe(), {"state":"exact","x":150,"y":130})

    def test_unknown_marker_is_refused_before_reading_any_application(self):
        for key in ("qa-fixture-link-same", "671-00", "671-26", "671-019", "671-19\n", "６７１-19", 19):
            with self.subTest(key=key):
                self.assertEqual(probe.observe(None, 71, "Owned", self.bounds, key), {"state":"unusable"})

    def test_absence_is_distinct_from_corrupt_or_stale_positive_geometry(self):
        geometry = dict(zip(('x','y','width','height'), self.bounds))
        def run(reply):
            with patch.object(target.subprocess, 'run', return_value=NS(returncode=0,stdout=json.dumps(reply).encode("ascii"))) as child:
                result = target.lookup(71,'Owned',geometry,self.ident)
            self.assertEqual(child.call_args.args[0][0:2], ['/usr/bin/python3','-I'])
            return result
        self.assertEqual(run({'state':'no-provider'}), ('no-provider',None))
        first=run({'state':'exact','x':150,'y':130})
        for bad in [{'state':'ambiguous'}, {'state':'not-exposed','x':150}, {'state':'exact','x':False,'y':130},
                    {'state':'exact','x':900,'y':0}]:
            with self.assertRaises(StepError):run(bad)
        for second in [('not-exposed',None),('exact',(149,130))]:
            with self.assertRaises(StepError):target.confirm(first, second)
        self.assertIsNone(target.confirm(first, first))
