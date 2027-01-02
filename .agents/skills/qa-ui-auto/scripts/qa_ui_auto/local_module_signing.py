"""Build disposable, domain-separated module inputs for a local QA desktop.

The caller owns a fresh private temporary tree and compiles the returned pin
into its QA Core. There is no signing key parameter, key file or release mode.
Tao Browser has a separate runtime inventory and signer.
"""
from __future__ import annotations

import base64
import hashlib
import json
import os
from pathlib import Path
import platform as host
import re
import runpy
import secrets
import stat
import tempfile
import zipfile

from .ci_signed_inputs import MODULES
from .local_module_environment import require_local


ROOT = Path(__file__).resolve().parents[5]
PLUGINS = ROOT / "src-tauri/plugins"
SLUGS = frozenset(row[1] for row in MODULES.values()) - {"tao-browser"}
DOMAIN = b"taomni.local-qa.module.v1\x00"
LABEL = "untrusted comment: Taomni disposable local QA only"
BLOCK = 1024 * 1024
MAX_BYTES = 4 * 1024**3
FORBIDDEN_ENV = {
    "CI", "GITHUB_ACTIONS", "GITHUB_RUN_ID", "GITHUB_WORKFLOW", "GITHUB_EVENT_NAME",
    "RELEASE_TAG", "RELEASE_PLATFORM", "TAOMNI_RELEASE", "TAOMNI_RELEASE_BUILD",
    "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
    "APPLE_CERTIFICATE", "APPLE_SIGNING_IDENTITY", "MACOS_SIGNING_CERT_SHA1",
    "MINISIGN_SECRET_KEY", "MINISIGN_SECRET_KEY_FILE", "MINISIGN_PRIVATE_KEY",
}


def _require(ok, message: str):
    if not ok:
        raise ValueError(message)


def _local_only(platform: str):
    require_local(os.environ)
    _require(not FORBIDDEN_ENV.intersection(os.environ)
             and os.environ.get("PROFILE", "").lower() != "release"
             and os.environ.get("TAOMNI_BUILD_CHANNEL", "").lower() not in {"release", "production"},
             "Local QA signing is unavailable in CI or release environments")
    os_name = {"Windows": "windows", "Darwin": "darwin", "Linux": "linux"}.get(host.system())
    cpu = {"amd64": "x86_64", "x86_64": "x86_64", "arm64": "aarch64",
           "aarch64": "aarch64"}.get(host.machine().lower())
    _require(os_name and cpu and platform == f"{os_name}-{cpu}", "Local QA requires the current platform")


def _ordinary(path: Path, *, directory=False):
    info = path.lstat()
    reparse = getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    kind = stat.S_ISDIR(info.st_mode) if directory else stat.S_ISREG(info.st_mode) and info.st_nlink == 1
    _require(kind and not reparse and path.resolve(strict=True) == path,
             "Links, aliases and special files are forbidden in local QA")
    return info


def _output_parent(output: Path):
    temp = Path(tempfile.gettempdir()).resolve(strict=True)
    _require(output.is_absolute() and output.is_relative_to(temp) and not os.path.lexists(output),
             "Expected a new output inside a private local QA directory")
    parts = output.relative_to(temp).parts
    _require(len(parts) == 4 and re.fullmatch(r"taomni-qa-local-[A-Za-z0-9_-]{6,}", parts[0])
             and parts[1] == "inputs" and not any(part in ("", ".", "..") for part in parts)
             and not any(part.casefold() in {"com.taomni.app", "com.taomni.app.qa", "release", "releases"}
                         for part in temp.parts), "Expected taomni-qa-local-*/inputs/<slug>/<version>")
    for path in (output.parents[2], output.parents[1], output.parent):
        info = _ordinary(path, directory=True)
        if os.name == "posix":
            _require(info.st_uid == os.getuid() and stat.S_IMODE(info.st_mode) == 0o700,
                     "Local QA output ancestors must be private and owned by this user")


def _fields(pairs):
    data = dict(pairs)
    _require(len(data) == len(pairs), "Duplicate manifest field")
    return data


def _manifest(path: Path) -> dict:
    info = _ordinary(path)
    _require(0 < info.st_size <= 2 * BLOCK, "Invalid module manifest size")
    value = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=_fields)
    _require(isinstance(value, dict), "Invalid module manifest")
    return value


