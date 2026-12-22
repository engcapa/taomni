"""Bind selected security cases to exact authored bytes, never to a test result."""
from hashlib import sha256
from pathlib import Path

import yaml

from .behavior_contract import validate_contract
from .testcase import YAML_LOADER, validate_doc

MAX_CASE_BYTES = 2 * 1024 * 1024


def reviewed_contracts(directory: Path, requested: set[str]) -> dict:
    """Use declared YAML IDs (not filenames); a repeated selected ID is ambiguous."""
    if directory.is_symlink() or not directory.is_dir() or not requested:
        raise ValueError("missing case directory or empty security case selection")
    result = {}
    for path in sorted(directory.glob("*.testcase.yaml")):
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"expected regular testcase: {path.name}")
        with path.open("rb") as stream:
            raw = stream.read(MAX_CASE_BYTES + 1)
        if len(raw) > MAX_CASE_BYTES:
            raise ValueError(f"oversized testcase: {path.name}")
        try:
            doc = yaml.load(raw, Loader=YAML_LOADER)
        except yaml.YAMLError as exc:
            raise ValueError(f"invalid testcase YAML: {path.name}") from exc
        if not isinstance(doc, dict) or not isinstance(doc.get("id"), str):
            raise ValueError(f"testcase has no declared ID: {path.name}")
        case = doc["id"]
        if case not in requested:
            continue
        if case in result:
            raise ValueError(f"duplicate registered security case {case}")
        errors = validate_doc(doc, source=path.name) or validate_contract(doc, require_review=True)
        if errors:
            raise ValueError(f"invalid reviewed contract for {case}: {errors[0]}")
        result[case] = {"authoredFileSha256": sha256(raw).hexdigest(),
                        "contractReview": "reviewed", "execution": "not-assessed"}
    missing = sorted(requested - result.keys())
    if missing:
        raise ValueError("missing registered security case: " + ", ".join(missing))
    return dict(sorted(result.items()))
