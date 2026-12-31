"""Offline regression controls for the Linux Core selection reader."""
from __future__ import annotations

from copy import deepcopy
from pathlib import Path
import tempfile
import unittest

from review_runs import CASES, catalog, coverage, identifiers, input_digest, selection

KEY = "TC-BV2-005"
OTHER = "TC-BV2-APP-PROXY-003"
SHA = "2" * 64
HEAD = "f" * 40
IDENTITY = dict(source_sha256="a" * 64, runner_sha256="b" * 64)


def sample():
    pairs = {"browser": {KEY: SHA}, "native": {KEY: SHA, OTHER: SHA}}
    groups = [dict(id="linux-" + mode, selected_ids=list(data)) for mode, data in pairs.items()]
    shards = []
    for mode, data in pairs.items():
        for i, (key, value) in enumerate(data.items()):
            shards.append(dict(platform="Linux", platform_key="linux", group_id="linux-" + mode,
                               mode=mode, shard_count=len(data), shard_index=i, selected_ids=[key],
                               case_digests={key: value}, build_id="qa" if mode == "native" else ""))
    return dict(schema="qa-ui-auto.ci-selection.v1", head=HEAD, identity=IDENTITY, scope="selected",
                native_release=True, gaps=[], unreviewed=[], groups=groups, reasons={KEY: [], OTHER: []},
                builds=[dict(id="qa", platform="Linux", profile="release")], entries=shards)


def run(label, mode, status, key=KEY, sha=SHA):
    return dict(run=label, mode=mode, cases=[dict(id=key, caseSha256=sha, status=status)])


class Selected(unittest.TestCase):
    def setUp(self):
        self.plan = sample()
        self.pairs = selection(self.plan, HEAD, IDENTITY)

    def test_matching_groups(self):
        self.assertEqual(self.pairs, {"browser": {KEY: SHA}, "native": {KEY: SHA, OTHER: SHA}})
        for values in ([], [KEY, KEY], ["../unsafe"], [None], [KEY + "/"], KEY):
            with self.subTest(values=values), self.assertRaises(ValueError):
                identifiers(values)

    def test_reject_another_revision_incomplete_selection_and_debug(self):
        for changes in (dict(head="c" * 40), dict(identity=dict(IDENTITY, runner_sha256=SHA)),
                        dict(scope="affected"), dict(native_release=False), dict(gaps=[KEY]),
                        dict(unreviewed=[KEY]), dict(reasons={KEY: []}), dict(groups=self.plan["groups"][:1]),
                        dict(builds=[dict(id="qa", platform="Linux", profile="debug")])):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                selection(dict(self.plan, **changes), HEAD, IDENTITY)

    def test_reject_a_misplaced_case_and_a_missing_or_duplicate_shard(self):
        for changes in (dict(platform="Windows"), dict(platform_key="other"), dict(mode="other"),
                        dict(group_id="linux-browser"), dict(selected_ids=[KEY]), dict(case_digests={}),
                        dict(shard_count=3), dict(shard_index=True), dict(shard_index=0),
                        dict(shard_index=4), dict(build_id="other"),
                        dict(selected_ids=[KEY], case_digests={KEY: SHA})):
            plan = deepcopy(self.plan)
            plan["entries"][-1].update(changes)
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                selection(plan, HEAD, IDENTITY)
        with self.assertRaises(ValueError):
            selection(dict(self.plan, entries=self.plan["entries"][:-1]), HEAD, IDENTITY)

    def test_yaml_platform_and_exact_digest_in_both_modes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / CASES).mkdir(parents=True)
            case = root / CASES / (KEY + "-owner.testcase.yaml")
            case.write_text(f"id: {KEY}\nmodes: [browser, native]\n")
            other = root / CASES / (OTHER + "-settings.testcase.yaml")
            other.write_text(f"id: {OTHER}\nmodes: [native]\nnative_platforms: [Linux]\n")
            cases = {"browser": {KEY: input_digest(case)},
                     "native": {KEY: input_digest(case), OTHER: input_digest(other)}}
            self.assertEqual(set(catalog(root, cases)), {KEY, OTHER})
            broken = deepcopy(cases)
            broken["native"][KEY] = SHA
            with self.assertRaisesRegex(ValueError, "digest"):
                catalog(root, broken)
            copy = case.with_name(KEY + "-duplicate.testcase.yaml")
            copy.write_bytes(case.read_bytes())
            with self.assertRaisesRegex(ValueError, "ambiguous"):
                catalog(root, cases)
            copy.unlink()
            other.write_text(f"id: {OTHER}\nmodes: [native]\nnative_platforms: [Windows]\n")
            with self.assertRaisesRegex(ValueError, "modes"):
                catalog(root, cases)
            other.unlink()
            with self.assertRaisesRegex(ValueError, "missing"):
                catalog(root, cases)

    def test_keep_both_results_and_separate_platform_modes(self):
        rows = [run("a", "browser", "passed"), run("b", "native", "failed"),
                run("c", "native", "passed"), run("d", "browser", "passed")]
        result = coverage(self.pairs, rows)
        self.assertEqual(coverage(self.pairs, list(reversed(rows))), result)
        self.assertEqual(result["browser"]["passed"], [KEY])
        self.assertEqual(result["browser"]["attempts"], {"passed": 2})
        self.assertEqual(result["native"]["passed"], [])
        self.assertEqual(result["native"]["mixed"], [KEY])
        self.assertEqual(result["native"]["unobserved"], [OTHER])
        self.assertEqual(result["native"]["attempts"], {"passed": 1, "failed": 1})

    def test_skip_is_an_attempt_without_a_pass(self):
        result = coverage(self.pairs, [run("a", "native", "skipped"), run("b", "native", "failed", OTHER)])
        self.assertEqual(result["browser"]["unobserved"], [KEY])
        self.assertEqual(result["native"]["skipped"], [KEY])
        self.assertEqual(result["native"]["failed"], [OTHER])

    def test_foreign_or_repeated_execution(self):
        valid = run("a", "browser", "passed")
        for other in (valid, run("b", "browser", "passed", OTHER),
                      run("c", "native", "passed", sha="3" * 64)):
            with self.subTest(other=other), self.assertRaises(ValueError):
                coverage(self.pairs, [valid, other])


if __name__ == "__main__":
    unittest.main()
