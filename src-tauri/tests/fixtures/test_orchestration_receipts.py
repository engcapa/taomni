"""Exercise receipt matching without running commands or native cases."""

import re
import shlex
import unittest
import contextlib
import io

from pathlib import Path
import tempfile

from orchestration_receipts import LINUX_CLI, PARTS, main, required_paths, verify


CORE = "     Running unittests src/lib.rs (target/debug/deps/taomni_lib-1111111111111111)"
CLI = "     Running unittests src/main.rs (/build/debug/deps/taomni_cli-2222222222222222)"
EXTRA = "     Running tests/windows_isolation.rs (target/debug/deps/windows_isolation-abababababababab)"


def log_for(records, header=CORE, ignored=0, output=()):
    size = len(records)
    summary = (f"test result: ok. {size - ignored} passed; 0 failed; {ignored} ignored; "
               "0 measured; 72 filtered out; finished in 1.27s")
    return [header, "", f"running {size} test" + ("s" if size != 1 else ""), *records, *output, "", summary, ""]


class ReceiptTests(unittest.TestCase):
    def test_unframed_or_contradictory_output_is_not_a_run(self):
        path = "suite::original"
        record = f"test {path} ... ok"
        good = log_for([record])
        self.assertEqual(verify([path], good), 1)
        for bad in [
            [record], good[:-2], good[1:], log_for([record], CLI),
            [*good[:2], "running 2 tests", *good[3:]],
            [*good[:3], "successes:", "---- caller stdout ----", *good[3:]],
            [*good[:3], "running 1 test", *good[3:]],
            [*good[:3], "test unrelated::test ... FAILED", *good[3:]],
            [*good, good[-2]], [*good, "error: test failed, to rerun pass --lib"],
            [*good, *log_for(["test another::one ... ok"])],
            [*good, *log_for([], EXTRA)],
            [*good, "test another::one ... ok"],
            log_for([record, "test other::one ... ok", "test other::one ... ok"]),
            log_for([record, "test other::one ... ignored"]),
            log_for([record], output=["successes:", "test unrelated::one ... ok"]),
        ]:
            with self.subTest(log=bad), self.assertRaises(ValueError):
                verify([path], bad)

    def test_summary_must_reconcile_with_all_records(self):
        path = "suite::original"
        records = [f"test {path} ... ok", "test other::one ... ignored, requires an isolated host"]
        good = log_for(records, ignored=1, output=["successes:", "---- suite::original stdout ----",
                                                   "offline example", "successes:", "    suite::original"])
        self.assertEqual(verify([path], [line + "\r\n" for line in good]), 1)
        for original, altered in [
            ("ok.", "FAILED."), ("1 passed", "0 passed"), ("0 failed", "1 failed"),
            ("1 ignored", "0 ignored"), ("0 measured", "1 measured"), ("1.27s", "NaN"),
        ]:
            with self.subTest(change=altered), self.assertRaises(ValueError):
                verify([path], [*good[:-2], good[-2].replace(original, altered)])

    def test_cli_auxiliary_targets_cannot_supply_the_required_unit_results(self):
        path = "suite::cli"
        record = f"test {path} ... ok"
        unit = log_for([record], CLI)
        auxiliary = log_for([], EXTRA)
        self.assertEqual(verify([path], unit + auxiliary, linux_cli=True), 1)
        for bad in [unit + auxiliary[:-2], unit + auxiliary + auxiliary, log_for([record], CORE),
                    unit + log_for([record], EXTRA), log_for(["test other::only ... ok"], CLI)
                    + log_for([record], EXTRA)]:
            with self.subTest(log=bad), self.assertRaises(ValueError):
                verify([path], bad, linux_cli=True)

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
        self.assertEqual(verify(paths, log_for(records)), len(paths))
        with self.assertRaises(ValueError):
            verify(paths, log_for(records[:-1]))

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
                    verify(required_paths(), log_for([f"test {name} ... ok" for name in earlier]))

    def test_companion_results_cannot_replace_core_or_vice_versa(self):
        names = required_paths(LINUX_CLI)
        self.assertGreaterEqual(len(names), 73)
        self.assertTrue(set(names).isdisjoint(required_paths()))
        with tempfile.TemporaryDirectory() as temp:
            log = Path(temp) / "suite.log"
            for args, paths in [([], required_paths()), (["--linux-cli"], names)]:
                lines = [f"test {path} ... ok\n" for path in paths]
                header = CLI if args else CORE
                log.write_text("\n".join(log_for(lines, header)), encoding="utf-8")
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    main([*args, str(log)])
                self.assertIn(f"Verified {len(paths)} required", output.getvalue())
                with self.assertRaises(ValueError):
                    main([*([] if args else ["--linux-cli"]), str(log)])
                for bad in [lines[:-1], lines + lines[:1], ["test other::" + lines[0][5:], *lines[1:]]]:
                    log.write_text("\n".join(log_for(bad, header)), encoding="utf-8")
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
                verify(["suite::example"], log_for(lines))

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
                    verify(paths, log_for([f"test {name} ... ok"]))
            with self.assertRaises(ValueError):
                required_paths([])

    def test_invalid_inventory_cannot_waive_assertions(self):
        for paths in [[], ["suite::example"] * 2, [""], ["example"], ["suite::.*"]]:
            with self.subTest(paths=paths), self.assertRaises(ValueError):
                verify(paths, log_for(["test suite::example ... ok"]))


if __name__ == "__main__":
    unittest.main()
