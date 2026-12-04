"""Extract one pinned upstream web release into an ephemeral build directory."""
import hashlib
from pathlib import Path
import sys
from zipfile import ZipFile

RELEASES = {
    "wordcraft": ("0.19.1", "4124c4979e85619f00c12129b87164c841befeffafd752ab07cfe6ddc02a051a"),
    "gridcraft": ("0.20.0", "0ae1cc078775c692fcdb1f034367024d56f41cd143d9e47086f1b63796f07e4e"),
    "deckcraft": ("0.20.0", "43df09982a8472b7abf3519b9018c049f3b5024e77f7983ed7fd9644860e0551"),
}

if __name__ == "__main__":
    app, archives, directory = sys.argv[1:]
    version, expected = RELEASES[app]
    stem = f"{app}-web-{version}"
    archive = Path(archives) / (stem + ".zip")
    with archive.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise ValueError(f"Unexpected SHA-256 for {archive.name}")
    with ZipFile(archive) as release:
        release.extractall(directory)
    print(Path(directory) / stem)
