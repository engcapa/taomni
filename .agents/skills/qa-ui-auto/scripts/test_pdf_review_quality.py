"""Guard the PdfCraft saved-PDF inspectors against vacuous passes."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from qa_ui_auto.pdf_review_quality import (  # noqa: E402
    inspect_draft_form,
    inspect_markup,
    inspect_redacted_review,
)
from qa_ui_auto.steps import StepError  # noqa: E402

ASSETS = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests" / "fixtures" / "taoffice"


class PdfReviewQualityTest(unittest.TestCase):
    def test_draft_form_rejects_the_unedited_fixture(self):
        with self.assertRaises(StepError):
            inspect_draft_form(ASSETS / "order-form.pdf")

    def test_redacted_review_rejects_the_unedited_fixture(self):
        with self.assertRaises(StepError):
            inspect_redacted_review(ASSETS / "redaction-review.pdf")

    def test_markup_rejects_a_document_without_the_expected_marks(self):
        with self.assertRaises(StepError):
            inspect_markup(ASSETS / "order-form.pdf", ["/Highlight", "/Underline"])


if __name__ == "__main__":
    unittest.main()
