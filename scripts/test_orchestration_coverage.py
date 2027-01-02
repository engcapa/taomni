"""Regression checks for the Agent source inventory. Does not start the application."""

import contextlib
import importlib.util
import io
import json
import sys
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("coverage_check", HERE / "check-orchestration-coverage.py")
COVERAGE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(COVERAGE)


class ActionContract(unittest.TestCase):
    def actions(self, forward, reverse, constants='', prefix=''):
        repo = {
            '/engine.rs': f"""
                {prefix}
                pub(super) fn from_action(action: &str) -> Option<Self> {{
                    match action {{
                        super::READ => Some(Self::Read),
                        {forward}
                        _ => None,
                    }}
                }}
                pub(super) fn action(self) -> &'static str {{
                    match self {{
                        Self::Read => super::READ,
                        {reverse}
                    }}
                }}
                pub(super) fn destination(self) -> &'static str {{
                    "local"
                }}
            """,
            '/mod.rs': 'const READ: &str = "files.read";\n' + constants,
            '/workspace/mod.rs': 'const LSP: &str = "lsp.symbols";',
        }
        return COVERAGE.scope_actions(lambda p: repo[p.removeprefix(COVERAGE.WORKER)])

    def test_actions_have_one_forward_and_one_reverse_mapping(self):
        self.assertEqual(self.actions(
            'super::workspace::LSP => Some(Self::Symbols),',
            'Self::Symbols => super::workspace::LSP,',
        ), ['files.read', 'lsp.symbols'])

    def test_reverse_only_or_duplicated_arms_are_not_skipped(self):
        for arm in ['Self::Retired => super::OLD,', 'Self::Read => super::READ,',
                    'Self::Undeclared => "hidden.read",']:
            with self.subTest(arm=arm), self.assertRaises(ValueError):
                self.actions('', arm)

    def test_other_functions_do_not_generate_scope_entries(self):
        self.assertEqual(self.actions('', '', prefix='Self::Other => super::READ,'), ['files.read'])

    def test_corrupt_constant_or_duplicate_action_is_not_accepted(self):
        for constant in ['const READ: &str = "new";', 'const ALIAS: &str = "files.read";']:
            with self.subTest(constant=constant), self.assertRaises(ValueError):
                self.actions('super::ALIAS => Some(Self::Alias),',
                             'Self::Alias => super::ALIAS,', constant)


class ModeContract(unittest.TestCase):
    def test_count_only_declared_modes(self):
        self.assertEqual(COVERAGE.case_header(
            'id: TC-AGENT-002\nmodes:\n- browser # no native receipt\nsteps:\n- native\n'
        ), ('TC-AGENT-002', 'B'))
        self.assertEqual(COVERAGE.case_header(
            'id: TC-AGENT-002\nmodes: [native, browser]\nsteps: []\n'
        ), ('TC-AGENT-002', 'BN'))

    def test_unknown_empty_or_repeated_modes_fail(self):
        for modes in ['[native, native]', '[browser, desktop]', '[]', '[browser-lite]']:
            with self.subTest(modes=modes), self.assertRaises(ValueError):
                COVERAGE.case_header(f'id: TC-AGENT-002\nmodes: {modes}\nsteps: []\n')


