"""Add a verified module renderer to a validated signing payload."""
import hashlib
import json
import re
from pathlib import Path
import sys


SCREENSHOT_ASSETS = {
    "worker.min.js", "eng.traineddata.gz", "chi_sim.traineddata.gz",
    "Tesseract-LICENSE.txt", "Tesseract-core-LICENSE.txt",
    *(f"tesseract-core{variant}.wasm{extension}"
      for variant in ("", "-simd", "-lstm", "-simd-lstm") for extension in ("", ".js")),
}


def frontend_files(built: Path, slug: str, *, with_receipt: bool) -> dict[str, Path]:
    if slug not in {"rdp-client", "vnc-client", "mail", "mfa", "screenshot", "sockscap",
                    "rdp-server", "vnc-server", "servers", "taoffice-pdf", "taoffice-excel", "taoffice-word", "taoffice-project", "taoffice-video",
                    "taoffice-ppt", "taoffice-visio", "taoffice-image", "calculator"}:
        raise ValueError("Unexpected module")
    expected = {"index.js"}
    directories = set()
    if slug == "calculator":
        expected.add("Decimal.js-LICENSE.md")
    if slug == "screenshot":
        directories.add("screenshot-ocr")
        expected.add("recorder.js")
        expected.update(f"screenshot-ocr/{name}" for name in SCREENSHOT_ASSETS)
    if slug == "taoffice-pdf":
        directories.update({"pdfjs", "pdfjs/cmaps", "pdfjs/iccs", "pdfjs/standard_fonts", "pdfjs/wasm"})
        expected.update({"pdfjs/LICENSE", "pdfjs/pdf.worker.mjs", "pdf-lib-LICENSE.md"})
    if slug in {"taoffice-excel", "taoffice-ppt", "taoffice-word"}:
        directories.add("BetterOffice-LICENSES")
        # Local Craft candidates carry the complete pinned editor and redistribution notices.
        craft = {"craft-editor.sandbox.html", "craft-editor.wasm", "Craft-NOTICES.txt"}
        if any((built / name).exists() for name in craft):
            expected.update(craft)
        expected.update({
            "BetterOffice-LICENSE",
            "BetterOffice-LICENSES/MIT-ruzstd.txt", "BetterOffice-LICENSES/MIT-twox-hash.txt",
            "BetterOffice-LICENSES/MIT-wuff.txt",
        })
    if slug == "taoffice-excel":
        expected.update({"workbook.worker.txt", "xlsx-wasm.wasm"})
    if slug == "taoffice-video":
        expected.add("mediabunny-LICENSE.txt")
    if slug == "taoffice-ppt":
        expected.update({"slide-engine.js", "slide-engine.sandbox.html", "PPTXViewJS-LICENSE.txt", "Chart.js-LICENSE.txt",
                         "JSZip-LICENSE.txt", "PptxGenJS-LICENSE.txt", "OfficeParser-LICENSE.txt",
                         "legacy-ppt.worker.txt", "legacy-odp.worker.txt", "ppt-converter_bg.wasm", "ppt-converter-NOTICES.txt",
                         "slide-structure.worker.txt", "presentation-wasm.wasm"})
    if slug == "taoffice-visio":
        expected.update({
            "visio.wasm", "visio-icu.dat", "visio-third-party-notices.txt",
            "drawio-editor.sandbox.html", "drawio-resources.zip", "LICENSE.diagrams-net.txt",
        })
    if slug == "taoffice-image":
        expected.update({"heif.wasm", "heif-third-party-notices.txt"})
    if slug == "taoffice-word":
        expected.update({"legacy-doc.worker.txt", "legacy-office.worker.txt", "doc-converter_bg.wasm",
                         "doc-converter-NOTICES.txt", "OfficeParser-LICENSE.txt", "JSZip-LICENSE.txt", "RTF.js-LICENSE.txt", "wordEngine.worker.txt", "word-edit.wasm",
                         "BetterOffice-fonts-NOTICES.txt", "Word-NotoCJK-LICENSE.txt", "word-font-cjk.otf",
                         *(f"word-font-{style}.ttf" for style in ("normal", "bold", "italic", "bold-italic"))})
    if with_receipt:
        expected.add("receipt.json")
    files = {}
    for path in built.rglob("*"):
        name = path.relative_to(built).as_posix()
        if path.is_symlink() or (path.is_dir() and name not in directories):
            raise ValueError("Unexpected path in module frontend artifact")
        if path.is_dir():
            continue
        if not path.is_file():
            raise ValueError("Unexpected file in module frontend artifact")
        files[name] = path
    pdf_asset = re.compile(
        r"pdfjs/(cmaps|iccs|standard_fonts|wasm)/(?:LICENSE[\w.-]*|[\w.-]+\.(?:bcmap|icc|pfb|ttf|wasm|js))",
        re.ASCII,
    )
    extra = set(files) - expected
    if not expected <= set(files) or (
        extra and (slug != "taoffice-pdf" or any(not pdf_asset.fullmatch(name) for name in extra))
    ):
        raise ValueError("Unexpected files in module frontend artifact")
    return files


def frontend_receipt(files: dict[str, Path], source: str, tooling: str, slug: str) -> dict:
    digests = {}
    for name, artifact in sorted(files.items()):
        with artifact.open("rb") as stream:
            digests[name] = hashlib.file_digest(stream, "sha256").hexdigest()
        if artifact.stat().st_size == 0:
            raise ValueError("Empty module frontend file")
    receipt = {"sourceSha": source, "toolingSha": tooling, "slug": slug, "sha256": digests["index.js"]}
    if slug in {"calculator", "screenshot", "taoffice-pdf", "taoffice-excel", "taoffice-video", "taoffice-ppt", "taoffice-visio", "taoffice-image", "taoffice-word"}:
        receipt["files"] = digests
    return receipt


def stage_frontend(built: Path, payload: Path, source: str, tooling: str, slug: str) -> None:
    files = frontend_files(built, slug, with_receipt=True)
    receipt = json.loads(files.pop("receipt.json").read_text(encoding="utf-8"))
    if receipt != frontend_receipt(files, source, tooling, slug):
        raise ValueError("Frontend receipt does not match the selected source and entry bytes")
    manifest = json.loads((payload / "module.json").read_text(encoding="utf-8"))
    if manifest["slug"] != slug or manifest["entry"]["frontend"] != "frontend/index.js":
        raise ValueError("Frontend path differs from the approved module manifest")
    frontend = payload / "frontend"
    frontend.mkdir()
    for name, artifact in files.items():
        destination = frontend / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(artifact.read_bytes())


if __name__ == "__main__":
    artifact, destination, source_sha, tooling_sha, module = sys.argv[1:]
    root = Path(artifact)
    if destination == "--receipt":
        files = frontend_files(root, module, with_receipt=False)
        (root / "receipt.json").write_text(json.dumps(frontend_receipt(files, source_sha, tooling_sha, module)) + "\n", encoding="utf-8")
    else:
        stage_frontend(root, Path(destination), source_sha, tooling_sha, module)
