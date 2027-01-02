"""Check that a synthetic meeting cannot pass with only a local preview."""
import unittest

from qa_ui_auto.fixtures.browser_compat import conference
from qa_ui_auto.steps import StepError


class PeerEvidenceTest(unittest.TestCase):
    def test_each_checkpoint_requires_received_and_sent_media_and_actual_decode(self):
        for position, phase in enumerate(conference.EVENTS):
            valid = dict(conference.COUNTS)
            conference.validate(phase, valid, position)
            for key, amount in valid.items():
                for value in [0, True, amount - 1, 100_000_001, "positive"]:
                    with self.subTest(key=key, phase=phase, value=value), self.assertRaises(StepError):
                        conference.validate(phase, {**valid, key: value}, position)
            with self.assertRaises(StepError):
                conference.validate(phase, {**valid, "sdp": "not permitted"}, position)
            with self.assertRaises(StepError):
                conference.validate(phase, valid, position + 1)