def _canonical(value: dict) -> str:
    # Python equality alone would conflate JSON booleans with integers.
    return json.dumps(value, sort_keys=True, allow_nan=False, separators=(",", ":"))


def _registered(payload: Path, output: Path, platform: str) -> dict:
    manifest = _manifest(payload / "module.json")
    slug = manifest.get("slug")
    _require(isinstance(slug, str) and slug in SLUGS, "Unknown or dedicated QA module")
    expected = _manifest(PLUGINS / slug / "module.json")
    if platform.startswith("windows-") and expected["entry"].get("host"):
        expected["entry"]["host"] += ".exe"
    _require(expected["id"] == f"taomni-plugin-{slug}" and expected["coreApiVersion"] == "1"
             and platform in expected["platforms"] and _canonical(manifest) == _canonical(expected),
             "Module manifest differs from the registered platform contract")
    _require(output.parent.name == slug and output.name == expected["version"],
             "Local QA output must match the registered slug and version")
    return expected


def _files(payload: Path):
    files = {}
    seen = set()

    def visit(directory):
        for path in directory.iterdir():
            name = path.relative_to(payload).as_posix()
            folded = name.casefold()
            _require(folded not in seen and len(name.encode()) <= 1024 and name.count("/") < 32
                     and not path.name.startswith(".") and not path.name.endswith((".", " "))
                     and not re.search(r'[\x00-\x1f\x7f\\:<>"|?*]', name)
                     and folded not in {"sha256sums", "provenance.json", "modules.json", "latest.json"}
                     and not folded.endswith((".minisig", ".taomni-plugin")),
                     "Invalid or already signed payload")
            seen.add(folded)
            if path.is_dir():
                _ordinary(path, directory=True)
                visit(path)
            else:
                info = _ordinary(path)
                _require(0 < info.st_size <= MAX_BYTES and len(files) < 49_999, "Invalid payload size")
                files[name] = info

    visit(payload)
    _require(sum(entry.st_size for entry in files.values()) <= MAX_BYTES, "QA archive exceeds 4 GiB")
    return files


def _expected_files(manifest: dict, payload: Path, platform: str) -> set[str]:
    """Match the staged host, renderer and platform-specific resource inventories."""
    slug, entry = manifest["slug"], manifest["entry"]
    scripts = ROOT / "scripts"
    source = PLUGINS / slug
    names = {"module.json"}
    if entry.get("host"):
        names.add(entry["host"])
    if entry.get("frontend"):
        if slug == "hello-plugin":
            names.update(p.relative_to(source).as_posix() for p in (source / "frontend").rglob("*")
                         if p.is_file())
        else:
            renderer = runpy.run_path(str(scripts / "stage-vnc-frontend.py"))
            files = renderer["frontend_files"](payload / "frontend", slug, with_receipt=False)
            names.update(f"frontend/{name}" for name in files)
    if slug == "vnc-client" and platform == "windows-x86_64":
        names.add("taomni-vnc-key-helper.exe")
    elif slug == "ai-voice-local":
        voice = runpy.run_path(str(scripts / "local_voice_runtime.py"))
        names.update(voice["runtime_files"](slug, platform))
    elif slug == "taoffice-project":
        project = runpy.run_path(str(source / "packaging/project_source.py"))
        library, _ = project["locked_source"]()
        names.update((project["NOTICE"] / p).as_posix() for p in (f"{library}.crate", "LICENSE", "RELINK.md"))
    elif slug == "taoffice-video":
        media = runpy.run_path(str(source / "packaging/runtime.py"))
        names.update(media["runtime_files"](platform))
    elif slug == "sockscap":
        xray = runpy.run_path(str(scripts / "sockscap_xray_resource.py"))
        names.update(xray["files"](platform))
        for kind in ("linux", "redirector"):
            resources = runpy.run_path(str(scripts / f"sockscap_{kind}_resource.py"))
            names.update(resources["files"](slug, platform))
        if platform == "windows-x86_64":
            pin = _manifest(source / "resources/windows/windivert-release.json")
            names.update(f"resources/windows/{name}" for name in ("sockscap-helper.exe", *pin["files"]))
    return names


def _member(name: str, executable=False):
    entry = zipfile.ZipInfo(name)
    entry.create_system = 3
    entry.external_attr = (stat.S_IFREG | (0o755 if executable else 0o644)) << 16
    return entry


