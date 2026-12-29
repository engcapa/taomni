"""Exercise receipt matching without running commands or native cases."""

import unittest

from pathlib import Path
import tempfile

from orchestration_receipts import PARTS, required_paths, verify


class ReceiptTests(unittest.TestCase):
    def test_all_registered_paths_have_unambiguous_receipts(self):
        paths = required_paths()
        self.assertEqual(len(paths), sum(len(p.read_text(encoding="utf-8").splitlines()) for p in PARTS))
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

    def test_each_required_part_must_exist_and_be_unique_complete_and_ordered(self):
        with tempfile.TemporaryDirectory() as temp:
            first = Path(temp) / "first"
            last = Path(temp) / "last"
            first.write_text("a::example\n", encoding="utf-8")
            with self.assertRaises(FileNotFoundError):
                required_paths([first, last])
            for value in ["", "a::example", "wrong", "b::test\nb::test", "c::test\nb::test",
                          "\n".join(f"case::item{i:04}" for i in range(801))]:
                last.write_text(value, encoding="utf-8")
                with self.assertRaises(ValueError):
                    required_paths([first, last])
            last.write_text("b::test\n", encoding="utf-8")
            paths = required_paths([first, last])
            self.assertEqual(paths, ["a::example", "b::test"])
            for name in paths:
                with self.assertRaises(ValueError):
                    verify(paths, [f"test {name} ... ok"])
            with self.assertRaises(ValueError):
                required_paths([])

    def test_invalid_inventory_cannot_waive_assertions(self):
        for paths in [[], ["suite::example"] * 2, [""], ["example"], ["suite::.*"]]:
            with self.subTest(paths=paths), self.assertRaises(ValueError):
                verify(paths, ["test suite::example ... ok"])


if __name__ == "__main__":
    unittest.main()
