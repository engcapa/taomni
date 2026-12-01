"""Collect license declarations and bundled notices from the locked Cargo graph."""

import json
from pathlib import Path
import sys


def license_files(package: dict) -> list[Path]:
    folder = Path(package["manifest_path"]).parent
    declared = package.get("license_file")
    if declared:
        explicit = [folder / declared]
    else:
        explicit = []
    while True:
        notices = [
            path for path in folder.iterdir()
            if path.is_file() and path.name.upper().startswith(("LICENSE", "COPYING", "NOTICE"))
            and path.suffix not in (".rs", ".toml")
        ]
        if notices or not package["source"].startswith("git+") or (folder / ".git").exists():
            return sorted(set(explicit + notices))
        folder = folder.parent


def collect(metadata: Path, output: Path) -> None:
    packages = json.loads(metadata.read_text(encoding="utf-8"))["packages"]
    written = set()
    with output.open("w", encoding="utf-8", newline="\n") as text:
        text.write("TaOffice PDF native host dependency licenses\n")
        for package in sorted(packages, key=lambda item: (item["name"], item["version"])):
            if not package["source"]:
                continue
            name, version = package["name"], package["version"]
            source = package["source"]
            if source.startswith("registry+"):
                source = f"https://crates.io/crates/{name}/{version}"
            text.write(f"\n{name} {version} ({package['license'] or package['license_file']})\n{source}\n")
            for path in license_files(package):
                if path in written:
                    continue
                rendered = path.read_text(encoding="utf-8-sig")
                text.write(f"\n{path.name}\n{rendered}\n")
                written.add(path)


if __name__ == "__main__":
    collect(*(Path(value) for value in sys.argv[1:]))
