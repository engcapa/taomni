"""Exercise receipt matching without running commands or native cases."""

import unittest

from orchestration_receipts import REQUIRED, verify


class ReceiptTests(unittest.TestCase):
    def test_all_registered_paths_have_unambiguous_receipts(self):
        paths = REQUIRED.read_text(encoding="utf-8").splitlines()
        records = [f"test {name} ... ok\n" for name in paths]
        self.assertEqual(verify(paths, records), len(paths))
        with self.assertRaises(ValueError):
            verify(paths, records[:-1])

    def test_near_matches_and_ignored_or_duplicated_results_are_rejected(self):
        complete = "test suite::example ... ok"
        for lines in [
            [], ["test other::example ... ok"], ["test suite::example ... ignored"],
            [complete, complete], [complete, "test suite::example ... FAILED"],
            ["debug " + complete], [complete + " later"], ["test suite::other_example ... ok"],
        ]:
            with self.subTest(lines=lines), self.assertRaises(ValueError):
                verify(["suite::example"], lines)

    def test_invalid_inventory_cannot_waive_assertions(self):
        for paths in [[], ["suite::example"] * 2, [""], ["example"], ["suite::.*"]]:
            with self.subTest(paths=paths), self.assertRaises(ValueError):
                verify(paths, ["test suite::example ... ok"])


if __name__ == "__main__":
    unittest.main()
