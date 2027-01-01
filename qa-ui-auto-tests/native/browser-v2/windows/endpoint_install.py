"""Read back the signed QA installation after a numbered Windows session.

Only inspect the caller-supplied desktop and the isolated version trees.
Never load a module, extract a ZIP, read profile contents or change trust.
"""
from hashlib import file_digest, sha256
import json
import mmap
import os
from pathlib import Path
import stat
from zipfile import ZipFile

from installation_checks import check_comment
from product_package import HOST, MODULE, PLATFORM, PROFILE, VERSIONS
from product_stage import NAMES
from release_identity import digest, pin_fields, require


PROOF = ".taomni-trust/package.taomni-plugin"
SIGNATURE = ".taomni-trust/signature.minisig"
INDEX = "cef-index.json"


def ordinary(path: Path, *, directory=False):
    info = path.lstat()
    linked = getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    expected = stat.S_ISDIR(info.st_mode) if directory else stat.S_ISREG(info.st_mode) and info.st_nlink == 1
    require(expected and not linked and path.resolve(strict=True) == path, "Indirect installation entry")
    return path


def version_files(root: Path):
    result = {}
    pending = [ordinary(root, directory=True)]
    while pending:
        for item in pending.pop().iterdir():
            if stat.S_ISDIR(item.lstat().st_mode):
                pending.append(ordinary(item, directory=True))
            else:
                result[item.relative_to(root).as_posix()] = ordinary(item)
    return result


def check_payload(files, archive):
    """Compare every installed byte with the authenticated ZIP without extraction."""
    installed = set(files) - {PROOF, SIGNATURE}
    with ZipFile(archive) as package:
        members = package.infolist()
        require(len(members) == len(installed) and {item.filename for item in members} == installed,
                "Unexpected retained module file set")
        hashes = {}
        for item in members:
            name = item.filename
            path = files[name]
            require(path.stat().st_size == item.file_size, "Changed installed file size")
            with package.open(item) as source:
                expected = file_digest(source, "sha256").hexdigest()
            require(digest(path) == expected, "Changed installed file bytes")
            hashes[name] = expected
    listing = "".join(f"{hashes[k]}  {k}\n" for k in sorted(hashes) if k != "SHA256SUMS")
    require(files["SHA256SUMS"].read_bytes() == listing.encode(), "Invalid retained checksums")
    return hashes


def check_version(root, version, public, expected=None):
    files = version_files(root)
    require({PROOF, SIGNATURE, INDEX, HOST, "module.json", "SHA256SUMS", "frontend/index.js"}
            <= files.keys(), "Missing installed proof or payload")
    archive = files[PROOF]
    package = digest(archive)
    require(expected is None or package == expected, "Active archive differs from desktop pin")
    with archive.open("rb") as source:
        prehash = file_digest(source, "blake2b").digest()
    signature = files[SIGNATURE].read_bytes()
    check_comment(public, {"bytes": archive.stat().st_size, "sha256": package,
                           "sidecar": signature.decode("ascii")}, version, prehash=prehash)
    hashes = check_payload(files, archive)
    manifest = json.loads(files["module.json"].read_bytes())
    require(manifest["id"] == MODULE and manifest["slug"] == "tao-browser"
            and manifest["platforms"] == [PLATFORM] and manifest["version"] == version
            and manifest["entry"]["host"] == HOST and manifest["coreApiVersion"] == "1"
            and manifest["permissions"] == ["fs.dataDir", "network.egress"], "Unexpected installed manifest")
    index = json.loads(files[INDEX].read_bytes())
    runtime = index["files"]
    require(index["cef"] == "158.0.7" and len(runtime) == 236
            and sha256("\n".join(sorted(runtime)).encode()).hexdigest() == NAMES,
            "Unexpected CEF inventory")
    require(set(hashes) == {HOST, INDEX, "module.json", "SHA256SUMS", "frontend/index.js"}
            | {"runtime/" + name for name in runtime}, "Unlisted installed file")
    for name, entry in runtime.items():
        relative = "runtime/" + name
        require(entry == {"bytes": files[relative].stat().st_size, "sha256": hashes[relative]},
                "Runtime differs from the signed inventory")
    result = {"version": version, "package": package, "files": len(hashes),
              "signature": sha256(signature).hexdigest(), "inventory": hashes[INDEX], "host": hashes[HOST]}
    return result, index


def desktop_pin(desktop: Path, identity: dict):
    # The path comes from the operator, never from an untrusted run summary.
    profile = desktop.with_name(desktop.name + ".qa-identity.json")
    metadata = json.loads(ordinary(profile).read_bytes())
    require(metadata["platform"] == "Windows" and metadata["identifier"] == PROFILE
            and metadata["profile"] == "release" and all(metadata[k] == identity[k] for k in (
                "identifier", "profile", "binary_sha256", "source_sha256")),
            "Mismatched installed desktop identity")
    pin = metadata["build_inputs"]["environment"]["TAOMNI_CEF_WORKBENCH_PIN"]
    with desktop.open("rb") as source:
        with mmap.mmap(source.fileno(), 0, access=mmap.ACCESS_READ) as image:
            require(sha256(image).hexdigest() == identity["binary_sha256"]
                    and image.find(pin.encode("ascii")) >= 0, "Unverified desktop or embedded pin")
    return pin


def installation(run: Path, desktop: Path, identity: dict):
    pin = desktop_pin(desktop, identity)
    initial, public, *_ = pin.split(":")
    root = run
    for part in ("native-appdata", PROFILE, "plugins", "tao-browser"):
        root = ordinary(root / part, directory=True)
    pointer = ordinary(root / "active.json")
    state = json.loads(pointer.read_bytes())
    require(state["activeVersion"] == VERSIONS["workbench"]
            and state["previousVersion"] == VERSIONS["upgrade"], "Unexpected rollback selection")
    versions = ordinary(root / "versions", directory=True)
    require({p.name for p in versions.iterdir()} == set(VERSIONS.values()),
            "Unexpected retained versions")
    if os.path.lexists(root / "data"):
        data = ordinary(root / "data", directory=True)
        require(not os.path.lexists(data / ".cef-owner"), "Browser lease remains after teardown")
    active, index = check_version(versions / state["activeVersion"], state["activeVersion"], public, initial)
    fields = pin_fields({**index, "workbench": {"public": public, "sha256": active["package"]}})
    require(":".join(fields) == pin, "Desktop ports differ from the signed runtime")
    previous, _ = check_version(versions / state["previousVersion"], state["previousVersion"], public)
    require(active["inventory"] == previous["inventory"] and active["host"] == previous["host"],
            "Different host or CEF builds in rollback pair")
    return {"pointer": digest(pointer), "active": active, "previous": previous}
