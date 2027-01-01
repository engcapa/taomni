"""Require a unique successful libtest record for each selected test path."""

import argparse
from pathlib import Path
import re


REQUIRED = Path(__file__).with_name("orchestration-required-tests.txt")
# Enumerate mandatory parts explicitly. A deleted or renamed inventory
# must fail the hosted gate even if the other parts are still present.
PARTS = (
    REQUIRED,
    REQUIRED.with_name("orchestration-required-tests-2.txt"),
    REQUIRED.with_name("orchestration-required-tests-3.txt"),
    REQUIRED.with_name("orchestration-required-tests-4.txt"),
)
LINUX_CLI = (REQUIRED.with_name("orchestration-required-cli-tests.txt"),)
NAME = r"[a-zA-Z_0-9]+(?:::[a-zA-Z_0-9]+)+"
RECORD = re.compile(r"test ([a-zA-Z_0-9]+(?:::[a-zA-Z_0-9]+)*) \.\.\. (ok|ignored(?:, .+)?)")
TARGET = re.compile(
    r"\s*Running (unittests src/(?:lib|main)\.rs|tests/[\w-]+\.rs) "
    r"\((?:.+/)?([\w-]+)-[0-9a-f]{16}\)"
)
START = re.compile(r"running (\d+) tests?")
SUMMARY = re.compile(
    r"test result: ok\. (\d+) passed; 0 failed; (\d+) ignored; "
    r"0 measured; \d+ filtered out; finished in \d+(?:\.\d+)?s"
)


def required_paths(parts=PARTS) -> list[str]:
    if not parts:
        raise ValueError("Missing orchestration test inventories")
    result = set()
    for part in parts:
        rows = part.read_text(encoding="utf-8").splitlines()
        if not 1 <= len(rows) <= 800 or rows != sorted(set(rows)):
            raise ValueError(f"Invalid test inventory size, ordering or duplicates in {part.name}")
        if any(not re.fullmatch(NAME, row) for row in rows) or result.intersection(rows):
            raise ValueError(f"Invalid or repeated test path in {part.name}")
        result.update(rows)
    return sorted(result)


def verify(required: list[str], lines, *, linux_cli=False) -> int:
    if not required or len(set(required)) != len(required):
        raise ValueError("The orchestration test inventory is empty or duplicated")
    if any(not re.fullmatch(NAME, name) for name in required):
        raise ValueError("Invalid test path in the orchestration test inventory")

    expected = ("unittests src/main.rs", "taomni_cli") if linux_cli else ("unittests src/lib.rs", "taomni_lib")
    wanted = set(required)
    passed = set()
    seen = set()
    targets = set()
    phase = "build"
    primary = False
    total = ignored = 0
    for line_number, raw in enumerate(lines, 1):
        line = raw.rstrip("\r\n")
        error = f"Invalid libtest receipt at line {line_number} during {phase}"
        if not line:
            continue
        if line.lstrip().startswith("Running "):
            target = TARGET.fullmatch(line)
            if not target or phase not in ("build", "finished") or target[1] in targets:
                raise ValueError(error)
            primary = phase == "build"
            if primary:
                if target.groups() != expected:
                    raise ValueError(error)
            elif not (linux_cli and target[1].startswith("tests/") and Path(target[1]).stem == target[2]):
                raise ValueError(error)
            # Cargo also runs platform-specific integration targets in the CLI
            # package. Their own totals must match, but none can satisfy a
            # required unit test, even one with the same fully qualified name.
            targets.add(target[1])
            phase = "target"
        elif line.startswith("running "):
            start = START.fullmatch(line)
            if phase != "target" or not start:
                raise ValueError(error)
            total, ignored = int(start[1]), 0
            seen.clear()
            phase = "records"
        elif line.startswith("test result:"):
            result = SUMMARY.fullmatch(line)
            if phase not in ("records", "output") or not result or len(seen) != total:
                raise ValueError(error)
            if (int(result[1]), int(result[2])) != (total - ignored, ignored):
                raise ValueError(error)
            phase = "finished"
        elif line.startswith("test "):
            record = RECORD.fullmatch(line)
            if phase != "records" or not record or record[1] in seen or len(seen) >= total:
                raise ValueError(error)
            name, outcome = record.groups()
            seen.add(name)
            if name in wanted:
                if not primary or outcome != "ok":
                    raise ValueError(error)
                passed.add(name)
            if outcome != "ok":
                ignored += 1
        elif line == "successes:":
            # --show-output prints the captured stdout after the results.
            if phase not in ("records", "output") or len(seen) != total:
                raise ValueError(error)
            phase = "output"
        elif line.startswith(("error: test failed", "error: could not compile", "failures:")):
            raise ValueError(error)
        elif line.startswith("EXITCODE=") and line != "EXITCODE=0":
            raise ValueError(error)
        elif phase in ("target", "records"):
            raise ValueError(error)
    if phase != "finished":
        raise ValueError("Missing complete libtest run")
    if missing := wanted - passed:
        raise ValueError("Missing required unit test receipts for " + ", ".join(sorted(missing)))
    return len(required)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--linux-cli", action="store_true", help="Check the separate Linux companion inventory")
    parser.add_argument("log", type=Path)
    args = parser.parse_args(argv)
    parts, suite = (LINUX_CLI, "Linux CLI") if args.linux_cli else (PARTS, "orchestration")
    with args.log.open(encoding="utf-8", errors="replace") as output:
        count = verify(required_paths(parts), output, linux_cli=args.linux_cli)
    print(f"Verified {count} required {suite} unit test receipts")


if __name__ == "__main__":
    main()
