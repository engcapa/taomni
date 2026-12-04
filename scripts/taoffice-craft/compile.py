"""Build the editor and its matching JS bindings from the pinned, patched source."""

import os
from pathlib import Path
import subprocess
import sys

REVISIONS = {
    "wordcraft": "5d658dc033f3139926839bffd6ae0eef558c210c",
    "gridcraft": "fc9fd456b70041e7beced6d295085b83349c3ea3",
    "deckcraft": "99f845c691382f9d6e38d224cd19b617ac49096d",
    "pdfcraft": "1955e5635f37405e001a086eb00f06762d3296a7",
}


def compile_editor(app, work):
    revision = REVISIONS[app]
    patch = Path(__file__).resolve().parent / "patches" / (app + ".patch")
    local = os.environ.get("TAOFFICE_CRAFT_SOURCES")
    source = Path(local) / app if local else work / app
    if not local:
        source.mkdir()
        subprocess.run(["git", "init", "--quiet"], cwd=source, check=True)
        upstream = f"https://github.com/storytold/{app}.git"
        subprocess.run(["git", "fetch", "--depth=1", upstream, revision], cwd=source, check=True)
        subprocess.run(["git", "checkout", "--quiet", "--detach", revision], cwd=source, check=True)
        subprocess.run(["git", "apply", str(patch)], cwd=source, check=True)

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=source)

    if (git("rev-parse", "HEAD").decode().strip() != revision
            or git("diff", "--no-ext-diff", "--no-color", "--abbrev=7", "HEAD") != patch.read_bytes()
            or git("ls-files", "--others", "--exclude-standard").strip()):
        raise RuntimeError(f"{app} source differs from its pinned revision and menu patch")
    if subprocess.check_output(["wasm-bindgen", "--version"]).strip() != b"wasm-bindgen 0.2.129":
        raise RuntimeError("Install wasm-bindgen-cli 0.2.129 to match the Craft Cargo.lock")

    target = Path(os.environ.get("CARGO_TARGET_DIR", work / "target")).resolve()
    binary = app + "-web"
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", "wasm32-unknown-unknown",
                    "-p", binary, "--target-dir", str(target)], cwd=source, check=True)
    bindings = work / "bindings"
    subprocess.run(["wasm-bindgen", "--target", "web", "--out-name", "editor", "--out-dir", str(bindings),
                    str(target / "wasm32-unknown-unknown" / "release" / (binary + ".wasm"))], check=True)


if __name__ == "__main__":
    compile_editor(sys.argv[1], Path(sys.argv[2]).resolve())
