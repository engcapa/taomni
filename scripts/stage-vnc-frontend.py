"""Add a verified module renderer to a validated signing payload."""
import hashlib
import json
from pathlib import Path
import sys


SCREENSHOT_ASSETS = {
    "worker.min.js", "eng.traineddata.gz", "chi_sim.traineddata.gz",
    "Tesseract-LICENSE.txt", "Tesseract-core-LICENSE.txt",
    *(f"tesseract-core{variant}.wasm{extension}"
      for variant in ("", "-simd", "-lstm", "-simd-lstm") for extension in ("", ".js")),
}


def frontend_files(built: Path, slug: str, *, with_receipt: bool) -> dict[str, Path]:
    if slug not in {"rdp-client", "vnc-client", "mail", "mfa", "screenshot", "sockscap", "tao-browser",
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
    if slug in {"taoffice-word", "taoffice-excel", "taoffice-ppt", "taoffice-pdf"}:
        expected.update({"craft-editor.sandbox.html", "craft-editor.wasm", "Craft-NOTICES.txt"})
    if slug == "taoffice-pdf":
        expected.update({"text-detection.onnx", "text-recognition.onnx"})
    if slug == "taoffice-word":
        expected.update({"legacy-doc.worker.txt", "legacy-office.worker.txt", "doc-converter_bg.wasm", "doc-converter-NOTICES.txt"})
    if slug == "taoffice-ppt":
        expected.update({"legacy-ppt.worker.txt", "legacy-odp.worker.txt", "ppt-converter_bg.wasm", "ppt-converter-NOTICES.txt"})
    if slug == "taoffice-video":
        expected.add("mediabunny-LICENSE.txt")
    if slug == "taoffice-visio":
        expected.update({
            "visio.wasm", "visio-icu.dat", "visio-third-party-notices.txt",
            "drawio-editor.sandbox.html", "drawio-resources.zip", "LICENSE.diagrams-net.txt",
        })
    if slug == "taoffice-image":
        expected.update({"heif.wasm", "heif-third-party-notices.txt"})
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
    if expected != set(files):
        missing = sorted(expected - set(files))
        unexpected = sorted(set(files) - expected)
        raise ValueError(f"Unexpected files in module frontend artifact: missing={missing}; unexpected={unexpected}")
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


def cache_receipt(built: Path, slug: str, key: str, *, verify: bool) -> None:
    """The cache records build inputs and bytes, never an invocation's signing claims."""
    files = frontend_files(built, slug, with_receipt=verify)
    receipt_path = built / "receipt.json"
    if verify:
        files.pop("receipt.json")
    digest = frontend_receipt(files, "", "", slug)
    expected = {"cacheKey": key, "slug": slug,
                "files": digest.get("files", {"index.js": digest["sha256"]})}
    if verify:
        if json.loads(receipt_path.read_text(encoding="utf-8")) != expected:
            raise ValueError("Cached frontend differs from its build inputs or original bytes")
    else:
        receipt_path.write_text(json.dumps(expected) + "\n", encoding="utf-8")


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
    if sys.argv[1] in ("--verify-cache", "--record-cache"):
        operation, folder, key, module = sys.argv[1:]
        cache_receipt(Path(folder), module, key, verify=operation == "--verify-cache")
        sys.exit(0)
    artifact, destination, source_sha, tooling_sha, module = sys.argv[1:]
    root = Path(artifact)
    if destination == "--receipt":
        files = frontend_files(root, module, with_receipt=False)
        (root / "receipt.json").write_text(json.dumps(frontend_receipt(files, source_sha, tooling_sha, module)) + "\n", encoding="utf-8")
    else:
        stage_frontend(root, Path(destination), source_sha, tooling_sha, module)
