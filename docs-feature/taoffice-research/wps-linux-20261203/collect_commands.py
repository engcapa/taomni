"""Index the installed WPS command declarations and menu placements for parity review."""
import argparse
import csv
import gzip
import hashlib
import io
import json
import xml.etree.ElementTree as ET
from pathlib import Path

APPS = {"wps": "word", "et": "excel", "wpp": "ppt", "ufd": "pdf"}
FIELDS = ["app", "resource", "owner", "order", "kind", "command", "label", "office_id",
          "shortcut", "filter", "condition"]


def placements(element, app, resource, owner=""):
    for order, child in enumerate(element, 1):
        identifier = child.get("idQ") or child.get("id") or child.get("ksoCmd")
        if identifier or child.get("text") or child.tag == "shortcut":
            yield [app, resource, owner, order, child.tag, identifier or "", child.get("text", ""),
                   child.get("idMso", ""), child.get("shortcutHint", "") or child.get("key", ""),
                   child.get("filter", ""), child.get("idKey", "")]
        yield from placements(child, app, resource, owner + "/" + (identifier or child.tag))


def collect(root, output):
    output.mkdir(parents=True, exist_ok=True)
    summary = {}
    for directory, app in APPS.items():
        sources = sorted((root / directory).rglob("*.kuip"))
        if not sources:
            raise ValueError(f"No WPS resources for {directory} under {root}")
        digest = hashlib.sha256()
        identifiers = set()
        rows = 0
        contexts = []
        with (output / f"{app}.csv.gz").open("wb") as raw:
            with gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
                with io.TextIOWrapper(compressed, encoding="utf-8", newline="") as stream:
                    writer = csv.writer(stream)
                    writer.writerow(FIELDS)
                    for source in sources:
                        path = source.relative_to(root / directory).as_posix()
                        data = source.read_bytes()
                        digest.update(path.encode() + b"\0" + hashlib.sha256(data).digest())
                        tree = ET.fromstring(data)
                        if path == "PopupMenu.kuip":
                            contexts = [node.get("id") for node in tree.findall("./subcommands/subcommand")]
                        for row in placements(tree, app, path):
                            writer.writerow(row)
                            if row[5]:
                                identifiers.add(row[5])
                            rows += 1
        summary[app] = dict(files=len(sources), rows=rows, identifiers=len(identifiers),
                            sources_sha256=digest.hexdigest(), popup_roots=contexts)
    (output / "resources.json").write_text(json.dumps(summary, ensure_ascii=False, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path("/opt/kingsoft/wps-office/office6/res/commands"))
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    collect(args.root, args.output)