class SelectionContract(unittest.TestCase):
    def selection(self, overlay=None, option="--case-ids"):
        original = Path.read_text
        out, err = io.StringIO(), io.StringIO()

        def read(path, *args, **kwargs):
            text = original(path, *args, **kwargs)
            if overlay and path.name.startswith(overlay[0]):
                self.assertIn(overlay[1], text)
                return text.replace(overlay[1], overlay[2], 1)
            return text

        with patch.object(Path, "read_text", read), patch.object(sys, "argv", ["audit", option]), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            return COVERAGE.main(), out.getvalue(), err.getvalue()

    def test_cases_are_ready_for_the_selected_planner(self):
        status, csv, _ = self.selection()
        self.assertEqual(status, 0)
        self.assertEqual(csv.count("\n"), 1)
        items = csv.rstrip("\n").split(",")
        self.assertEqual(items, sorted(set(items)))
        actual = {key for key in items if key.startswith("TC-AGENT-")}
        self.assertTrue({f"TC-AGENT-{i:03}" for i in range(1, 355)} <= actual)
        self.assertEqual(actual, {COVERAGE.case_header(path.read_text(encoding="utf-8"))[0]
                                  for path in (HERE.parent / COVERAGE.QA / "cases").glob("TC-AGENT-*.testcase.yaml")})
        extra = set(items) - actual
        self.assertEqual(len(extra), 22)
        self.assertTrue({"TC-MOBILE-024", "TC-MOBILE-003", "TC-TAO-HOME-027",
                         "TC-AI-869-04-pending-owner-reattach-native", "TC-UIC-031-backup-restore-cancel"} <= extra)
        self.assertFalse(any(key.startswith(("TC-RDPS-PERF-", "TC-ORCH-")) for key in items))

    def test_review_index_retains_leaf_ids_queues_and_independent_preset_evidence(self):
        status, payload, _ = self.selection(option="--review-index")
        self.assertEqual(status, 0)
        rows = json.loads(payload)
        items = {r["id"]: r for r in rows}
        self.assertEqual(len(rows), len(items))
        self.assertEqual(len(rows), 123)
        self.assertEqual({k for k, r in items.items() if r["queue"] == "P3"},
                         {"TASK-24a", "TASK-24b", "TASK-24c", "AC-16"})
        self.assertEqual({k for k, r in items.items() if r["queue"] is None},
                         {f"P{i:02}" for i in range(1, 43)})
        self.assertEqual(items["P02"]["preset"]["key"], "codex")
        for key, row in items.items():
            if key.startswith("P"):
                self.assertNotIn("pending", row)
                self.assertTrue(row["independentCheck"])
            else:
                self.assertTrue(row["pending"])
                self.assertLessEqual(set(row["pending"]), {"development", "hosted", "external"})
                self.assertTrue(all(item.strip() for items in row["pending"].values() for item in items))
        self.assertIn("pty:custom-pty", items["P42"]["independentCheck"])
        self.assertEqual(set(items["TASK-11"]["pending"]), {"development", "hosted", "external"})
        # A hosted exercise cannot address a missing product path.
        for key, term in {
            "TASK-11": "原始凭据",
            "TASK-14a": "签发",
            "TASK-21a": "替换",
            "TASK-21c": "多轮",
            "AC-03": "隔离",
            "AC-17": "缺件",
            "AC-18": "合入",
        }.items():
            pending = items[key]["pending"]
            self.assertTrue(any(term in item for item in pending["development"]), key)
            self.assertTrue({"hosted", "external"} & set(pending), key)
        self.assertEqual(set(items["TASK-22d"]["pending"]), {"development", "external"})
        self.assertEqual(set(items["AC-16"]["pending"]), {"external"})
        self.assertEqual(set(items["D17"]["pending"]), {"development", "hosted", "external"})
        self.assertEqual(len(items["D19"]["pending"]["external"]), 3)
        self.assertIn("ssh.exec", items["D02"]["pending"]["development"][0])
        self.assertEqual(items["P42"]["preset"]["transport"], "pty")
        self.assertEqual(items["P42"]["preset"]["boundary"], "not_dispatchable")
        self.assertEqual(items["P02"]["review"]["cases"]["TC-AGENT-338"], "B")
        self.assertEqual(items["P02"]["evidence"]["cases"]["TC-AGENT-141"], "B")
        self.assertNotIn("TC-AGENT-338", items["P02"]["evidence"]["cases"])
        self.assertEqual(items["AC-16"]["evidence"]["cases"]["TC-AGENT-032"], "BN")
        self.assertEqual(items["TASK-01"]["review"]["cases"]["TC-AGENT-013"], "N")
        for source, file in [("review", "review-1531-1575.md"), ("evidence", "runtime-evidence-audit.md")]:
            lines = (HERE.parent / COVERAGE.DOC / file).read_text(encoding="utf-8").splitlines()
            for key, item in items.items():
                number = str(int(key[1:])) if source == "review" and key.startswith("P") else key
                self.assertEqual(lines[item[source]["line"] - 1].split()[1], number)
                if source == "review":
                    self.assertTrue(item[source]["cases"])

    def test_unclassified_work_does_not_become_an_empty_result(self):
        for source in ["", "no evidence", "D ", "D task。X ", "H host，D 。X device"]:
            with self.subTest(source=source), self.assertRaises(ValueError):
                COVERAGE.pending_work(source)
        self.assertEqual(COVERAGE.pending_work("X SSH 无连接。D 任务。H`O/example.rs#case`"),
                         {"external": ["SSH 无连接"], "development": ["任务"],
                          "hosted": ["`O/example.rs#case`"]})

    def test_domain_action_swaps_fail_even_when_all_55_actions_are_present(self):
        draft = (HERE.parent / COVERAGE.DOC / "runtime-evidence-audit.md").read_text(encoding="utf-8")
        first, second = "w`ssh.verify_tree`", "w`sftp.verify_file`"
        moved = draft.replace(first, "PENDING_SWAP").replace(second, first).replace("PENDING_SWAP", second)
        status, payload, errors = self.selection(("runtime-evidence-audit", draft, moved), "--review-index")
        self.assertEqual(status, 1)
        self.assertEqual(payload, "")
        self.assertIn("D02", errors)
        self.assertIn("sftp.verify_file", errors)

    def test_domain_index_links_each_database_action_to_one_policy_and_its_own_cases(self):
        status, payload, errors = self.selection(option="--review-index")
        self.assertEqual(status, 0, errors)
        records = json.loads(payload)
        domains = {r["id"]: r for r in records if r["id"].startswith("D")}
        self.assertEqual(len(domains), 19)
        self.assertFalse(any("workerActions" in r for r in records if r["id"] not in domains))
        actions = [a for domain in domains.values() for a in domain["workerActions"]]
        self.assertEqual(len(actions), 55)
        self.assertEqual(len(set(actions)), len(actions))
        self.assertEqual(domains["D06"]["workerActions"], [])
        self.assertEqual(set(domains["D02"]["workerActions"]), {"ssh.verify_tree", "terminal.run"})
        policies = {}
        lines = (HERE.parent / COVERAGE.DOC / "runtime-evidence-audit.md").read_text(encoding="utf-8").splitlines()
        for key in ["D07", "D08"]:
            current = domains[key]["databasePolicies"]
            self.assertCountEqual([a for p in current.values() for a in p["workerActions"]], domains[key]["workerActions"])
            self.assertFalse(policies.keys() & current.keys())
            for engine, record in current.items():
                self.assertTrue(lines[record["line"] - 1].startswith("| DB-" + engine + " | "))
                self.assertTrue(record["cases"])
            policies.update(current)
        self.assertEqual(len(policies), 11)
        self.assertEqual(policies["sqlite"]["workerActions"], [])
        self.assertIn("db.mariadb.describe", policies["mysql"]["workerActions"])
        self.assertCountEqual(policies["presto_trino"]["workerActions"], ["db.presto.describe", "db.trino.describe"])
        self.assertCountEqual(domains["D08"]["databasePolicies"], ["redis", "hbase"])

    def test_pending_summary_counts_each_row_once_per_category(self):
        rows = [
            "| TASK-01 | source | evidence | D one。D two。H hosted。X external |",
            "| AC-01 | tasks | evidence | X one。X two。X three |",
            "| D01 | domain | evidence | D one。H`src` |",
        ]
        self.assertEqual(COVERAGE.pending_summary(rows),
                         "前 3 条中有 2 条明确列出开发工作，2 条涉及受控环境，2 条涉及外部条件。")

    def test_stale_summary_cannot_publish_an_inconsistent_review_index(self):
        status, payload, errors = self.selection(
            ("runtime-evidence-audit", "前 81 条中有 ", "前 81 条中有 999"), "--review-index")
        self.assertEqual(status, 1)
        self.assertEqual(payload, "")
        self.assertIn("待办统计", errors)

    def test_broken_catalog_never_prints_a_partial_review_index(self):
        for change in [
            ("policy.yaml", "- TC-AGENT-338", "- TC-AGENT-338x"),
            ("runtime-evidence-audit.md", "TC-AGENT-266(B)", "TC-AGENT-266(N)"),
            ("review-1531-1575.md", "| P3 |", "| 6 |"),
            ("review-1531-1575.md", "| 42 | custom-pty", "| 41 | custom-pty"),
            ("runtime-evidence-audit.md", "| X 三套独立环境", "| 三套独立环境"),
            ("runtime-evidence-audit.md", "| X 三套独立环境", "| D misaligned | X 三套独立环境"),
            ("runtime-evidence-audit.md", "Taomni Built-in，本地检查，不计作真实外部提供方 TC-AGENT-023(N)", ""),
        ]:
            with self.subTest(change=change):
                status, payload, err = self.selection(change, "--review-index")
                self.assertEqual(status, 1)
                self.assertEqual(payload, "")
                self.assertTrue(err)

    def test_incomplete_or_mismatched_inputs_never_emit_partial_lists(self):
        for change in [
            ("TC-MOBILE-024-", "modes: [browser]", "modes: [native]"),
            ("TC-UIC-031-", "id: TC-UIC-031-backup-restore-cancel", "id: TC-UIC-031"),
            ("TC-VOICE-004-", "id: TC-VOICE-004", "id: TC-VOICE-003"),
            ("policy.yaml", "- TC-TAO-HOME-027", "- TC-TAO-HOME-027x"),
            ("policy.yaml", "- TC-AGENT-354", "- TC-AGENT-355"),
            ("dependencies.yaml", "TC-MFA-103:", "TC-MFA-103x:"),
            ("dependencies.yaml", "TC-AGENT-354:", "TC-AGENT-355:"),
            ("runtime-evidence-audit.md", "TC-AGENT-266(B)", "TC-AGENT-266(N)"),
        ]:
            with self.subTest(change=change):
                status, csv, err = self.selection(change)
                self.assertEqual(status, 1)
                self.assertEqual(csv, "")
                self.assertTrue(err)


