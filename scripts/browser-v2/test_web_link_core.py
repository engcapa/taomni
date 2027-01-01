"""Unit checks only. No browser process, network, signing or execution receipt is created."""
from copy import deepcopy
import hashlib
from pathlib import Path, PureWindowsPath
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import check_web_link_core as contract
import web_link_core_evidence as evidence
from qa_ui_auto.behavior_contract import execution_contract


class LinkRetentionTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.report, cls.frozen, cls.core = contract.check()
        cls.plan = contract.read_manifest()

    def test_all_historical_actions_and_results_survive(self):
        mapping = self.report["mapping"]
        old = mapping["original_to_enhanced"]
        rows = mapping["enhanced_replay"]
        self.assertEqual([r["enhanced"] for r in rows], list(range(1, 227)))
        self.assertEqual([r["original"] for r in rows if r["original"]], list(range(1, 146)))
        self.assertEqual([r["enhanced"] for r in rows if r["change"] == "added"], old["added_steps"])
        self.assertEqual(len(old["added_steps"]), 81)
        self.assertEqual([len(r["checkpoints"]) for r in old["requirements"]], [6, 7, 12, 34])
        points = [(r["enhanced"], ref) for r in rows for ref in r["references"]
                  if ref["role"] == "checkpoint"]
        self.assertEqual(len(points), 102)
        for req in old["requirements"]:
            observed = {n: ref["expectation_sha256"] for n, ref in points if ref["requirement"] == req["id"]}
            for check in req["checkpoints"]:
                pos = check["current"]
                self.assertEqual(rows[pos - 1]["original"], check["original"])
                self.assertEqual(observed[pos], check["current_expectation_sha256"])
            self.assertEqual(set(observed), {item["current"] for item in req["checkpoints"]}
                             | set(req["additional_checkpoints"]))

    def test_positive_online_actions_remain_open(self):
        rows = self.report["mapping"]["enhanced_replay"]
        for index in (27, 31, 55, 75, 100, 105, 111, 132, 138, 151, 154, 165, 183, 203, 210, 220, 223):
            self.assertIsNone(rows[index - 1]["core_context"])
        for index in (16, 45, 63, 90, 125, 177, 192, 199, 217):
            self.assertTrue(rows[index - 1]["core_context"]["requirements"])
        self.assertEqual(set(self.report["open_gates"]), {"workspace", "delivery", "context"})
        self.assertIn("TC-BV2-031", self.report["open_gates"]["delivery"])

    def test_gaps_overlaps_and_unobserved_substitutions_are_rejected(self):
        for target in ({"enhanced": [13, 26]}, {"enhanced": [15, 26]},
                       {"core": [1, 3]}, {"core": [1, len(self.core["steps"]) + 1]}, {"core": [91, 90]}):
            plan = deepcopy(self.plan)
            plan["ranges"][1].update(target)
            with self.subTest(target=target), self.assertRaises(ValueError):
                contract.overlap(plan, self.core)
        plan = deepcopy(self.plan)
        plan["ranges"].pop()
        with self.assertRaises(ValueError):
            contract.overlap(plan, self.core)

    def test_content_freeze_catches_removed_or_relaxed_actions(self):
        changes = {
            "enhanced": [
                ("browser-new-tab", "browser-address"), ("same_ids_as:", "preserve_ids_from:"),
                ("Shift+F10", "Enter"), ("browser-move-group", "browser-tab"),
                ("Cancel has initial focus", "May have focus"),
            ],
            "core": [
                ("context-menu-item-web-copy-link", "context-menu-item-web-open-system"),
                ("web-link-dialog-cancel", "web-link-dialog-confirm"),
                ("dblclick:", "click:"), ("Shift+F10", "Escape"),
                ("qc-recent", "session-tree-item"), ("count: 6", "count: 7"),
                ("JSON.stringify(window.__taomniExternalOpens)", "undefined"),
                ("file_open_browser_link_sha", "file_open_next_sha"),
            ],
        }
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "copy.yaml"
            for key, rewrites in changes.items():
                frozen = self.plan[key]
                text = (contract.ROOT / frozen["file"]).read_text("utf8")
                path.write_bytes(text.replace("\n", "\r\n").encode())
                contract.verify_content(path, frozen)
                for before, after in rewrites:
                    self.assertIn(before, text)
                    path.write_bytes(text.replace(before, after, 1).encode())
                    with self.subTest(change=before), self.assertRaises(ValueError):
                        contract.verify_content(path, frozen)

    def test_neither_case_can_disappear_or_be_opted_out(self):
        ci = contract.ROOT / "qa-ui-auto-tests/ci"
        policy = contract.decode((ci / "policy.yaml").read_bytes())
        dependencies = contract.decode((ci / "dependencies.yaml").read_bytes())
        for case_id in (contract.ONLINE, contract.CORE):
            for field in ("unavailable", "requires_plugin", "opt_in", "cases", "dependencies"):
                p, deps = deepcopy(policy), deepcopy(dependencies)
                if field == "cases":
                    p[field].remove(case_id)
                elif field == "opt_in":
                    p[field]["fake"] = {"cases": {case_id: {}}}
                elif field == "dependencies":
                    deps[case_id] = ["extra"]
                else:
                    p[field][case_id] = "plugin"
                with self.subTest(id=case_id, field=field), self.assertRaises(ValueError):
                    contract.verify_selection(p, deps)

    def test_receiver_totals_and_sequence_match_both_modes(self):
        self.assertEqual(self.report["core_steps"], 221)
        self.assertEqual(self.report["core_checkpoints"], 124)
        site = "$" + "{fixture.browser_site_origin}/b"
        urls = [evidence.PUBLIC] * 6 + [site] * 2 + [evidence.PUBLIC + "from-local"]
        deliveries, counts = [], {}
        for step in self.core["steps"]:
            if "assert_system_open" not in step:
                continue
            check = step["assert_system_open"]
            url, count = check["url"], check["count"]
            previous = counts.get(url, 0)
            self.assertIn(count - previous, (0, 1))
            if count > previous:
                deliveries.append(url)
            counts[url] = count
        self.assertEqual(deliveries, urls)
        projections = [step["eval_readonly"]["expression"] for step in self.core["steps"]
                       if "__taomniExternalOpens" in str(step)]
        self.assertEqual(len(projections), 1)
        self.assertIn('["' + '","'.join(urls) + '"]', projections[0])
        self.assertTrue(all("assert_browser_requests" not in step for step in self.core["steps"]))


