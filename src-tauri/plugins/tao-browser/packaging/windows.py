"""Stage a public-only Windows x64 payload. This process never sees a signing key."""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import stat
import struct
import tempfile

MODULE = Path(__file__).resolve().parents[1]
ROOT = MODULE.parents[2]
HOST = "taomni-plugin-tao-browser.exe"
PLATFORM = "windows-x86_64"
INDEX = "e1c2e9e9398ddd4f47a15bcdc42dc7c6c62c8c77ffff57c2983f01a0f5e32d2a"


def require(value: bool, message: str) -> None:
    if not value:
        raise ValueError(message)


def regular(path: Path, *, directory: bool = False) -> None:
    info = path.lstat()
    kind = stat.S_ISDIR if directory else stat.S_ISREG
    require(kind(info.st_mode) and path.absolute() == path.resolve(strict=True)
            and not getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT,
            f"unexpected file type or indirect path {path.name}")


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def public_index(runtime: Path) -> bytes:
    regular(runtime, directory=True)
    files = {}
    for path in runtime.iterdir():
        if path.name == "locales":
            regular(path, directory=True)
            children = list(path.iterdir())
        else:
            children = [path]
        for file in children:
            regular(file)
            name = file.relative_to(runtime).as_posix()
            files[name] = {"bytes": file.stat().st_size, "sha256": digest(file)}
    raw = json.dumps({"cef": "158.0.7", "files": files},
                     separators=(",", ":"), sort_keys=True).encode()
    require(len(files) == 236 and hashlib.sha256(raw).hexdigest() == INDEX,
            "CEF runtime differs from the approved Windows inventory")
    return raw


def public_manifest(rehearsal: bool) -> dict:
    data = json.loads((MODULE / "module.json").read_bytes())
    require(data["slug"] == "tao-browser" and data["entry"]["host"] == HOST[:-4],
            "unexpected browser host declaration")
    if rehearsal and data["status"] == "provisional":
        require(data["permissions"] == ["fs.dataDir"], "unexpected provisional rights")
        data.update(status="stable", platforms=[PLATFORM], minCoreVersion="0.6.16",
                    description="Browse public websites with isolated identities, bookmarks and proxy settings.")
        data["permissions"].append("network.egress")
    require(data["status"] == "stable" and (data["platforms"] == ["linux-aarch64", "windows-aarch64", "linux-x86_64", "windows-x86_64", "darwin-aarch64", "darwin-x86_64"] or (rehearsal and data["platforms"] == [PLATFORM]))
            and data["permissions"] == ["fs.dataDir", "network.egress"],
            "Windows release declaration is still provisional")
    data["entry"]["host"] = HOST
    return data


def host_bytes(host: Path) -> bytes:
    regular(host)
    require(host.name == HOST and host.stat().st_size < 128 * 1024 * 1024, "invalid host")
    image = host.read_bytes()
    require(len(image) > 64 and image[:2] == b"MZ", "missing Windows image")
    offset, = struct.unpack_from("<I", image, 60)
    require(image[offset:offset+6] == b"PE\0\0\x64\x86" and INDEX.encode() in image,
            "build the x64 host with windows-cef-release")
    return image


def add_runtime(runtime: Path, payload: Path, *, rehearsal: bool = False) -> None:
    """The release workflow attaches the verified frontend later in the signing job."""
    regular(payload, directory=True)
    regular(payload / "module.json")
    require(json.loads((payload / "module.json").read_bytes()) == public_manifest(rehearsal),
            "unexpected staged browser declaration")
    host_bytes(payload / HOST)
    raw = public_index(runtime)
    (payload / "runtime").mkdir()
    (payload / "runtime" / "locales").mkdir()
    for name in json.loads(raw)["files"]:
        source = runtime / name
        regular(source)
        target = payload / "runtime" / name
        with target.open("xb") as dest, source.open("rb") as origin:
            shutil.copyfileobj(origin, dest)
    require(public_index(payload / "runtime") == raw, "runtime changed during staging")
    with (payload / "cef-index.json").open("xb") as index:
        index.write(raw)


def stage(runtime: Path, host: Path, output: Path, rehearsal: bool) -> None:
    if rehearsal:
        private = (ROOT / "qa-ui-auto-report" / "_local").resolve(strict=True)
        require(output.resolve().is_relative_to(private), "rehearsal must remain in the local QA workspace")
    declaration = public_manifest(rehearsal)
    renderer = MODULE / "dist" / "frontend" / "index.js"
    regular(renderer)
    require(renderer.stat().st_size > 0, "empty release renderer")
    image = host_bytes(host)
    require(not output.exists() and not output.is_symlink(), "destination already exists")
    output.parent.mkdir(parents=True, exist_ok=True)
    regular(output.parent, directory=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        staging = Path(tmp) / "payload"
        (staging / "frontend").mkdir(parents=True)
        (staging / HOST).write_bytes(image)
        shutil.copyfile(renderer, staging / "frontend" / "index.js")
        (staging / "module.json").write_bytes(json.dumps(declaration, indent=2).encode() + b"\n")
        add_runtime(runtime, staging, rehearsal=rehearsal)
        staging.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", type=Path, required=True)
    parser.add_argument("--host", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--attach", type=Path, help="existing unsigned release payload")
    parser.add_argument("--rehearsal", action="store_true",
                        help="exercise the public manifest shape in an isolated unsigned staging directory")
    args = parser.parse_args()
    if args.attach and not (args.host or args.output or args.rehearsal):
        add_runtime(args.runtime.absolute(), args.attach.absolute())
    elif not args.attach and args.host and args.output:
        stage(args.runtime.absolute(), args.host.absolute(), args.output.absolute(), args.rehearsal)
    else:
        parser.error("choose --attach or --host and --output")
    print(json.dumps({"platform": PLATFORM, "inventory": INDEX, "rehearsal": args.rehearsal,
                      "signed": False}))