class InventoryContract(unittest.TestCase):
    def review(self, before='', after='', overlay=None):
        doc = (HERE.parent / COVERAGE.DOC / 'runtime-evidence-audit.md').read_text(encoding="utf-8")
        if before:
            self.assertIn(before, doc)
            doc = doc.replace(before, after, 1)
        report = io.StringIO()
        source = Mock()
        source.read_text.return_value = doc
        original = Path.read_text

        def read(path, *args, **kwargs):
            if overlay and path.name in overlay:
                return overlay[path.name]
            return original(path, *args, **kwargs)

        with patch.object(Path, 'read_text', read), contextlib.redirect_stderr(report), \
                contextlib.redirect_stdout(io.StringIO()):
            return COVERAGE.check(HERE.parent, source), report.getvalue()

    def test_repository_has_all_documented_sources(self):
        self.assertEqual(self.review(), (0, ''))

    def test_plan_mapping_keeps_both_first_plan_conditions_and_exact_modes(self):
        name = "acceptance-plan-map.md"
        content = (HERE.parent / COVERAGE.DOC / name).read_text(encoding="utf-8")
        delivery = (HERE.parent / COVERAGE.DOC / "delivery.md").read_text(encoding="utf-8")
        ledger = (HERE.parent / COVERAGE.DOC / "runtime-evidence-audit.md").read_text(encoding="utf-8")
        rows = COVERAGE.groups(ledger, r"^\| AC-\d")
        cases = dict(COVERAGE.CASE.findall(ledger))

        def reviewed(text, plan=delivery):
            errors = []
            mapped = COVERAGE.plan_crosswalk(text, plan, rows, cases, errors)
            return mapped, errors

        mapped, errors = reviewed(content)
        self.assertFalse(errors)
        self.assertEqual(len(mapped), 19)
        self.assertEqual([line.split()[5] for line in mapped if line.startswith("| TC-ORCH-001 ")],
                         ["AC-01", "AC-02"])
        for before, after in [
            (mapped[0], ""), (mapped[1], mapped[0]), (mapped[3], mapped[3] + "\n" + mapped[3]),
            ("TC-ORCH-001 | V-02", "TC-ORCH-002 | V-02"),
            ("AC-16 | U/N", "AC-16 | U/B/N"), ("TC-AGENT-006(B)", "TC-AGENT-006(N)"),
            ("TC-AGENT-006(B)", "TC-AGENT-013(N)"), ("TC-AGENT-006(B)", "TC-AGENT-006"),
            ("TC-AGENT-006(B)", "TC-AGENT-006(B)、TC-AGENT-006(B)"),
            ("无显示启动、重启恢复", ""),
        ]:
            with self.subTest(before=before, after=after):
                self.assertTrue(reviewed(content.replace(before, after, 1))[1])
        self.assertTrue(reviewed(content, delivery.replace("V-02 U/N", "V-01 U/N"))[1])

    def test_review_preserves_queues_leaf_scope_and_distinct_evidence(self):
        audit = 'final-p0-p2-audit.md'
        review = 'review-1531-1575.md'
        for name, before, after, expected in [
            (audit, '| 8 · 11/12', '| 7 · 11/12', '终审队列'),
            (audit, 'pty:cline` 待实测', 'pty:other` 待实测', '终端标识'),
            (review, '| 1 | 逐份复核', '| 9 | 逐份复核', '复核队列'),
            (review, '| TASK-24b ', '| TASK-24c ', '复核条目'),
            (review, '| P3 |', '| 7 |', '所属队列'),
            (review, '| D19 ', '| D18 ', '复核条目'),
            (review, '| AC-16 ', '| AC-15 ', '复核条目'),
            (review, '[013](', '[012](', '用例编号'),
            (review, '/writer_lease.rs)', '/missing_entry.rs)', '失效链接'),
            (review, '| 42 | custom-pty', '| 41 | custom-pty', '复核预设'),
            (review, '| Codex | json_rpc |', '| Other | json_rpc |', '复核预设'),
            (review, 'pty:cline`', 'pty:cline-fork`', '终端标识'),
        ]:
            with self.subTest(change=after):
                source = (HERE.parent / COVERAGE.DOC / name).read_text(encoding='utf-8')
                self.assertIn(before, source)
                status, report = self.review(overlay={name: source.replace(before, after, 1)})
                self.assertEqual(status, 1)
                self.assertIn(expected, report)

    def test_unrecognized_references_do_not_vanish_from_the_audit(self):
        for before, after, expected in [
            ('TC-AGENT-266(B)', 'TC-AGENT-266(Q)', '用例引用'),
            ('TC-AGENT-266(B)', 'TC-AGENT-266(N)', '模式'),
            ('O/handoff_review.rs#recheck', 'O/handoff_review.rs#missing_review', '定位失败'),
            ('| AC-12 | 18 ', '| AC-12 | 99 ', '叶子任务'),
            ('| P09 | cline | tier3', '| P09 | cline | tier1', '预设身份'),
            ('pty:cline`', 'pty:cline-fork`', '终端标识'),
            ('w`fs.list_selected`', 'w`fs.list_unrestricted`', '独立动作'),
        ]:
            with self.subTest(change=after):
                status, report = self.review(before, after)
                self.assertEqual(status, 1)
                self.assertIn(expected, report)


if __name__ == "__main__":
    unittest.main()