def _unchanged(info, original):
    _require(os.path.samestat(info, original) and info.st_nlink == 1
             and info.st_size == original.st_size and info.st_mtime_ns == original.st_mtime_ns
             and info.st_ctime_ns == original.st_ctime_ns, "Local QA payload changed during packaging")


def _new_file(path: Path):
    flags = os.O_RDWR | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    return os.fdopen(os.open(path, flags, 0o600), "w+b")


def _archive(stream, payload: Path, files: dict, manifest: dict):
    sums = []
    with zipfile.ZipFile(stream, "w") as package:
        for name, original in sorted(files.items()):
            entry = _member(name, name == manifest["entry"].get("host"))
            entry.file_size = original.st_size
            path = payload / name
            _unchanged(_ordinary(path), original)
            digest = hashlib.sha256()
            with path.open("rb") as src, package.open(entry, "w") as dest:
                _unchanged(os.fstat(src.fileno()), original)
                while block := src.read(BLOCK):
                    digest.update(block)
                    dest.write(block)
                _unchanged(os.fstat(src.fileno()), original)
            sums.append(f"{digest.hexdigest()}  {name}\n")
        checksums = "".join(sums).encode("utf-8")
        _require(len(checksums) <= 8 * BLOCK, "Too many payload checksums")
        package.writestr(_member("SHA256SUMS"), checksums)
    _require(stream.tell() <= MAX_BYTES, "QA archive exceeds 4 GiB")
    stream.seek(0)
    with zipfile.ZipFile(stream) as package:
        staged = json.loads(package.read("module.json").decode("utf-8"), object_pairs_hook=_fields)
        _require(_canonical(staged) == _canonical(manifest), "Manifest changed during packaging")


def _encoded(data: bytes) -> str:
    return base64.b64encode(data).decode("ascii")


def _sign(stream, manifest: dict, platform: str):
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

    # SHA256 identifies the original ZIP. The Ed25519 signature deliberately
    # cannot authenticate that ZIP in a production minisign verifier.
    digest = hashlib.sha256()
    prehash = hashlib.blake2b(DOMAIN)
    stream.seek(0)
    while block := stream.read(BLOCK):
        digest.update(block)
        prehash.update(block)
    sha256 = digest.hexdigest()
    comment = (f"scope=local-qa id={manifest['id']} version={manifest['version']} "
               f"platform={platform} coreApiVersion=1 sha256={sha256}").encode("ascii")
    key = Ed25519PrivateKey.generate()
    public = key.public_key()
    identifier = secrets.token_bytes(8)
    signature = key.sign(prehash.digest())
    outer = key.sign(signature + comment)
    public.verify(signature, prehash.digest())
    public.verify(outer, signature + comment)
    packet = _encoded(b"ED" + identifier + signature)
    envelope = f"{LABEL}\n{packet}\ntrusted comment: {comment.decode('ascii')}\n{_encoded(outer)}\n"
    public_packet = _encoded(b"Ed" + identifier + public.public_bytes_raw())
    return envelope.encode("ascii"), {"slug": manifest["slug"], "version": manifest["version"],
                                     "platform": platform, "sha256": sha256,
                                     "publicKey": _encoded(f"{LABEL}\n{public_packet}\n".encode("ascii"))}


def make_input(payload: Path, output: Path, platform: str) -> dict:
    """Write <id>-<version>-<platform>.taomni-plugin and its .minisig, returning the QA pin."""
    _local_only(platform)
    _output_parent(output)
    _ordinary(payload, directory=True)
    _require(not output.is_relative_to(payload), "Output cannot be nested in the staged payload")
    files = _files(payload)
    manifest = _registered(payload, output, platform)
    _require(set(files) == _expected_files(manifest, payload, platform),
             "Unexpected or missing staged module files")
    archive = output / f"{manifest['id']}-{manifest['version']}-{platform}.taomni-plugin"
    sidecar = output / f"{archive.name}.minisig"
    output.mkdir(mode=0o700)
    try:
        with _new_file(archive) as stream:
            _archive(stream, payload, files, manifest)
            signature, pin = _sign(stream, manifest, platform)
        with _new_file(sidecar) as stream:
            stream.write(signature)
        return pin
    except BaseException:
        sidecar.unlink(missing_ok=True)
        archive.unlink(missing_ok=True)
        output.rmdir()
        raise
