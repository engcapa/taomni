"""Exercise receipt matching without running commands or native cases."""

import re
import shlex
import unittest
import contextlib
import io

from pathlib import Path
import tempfile

from orchestration_receipts import LINUX_CLI, PARTS, main, required_paths, verify


class ReceiptTests(unittest.TestCase):
    def test_hosted_core_command_selects_every_required_test(self):
        workflow = Path(__file__).resolve().parents[3] / ".github/workflows/qa-orchestration.yml"
        script = re.sub(r"\\\r?\n\s*", " ", workflow.read_text(encoding="utf-8"))
        commands = [shlex.split(line.strip()) for line in script.splitlines()
                    if line.strip().startswith("cargo test ")
                    and line.strip().endswith("tee ../evidence/unit-regressions.log")]
        self.assertEqual(len(commands), 1, "Expected the hosted Core libtest evidence command")
        command, = commands
        self.assertEqual(command[:5], ["cargo", "test", "--locked", "--lib", "--"])
        self.assertEqual(command[-6:], ["--test-threads=1", "--show-output", "2>&1", "|", "tee",
                                       "../evidence/unit-regressions.log"])
        filters = command[5:-6]
        self.assertTrue(filters)
        for term in filters:
            self.assertRegex(term, r"^[A-Za-z0-9_:]+$")
        # libtest matches any substring against the entire fully qualified name.
        # Matching a filter cannot replace the unique success receipt checked below.
        missing = [name for name in required_paths() if not any(term in name for term in filters)]
        self.assertFalse(missing, f"Required Core tests outside the hosted selection: {missing}")

    def test_all_registered_paths_have_unambiguous_receipts(self):
        paths = required_paths()
        self.assertEqual(len(paths), sum(len(p.read_text(encoding="utf-8").splitlines()) for p in PARTS))
        records = [f"test {name} ... ok\n" for name in paths]
        self.assertEqual(verify(paths, records), len(paths))
        with self.assertRaises(ValueError):
            verify(paths, records[:-1])

    def test_later_inventories_are_mandatory_and_cannot_reuse_prior_receipts(self):
        for number in (3, 4):
            with self.subTest(part=number):
                part = Path(__file__).with_name(f"orchestration-required-tests-{number}.txt")
                self.assertIn(part, PARTS)
                new = required_paths((part,))
                earlier = required_paths(tuple(p for p in PARTS if p != part))
                self.assertTrue(new)
                self.assertTrue(set(new).isdisjoint(earlier))
                self.assertEqual(required_paths(), sorted([*earlier, *new]))
                with self.assertRaises(ValueError):
                    verify(required_paths(), [f"test {name} ... ok" for name in earlier])

    def test_companion_results_cannot_replace_core_or_vice_versa(self):
        names = required_paths(LINUX_CLI)
        self.assertGreaterEqual(len(names), 73)
        self.assertTrue(set(names).isdisjoint(required_paths()))
        with tempfile.TemporaryDirectory() as temp:
            log = Path(temp) / "suite.log"
            for args, paths in [([], required_paths()), (["--linux-cli"], names)]:
                lines = [f"test {path} ... ok\n" for path in paths]
                log.write_text("".join(lines), encoding="utf-8")
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    main([*args, str(log)])
                self.assertIn(f"Verified {len(paths)} required", output.getvalue())
                with self.assertRaises(ValueError):
                    main([*([] if args else ["--linux-cli"]), str(log)])
                for bad in [lines[:-1], lines + lines[:1], ["test other::" + lines[0][5:], *lines[1:]]]:
                    log.write_text("".join(bad), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        main([*args, str(log)])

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
