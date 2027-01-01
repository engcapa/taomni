"""Synthetic records exercise the offline review tool; these are not QA runs."""
from hashlib import sha256
from pathlib import Path
import tempfile
import unittest
from qa_ui_auto.security_matrix import ROOT, PLATFORMS, SCENARIOS, compare, index, parse_json


A, B = "a" * 40, "b" * 40


def sample(rev=A, platform="linux", scenario="first-entry", trial=1, **overrides):
    run = f"{rev[0]}-{platform}-{scenario}-{trial}"
    record = dict(sha=rev, platform=platform, arch="x64", osBuild="QA-1", engineBuild="2.1",
                  machineClass="QA-8core", buildMode="qa-debug", probeVersion="2.4",
                  fixtureSha256="1" * 64, workloadSha256="2" * 64, scenario=scenario,
                  trial=trial, runId=run, finishedAt="2026-12-19T10:11:12Z",
                  rawSha256=sha256(run.encode()).hexdigest(), outcome="ok",
                  elapsedMs=14, rssStartBytes=700, rssPeakBytes=1200, rssEndBytes=800,
                  remainingContexts=0 if scenario == "private-final-close" else None)
    return {**record, **overrides}


def result(*samples):
    return compare(A, B, [({"schema": 1, "samples": list(samples)}, "f"*64)])


class ReviewTest(unittest.TestCase):
    def test_mapping_indexes_real_cases_for_all_issues_and_acs(self):
        matrix = index(ROOT)
        self.assertEqual((len(matrix["checks"]), len(matrix["issues"])), (15, 49))
        self.assertIn("TC-MOBILE-021", matrix["issues"]["01"]["cases"])
        self.assertEqual(matrix["issues"]["49"]["acceptance"], "not-inferred")

    def test_empty_is_missing_not_zero_or_pass(self):
        r = result()
        self.assertEqual(len(r["cells"]), 3)
        self.assertTrue(all(not cell for v in r["cells"].values() for cell in v.values()))
        self.assertEqual((r["sampleCoverage"], r["releaseAcceptance"]), ("incomplete", "not-assessed"))

    def test_matching_all_cells_does_not_certify_release(self):
        cases = [sample(v, p, s) for v in (A, B) for p in PLATFORMS for s in SCENARIOS]
        r = result(*cases)
        self.assertEqual(r["sampleCoverage"], "paired-all-cells")
        self.assertEqual(r["releaseAcceptance"], "not-assessed")
        cell = r["cells"]["linux"]["private-final-close"][0]
        self.assertEqual(cell["metrics"]["remainingContexts"]["candidate"]["median"], 0)
        self.assertEqual(len(cell["samples"]), 2)

    def test_exact_conditions_and_trial_are_required(self):
        for field, value in (("arch", "arm64"), ("engineBuild", "2.2"), ("buildMode", "release"),
                             ("workloadSha256", "3"*64), ("fixtureSha256", "4"*64),
                             ("probeVersion","2.5"), ("machineClass","other"), ("trial", 2)):
            with self.subTest(field=field):
                cells = result(sample(), sample(B, **{field:value}))["cells"]["linux"]["first-entry"]
                self.assertFalse(any(c["metrics"] for c in cells))
                self.assertEqual(sum(len(c["unpaired"]) for c in cells), 2)

    def test_nullable_does_not_hide_failure(self):
        r = result(sample(), sample(B, outcome="failed", elapsedMs=None, rssPeakBytes=None))
        cell = r["cells"]["linux"]["first-entry"][0]
        self.assertEqual(cell["failures"], [[1, "candidate"]])
        self.assertEqual(cell["metrics"], {})
        self.assertEqual(cell["samples"][1]["elapsedMs"], None)

    def test_paired_deltas_use_raw_matched_trials_not_aggregate_subtraction(self):
        r = result(*(sample(rev, trial=i, elapsedMs=x) for rev,xs in
                     ((A,[12,30,10]),(B,[9,34,14])) for i,x in enumerate(xs,1)))
        d = r["cells"]["linux"]["first-entry"][0]["metrics"]["elapsedMs"]["pairedDelta"]
        self.assertEqual((d["n"],d["median"],d["p95"]), (3,4,4))

    def test_reused_samples_or_foreign_git_revisions_rejected(self):
        s = sample()
        for b in (s, sample(B, runId=s["runId"]), sample(B, rawSha256=s["rawSha256"]), sample("c"*40)):
            with self.assertRaises(ValueError): result(s, b)
        with self.assertRaises(ValueError): compare(A, A, [])
        with self.assertRaises(ValueError): compare(A[:12], B, [])

    def test_unknown_fields_sensitive_labels_invalid_measurements_and_stale_contexts_rejected(self):
        for change in ({"extra":"forbidden"}, {"runId":"https://invalid.example"}, {"probeVersion":"../file"},
                       {"finishedAt":"2026-12-19T10:11:12"}, {"rssPeakBytes":12}, {"elapsedMs":False},
                       {"rssEndBytes":None}, {"scenario":"private-final-close", "remainingContexts":1}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                result(sample(**change))

    def test_duplicate_json_keys_and_symlinks_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp)/"test.json"
            p.write_text('{"schema":1,"schema":1,"samples":[]}')
            with self.assertRaises(ValueError): parse_json(p)
            p.write_text('{"schema":1,"samples":[]}')
            link = p.with_name("other.json")
            link.symlink_to(p)
            with self.assertRaises(ValueError): parse_json(link)
            doc, digest = parse_json(p)
            self.assertEqual((doc["samples"], len(digest)), ([],64))


if __name__ == "__main__":
    unittest.main()
