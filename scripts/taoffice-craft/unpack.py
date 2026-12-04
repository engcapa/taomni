"""Resolve a pinned web release for a build. Installed editors run offline."""
import hashlib
import os
from pathlib import Path
import shutil
import sys
import tempfile
import urllib.request
from zipfile import ZipFile

RELEASES = {
    "wordcraft": ("0.19.1", "4124c4979e85619f00c12129b87164c841befeffafd752ab07cfe6ddc02a051a"),
    "gridcraft": ("0.20.0", "0ae1cc078775c692fcdb1f034367024d56f41cd143d9e47086f1b63796f07e4e"),
    "deckcraft": ("0.20.0", "43df09982a8472b7abf3519b9018c049f3b5024e77f7983ed7fd9644860e0551"),
    "pdfcraft": ("0.23.2", "b5e754838b000e4ad1633cfe9f73b268a3a1dc905ffcfbfdbadd530c9358dedb"),
}


def verify(path, expected):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise ValueError(f"Unexpected SHA-256 for {path.name}")


def unpack(app, directory):
    version, expected = RELEASES[app]
    stem = f"{app}-web-{version}"
    supplied = os.environ.get("TAOFFICE_CRAFT_ARCHIVES")
    cache = Path(supplied) if supplied else Path(os.getenv("XDG_CACHE_HOME", Path.home() / ".cache")) / "taoffice-craft"
    archive = cache / (stem + ".zip")
    if not supplied and not archive.exists():
        cache.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=cache) as temp:
            path = Path(temp) / archive.name
            url = f"https://github.com/storytold/{app}/releases/download/v{version}/{archive.name}"
            with urllib.request.urlopen(url, timeout=120) as response, path.open("wb") as file:
                shutil.copyfileobj(response, file)
            verify(path, expected)
            path.replace(archive)
    verify(archive, expected)
    with ZipFile(archive) as release:
        release.extractall(directory)
    return Path(directory) / stem


if __name__ == "__main__":
    print(unpack(*sys.argv[1:]))
