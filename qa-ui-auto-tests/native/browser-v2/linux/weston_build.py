"""Build the optional local Weston observer and calibrate with three real clients."""
from __future__ import annotations

from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
import hashlib
import os
import sys
import subprocess
import tempfile

from distribution import digest, regular, require
from nested_display import CLIENT_BASE, isolated_display
from weston_evidence import WHITE, SHAPE, check_output, settled_from
from weston_monitor import Monitor
import weston_calibration

HERE = Path(__file__).resolve().parent
HEADER = "226cf3bc0f4e29e7e7752702172edbb3216b8db31762b27084034c527e6c2cd3"
VERSION = "3b7ebc0e8fc355ef33a29149a829cc2fff88757f94e1c22d1dabc5bf84e06e5b"
LIBRARY = "43b9fa91a93abfa25bff56116c85d312c988cec019c9af56550c67eb9e3cdcf5"
SERVER = "5e7b342da0d38508b3001c291f080fbe35c4101f32ade0babc8458915f87352a"
PROTOCOL = "9d9e27038ca722f159a361293f8c6cd270dab907ab52de5b8ecfbb8d6b9651c2"
ENV = {"PATH": "/usr/bin:/bin", "LC_ALL": "C"}


@dataclass(frozen=True)
class Tools:
    module: Path
    client: Path
    hashes: dict

    def checked(self) -> dict:
        for key, path in (("module", self.module), ("client", self.client)):
            regular(path)
            require(digest(path) == self.hashes[key], "observer changed")
        return dict(self.hashes)


def build(directory: Path) -> Tools:
    require(sys.platform == "linux" and os.getuid() > 0, "unprivileged Linux only")
    usr = Path(os.environ.get("BV2_QA_USR", "/usr"))
    headers = Path(os.environ["BV2_QA_WESTON_HEADERS"])
    xcb = Path(os.environ.get("BV2_QA_XCB_HEADERS", usr / "include"))
    for path in (usr, headers, xcb):
        require(path.is_absolute() and path.resolve() == path and path.is_dir(),
                "supply the trusted local Debian development roots")
    libraries = usr / "lib/x86_64-linux-gnu"
    protocol = usr / "share/wayland-protocols/stable/xdg-shell/xdg-shell.xml"
    for soname, expected in (
        ("libxcb-res.so.0", "aeaf712f2311efee217a5d63278fc90c6057e4840c136799ca9767dc73b94c46"),
        ("libxcb.so.1", "a1cde2cec9b7b8b38e4cca450c55c63651efb80a2458d76964b56b763043f533"),
    ):
        # The compositor sees the optional Debian overlay before the base.
        path = libraries / soname
        if not os.path.lexists(path):
            path = Path("/usr/lib/x86_64-linux-gnu") / soname
        require(path.resolve().parent == path.parent and digest(path) == expected,
                "unexpected XCB observer dependency")
    for source, expected in (
        (xcb / "xcb/res.h", "4a8e3e6d31ed3315a82c97428e791757a508daea7ae2f3ddc629a7e418bb381d"),
        (headers / "libweston/libweston.h", HEADER), (headers / "libweston/version.h", VERSION),
        (libraries / "libweston-14.so.0", LIBRARY), (usr / "bin/weston", SERVER),
        (protocol, PROTOCOL),
    ):
        require(digest(source) == expected, "wrong Debian Weston or protocol revision")
    for name in ("weston_witness.c", "weston_output.h", "test_weston_client.c"):
        regular(HERE / name)
    compiler = ["/usr/bin/gcc", "-Werror", "-Wall", "-Wextra", "-std=gnu11", "-O2",
                "-Wl,-z,defs,-z,relro,-z,now", "-fstack-protector-strong", "-D_FORTIFY_SOURCE=3",
                "-I" + str(usr / "include"), "-L" + str(libraries)]

    def run(args):
        subprocess.run(args, cwd=directory, env=ENV, check=True, timeout=60)

    module = directory / "watch.so"
    client = directory / "test-client"
    run([*compiler, "-fPIC", "-shared", "-I" + str(headers), "-I" + str(usr / "include/pixman-1"),
         "-I" + str(xcb), "-I" + str(usr / "include/xcb"), HERE / "weston_witness.c",
         "-l:libxcb-res.so.0", "-l:libxcb.so.1", "-l:libweston-14.so.0", "-l:libwayland-server.so.0", "-o", module])
    for mode, suffix in (("client-header", "h"), ("private-code", "c")):
        run([usr / "bin/wayland-scanner", mode, protocol, "xdg-shell." + suffix])
    run([*compiler, "-I.", HERE / "test_weston_client.c", "xdg-shell.c",
         "-l:libwayland-client.so.0", "-o", client])
    return Tools(module, client, {"module": digest(module), "client": digest(client), "header": HEADER})


