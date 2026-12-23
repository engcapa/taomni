"""Protect the responsive identity case without starting a browser or native app."""
from pathlib import Path
import unittest

import yaml
from qa_ui_auto.behavior_contract import validate_contract


CASES = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/cases"
CHIP = '[data-testid="browser-identity"]'
LABEL = '[data-testid="browser-identity-label"]'


class IdentityResizeContract(unittest.TestCase):
    def test_real_resize_waits_for_each_observed_variant_before_independent_checks(self):
        case = yaml.safe_load(next(CASES.glob('TC-BROWSER-068-*.testcase.yaml')).read_text(encoding='utf-8'))
        self.assertEqual(validate_contract(case), [])
        steps = case['steps']
        sizes = [i for i, step in enumerate(steps) if 'set_viewport' in step]
        self.assertEqual([steps[i]['set_viewport']['width'] for i in sizes], [1540, 640, 1540])
        narrow, wide = sizes[1:]
        self.assertEqual(steps[narrow + 1], {'wait_for': CHIP + '[data-compact="true"]'})
        self.assertEqual(steps[narrow + 2], {'assert_attribute': {'selector': CHIP, 'name': 'data-compact', 'equals': 'true'}})
        self.assertEqual(steps[narrow + 3], {'assert_not_visible': LABEL})
        self.assertEqual(steps[narrow + 4]['assert_element_geometry']['min_width'], 32)
        self.assertEqual(steps[narrow + 4]['assert_element_geometry']['min_height'], 32)
        self.assertIn({'assert_focus_on': CHIP}, steps[narrow + 4:wide])
        self.assertEqual(steps[wide + 1], {'wait_for': CHIP + '[data-compact="false"]'})
        self.assertEqual(steps[wide + 2]['assert_text'], {'selector': LABEL, 'contains': 'Keyboard QA'})
        self.assertFalse(any('sleep' in step for step in steps))
