"""Rebuild the QA BOM, then validate against a pinned local CycloneDX schema."""
from __future__ import annotations

import argparse
import hashlib
from io import BytesIO
import json
from pathlib import Path
from zipfile import ZipFile

from jsonschema import Draft7Validator
from referencing import Registry

from distribution import canonical, regular, require
from notices.bom import audit


# Read just this JSON member from cyclonedx-python-lib 9.1.0. No install or import.
WHEEL_SHA256 = "55693fca8edaecc3363b24af14e82cc6e659eb1e8353e58b587c42652ce0fb52"
SCHEMA_SHA256 = "cb88c8121ae6be6ec0d2f01909b4458e12852f260b372f18d20e3dc2ef90ea15"
SCHEMA_FILE = "cyclonedx/schema/_res/bom-1.6.SNAPSHOT.schema.json"


def read_small(path: Path) -> bytes:
    limit = 1024**2
    require(0 < regular(path).st_size <= limit, "expected a bounded BOM or schema wheel")
    with path.open("rb") as source:
        data = source.read(limit + 1)
    require(len(data) <= limit, "input grew during review")
    return data


def schema(wheel: Path) -> dict:
    data = read_small(wheel)
    require(hashlib.sha256(data).hexdigest() == WHEEL_SHA256, "unreviewed schema wheel")
    with ZipFile(BytesIO(data)) as archive:
        require(archive.getinfo(SCHEMA_FILE).file_size <= 1024**2, "oversized BOM schema")
        payload = archive.read(SCHEMA_FILE)
    require(hashlib.sha256(payload).hexdigest() == SCHEMA_SHA256, "unreviewed BOM schema")
    return json.loads(payload)


def validate(document: dict, specification: dict) -> None:
    require(document["$schema"] == specification["$id"], "wrong schema identifier")
    Draft7Validator.check_schema(specification)
    # An empty registry has no retrieval handler. Neither the schema nor the
    # document can trigger network resolution or a load of a local file.
    Draft7Validator(specification, registry=Registry()).validate(document)


def verify(cache: Path, wheel: Path, report: Path) -> str:
    specification = schema(wheel.absolute())
    data = read_small(report.absolute())
    document = audit(cache)
    require(data == canonical(document) + b"\n", "BOM differs from the reviewed runtime")
    validate(document, specification)
    return hashlib.sha256(data).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cache", type=Path)
    parser.add_argument("wheel", type=Path)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    print(verify(args.cache, args.wheel, args.report))


if __name__ == "__main__":
    main()
