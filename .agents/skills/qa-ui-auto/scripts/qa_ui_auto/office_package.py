"""Read an Office original from the QA fixture after a real UI save."""
import hashlib
from io import BytesIO
import json
import posixpath
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from .fixtures.file_open_files import TAOFFICE_ASSETS
from .steps import StepError

NS = {
    "w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "wp": "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    "x": "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
    "c": "http://schemas.openxmlformats.org/drawingml/2006/chart",
    "a": "http://schemas.openxmlformats.org/drawingml/2006/main",
    "p": "http://schemas.openxmlformats.org/presentationml/2006/main",
    "r": "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "rel": "http://schemas.openxmlformats.org/package/2006/relationships",
}
STRICT_R = "http://purl.oclc.org/ooxml/officeDocument/relationships"
XML_SPACE = "{http://www.w3.org/XML/1998/namespace}space"


def structure(node, *, normalize_word_text=False):
    attributes = dict(node.attrib)
    text = node.text or ""
    word_text = normalize_word_text and node.tag == f"{{{NS['w']}}}t"
    if word_text and text == text.strip():
        attributes.pop(XML_SPACE, None)
    return (node.tag, sorted(attributes.items()), text if word_text else text.strip(),
            tuple(structure(child, normalize_word_text=normalize_word_text) for child in node))


def _local(tag):
    return tag.rsplit("}", 1)[-1]


def _resolve_target(owner, target):
    if target.startswith("/"):
        return target.lstrip("/")
    return posixpath.normpath(posixpath.join(posixpath.dirname(owner), target))


def _relationships(archive, owner, *, include_external=False):
    parent, name = posixpath.split(owner)
    rel_part = posixpath.join(parent, "_rels", f"{name}.rels") if owner else "_rels/.rels"
    if rel_part not in archive.namelist():
        return []
    root = ET.fromstring(archive.read(rel_part))
    return [node for node in root if _local(node.tag) == "Relationship"
            and (include_external or node.get("TargetMode") != "External")]


def _relationship_graph(archive, part):
    targets = {}
    for rel in _relationships(archive, part, include_external=True):
        identity, kind, target = (rel.get(key) for key in ("Id", "Type", "Target"))
        mode = rel.get("TargetMode", "Internal")
        if not identity or not kind or not target or identity in targets:
            raise StepError(f"{part} has a malformed or duplicated relationship")
        if mode == "Internal":
            target = _resolve_target(part, target)
            if target not in archive.namelist():
                raise StepError(f"{part} references an absent part: {target}")
        targets[identity] = (kind, mode, target)
    if not targets:
        raise StepError(f"{part} has no relationships")
    references = []
    for node in ET.fromstring(archive.read(part)).iter():
        for attribute, identity in node.attrib.items():
            if attribute.startswith((f"{{{NS['r']}}}", f"{{{STRICT_R}}}")):
                if identity not in targets:
                    raise StepError(f"{part} has a dangling relationship: {identity}")
                references.append((node.tag, attribute, targets[identity]))
    return sorted(targets.values()), sorted(references)


def _presentation_slides(archive):
    office_doc = next(
        (_resolve_target("", rel.get("Target", "")) for rel in _relationships(archive, "")
         if (rel.get("Type") or "").endswith("/officeDocument") and rel.get("Target")),
        None,
    )
    if not office_doc or office_doc not in archive.namelist():
        raise StepError("Presentation package is missing an officeDocument relationship")
    pres_root = ET.fromstring(archive.read(office_doc))
    rel_map = {
        rel.get("Id"): _resolve_target(office_doc, rel.get("Target", ""))
        for rel in _relationships(archive, office_doc)
        if rel.get("Id") and rel.get("Target")
    }
    sld_id_lst = next((child for child in pres_root if _local(child.tag) == "sldIdLst"), None)
    if sld_id_lst is None:
        raise StepError(f"{office_doc} is missing p:sldIdLst")
    slides = []
    for index, node in enumerate((child for child in sld_id_lst if _local(child.tag) == "sldId"), 1):
        rid = node.get(f"{{{NS['r']}}}id") or node.get(f"{{{STRICT_R}}}id")
        part = rel_map.get(rid)
        if not rid or not part or part not in archive.namelist():
            raise StepError(f"Slide {index} references missing relationship {rid!r}")
        notes_part = next(
            (_resolve_target(part, rel.get("Target", "")) for rel in _relationships(archive, part)
             if (rel.get("Type") or "").endswith("/notesSlide") and rel.get("Target")),
            None,
        )
        slides.append({"index": index, "relationship_id": rid, "part": part, "notes_part": notes_part})
    return slides


