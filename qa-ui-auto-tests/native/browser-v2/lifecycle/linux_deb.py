"""00A Linux release formats on Debian in disposable, unprivileged namespaces."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import shutil
import subprocess
import tempfile

from linux_releases import PINS, ROOT, inventory, require, stage

HERE = Path(__file__).resolve().with_name("linux-deb")
BASE = ROOT / "qa-ui-auto-report" / "_local"
VERSIONS = ("0.6.13", "0.6.14")
TEMP = ("--unshare-all", "--die-with-parent", "--new-session", "--cap-drop", "ALL")


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def parent_directories(entries: list[str]) -> set[PurePosixPath]:
    """Make empty, user-owned parents on top of the read-only system files."""
    parents = {PurePosixPath("usr")}
    for name in entries:
        path = PurePosixPath(name)
        require(not path.is_absolute() and ".." not in path.parts, "invalid package entry")
        if path.parts[:1] == ("usr",):
            parents.update(parent for parent in path.parents if parent.parts)
    return parents


def selected_asset(kind: str, version: str) -> str:
    require(version in VERSIONS and kind in ("AppImage", "deb", "rpm"), "unknown release target")
    return (f"Taomni-{version}-1.x86_64.rpm" if kind == "rpm"
            else f"Taomni_{version}_amd64.{kind}")


def package_parents(path: Path) -> set[PurePosixPath]:
    names = subprocess.check_output(["bsdtar", "-tf", path], text=True, timeout=120)
    if path.suffix == ".rpm":
        return parent_directories([name.removeprefix("/") for name in names.splitlines()])
    # bsdtar lists ar members for .deb, not the data archive.
    require(path.suffix == ".deb" and "debian-binary" in names.splitlines(),
            "invalid deb container")
    with subprocess.Popen(["dpkg-deb", "--fsys-tarfile", path], stdout=subprocess.PIPE) as unpack:
        entries = subprocess.check_output(["tar", "-tf", "-"], stdin=unpack.stdout,
                                          text=True, timeout=180)
        require(unpack.wait(timeout=30) == 0, "failed to inspect deb payload")
    return parent_directories(entries.splitlines())


def prepare(assets: Path, cache: Path | None, staging: Path, kind: str) -> list[str]:
    # Recheck the complete release, then stage only the pinned format.
    source, deps, empty = [staging / name for name in ("source", "deps", "empty")]
    for directory in (source, deps, empty):
        directory.mkdir()
    expected = []
    for version in VERSIONS:
        tag = "v" + version
        result = inventory(assets, tag)
        name = selected_asset(kind, version)
        stage(assets / tag, source, name, PINS[tag]["assets"][name])
        staged = source / (version + "." + kind)
        (source / name).rename(staged)
        if kind == "AppImage":
            staged.chmod(0o700)
        expected.append(result[kind]["sha256"])
    if cache:
        # Optional for the unprivileged Debian 13 cloud image. Never take an
        # arbitrary package, URI, executable or APT option from an argument.
        packages = json.loads((HERE / "trixie.json").read_bytes())
        if kind == "rpm":
            packages.update(json.loads((HERE / "trixie-rpm.json").read_bytes()))
        for name, pin in packages.items():
            stage(cache.absolute(), deps, name, pin)
    for path in [*source.iterdir(), *deps.iterdir()]:
        print(f"{digest(path)} {path.name}", flush=True)
        if path.suffix == ".AppImage":
            continue
        for parent in package_parents(path):
            if (Path("/") / parent).is_dir():
                (empty / parent).mkdir(parents=True, exist_ok=True)
    return expected


def sandbox(staging: Path, out: Path, fonts: Path | None) -> list[str]:
    (staging / "empty/usr").mkdir(parents=True, exist_ok=True)
    command = ["bwrap", "--clearenv", *TEMP, "--hostname", "bv2-deb",
               "--overlay-src", "/usr", "--overlay-src", staging / "empty/usr",
               "--tmp-overlay", "/usr", "--proc", "/proc", "--dev", "/dev",
               "--tmpfs", "/tmp", "--tmpfs", "/var", "--tmpfs", "/run",
               "--tmpfs", "/home", "--dir", "/home/qa", "--bind", out, "/output"]
    for name in ("bin", "lib", "lib64", "sbin"):
        command.extend(["--symlink", "usr/" + name, "/" + name])
    for name in ("ld.so.conf", "ld.so.conf.d", "passwd", "group", "debian_version",
                 "ssl/certs", "xdg", "alternatives"):
        command.extend(["--ro-bind", "/etc/" + name, "/etc/" + name])
    if fonts:
        (staging / "fonts").mkdir()
        shutil.copyfile(fonts, staging / "fonts/taomni-qa-fonts.conf")
        command.extend(["--overlay-src", "/etc/fonts", "--overlay-src", staging / "fonts",
                        "--ro-overlay", "/etc/fonts"])
    else:
        command.extend(["--ro-bind", "/etc/fonts", "/etc/fonts"])
    for path, name in (("/var/lib/dpkg", "/db"), (staging / "source", "/source"),
                       (staging / "deps", "/deps"), (HERE / "control.sh", "/opt/test.sh"),
                       (HERE / "window.sh", "/opt/observe.sh"), (HERE / "rpm.sh", "/opt/rpm.sh")):
        command.extend(["--ro-bind", path, name])
    command.extend(["--setenv", "HOME", "/home/qa", "--setenv", "PATH", "/usr/bin:/bin:/usr/sbin",
                    "--setenv", "LANG", "C.UTF-8", "--setenv", "DEBIAN_FRONTEND", "noninteractive",
                    "--chdir", "/tmp", "bash", "/opt/test.sh"])
    return list(map(str, command))


def require_clean_base() -> None:
    require(platform.system() == "Linux" and platform.machine() == "x86_64" and os.getuid() != 0,
            "non-root Linux x86-64 only")
    require(not any(os.path.lexists(path) for path in
                    ("/usr/bin/taomni", "/var/lib/dpkg/info/taomni.list", "/usr/lib/Taomni")),
            "use an isolated QA image without Taomni")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("assets", type=Path)
    parser.add_argument("--format", choices=("deb", "rpm", "AppImage"), default="deb")
    parser.add_argument("--trixie-cache", type=Path, help="optional frozen Debian 13 runtime packages")
    args = parser.parse_args()
    require_clean_base()
    os.umask(0o077)
    BASE.mkdir(exist_ok=True, parents=True)
    out = Path(tempfile.mkdtemp(prefix=f"linux-debian-{args.format}-", dir=BASE))
    print(f"Evidence {out}", flush=True)
    fonts = os.environ.get("BV2_QA_FONT_CONFIG")
    with tempfile.TemporaryDirectory() as temp:
        staging = Path(temp)
        expected = prepare(args.assets.absolute(), args.trixie_cache, staging, args.format)
        command = sandbox(staging, out, Path(fonts).resolve(strict=True) if fonts else None)
        subprocess.run([*command, *expected, args.format], check=True, timeout=850)
    require_clean_base()
    for version in VERSIONS:
        print(version, digest(out / version / "first.png"))


if __name__ == "__main__":
    main()
