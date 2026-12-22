import unittest
from types import SimpleNamespace
from unittest.mock import patch
from qa_ui_auto.sandbox_cancel import keep_blocked, StepError

class SandboxCancel(unittest.TestCase):
    def test_no_owner_never_sends_input(self):
        with patch("qa_ui_auto.sandbox_cancel.subprocess.run") as run:
            for pid in (None,True,0,1,"33"):
                with self.assertRaises(StepError):keep_blocked(SimpleNamespace(session=SimpleNamespace(owned_app_pid=pid)),None)
            run.assert_not_called()
    def test_exact_cancel_receipt_required(self):
        ctx=SimpleNamespace(session=SimpleNamespace(owned_app_pid=123))
        for status,reply,success in [(0,"kept-blocked",True),(0,"unknown",False),(1,"kept-blocked",False)]:
            with patch("qa_ui_auto.sandbox_cancel.subprocess.run",return_value=SimpleNamespace(returncode=status,stdout=reply)) as run:
                if success:keep_blocked(ctx,None)
                else:
                    with self.assertRaises(StepError):keep_blocked(ctx,None)
                self.assertEqual(run.call_args.args[0][-1],"123")
                self.assertTrue(run.call_args.args[0][-2].endswith("sandbox_cancel_atspi.py"))
