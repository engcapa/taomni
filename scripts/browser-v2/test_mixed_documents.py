"""Unit tests for the mixed Browser ledger and offline tab projection."""
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import check_mixed_documents as audit
from mixed_document_trace import analyze, read_trace


class MappingTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.report, cls.cases = audit.check()
        cls.metadata = audit.manifest()["cases"]

    def test_every_step_and_original_checkpoint_has_a_unique_destination(self):
        self.assertEqual(self.report["totals"], {
            "original_steps": 591, "original_checkpoints": 254,
            "enhanced_steps": 700, "enhanced_checkpoints": 312,
            "core_steps": 313, "core_checkpoints": 148,
        })
        for report in self.report["retained"]:
            details = report["detail"]
            history, rows = details["history"], details["enhanced"]
            self.assertEqual([r["enhanced"] for r in rows], list(range(1, report["enhanced_steps"] + 1)))
            self.assertEqual([r["original"] for r in rows if r["original"]],
                             list(range(1, report["original_steps"] + 1)))
            self.assertEqual([r["enhanced"] for r in rows if r["change"] == "inserted"],
                             history["added_steps"])
            for req in history["requirements"]:
                after = {row["enhanced"]: check["expectation_sha256"] for row in rows
                         for check in row["checkpoints"] if check["id"] == req["id"]}
                for point in req["checkpoints"]:
                    i = point["current"]
                    self.assertEqual(rows[i - 1]["original"], point["original"])
                    self.assertEqual(after[i], point["current_expectation_sha256"])
                self.assertEqual(set(after), {p["current"] for p in req["checkpoints"]}
                                 | set(req["additional_checkpoints"]))
            for row in rows:
                if row["owner"] == "core":
                    self.assertTrue(row["core"])
                    if row["checkpoints"]:
                        self.assertTrue(all(item["checkpoints"] for item in row["core"]))
                if row["owner"] == "online":
                    self.assertFalse(row["core"])

    def test_online_owners_and_single_document_neighbor_remain_separate(self):
        for item, original_online in zip(self.report["retained"], (
            (15, 20, 57, 63, 71, 90, 102, 193),
            (18, 29, 64, 96, 103, 114, 153, 249, 274, 281, 289, 292),
            (10, 13, 16, 42, 53, 75, 76, 121, 124),
            (26, 36, 47, 49, 55, 58, 67),
        ), strict=True):
            rows = item["detail"]["enhanced"]
            self.assertTrue(all(rows[i - 1]["owner"] == "online" for i in original_online))
            if item["case"] == "TC-BROWSER-004":
                self.assertEqual(rows[75]["owner"], "neighbor")
                self.assertEqual(rows[123]["owner"], "mixed")
                self.assertEqual(rows[155]["owner"], "core")
        self.assertEqual(self.report["neighbor"], {"TC-BV2-OFFLINE-001": ["V-02-CANCEL", "V-02-REOPEN"]})

    def test_exact_core_step_identity_includes_keys_order_counts_and_file_digests(self):
        for name, steps in (
            ("TC-BROWSER-002", (148, 153, 158, 162, 165, 167, 169, 175, 176, 182, 185, 190)),
            ("TC-BROWSER-004", (135, 136, 144, 157, 162, 217, 219, 231, 238, 265, 295, 297, 299)),
            ("TC-BROWSER-011", (93, 98, 104, 105, 108, 112, 113, 115, 117, 125)),
            ("TC-BROWSER-017", (17, 20, 24, 60, 61, 65, 68, 69)),
        ):
            meta = self.metadata[name]
            source, target = self.cases[name], self.cases[meta["target"]]
            phases = audit.phases_for(meta)
            steps_map = audit.direct_steps(source, target, meta, phases)
            for index in steps:
                for mapping in steps_map[index]:
                    copy = deepcopy(target)
                    j = mapping["step"]
                    copy["steps"][j - 1] = {"wait": 0.1}
                    with self.subTest(name=name, old=index, new=j), self.assertRaises(ValueError):
                        audit.direct_steps(source, copy, meta, phases)

    def test_incomplete_mapping_and_orphaned_checkpoint_fail(self):
        name = "TC-BROWSER-002"
        source = self.cases[name]
        target = self.cases[audit.CLOSE]
        for rewrite in ("missing", "overlap", "online", "target", "out-of-bounds"):
            meta = deepcopy(self.metadata[name])
            if rewrite == "missing":
                meta["runs"].pop(-1)
            if rewrite == "overlap":
                meta["runs"].append(meta["runs"][-1])
            if rewrite == "online":
                meta["runs"].append([3, 3, 3])
            if rewrite == "target":
                meta["target"] = audit.RETURN
            if rewrite == "out-of-bounds":
                meta["runs"].append([190, 190, 188])
            with self.subTest(rewrite=rewrite), self.assertRaises(ValueError):
                audit.direct_steps(source, target, meta, audit.phases_for(meta))
        meta = self.metadata[name]
        copy = deepcopy(target)
        req = copy["verification"]["requirements"][-1]
        req["checkpoints"].pop()
        with self.assertRaisesRegex(ValueError, "no Core checkpoint"):
            audit.direct_steps(source, copy, meta, audit.phases_for(meta))

    def test_overlapping_or_missing_phase_is_never_accepted(self):
        for shift in (-1, 1):
            info = deepcopy(self.metadata["TC-BROWSER-017"])
            info["phases"][2]["range"][0] += shift
            with self.assertRaises(ValueError):
                audit.phases_for(info)

    def test_selected_cases_cannot_be_hidden_or_weakened(self):
        directory = audit.ROOT / "qa-ui-auto-tests/ci"
        policy = audit.decode((directory / "policy.yaml").read_bytes())
        dependencies = audit.decode((directory / "dependencies.yaml").read_bytes())
        for name in (*audit.LEGACY, *audit.TARGETS):
            for edit in ("requires_plugin", "unavailable", "cases", "opt_in", "dependencies", "duplicate"):
                p, deps = deepcopy(policy), deepcopy(dependencies)
                if edit == "dependencies":
                    deps[name] = ["extra"]
                elif edit == "cases":
                    p["cases"].remove(name)
                elif edit == "duplicate":
                    p["cases"].append(name)
                elif edit == "opt_in":
                    p[edit]["gate"] = {"cases": {name: {}}}
                else:
                    p[edit][name] = "gate"
                with self.subTest(name=name, edit=edit), self.assertRaises(ValueError):
                    audit.select(p, deps)
            altered = dict(self.metadata[name], sha256="0" * 64)
            with self.assertRaisesRegex(ValueError, "case path or contents"):
                audit.load(name, altered)

    def test_no_legacy_launch_or_extra_system_dialog_in_the_core_flows(self):
        for name in audit.TARGETS:
            case = self.cases[name]
            self.assertEqual(case["fixtures"], ["reset_db", "file_open_files"])
            for step in case["steps"]:
                verb, args = next(iter(step.items()))
                if verb in {"click", "dblclick", "right_click", "press", "fill", "switch_window"}:
                    for legacy in ("side-tab-browser", "browser-address", "browser-window", "browser-tab"):
                        self.assertNotIn(legacy, str(args))
                self.assertNotIn(verb, ("native_open_file", "save_download_path", "native_restart_app"))
        self.assertEqual(self.cases[audit.CLOSE]["modes"], ["browser", "native"])
        self.assertEqual(self.cases[audit.RETURN]["modes"], ["native"])


