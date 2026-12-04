"""Stage the pinned, offline diagrams.net editor resources for the Visio module."""

import hashlib
import os
from pathlib import Path
import shutil
import sys
import tarfile
import tempfile
import urllib.request
import zipfile


REVISION = "22173aeefc0fb7a5145f255b5536ca54fe775e92"
SHA256 = "4ed03f1a010a81233e90c7558cf34aefba1cd0c18972649b5abd6f4eb863e98a"
ROOT = f"drawio-{REVISION}"
WEB = f"{ROOT}/src/main/webapp/"
SCRIPTS = (
    "js/app.min.js", "js/extensions.min.js", "js/shapes-14-6-5.min.js",
    "js/stencils.min.js",
)
ASSET_FOLDERS = ("images/", "img/", "mxgraph/images/", "mxgraph/css/", "styles/", "resources/", "shapes/", "stencils/", "templates/")
ASSET_EXTENSIONS = {".css", ".gif", ".jpeg", ".jpg", ".png", ".svg", ".ttf", ".woff", ".woff2", ".xml", ".txt"}


def archive_in(cache):
    if "TAOMNI_DRAWIO_ARCHIVE" in os.environ:
        return Path(os.environ["TAOMNI_DRAWIO_ARCHIVE"])
    cached = cache / f"{REVISION}.tar.gz"
    if not cached.is_file():
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as partial:
            path = Path(partial.name)
            try:
                url = f"https://codeload.github.com/jgraph/drawio/tar.gz/{REVISION}"
                with urllib.request.urlopen(url, timeout=90) as response:
                    shutil.copyfileobj(response, partial)
                partial.close()
                verify(path)
                path.replace(cached)
            finally:
                path.unlink(missing_ok=True)
    return cached


def verify(path):
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != SHA256:
            raise ValueError(f"Incorrect diagrams.net archive digest: {path}")


def build(cache, output):
    cache.mkdir(parents=True, exist_ok=True)
    source = archive_in(cache)
    verify(source)
    with tarfile.open(source, mode="r|gz") as archive, zipfile.ZipFile(
        output / "drawio-resources.zip", mode="w", compression=zipfile.ZIP_DEFLATED,
    ) as bundle:
        found = set()
        for entry in archive:
            if not entry.isfile():
                continue
            if entry.name == f"{ROOT}/LICENSE":
                (output / "LICENSE.diagrams-net.txt").write_bytes(archive.extractfile(entry).read())
                continue
            if not entry.name.startswith(WEB):
                continue
            name = entry.name[len(WEB):]
            if name in SCRIPTS:
                found.add(name)
                (output / Path(name).name).write_bytes(archive.extractfile(entry).read())
            elif name.startswith(ASSET_FOLDERS) and Path(name).suffix.lower() in ASSET_EXTENSIONS:
                info = zipfile.ZipInfo(name)
                info.compress_type = zipfile.ZIP_DEFLATED
                bundle.writestr(info, archive.extractfile(entry).read())
        if found != set(SCRIPTS):
            raise ValueError(f"Missing diagrams.net editor sources: {set(SCRIPTS) - found}")


if __name__ == "__main__":
    build(*(Path(argument) for argument in sys.argv[1:]))
