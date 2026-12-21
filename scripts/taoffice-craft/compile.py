"""Build the editor and its matching JS bindings from the pinned, patched source."""

import os
from pathlib import Path
import re
import subprocess
import sys

REVISIONS = {
    "wordcraft": "5d658dc033f3139926839bffd6ae0eef558c210c",
    "gridcraft": "fc9fd456b70041e7beced6d295085b83349c3ea3",
    "deckcraft": "120812fdc57220bdd7124ff2e56af625491f36b1",
    "pdfcraft": "1955e5635f37405e001a086eb00f06762d3296a7",
}

_INDEX_LINE = re.compile(r"^(index )([0-9a-f]+)\.\.([0-9a-f]+)(.*)$", re.MULTILINE)


def normalize_diff_index_lines(value: bytes) -> bytes:
    """Ignore Git's variable-length object abbreviations in patch metadata."""
    text = value.decode()
    return _INDEX_LINE.sub(r"\1<old>..<new>\4", text).encode()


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
        subprocess.run(["git", "apply", "--index", str(patch)], cwd=source, check=True)

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=source)

    if (git("rev-parse", "HEAD").decode().strip() != revision
            or normalize_diff_index_lines(git("diff", "--no-ext-diff", "--no-color", "--abbrev=7", "HEAD"))
            != normalize_diff_index_lines(patch.read_bytes())
            or git("ls-files", "--others", "--exclude-standard").strip()):
        raise RuntimeError(f"{app} source differs from its pinned revision and menu patch")
    if subprocess.check_output(["wasm-bindgen", "--version"]).strip() != b"wasm-bindgen 0.2.129":
        raise RuntimeError("Install wasm-bindgen-cli 0.2.129 to match the Craft Cargo.lock")

    environment = os.environ.copy()
    # Limit LLVM inlining and code expansion for the Wasm loaded by each editor.
    # The native WebView validates and compiles this code on a cold open.
    environment["CARGO_PROFILE_RELEASE_OPT_LEVEL"] = "s"
    environment["TAOFFICE_UI_FONT"] = str(patch.parent.parent / "fonts" / "DroidSansFallback-CraftUI.ttf")
    locale_pin = source / "craft-i18n.rev"
    if locale_pin.exists():
        revision = locale_pin.read_text().strip()
        dictionaries = Path(local) / ("i18n-" + app) if local else work / "craft-i18n"
        if not dictionaries.exists():
            dictionaries.mkdir()
            subprocess.run(["git", "init", "-q"], cwd=dictionaries, check=True)
            subprocess.run(["git", "fetch", "--depth=1", "https://github.com/storytold/craft-i18n.git", revision], cwd=dictionaries, check=True)
            subprocess.run(["git", "checkout", "-q", "--detach", revision], cwd=dictionaries, check=True)
        current = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=dictionaries, text=True).strip()
        changes = subprocess.check_output(["git", "status", "--porcelain"], cwd=dictionaries)
        if current != revision or changes:
            raise RuntimeError(f"{app} requires the unmodified craft-i18n dictionary {revision}")
        environment["CRAFT_I18N_DIR"] = str(dictionaries.resolve())
        notices = [dictionaries / name for name in ("LICENSE-APACHE", "LICENSE-MIT", "ATTRIBUTION.md")]
        (work / "i18n-notices.txt").write_text("\n".join(path.read_text() for path in notices))
    target = Path(os.environ.get("CARGO_TARGET_DIR", work / "target")).resolve()
    binary = app + "-web"
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", "wasm32-unknown-unknown",
                    "-p", binary, "--target-dir", str(target)], cwd=source, env=environment, check=True)
    bindings = work / "bindings"
    subprocess.run(["wasm-bindgen", "--target", "web", "--remove-name-section",
                    "--out-name", "editor", "--out-dir", str(bindings),
                    str(target / "wasm32-unknown-unknown" / "release" / (binary + ".wasm"))], check=True)


if __name__ == "__main__":
    compile_editor(sys.argv[1], Path(sys.argv[2]).resolve())