class LinkEvidenceTests(unittest.TestCase):
    """Exercise individual validators with in-memory test doubles, never signed reports."""

    def setUp(self):
        self.frozen = contract.read_manifest()["core"]
        _, self.core = contract.load_case(contract.CORE)
        self.identity = {"source_sha256": "1" * 64, "runner_sha256": "2" * 64}
        self.site = {
            "schema": "qa.browser-site.v2", "mode": "native", "origin": "http://127.0.0.1:14567",
            "nonce": "a" * 32, "proxies": {"app": {}, "custom": {}, "system": {}},
            "serverLog": f"report/{contract.CORE}/{evidence.ORIGIN_LOG}",
            "systemUrlLog": f"report/{contract.CORE}/{evidence.RECEIVER_LOG}",
        }
        self.log = ([evidence.PUBLIC] * 6 + [self.site["origin"] + "/b"] * 2
                    + [evidence.PUBLIC + "from-local"])

    @staticmethod
    def lines(items):
        return "".join(item + "\r\n" for item in items).encode()

    def test_only_ordered_complete_handoffs_and_empty_origin_are_accepted(self):
        expected = self.lines(self.log)
        evidence.validate_site(self.site, "native", b"", expected)
        for data in (b"", self.lines(self.log[:-1]), self.lines(self.log[::-1]),
                     self.lines(self.log + [self.log[-1]]), expected + b"other\n", expected + b"\n",
                     expected.replace(b"example.test/", b"example.test", 1)):
            with self.assertRaises(ValueError):
                evidence.validate_site(self.site, "native", b"", data)
        self.site["mode"] = "browser"
        evidence.validate_site(self.site, "browser", b"", b"")
        with self.assertRaises(ValueError):
            evidence.validate_site(self.site, "browser", b"", expected)
        for mode in ("native", "browser"):
            self.site["mode"] = mode
            for record in (b"{}\n", b"\n", b'{"event":"request"}\n'):
                with self.assertRaises(ValueError):
                    evidence.validate_site(self.site, mode, record, expected if mode == "native" else b"")

    def test_wrong_ownership_or_non_local_listener_is_rejected(self):
        for overrides in ({"origin": "http://127.0.0.1:70000"}, {"origin": "https://example.test/"},
                          {"serverLog": "other/browser-site.jsonl"}, {"systemUrlLog": "other.log"},
                          {"nonce": ""}, {"mode": "browser"}, {"proxies": {}}):
            with self.subTest(changed=overrides), self.assertRaises(ValueError):
                evidence.validate_site(self.site | overrides, "native", b"", self.lines(self.log))

    def test_missing_empty_or_modified_artifact_are_distinct(self):
        name = evidence.ORIGIN_LOG
        index = {PureWindowsPath(name): {"bytes": 0, "sha256": "sha256:" + hashlib.sha256(b"").hexdigest()}}
        with TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            with self.assertRaises(FileNotFoundError):
                evidence.artifact(root, index, name)
            (root / name).write_bytes(b"")
            self.assertEqual(evidence.artifact(root, index, name), b"")
            with self.assertRaises(ValueError):
                evidence.artifact(root, {}, name)
            (root / name).write_bytes(b"1")
            with self.assertRaises(ValueError):
                evidence.artifact(root, index, name)
            with self.assertRaises(ValueError):
                evidence.artifact(root, index, name, limit=0)

    def test_unverified_receipts_and_ambiguous_artifact_indexes_are_rejected(self):
        with self.assertRaises(ValueError):
            evidence.file_index({})
        with patch.object(evidence, "verify_runner_receipt", return_value={"valid": True}):
            for paths in (("../outside",), ("C:/unexpected",), ("A/file", "a\\file")):
                with self.assertRaises(ValueError):
                    evidence.file_index({"artifacts": [{"path": name} for name in paths]})

    def documents(self):
        snapshots = []
        for item in self.core["steps"]:
            verb, args = next(iter(item.items()))
            if verb in ("record_browser_tabs", "assert_browser_tabs"):
                snapshots.append({
                    "label": args["label"], "verb": verb, "passed": True, "mode": "browser", "args": args,
                    "surface": {"detached": False, "windowId": ""},
                    "tabs": [{"kind": "local", "phase": "ready", "title": "browser-link.html",
                              "active": True, "id": "one-original-id"}],
                })
        files = {"schema": "qa.file-open-fixture.v1", "mode": "browser", "root": "/fixture",
                 "files": {name: "a" * 64 for name in ("table.md", "browser-link.md", "browser-link.html")}}
        samples = [{"mode": "browser", "path": "/fixture/browser-link.html", "passed": True,
                    "samples": [{"size": 42, "exists": True, "sha256": "a" * 64}]} for _ in range(2)]
        return snapshots, files, samples

    def test_owner_and_file_are_checked_independently_of_the_last_step(self):
        evidence.verify_document(self.core, "browser", *self.documents())
        for mutation in (
            lambda tabs, files, samples: tabs.pop(2),
            lambda tabs, files, samples: tabs[2]["tabs"][0].update(id="other"),
            lambda tabs, files, samples: tabs[3]["surface"].update(detached=True),
            lambda tabs, files, samples: tabs[1]["tabs"].append(tabs[1]["tabs"][0]),
            lambda tabs, files, samples: tabs[4]["tabs"][0].update(kind="web"),
            lambda tabs, files, samples: tabs[4].update(passed=False),
            lambda tabs, files, samples: files["files"].update({"browser-link.html": "1" * 64}),
            lambda tabs, files, samples: samples[1].update(path="/another/browser-link.html"),
            lambda tabs, files, samples: samples[0]["samples"][0].update(exists=False),
            lambda tabs, files, samples: samples.pop(),
        ):
            docs = self.documents()
            mutation(*docs)
            with self.assertRaises(ValueError):
                evidence.verify_document(self.core, "browser", *docs)

    def result(self, mode):
        timings = [{"index": i, "verb": next(iter(step)), "status": "passed", "duration_sec": 0.01}
                   for i, step in enumerate(self.core["steps"], 1)]
        result = {"id": contract.CORE, "status": "passed", "step_timings": timings,
                  "step_count": len(timings), "case_sha256": self.frozen["sha256"]}
        result["verification"] = execution_contract(self.core["verification"], result, dry_run=False)
        summary = {
            "mode": mode, "platform": "Windows", "identity_stable": True, "dry_run": False,
            "identity": dict(self.identity), "exit_code": 0, "started_at": "start", "finished_at": "end",
            "native_identity": {"identifier": "com.taomni.app.qa", "source_sha256": "1" * 64,
                                "binary_sha256": "a" * 64, "profile": "release"},
            "selection": {"selected": [contract.CORE]}, "cases": [result],
        }
        metadata = {"purpose": mode + "-runner", "exitCode": 0, "startedAt": "start", "finishedAt": "end"}
        return summary, metadata, result

    def test_every_step_and_identity_must_match(self):
        for mode in ("browser", "native"):
            summary, metadata, _ = self.result(mode)
            self.assertEqual(evidence.verify_result(summary, metadata, self.frozen, self.core, self.identity), mode)
        for mutation in (
            lambda s, m, r: s.update(platform="Linux"),
            lambda s, m, r: s.update(dry_run=True),
            lambda s, m, r: s.update(identity_stable=False),
            lambda s, m, r: s["identity"].update(runner_sha256="0" * 64),
            lambda s, m, r: s["selection"].update(selected=[]),
            lambda s, m, r: s["native_identity"].update(identifier="com.taomni.app"),
            lambda s, m, r: s["native_identity"].update(profile="debug"),
            lambda s, m, r: s["native_identity"].update(source_sha256="0" * 64),
            lambda s, m, r: m.update(purpose="browser-runner"),
            lambda s, m, r: m.update(startedAt="wrong"),
            lambda s, m, r: r.update(status="skipped"),
            lambda s, m, r: r.update(case_sha256="0" * 64),
            lambda s, m, r: r["verification"]["requirements"][1].update(status="unrun"),
            lambda s, m, r: r["step_timings"][9].update(verb="wait"),
            lambda s, m, r: r["step_timings"][32].update(status="failed"),
            lambda s, m, r: r["step_timings"].pop(2),
        ):
            summary, metadata, case = self.result("native")
            mutation(summary, metadata, case)
            with self.assertRaises(ValueError):
                evidence.verify_result(summary, metadata, self.frozen, self.core, self.identity)


if __name__ == "__main__":
    unittest.main()