class TraceTests(unittest.TestCase):
    """Use in-memory tab models only. No run folder or signed receipt is constructed."""

    @classmethod
    def setUpClass(cls):
        cls.close = audit.load(audit.CLOSE)
        cls.transfer = audit.load(audit.RETURN)

    @staticmethod
    def tab(name, version, state="ready", *, dirty=False):
        title = ("report" if name.startswith("report") else name) + ".html"
        return {"id": name, "kind": "local", "phase": state, "title": title,
                "dataset": {"tabId": name, "testid": "html-document-tab", "kind": "local",
                            "phase": state, "dirty": str(dirty).lower(), "generation": str(version)}}

    @staticmethod
    def observation(case, i, tabs, *, active=0, window="", mode="native"):
        verb, args = next(iter(case["steps"][i - 1].items()))
        result = {
            "verb": verb, "mode": mode, "label": args.get("label"), "args": args, "passed": True,
            "surface": {"windowId": window, "detached": bool(window), "workspace": True,
                        "windowKind": "detached" if window else "main"},
            "tabs": deepcopy(tabs),
        }
        for j, tab in enumerate(result["tabs"]):
            tab["active"] = active == j
            tab["dataset"]["active"] = str(tab["active"]).lower()
        return result

    def close_trace(self):
        dirty = [self.tab("report-old", 1, dirty=True)]
        rows = [self.observation(self.close, i, dirty, mode="browser") for i in (21, 22, 38, 51)]
        for i in (106, 109, 132, 151):
            group = [self.tab("report", 2, dirty=i <= 109), self.tab("next", 3, dirty=True),
                     self.tab("batch", 4, dirty=True)]
            rows.append(self.observation(self.close, i, group, active=2, mode="browser"))
        rows.append(self.observation(self.close, 169, [self.tab("batch", 4, dirty=True)], mode="browser"))
        return rows

    def transfer_trace(self):
        rows = []
        first = self.tab("report-old", 1)
        first_pending = self.tab("report-old", 2, "pending")
        report = self.tab("report", 3)
        adjacent = self.tab("next", 4)
        returned = self.tab("report", 7, "pending")
        group = [self.tab("report", 8), self.tab("batch", 9)]

        def add(steps, docs, active=0, child=""):
            for i in steps:
                rows.append(self.observation(self.transfer, i, docs, active=active, window=child))

        add([16, 18], [first])
        add([22, 36], [first_pending], child="first")
        add([57, 58], [report])
        add([63, 64], [report, adjacent], 1)
        add([73], [self.tab("report", 5, "pending")], child="inactive")
        add([77, 78], [adjacent])
        add([89], [self.tab("report", 6)], child="inactive")
        add([97], [adjacent, returned], 1)
        add([102, 106, 107], [returned])
        add([126, 127], group, 1)
        add([161, 188], [self.tab("report", 8, dirty=True), self.tab("batch", 9, dirty=True)], 1)
        add([203, 216], [self.tab("report", 10, "pending"), self.tab("batch", 11, "pending")], 1, "pair")
        pending = self.tab("report", 12, "pending")
        ready = self.tab("batch", 14)
        add([221], [pending, self.tab("batch", 13, "pending")], 1)
        add([232], [pending, ready], 1)
        add([238], [pending, ready])
        add([241], [self.tab("report", 15), ready])
        return rows

    def test_close_preserves_the_saving_and_cancelling_owners(self):
        facts = analyze(self.close, self.close_trace())
        self.assertEqual((facts["snapshots"], facts["detached_windows"]), (9, 0))
        for change in (
            lambda rows: rows[2]["tabs"][0]["dataset"].update(dirty="false"),
            lambda rows: rows[-2]["tabs"][0]["dataset"].update(dirty="true"),
            lambda rows: rows[-2]["tabs"][1]["dataset"].update(dirty="false"),
            lambda rows: rows[-1]["tabs"][0].update(id="another"),
            lambda rows: rows[4]["tabs"].reverse(),
        ):
            rows = self.close_trace()
            change(rows)
            with self.assertRaises(ValueError):
                analyze(self.close, rows)

    def test_group_moves_rotate_grants_and_keep_pending_references_inert(self):
        facts = analyze(self.transfer, self.transfer_trace())
        self.assertEqual((facts["snapshots"], facts["detached_windows"], facts["grant_transitions"]),
                         (26, 3, 11))
        for change in (
            lambda rows: rows.pop(-2),
            lambda rows: rows[3].update(mode="browser"),
            lambda rows: rows[2]["tabs"][0]["dataset"].update(generation="1"),
            lambda rows: rows[3]["tabs"][0]["dataset"].update(generation="3"),
            lambda rows: rows[8]["tabs"][0]["dataset"].update(dirty="true"),
            lambda rows: rows[-3]["tabs"][0]["dataset"].update(dirty="true"),
            lambda rows: rows[-3]["tabs"][0].update(phase="ready"),
            lambda rows: rows[-4]["tabs"].reverse(),
            lambda rows: rows[-1]["tabs"][0]["dataset"].update(generation="12"),
            lambda rows: rows[-1].update(passed=False),
            lambda rows: rows[-5]["surface"].update(windowId=""),
        ):
            rows = self.transfer_trace()
            change(rows)
            with self.assertRaises(ValueError):
                analyze(self.transfer, rows)

    def test_missing_or_empty_observation_is_no_trace(self):
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            with self.assertRaises(FileNotFoundError):
                read_trace(folder)
            (folder / "browser-tab-snapshots.jsonl").write_bytes(b"")
            with self.assertRaises(ValueError):
                read_trace(folder)


if __name__ == "__main__":
    unittest.main()
