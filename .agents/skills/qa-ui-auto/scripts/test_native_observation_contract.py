import unittest
from unittest.mock import Mock
from qa_ui_auto.native_element_state import observe


class ObservationContract(unittest.TestCase):
    def test_missing_response_or_transport_error_is_not_absence(self):
        for result in [None, False, {}, {"found": "false", "visible": False}]:
            with self.subTest(result=result), self.assertRaises(ValueError):
                observe(Mock(execute=Mock(return_value=result)), '[data-testid="fact"]')
        with self.assertRaises(OSError):
            observe(Mock(execute=Mock(side_effect=OSError("session closed"))), "text=closed")

    def test_valid_absence_and_css_or_xpath_use_the_active_document(self):
        for selector, primitive in [('text=absent', 'document.evaluate'), ('[data-testid="row"]', 'document.querySelector')]:
            session = Mock(execute=Mock(return_value={"found": False, "visible": False}))
            self.assertEqual(observe(session, selector), (False, False))
            self.assertIn(primitive, session.execute.call_args.args[0])