@contextmanager
def observer(tools: Tools | None, image: Path):
    if tools is None:
        yield None
        return
    with tempfile.TemporaryDirectory(prefix="bv2-witness-", dir="/tmp") as name:
        handle = Monitor(Path(name), tools.module, image, tools.checked())
        try:
            yield handle
        finally:
            handle.close()
            tools.checked()


def calibrate(tools: Tools):
    expected = bytearray(b"\xff" * (800 * 500 * 4))
    middle = (800 * 250 + 400) * 4
    expected[middle:middle+3] = b"\x00" * 3
    marked = hashlib.sha256(expected).hexdigest()
    expected[middle:middle+3] = bytes((0x13, 0x57, 0xae))
    color = hashlib.sha256(expected).hexdigest()
    require(len({marked, color, WHITE}) == 3, "bad negative control")
    usr = os.environ.get("BV2_QA_USR", "/usr")
    for style, reference in (("white", WHITE), ("marked", marked), ("color", color)):
        change = 0 if style == "white" else 3
        counters = {"changed": change, "fourth": 0, "inner": change,
                    "bounds": None if change == 0 else [400, 250, 401, 251]}
        with (observer(tools, tools.client) as monitor,
              isolated_display("wayland", monitor) as (mounts, peers)):
            command = [*CLIENT_BASE, "--cap-drop", "ALL", *mounts,
                       "--ro-bind", usr + "/lib/x86_64-linux-gnu/libwayland-client.so.0",
                       "/opt/libwayland-client.so.0", "--setenv", "LD_LIBRARY_PATH", "/opt",
                       "--perms", "0700", "--dir", "/run/test", "--setenv", "XDG_RUNTIME_DIR", "/run/test",
                       "--ro-bind", str(tools.client), "/opt/test-client", "/opt/test-client", style]
            child = weston_calibration.calibrate(monitor, command, ENV, reference, CLIENT_BASE)
            rows = monitor.record["frames"]
            print("Calibration", style, "exit", child.returncode, "frames", len(rows),
                  "error", monitor.record["error"], flush=True)
            require(child.returncode == 0 and not monitor.record["error"] and 3 <= len(rows) <= 256,
                    "incomplete compositor calibration")
            require(peers["peers"]["weston"]["sha256"] == SERVER
                    and len({(r["pid"], r["local"], r["start"], r["object"]) for r in rows}) == 1
                    and all(row["sha256"] == reference and row["difference"] == counters
                            and row["seq"] == rows[0]["seq"] + index
                            and all(row[k] == v for k, v in SHAPE.items()) for index, row in enumerate(rows)),
                    "inconsistent client or pixels")
            for row in rows:
                check_output(row)
            print("Ready", monitor.record["readySeq"], "output",
                  [(row["seq"], row["output"]["status"], row["output"]["sha256"])
                   for row in rows], flush=True)
            print("First and last", rows[0]["output"], rows[-1]["output"], flush=True)
            fade = settled_from(rows, reference)
            print("Initial output transitions", fade, "verified", len(rows) - fade, flush=True)
            print("Verified Weston", style, len(rows), "frames", reference, flush=True)


@contextmanager
def optional_tools():
    if "BV2_QA_WESTON_HEADERS" not in os.environ:
        yield None
        return
    with tempfile.TemporaryDirectory(prefix="bv2-weston-", dir="/tmp") as name:
        tools = build(Path(name))
        calibrate(tools)
        yield tools
        tools.checked()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="bv2-weston-", dir="/tmp") as name:
        observer_tools = build(Path(name))
        print(observer_tools.checked(), flush=True)
        calibrate(observer_tools)
