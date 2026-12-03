"""Read an Office original from the native QA fixture after a real UI save."""
import hashlib
import json
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from .fixtures.file_open_files import TAOFFICE_ASSETS
from .steps import StepError

NS = {
    "w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "x": "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    "a": "http://schemas.openxmlformats.org/drawingml/2006/main",
    "p": "http://schemas.openxmlformats.org/presentationml/2006/main",
    "r": "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "rel": "http://schemas.openxmlformats.org/package/2006/relationships",
}


def structure(node):
    return (node.tag, sorted(node.attrib.items()), (node.text or "").strip(),
            tuple(structure(child) for child in node))


def check_package(saved, reference, args):
    observed = []
    with ZipFile(saved) as out, ZipFile(reference) as src:
        for part in args.get("preserve_parts", []):
            with src.open(part) as before, out.open(part) as after:
                digest = hashlib.file_digest(after, "sha256").hexdigest()
                if hashlib.file_digest(before, "sha256").hexdigest() != digest:
                    raise StepError(f"Changed original package part: {part}")
                observed.append({"part": part, "sha256": digest})
        for check in args.get("preserve_xml", []):
            part, query = check["part"], check["xpath"]
            before = ET.fromstring(src.read(part)).findall(query, NS)
            after = ET.fromstring(out.read(part)).findall(query, NS)
            if not before or list(map(structure, before)) != list(map(structure, after)):
                raise StepError(f"Changed or missing original nodes in {part}: {query}")
            observed.append({"part": part, "xpath": query, "preserved": len(after)})
        for check in args.get("attributes", []):
            part, query, name, expected = (check["part"], check["xpath"], check["name"], check["value"])
            nodes = ET.fromstring(out.read(part)).findall(query, NS)
            values = [node.get(name) for node in nodes]
            if values != [expected] * len(nodes) or not nodes:
                raise StepError(f"{part} {query} @{name}: expected {expected!r}, found {values!r}")
            observed.append({"part": part, "xpath": query, "name": name, "value": expected})
        for check in args["xml"]:
            part, query = check["part"], check["xpath"]
            nodes = ET.fromstring(out.read(part)).findall(query, NS)
            values = ["".join(node.itertext()) for node in nodes]
            if values != check["values"]:
                raise StepError(f"{part} {query}: expected {check['values']!r}, found {values!r}")
            observed.append({"part": part, "xpath": query, "values": values})
    return observed


def native(ctx, args):
    if getattr(ctx, "dry_run", False):
        return "dry-run"
    manifest = json.loads((ctx.case_dir / "file-open-fixture.json").read_text(encoding="utf-8"))
    filename = args["file"]
    root = Path(manifest["root"]).resolve()
    path = root / filename
    if manifest.get("mode") != "native" or path.resolve().parent != root or path.is_symlink():
        raise StepError("Office package assertions require the native fixture's original path")
    reference = (ctx.case_dir / "large-original.docx" if filename == "128MiB.docx"
                 else TAOFFICE_ASSETS / filename)
    observed = check_package(path, reference, args)
    with (ctx.case_dir / "office-package-readback.jsonl").open("a", encoding="utf-8") as report:
        report.write(json.dumps({"file": filename, "size": path.stat().st_size, "observed": observed}) + "\n")
    return f"Verified {len(observed)} disk package checks in {filename}"
