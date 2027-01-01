"""Stage the pinned x64 CEF 158 runtime for the isolated Tao Browser package.

This entry never runs Windows signing tools, modifies a trust store or publishes
a module. Package signatures and installed activation are separate steps.
"""
from pathlib import Path
import hashlib
import json
import shutil
import socket
import struct
from contextlib import ExitStack

from candidate import WORK, check_bootstrap, check_tree, identity, require, runtime_map

STAGE = WORK.parent / "bv2-workbench"
BUILD = WORK.parent / "bv2-product-win158"
INPUT = "108ddf43621e0d5924e2ae75cc48ce0bd23b9cf6745af15a68d9bf5f5ca204b3"
NAMES = "7ca2d707e2876a033c4fbfb3f468790e79873529a23e7cda208ff0a1a337ddb6"


def canonical(value):
    return json.dumps(value, separators=(",", ":"), sort_keys=True).encode()


def local_ports(prior):
    ports = {}
    with ExitStack() as stack:
        for name in ("site", "proxy", "tls", "reject"):
            sock = stack.enter_context(socket.socket())
            sock.bind(("127.0.0.1", prior.get(name, 0)))
            ports[name] = sock.getsockname()[1]
    return ports


def unsigned(path: Path):
    """The release owner keeps the locally built images unsigned."""
    with path.open("rb") as f:
        header = f.read(64)
        require(header[:2] == b"MZ", "missing Windows image")
        f.seek(struct.unpack_from("<I", header, 60)[0])
        pe = f.read(24 + 160)
        require(pe[:4] == b"PE\0\0" and struct.unpack_from("<H", pe, 4)[0] == 0x8664
                and struct.unpack_from("<H", pe, 24)[0] == 0x20b
                and struct.unpack_from("<II", pe, 24 + 112 + 32) == (0, 0),
                "expected unsigned x64 PE32+ image")


def stage():
    source = WORK / "input"
    require(source.resolve() == source and BUILD.resolve() == BUILD, "unverified source directory")
    inventory = {p.relative_to(source).as_posix(): identity(p) for p in source.rglob("*") if p.is_file()}
    require(hashlib.sha256(canonical(inventory)).hexdigest() == INPUT, "CEF 158 input differs")
    check_tree(source, inventory)
    client = BUILD / "taomni_browser.dll"
    unsigned(client)
    mapping = runtime_map(inventory)
    payload = {name: source / origin for origin, name in mapping.items()}
    payload["taomni_browser.exe"] = payload.pop("taomni_cef_qa.exe")
    payload["taomni_browser.dll"] = client
    check_bootstrap(payload["taomni_browser.exe"])
    require(hashlib.sha256("\n".join(sorted(payload)).encode()).hexdigest() == NAMES,
            "unexpected Windows payload")
    current = STAGE / "cef-index.json"
    if not STAGE.exists():
        STAGE.mkdir()
    require(STAGE.resolve() == STAGE, "linked workbench staging")
    target = STAGE / "runtime"
    if current.exists():
        prior = json.loads(current.read_bytes())
        check_tree(target, prior["files"])
        require(all(prior["files"].get(name) == identity(original)
                    for name, original in payload.items() if name != "taomni_browser.dll"),
                "unexpected vendor input change")
        ports = local_ports(prior)
        pending = STAGE / "new-client"
        with pending.open("xb") as out, client.open("rb") as src:
            shutil.copyfileobj(src, out)
        pending.replace(target / "taomni_browser.dll")
    else:
        ports = local_ports({})
        target.mkdir()
        for name, original in payload.items():
            dst = target / name
            dst.parent.mkdir(exist_ok=True)
            require(dst.parent.resolve() == dst.parent, "linked workbench entry")
            with dst.open("xb") as out, original.open("rb") as src:
                shutil.copyfileobj(src, out)
    entries = {name: identity(original) for name, original in payload.items()}
    check_tree(target, entries)
    index = canonical({"cef": "158.0.7", **ports, "files": entries})
    pending = STAGE / "new-index"
    with pending.open("xb") as f:
        f.write(index)
    pending.replace(current)
    return {**ports, "indexSha256": hashlib.sha256(index).hexdigest(),
            "files": len(entries), "bytes": sum(item["bytes"] for item in entries.values())}


if __name__ == "__main__":
    print(json.dumps(stage()))
