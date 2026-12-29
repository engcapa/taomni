"""Require a unique successful libtest record for each selected test path."""

from collections import defaultdict
from pathlib import Path
import re
import sys


REQUIRED = Path(__file__).with_name("orchestration-required-tests.txt")
# Enumerate mandatory parts explicitly. A deleted or renamed inventory
# must fail the hosted gate even if the other parts are still present.
PARTS = (REQUIRED, REQUIRED.with_name("orchestration-required-tests-2.txt"))
NAME = r"[a-zA-Z_0-9]+(?:::[a-zA-Z_0-9]+)+"
RECORD = re.compile(rf"test ({NAME}) \.\.\. (.*)")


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


def verify(required: list[str], lines) -> int:
    if not required or len(set(required)) != len(required):
        raise ValueError("The orchestration test inventory is empty or duplicated")
    if any(not re.fullmatch(NAME, name) for name in required):
        raise ValueError("Invalid test path in the orchestration test inventory")
    records = defaultdict(list)
    for line in lines:
        match = RECORD.fullmatch(line.rstrip("\r\n"))
        if match:
            records[match[1]].append(match[2])
    missing = [name for name in required if records.get(name) != ["ok"]]
    if missing:
        raise ValueError("Expected exactly one successful test record for " + ", ".join(missing))
    return len(required)


if __name__ == "__main__":
    with Path(sys.argv[1]).open(encoding="utf-8", errors="replace") as output:
        count = verify(required_paths(), output)
    print(f"Verified {count} required orchestration unit test receipts")