def _check_slides(out, args, observed):
    if "slide_count" not in args and "slides" not in args:
        return
    ordered = _presentation_slides(out)
    if "slide_count" in args:
        expected_count = args["slide_count"]
        if len(ordered) != expected_count:
            raise StepError(f"Presentation slide count: expected {expected_count}, found {len(ordered)}")
        observed.append({"slide_count": len(ordered), "order": [item["part"] for item in ordered]})
    for check in args.get("slides", []):
        index = check["index"]
        if index < 1 or index > len(ordered):
            raise StepError(f"Slide {index} out of range (presentation has {len(ordered)} slides)")
        entry = ordered[index - 1]
        part = entry["part"]
        root = ET.fromstring(out.read(part))
        detail = {"slide": index, "part": part}
        if "object_order" in check:
            tree = root.find("p:cSld/p:spTree", NS)
            if tree is None:
                raise StepError(f"Slide {index} ({part}) is missing its shape tree")
            drawables = {"sp", "pic", "grpSp", "graphicFrame", "cxnSp", "contentPart"}
            order = []
            for child in tree:
                if _local(child.tag) in drawables:
                    identity = child.find("*/p:cNvPr", NS)
                    order.append(identity.get("id") if identity is not None else None)
            if order != check["object_order"]:
                raise StepError(f"Slide {index} ({part}) object order: expected {check['object_order']}, found {order}")
            detail["object_order"] = order
        if "hidden" in check:
            show = root.get("show")
            is_hidden = show in ("0", "false")
            expected_hidden = check["hidden"]
            if expected_hidden:
                if show != "0":
                    raise StepError(f"Slide {index} ({part}) @show: expected '0', found {show!r}")
            elif is_hidden or show not in (None, "1", "true"):
                raise StepError(f"Slide {index} ({part}) @show: expected visible, found {show!r}")
            detail["show"] = show
            detail["hidden"] = is_hidden
        if "notes" in check:
            notes_part = entry["notes_part"]
            if notes_part is None:
                values = []
            else:
                notes_root = ET.fromstring(out.read(notes_part))
                values = ["".join(node.itertext()) for node in notes_root.findall(".//p:sp[p:txBody]/p:txBody/a:p/a:r/a:t", NS)]
            if values != check["notes"]:
                raise StepError(f"Slide {index} ({part}) notes ({notes_part}): expected {check['notes']!r}, found {values!r}")
            detail["notes_part"] = notes_part
            detail["notes"] = values
        for xml_check in check.get("xml", []):
            query = xml_check["xpath"]
            values = ["".join(node.itertext()) for node in root.findall(query, NS)]
            if values != xml_check["values"]:
                raise StepError(f"Slide {index} ({part}) {query}: expected {xml_check['values']!r}, found {values!r}")
            detail.setdefault("xml", []).append({"xpath": query, "values": values})
        for count_check in check.get("node_counts", []):
            query = count_check["xpath"]
            actual = len(root.findall(query, NS))
            if actual != count_check["count"]:
                raise StepError(f"Slide {index} ({part}) {query}: expected {count_check['count']} nodes, found {actual}")
            detail.setdefault("node_counts", []).append({"xpath": query, "count": actual})
        observed.append(detail)


