import hashlib
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from qa_ui_auto.local_grant_observation import native, run
from qa_ui_auto.steps import StepError


class LocalGrantObservation(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve() / "file-open-0123456789"
        root.mkdir()
        self.path = root / "report.html"
        self.path.write_bytes(b"<p>report</p>")
        self.result = dict(issued=True, cancelledTwice=True, beforeExpiry=True,
                           staleOwner=True, unknownGrant=True, offlineReturned=True,
                           prohibited=True, foreign=True, wrongRequest=True, replay=True,
                           reuse=True, rotated=True, staleClose=True, preserved=True, closed=True,
                           staleAfterReload=True, staleAfterClose=True, freshOwner=True)
        self.ctx = SimpleNamespace(
            fixture_context=SimpleNamespace(case_id="TC-BV2-005", values={"file_open_root": str(root)}),
            case_dir=root.parent, session=Mock(),
        )
        (self.ctx.case_dir / "file-open-fixture.json").write_text(json.dumps({
            "schema": "qa.file-open-fixture.v1", "root": str(root), "mode": "native",
            "files": {"report.html": hashlib.sha256(self.path.read_bytes()).hexdigest()},
        }), encoding="utf-8")

    def test_fixed_native_grant_and_redacted_result(self):
        self.ctx.session.execute.side_effect = [True, self.result, True]
        receipt = native(self.ctx, None)
        self.assertIn("grant-unknown", receipt)
        self.assertNotIn(str(self.path), receipt)
        self.assertIn("delete window", self.ctx.session.execute.call_args.args[0])
        probe = self.ctx.session.execute.call_args_list[0].args[0]
        self.assertNotIn("browser_local_grant", probe)
        self.assertNotIn("browser_request_open", probe)
        self.assertIn('const firstGrant = await send("grant"', probe)
        self.assertIn('i < 2', probe)
        self.assertIn('firstGrant.ownerWindow === label', probe)
        self.assertIn('Date.now() < firstGrant.expiresAt', probe)
        self.assertIn('grantId !== firstGrant.grantId', probe)
        self.assertIn('invoke("viewer_local_html"', probe)
        self.assertIn('send("close", version(current))', probe)
        self.assertIn("staleClose", receipt)
        self.assertIn("staleAfterReload", receipt)
        self.assertIn("staleAfterClose", receipt)
        self.assertIn("freshOwner", receipt)
        self.assertIn("Date.now() < grant.expiresAt", probe)

    def test_unexpected_result_cannot_expose_capabilities(self):
        for other in [{"token": "private"}, {"closed": "private"}]:
            self.ctx.session.execute.side_effect = [True, {**self.result, **other}, True]
            with self.assertRaises(StepError) as caught:
                native(self.ctx, None)
            self.assertNotIn("private", str(caught.exception))

    def test_retired_options_require_the_exact_unmodified_file_and_individual_refusals(self):
        from qa_ui_auto.local_grant_observation import retired_options
        with self.assertRaises(StepError):
            retired_options(self.ctx, None)
        self.ctx.fixture_context.case_id = "TC-BROWSER-071"
        with self.assertRaises(StepError):
            retired_options(self.ctx, {"origin": "arbitrary"})
        self.ctx.session.execute.assert_not_called()
        expected = dict(network=True, origin=True, proxy=True, scripts=True, unchanged=True)
        self.ctx.session.execute.side_effect = [True, expected, True]
        self.assertIn("same document", retired_options(self.ctx, None))
        probe = self.ctx.session.execute.call_args_list[0].args[0]
        self.assertIn('developmentOrigin: "not-an-origin"', probe)
        self.assertIn('"invalid-operation"', probe)
        self.assertIn('doc.token === prior.token', probe)
        self.assertNotIn("browser_request_open", probe)
        for extra in [{k: False} for k in expected] + [{"private": "hidden"}]:
            self.ctx.session.execute.side_effect = [True, {**expected, **extra}, True]
            with self.subTest(extra=list(extra)), self.assertRaises(StepError) as caught:
                retired_options(self.ctx, None)
            self.assertNotIn("hidden", str(caught.exception))
        self.ctx.session.execute.reset_mock()
        self.path.write_bytes(b"<p>replaced</p>")
        with self.assertRaises(StepError):
            retired_options(self.ctx, None)
        self.ctx.session.execute.assert_not_called()

    def test_bad_invocation_never_reaches_the_window(self):
        with self.assertRaises(StepError):
            native(self.ctx, {"path": "report.html"})
        self.ctx.fixture_context.case_id = "other"
        with self.assertRaises(StepError):
            native(self.ctx, None)
        self.ctx.session.execute.assert_not_called()

    def test_changed_fixture_is_not_admitted(self):
        self.path.write_bytes(b"changed")
        with self.assertRaises(StepError):
            native(self.ctx, None)
        self.ctx.session.execute.assert_not_called()

    def test_expiry_other_rejections_and_successful_opens_do_not_count(self):
        for key in self.result:
            self.ctx.session.execute.side_effect = [True, {**self.result, key: False}, True]
            with self.assertRaises(StepError):
                native(self.ctx, None)
        self.ctx.session.execute.side_effect = [True, {"accepted": True}, True]
        with self.assertRaises(StepError):
            native(self.ctx, None)

    def test_browser_requires_all_owner_verdicts_and_real_vfs_resources(self):
        self.ctx.case_id = "TC-BV2-005"
        self.ctx.page = Mock()
        (self.ctx.case_dir / "file-open-fixture.json").write_text(json.dumps({
            "schema": "qa.file-open-fixture.v1", "root": "/preview/file-open-0123456789", "mode": "browser",
        }), encoding="utf-8")
        result = {**self.result, "typed": True, "embedded": True, "typedRotation": True, "typedCleanup": True}
        self.ctx.page.evaluate.return_value = result
        summary = run(self.ctx, None, "browser")
        self.assertIn("Browser offline owner", summary)
        self.assertIn("embedded", summary)
        self.assertNotIn("/preview/", summary)
        probe = self.ctx.page.evaluate.call_args.args[0]
        self.assertIn("new LocalHtmlOwner(localHtmlTransport)", probe)
        self.assertIn("fetch(doc.url)", probe)
        self.assertIn("await owner.close(doc)", probe)
        for key in result:
            self.ctx.page.evaluate.return_value = {**result, key: False}
            with self.assertRaises(StepError):
                run(self.ctx, None, "browser")

    def test_browser_cannot_consume_native_fixture(self):
        self.ctx.case_id = "TC-BV2-005"
        with self.assertRaises(StepError):
            run(self.ctx, None, "browser")
