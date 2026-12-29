"""The single-host option changes scheduling, not the native selection or authority."""
import copy
import os
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import yaml

from qa_ui_auto import ci_macos_host as m

ROOT = Path(__file__).resolve().parents[4]
SHA = "a" * 40


def plan():
    row = dict(id="macos-native", build_id="native-build-macos-x64-release-signed-mail",
               platform_key="macos", mode="native", runner="macos-15-intel", arch="X64",
               capabilities=["display","release","secret-service","signed-mail"], cache_key="macos",
               linux_profile="", linux_wrapper="", workers=1, rdp_unit_contracts=False,
               selected_ids=["TC-BROWSER-001"], case_digests={"TC-BROWSER-001":"d"*64})
    build = {**copy.deepcopy(row),"id":row["build_id"],"profile":"release"}
    return {"scope":"selected","head":SHA,"entries":[row],"builds":[build]}


class MacSerialHostTests(unittest.TestCase):
    def test_hosted_auto_sharding_requires_the_same_pinned_dispatch_as_inline_execution(self):
        args = SimpleNamespace(scope="selected", event_name="workflow_dispatch",
                               exact_cases=True, case_ids="TC-001", tags="", features="",
                               base="", native_release=True)
        with patch.dict(os.environ, GITHUB_ACTIONS="true"):
            os.environ.pop("QA_SERIAL_REQUESTED", None)
            self.assertFalse(m.compact_request(args))
            os.environ["QA_SERIAL_REQUESTED"] = "false"
            self.assertFalse(m.compact_request(args))
            os.environ["QA_SERIAL_REQUESTED"] = "true"
            self.assertTrue(m.compact_request(args))
            args.base = "paired"
            self.assertFalse(m.compact_request(args))

    def test_arm64_exact_release_keeps_all_selected_ids_on_one_host_under_the_budget(self):
        from qa_ui_auto.ci_sharding import schedule
        from test_ci_sharding import cases, entry
        ids = [f"TC-{i:03}" for i in range(50)]
        fixtures = {ids[0]: ["rdp_audio_required", "mysql_required", "ssh_required"],
                    ids[-1]: ["java_test_bundle", "mail_server"]}
        data = cases(ids, fixtures)
        for runner in ("macos-15", "macos-26"):
            base = dict(entry(ids, platform="macos"), runner=runner, arch="ARM64",
                        case_digests={cid: "a"*64 for cid in ids},
                        capabilities=sorted(m.ARM64_CAPABILITIES))

            def make(seconds, *, compact=True, shards="auto", scope="selected"):
                rows, _, builds = schedule([base], data, {ids[1]: [ids[0]]},
                    scope=scope, compact_macos=compact, shards=shards,
                    costs={base["id"]: dict.fromkeys(ids, seconds)})
                return dict(entries=rows, builds=builds, scope=scope, head=SHA, macos_runner=runner)

            p = make(36)
            self.assertEqual(len(p["entries"]), 1)
            self.assertEqual(p["entries"][0]["selected_ids"], ids)
            self.assertEqual(p["entries"][0]["workers"], 1)
            row = m.serial_matrix(p, True, SHA)
            self.assertEqual(row["runner"], runner)
            self.assertEqual(row["build_id"], "native-build-macos-arm64-release")
            self.assertIsNone(m.serial_matrix(p, False, SHA))
            self.assertIsNone(m.serial_matrix(p, True, "e"*40))
            for other in (make(37), make(36, compact=False), make(36, shards="2"), make(36, scope="all")):
                self.assertGreater(len(other["entries"]), 1)
                self.assertIsNone(m.serial_matrix(other, True, SHA))
            for field, bad in [("runner", "macos-15-intel"), ("arch", "X64"),
                               ("capabilities", ["release", "signed-module"]),
                               ("estimated_seconds", 1801), ("case_digests", {})]:
                changed = copy.deepcopy(p)
                changed["entries"][0][field] = bad
                self.assertIsNone(m.serial_matrix(changed, True, SHA))

    def test_explicit_exact_single_shard_keeps_distinct_build_and_execution_ids(self):
        p = plan(); original = copy.deepcopy(p)
        row = m.serial_matrix(p, True, SHA)
        self.assertEqual(row["id"],"macos-native")
        self.assertEqual(row["build_id"],p["builds"][0]["id"])
        self.assertEqual(row["profile"],"release")
        self.assertEqual(row["capabilities"],p["entries"][0]["capabilities"])
        self.assertNotIn("case_digests",row)
        self.assertEqual(p,original)

    def test_second_shard_build_or_unknown_capability_never_coalesces(self):
        for key in ("entries","builds"):
            p = plan(); p[key].append(copy.deepcopy(p[key][0]))
            self.assertIsNone(m.serial_matrix(p, True, SHA))
        p = plan()
        for r in (p["entries"][0],p["builds"][0]):r["capabilities"].append("unreviewed-workload")
        self.assertIsNone(m.serial_matrix(p, True, SHA))

    def test_never_rebinds_a_different_sha_arch_digest_selection_or_runner(self):
        self.assertIsNone(m.serial_matrix(plan(), False, SHA))
        self.assertIsNone(m.serial_matrix(plan(), True, "b"*40))
        self.assertIsNone(m.serial_matrix(plan(), True, ""))
        for key,bad in (("arch","ARM64"),("selected_ids",["TC-BROWSER-999"]),
                        ("case_digests",{"TC-BROWSER-001":"x"}),("runner","self-hosted"),
                        ("build_id","different")):
            with self.subTest(key=key):
                p=plan();p["builds"][0][key]=bad
                self.assertIsNone(m.serial_matrix(p, True, SHA))
        p=plan();p["scope"]="all"
        self.assertIsNone(m.serial_matrix(p, True, SHA))

    def test_only_eligible_caller_uses_original_immutable_archive_and_real_case_step(self):
        root=yaml.safe_load((ROOT/".github/workflows/qa-ui-auto-platforms.yml").read_text())["jobs"]
        plan_options=next(s for s in root["plan"]["steps"] if s.get("id")=="macos-serial")
        guard = root["plan"]["env"]["QA_SERIAL_REQUESTED"]
        self.assertEqual(root["plan"]["env"]["QA_SERIAL_SHA"], "${{ github.sha }}")
        self.assertEqual(plan_options["run"], "python -m qa_ui_auto.ci_macos_host plan")
        for step in root["plan"]["steps"]:
            self.assertNotIn("QA_SERIAL_REQUESTED", step.get("env", {}))
        for required in ("workflow_dispatch","inputs.shards == '1'","inputs.exact_cases","inputs.scope == 'selected'","inputs.head == github.sha","refs/heads/"):
            self.assertIn(required,guard)
        self.assertIn("macos_inline",root["build-macos"]["if"])
        execute=root["execute-macos-native"]
        self.assertIn("build-macos.result == 'success'",execute["if"])
        self.assertIn("(needs.plan.outputs.macos_inline == 'true' && needs.build-macos.result == 'skipped')",execute["if"])
        # The one-allocation mode preserves the invocation's Mail identity, but it
        # now uses the same per-shard wait as ordinary native runs.
        self.assertEqual(execute["needs"],["plan","build-macos","macos-exports"])
        from qa_ui_auto.ci_lanes import lanes
        p = plan()
        p["entries"][0]["estimated_seconds"] = 10
        producers = lanes(p, "macos", "test")["independent"]
        self.assertEqual([(row["caller"], row["key"]) for row in producers],
                         [("signed-mail-macos", "test-mail")])
        self.assertIn("packages-macos-independent", root["summarize"]["needs"])
        self.assertEqual(root["packages-macos-independent"]["strategy"]["matrix"],
                         "${{ fromJSON(needs.plan.outputs.macos_independent) }}")
        self.assertEqual(execute["with"]["matrix"],
                         "${{ needs.plan.outputs.macos_inline == 'true' && needs.plan.outputs.macos_inline_matrix || needs.plan.outputs.macos_early }}")
        self.assertEqual(execute["with"]["inline_macos_build"],"${{ needs.plan.outputs.macos_inline == 'true' }}")
        entry=yaml.safe_load((ROOT/".github/workflows/qa-ui-auto-entry.yml").read_text())
        self.assertEqual(entry["permissions"],{"contents":"read","actions":"read"})
        steps=entry["jobs"]["entry"]["steps"]
        names=[s.get("name","") for s in steps]
        verify=names.index("Verify the exact serial macOS producer and shard")
        build=names.index("Build and export the verified native runtime")
        upload=names.index("Upload native runtime once per build")
        get=names.index("Download this invocation's verified native runtime")
        cases=names.index("Run selected cases")
        self.assertLess(verify,build);self.assertLess(build,upload);self.assertLess(upload,get);self.assertLess(get,cases)
        self.assertEqual(steps[upload]["with"]["name"],steps[get]["with"]["name"])
        self.assertIn("matrix.build_id",steps[build]["env"]["QA_BUILD_ID"])
        self.assertNotIn("continue-on-error",steps[verify])
        self.assertNotIn("continue-on-error",steps[cases])
        self.assertIn("qa-ui-auto-report/native-runtime",steps[get]["with"]["path"])
        clean=names.index("Start the serial macOS consumer from the clean pinned checkout")
        selection=names.index("Restore the original serial macOS selection")
        services=names.index("Prepare selected services in the clean serial macOS consumer")
        select=names.index("Select this shard's invocation-signed module capabilities")
        mail=names.index("Wait for this shard's signed modules")
        self.assertLess(upload,clean);self.assertLess(clean,selection);self.assertLess(selection,services)
        self.assertLess(services,select);self.assertLess(select,mail);self.assertLess(mail,get)
        self.assertEqual(steps[clean]["with"],{"ref":"${{ inputs.head }}","clean":True,"persist-credentials":False})
        self.assertEqual(steps[selection]["with"]["name"],"qa-selection-${{ inputs.artifact_key }}")
        self.assertEqual(steps[mail]["uses"],"./.github/actions/qa-wait-artifact")
        self.assertEqual(steps[mail]["with"],{
            "platform":"${{ steps.module_platform.outputs.platform }}",
            "artifact-key":"${{ inputs.artifact_key }}",
            "capabilities":"${{ steps.signed-capabilities.outputs.capabilities }}",
        })
        self.assertNotIn("!inputs.inline_macos_build",steps[mail]["if"])
        self.assertNotIn("continue-on-error",steps[mail])
        self.assertEqual(steps[get]["uses"],"./.github/actions/qa-download-artifact")
