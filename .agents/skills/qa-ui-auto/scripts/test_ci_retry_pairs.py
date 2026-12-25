import json
from pathlib import Path
from types import SimpleNamespace
import unittest

from ci_plan_test_support import repository_plan_snapshot
from qa_ui_auto import ci, ci_retry_pairs as scoped


SOURCE = {"run":12345, "attempt":2, "head":"a"*40, "summary_sha256":"sha256:"+"b"*64}


def request(groups, **kwargs):
    literal = set().union(*map(set, groups.values()))
    values = dict(scope="selected", event_name="workflow_dispatch", exact_cases=True,
                  case_ids=",".join(sorted(literal)), platforms="linux,windows,macos", modes="browser,native",
                  linux_profiles="ubuntu-24.04-xvfb,ubuntu-22.04-x11", module_profile="default",
                  head="", base=scoped.PREFIX+json.dumps({"from":SOURCE,"pairs":groups}),
                  features="", tags="", shards="1", native_release=True)
    return SimpleNamespace(**(values|kwargs))


def actual(m):
    return {(scoped.key(e["platform_key"], e["mode"], e["linux_profile"]), cid)
            for e in m["entries"] for cid in e["selected_ids"]}


class ParserTests(unittest.TestCase):
    def setUp(self):
        self.groups={"windows/native":["TC-A"],"linux/native/ubuntu-22.04-x11":["TC-B"]}
        self.args=request(self.groups)
    def parse(self, args, ids=None):
        return scoped.parse(args, ids if ids is not None else {"TC-A","TC-B"}, ["linux","windows"], ["native","browser"],
                            ["ubuntu-22.04-x11"], {}, {"TC-A","TC-B"}, ci.dependency_order)

    def test_missing_or_malformed_exact_request_does_not_fall_back_to_cartesian(self):
        for raw in ("qa-retry-pairs-v2:{}","some-misspelled-selector",scoped.PREFIX+"{",scoped.PREFIX+"[]",
                    scoped.PREFIX+'{"from":{},"pairs":{},"pairs":{}}',scoped.PREFIX+"x"*48001):
            with self.subTest(raw=raw[:25]), self.assertRaises(ValueError):
                self.parse(request(self.groups,base=raw))
        self.assertIsNone(self.parse(request(self.groups,base="")))

    def test_only_an_explicit_literal_manual_selection_can_request_pairs(self):
        for changes in ({"event_name":"pull_request"},{"event_name":"schedule"},{"scope":"all"},{"scope":"impacted"},
                        {"tags":"ui-contract"},{"features":"F-BROWSER-1"},{"exact_cases":False},{"exact_cases":"false"},
                        {"nightly_policy":True},{"module_profile":"full"}):
            with self.subTest(changes=changes),self.assertRaises(ValueError):
                self.parse(request(self.groups, **changes))

    def test_rejects_unknown_pairs_duplicate_ids_wrong_union_and_bad_source_reference(self):
        for g in ({"linux/native":["TC-A"]},{"macos/native":["TC-A"]},{"linux/native/ubuntu-24.04-xvfb":["TC-A"]},
                  {"windows/native":[]},{"windows/native":["TC-A", "TC-A"]},{"windows/native":["TC-Z"]},
                  {"windows/native":["TC-A", "../../../private"]}):
            with self.subTest(groups=g),self.assertRaises(ValueError): self.parse(request(g))
        with self.assertRaisesRegex(ValueError,"union"): self.parse(self.args, {"TC-A"})
        for invalid in ({**SOURCE,"attempt":True},{**SOURCE,"summary_sha256":"hash"},{**SOURCE,"head":"main"},
                        {**SOURCE,"run":-1},{**SOURCE,"url":"not-an-input"}):
            raw=scoped.PREFIX+json.dumps({"from":invalid,"pairs":self.groups})
            with self.subTest(invalid=invalid),self.assertRaises(ValueError):self.parse(request(self.groups,base=raw))

    def test_an_unavailable_or_duplicate_pair_cannot_be_reported_as_completed_selection(self):
        obj=self.parse(self.args)
        e={"platform_key":"windows","mode":"native","linux_profile":"","selected_ids":["TC-A"]}
        for entries in ([e], [e,e], [{**e,"selected_ids":["TC-A","TC-B"]}]):
            with self.subTest(entries=entries),self.assertRaises(ValueError):obj.receipt(entries)


class OriginalPlannerTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.snapshot=repository_plan_snapshot(Path.cwd())
        cls.snapshot.__enter__()
        cls.addClassCleanup(cls.snapshot.__exit__,None,None,None)

    def test_original_planner_runs_the_two_exact_pairs_instead_of_their_cross_product(self):
        groups={"windows/native":["TC-BROWSER-002"], "linux/native/ubuntu-22.04-x11":["TC-BROWSER-033"]}
        m=ci.make_plan(request(groups))
        self.assertEqual(actual(m), {(g,c)for g,cs in groups.items() for c in cs})
        self.assertEqual(len(m["entries"]),2)
        self.assertFalse(m["gaps"] or m["not_applicable"])
        self.assertEqual(m["paired_selection"]["prerequisite_only"],{})
        self.assertTrue(m["paired_selection"]["scope_only"])
        self.assertIn("not run", "\n".join(scoped.describe(m["paired_selection"])))
        control=ci.make_plan(request(groups,base=""))
        self.assertGreater(len(actual(control)),2)
        self.assertNotIn("paired_selection",control)
        self.assertEqual(scoped.describe(None),[])

    def test_only_same_group_declared_prerequisite_is_added_and_disclosed(self):
        groups={"windows/native":["TC-BROWSER-062"], "linux/native/ubuntu-22.04-x11":["TC-BROWSER-033"]}
        m=ci.make_plan(request(groups,shards="2"))
        self.assertEqual(actual(m),{("windows/native","TC-BROWSER-062"),("windows/native","TC-BROWSER-021"),
                                    ("linux/native/ubuntu-22.04-x11","TC-BROWSER-033")})
        self.assertEqual(m["paired_selection"]["prerequisite_only"],{"windows/native":["TC-BROWSER-021"]})
        self.assertEqual(m["paired_selection"]["requested"],dict(sorted(groups.items())))
        self.assertIn("TC-BROWSER-021","\n".join(scoped.describe(m["paired_selection"])))

    def test_case_declared_native_only_cannot_be_silently_counted_as_a_browser_pass(self):
        with self.assertRaises(ValueError):
            ci.make_plan(request({"windows/browser":["TC-BROWSER-052"],"macos/native":["TC-BROWSER-052"]}))


if __name__=="__main__": unittest.main()