def _check_shared_string_cells(archive, checks, observed):
    if not checks:
        return
    entries = ET.fromstring(archive.read("xl/sharedStrings.xml")).findall("x:si", NS)
    for check in checks:
        part, address = check["part"], check["cell"]
        root = ET.fromstring(archive.read(part))
        cells = [node for node in root.findall("x:sheetData/x:row/x:c", NS) if node.get("r") == address]
        if len(cells) != 1 or cells[0].get("t") != "s":
            raise StepError(f"{part} {address}: expected one shared string cell")
        index = cells[0].findtext("x:v", default="", namespaces=NS)
        if not index.isdecimal() or int(index) >= len(entries):
            raise StepError(f"{part} {address}: invalid shared string index {index!r}")
        entry = entries[int(index)]
        value = "".join(node.text or "" for node in entry.findall("x:t", NS) + entry.findall("x:r/x:t", NS))
        if value != check["text"]:
            raise StepError(f"{part} {address}: expected {check['text']!r}, found {value!r}")
        observed.append({"part": part, "cell": address, "text": value})


def check_package(saved, reference, args):
    observed = []
    with ZipFile(saved) as out, ZipFile(reference) as src:
        _check_shared_string_cells(out, args.get("shared_string_cells"), observed)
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
            normalize = check.get("normalize_word_text", False)
            if not before or ([structure(node, normalize_word_text=normalize) for node in before]
                              != [structure(node, normalize_word_text=normalize) for node in after]):
                raise StepError(f"Changed or missing original nodes in {part}: {query}")
            observed.append({"part": part, "xpath": query, "preserved": len(after)})
        for part in args.get("preserve_relationships", []):
            before, after = _relationship_graph(src, part), _relationship_graph(out, part)
            if before != after:
                raise StepError(f"Changed relationship targets or references in {part}: {after!r}")
            observed.append({"part": part, "relationships": len(after[0]), "references": len(after[1])})
        for check in args.get("attributes", []):
            part, query, name, expected = (check["part"], check["xpath"], check["name"], check["value"])
            nodes = ET.fromstring(out.read(part)).findall(query, NS)
            values = [node.get(name) for node in nodes]
            if values != [expected] * len(nodes) or not nodes:
                raise StepError(f"{part} {query} @{name}: expected {expected!r}, found {values!r}")
            observed.append({"part": part, "xpath": query, "name": name, "value": expected})
        _check_slides(out, args, observed)
        for check in args.get("xml", []):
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
    observed = check_package(path, reference_for(ctx, args, path), args)
    record_readback(ctx, filename, path.stat().st_size, observed)
    return f"Verified {len(observed)} disk package checks in {filename}"


def reference_for(ctx, args, saved):
    reference_name = args.get("reference")
    if reference_name is None and any(args.get(key) for key in ("preserve_parts", "preserve_xml", "preserve_relationships")):
        reference_name = args["file"]
    if reference_name is None:
        return saved
    if Path(reference_name).name != reference_name:
        raise StepError("Office reference must be a fixture file name")
    return (ctx.case_dir / "large-original.docx" if reference_name == "128MiB.docx"
            else TAOFFICE_ASSETS / reference_name)


def record_readback(ctx, filename, size, observed):
    with (ctx.case_dir / "office-package-readback.jsonl").open("a", encoding="utf-8") as report:
        report.write(json.dumps({"file": filename, "size": size, "observed": observed}) + "\n")


def browser(ctx, args):
    manifest = json.loads((ctx.case_dir / "file-open-fixture.json").read_text(encoding="utf-8"))
    filename = args["file"]
    if manifest.get("mode") != "browser" or Path(filename).name != filename:
        raise StepError("Office package assertions require a browser fixture original")
    content = ctx.page.evaluate("""async (path) => {
        const { vfsReadBytes } = await import('/src/stubs/localVfs.ts');
        return Array.from(new Uint8Array(await vfsReadBytes(path)));
    }""", f"{manifest['root']}/{filename}")
    data = bytes(content)
    observed = check_package(BytesIO(data), reference_for(ctx, args, BytesIO(data)), args)
    record_readback(ctx, filename, len(data), observed)
