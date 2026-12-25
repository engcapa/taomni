import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace as NS
import unittest
from unittest.mock import patch

from qa_ui_auto.fixtures import browser_site, windows_handoff_observation as trace
from native_driver_lifecycle import driver_start_environment


class OriginalHandoffObservation(unittest.TestCase):
    @staticmethod
    def hosted():
        return {"GITHUB_ACTIONS":"true","RUNNER_ENVIRONMENT":"github-hosted","RUNNER_OS":"Windows","GITHUB_RUN_ID":"98"}

    def test_actual_original_fixture_setup_arms_only_constant_marker_and_destroys_it(self):
        with tempfile.TemporaryDirectory() as td, patch.dict(os.environ,self.hosted()), \
                patch.object(browser_site.platform,"system",return_value="Windows"), \
                patch.object(browser_site.platform_workspace_root,"setup"), patch.object(browser_site.platform_workspace_root,"teardown"):
            os.environ.pop(trace.FLAG,None)
            ctx=NS(case_id="TC-BROWSER-004",case_dir=Path(td),cfg={"app":{"mode":"native"}},
                   fixtures=(),values={},env={})
            try:
                browser_site.setup(ctx)
                self.assertEqual(os.environ.get(trace.FLAG),"original-b004-v1")
                # Run a child with the actual driver's captured environment.
                # It reports one closed bit, never a dump of the environment.
                owner=NS()
                inherited=driver_start_environment(owner)
                self.assertEqual(owner._inherited_path,os.environ["PATH"])
                child=subprocess.run([sys.executable,"-I","-c",
                    "import os; print(int(os.environ.get('TAOMNI_QA_WINDOWS_HANDOFF_TRACE')=='original-b004-v1'))"],
                    env=inherited,capture_output=True,check=True,timeout=10)
                self.assertEqual(child.stdout.strip(), b"1")
            finally:
                browser_site.teardown(ctx)
            self.assertNotIn(trace.FLAG,os.environ)
            self.assertNotIn(trace.FLAG,driver_start_environment(NS()))

    def test_other_cases_user_or_self_hosted_environments_cannot_arm(self):
        for cid,native,platform,changed in [
                ("TC-BROWSER-009",True,"Windows",{}),("TC-BROWSER-004",False,"Windows",{}),
                ("TC-BROWSER-004",True,"Linux",{}),("TC-BROWSER-004",True,"Darwin",{}),
                ("TC-BROWSER-004",True,"Windows",{"RUNNER_ENVIRONMENT":"self-hosted"}),
                ("TC-BROWSER-004",True,"Windows",{"GITHUB_ACTIONS":"false"}),
                ("TC-BROWSER-004",True,"Windows",{"RUNNER_OS":"linux"}),
                ("TC-BROWSER-004",True,"Windows",{"GITHUB_RUN_ID":"other"})]:
            env={**self.hosted(),**changed}
            trace.arm(NS(case_id=cid),native=native,system=platform,env=env)
            self.assertNotIn(trace.FLAG,env)

    def test_preexisting_replaced_and_later_equal_markers_are_not_removed(self):
        ctx=NS(case_id="TC-BROWSER-004")
        env={**self.hosted(),trace.FLAG:"earlier"}
        trace.arm(ctx,native=True,system="Windows",env=env)
        trace.disarm(ctx,env)
        self.assertEqual(env[trace.FLAG],"earlier")
        env=self.hosted()
        trace.arm(ctx,native=True,system="Windows",env=env)
        env[trace.FLAG]="newer"
        trace.disarm(ctx,env)
        self.assertEqual(env[trace.FLAG],"newer")
        env[trace.FLAG]=trace.MARK
        trace.disarm(ctx,env)
        self.assertEqual(env[trace.FLAG],trace.MARK)
