"""Run an isolated signed Intel macOS CEF workbench with the existing QA WebView.

The operator owns the independent WebView driver. For each run supply a new
private token on stdin, then pair the QA WebView to the emitted port. No release
key, production profile, general URL, or hosted-only environment is required.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import socket
import subprocess
import sys
import tempfile
import time

from PIL import Image

from blank_peer import cleanup, diagnostic_sites, require
from bridge import EXTENT, FRAME, WIRE, paired
from bundle_inventory import inventory, inspect_binary
from hosted_blank import mac_image, mac_postflight, manifest, sign
from mac_graphics import AngleUnavailable, preflight
from mac_observer import MacOwner, RecordedSocket, build_probe
from posix_observer import observe
from sdk import PINS, VERSION

HERE = Path(__file__).resolve().parent
SDK = "macosx64"


def write(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf8")


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def verify(stage, binary, expected):
    payload = manifest(stage / "image")
    require(hashlib.sha256(payload).hexdigest() == expected, "runtime tree changed")
    subprocess.run(["/usr/bin/openssl", "dgst", "-sha256", "-verify", stage / "public.pem",
                    "-signature", stage / "tree.sig"], input=payload, check=True, timeout=20)
    subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", binary.parents[2]],
                   check=True, timeout=30)


class Frames:
    """Keep the raw QA pixels before WebView presentation, without pairing data."""

    def __init__(self, channel, out, report):
        self.channel = channel
        self.out = out
        self.frames = report["frames"] = []
        self.commands = report["commands"] = []

    def send(self, message):
        if isinstance(message, bytes):
            tab, epoch, seq = FRAME.unpack_from(message)
            pixels = message[FRAME.size:]
            name = f"frame-{seq:05d}.png"
            self.frames.append(dict(tab=tab, epoch=epoch, seq=seq, file=name,
                                    rgbaSha256=hashlib.sha256(pixels).hexdigest()))
            Image.frombytes("RGBA", EXTENT, pixels).save(self.out / name, compress_level=1)
        self.channel.send(message)

    def recv(self, timeout):
        message = self.channel.recv(timeout=timeout)
        if isinstance(message, bytes) and len(message) == WIRE.size:
            code, tab, x, y, detail, epoch = WIRE.unpack(message)
            self.commands.append(dict(action=chr(code), tab=tab, epoch=epoch, x=x, y=y, detail=detail))
        return message


def session(work, binary, stage, probe, build, bridge, result, out):
    require(not list(work.iterdir()) and work.stat().st_mode & 0o777 == 0o700, "dirty work directory")
    bridge.channel = Frames(bridge.channel, out, result)
    result["metrics"] = bridge.metrics
    controller, peer = socket.socketpair()
    with controller, peer, tempfile.TemporaryFile(dir=stage) as errors:
        env = {"PATH": "/usr/bin:/bin", "HOME": str(work), "TMPDIR": str(work),
               "TAOMNI_CEF_QA_CHANNEL": str(peer.fileno())}
        child = subprocess.Popen([binary], cwd=work, env=env, start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                 stderr=errors, pass_fds=(peer.fileno(),))
        peer.close()
        result["spawned"] = build["cefLaunched"] = True
        owner = None
        try:
            owner = MacOwner(binary, child.pid, build["treeSha256"], probe,
                             stage / "public.pem", build["metal"], result)
            observe(owner, RecordedSocket(controller, owner), work, bridge)
            result["cefShutdownReturned"] = True
            require(child.wait(timeout=5) == 0, "browser exit")
            result["quitToExitMs"] = round(owner.ms() - result["quitMs"], 2)
        finally:
            try:
                child.wait(timeout=1)
            except subprocess.TimeoutExpired:
                pass
            result["exitBeforeCleanup"] = child.poll()
            try:
                result["groupReaped"] = cleanup(child, result)
            finally:
                if owner:
                    owner.exits.finish()
            result["exitAfterCleanup"] = child.returncode
            errors.seek(0)
            logs = errors.read(262144)
            log = work / "cef.log"
            if log.is_file() and not log.is_symlink() and log.stat().st_nlink == 1:
                with log.open("rb") as stream:
                    logs += stream.read(262144)
            result["errorSites"] = diagnostic_sites(logs)
            result["fatal"] = [error for error in ("FATAL:", "Check failed", "uncaught exception",
                                "Teardown watchdog expired", "Terminating app") if error.encode() in logs]
        owner.exits.verify(result["events"])
        require(not result["errorSites"], "Chromium emitted runtime errors")
        require(not result["fatal"] and not result["forcedTermination"] and result["groupReaped"]
                and result["exitBeforeCleanup"] == 0 and not result["remainingPids"],
                "incomplete shutdown")


def run_once(stage, binary, probe, build, out, index):
    out.mkdir(mode=0o700)
    result = dict(index=index, head=build["head"], treeSha256=build["treeSha256"], passed=False,
                  spawned=False, cefShutdownReturned=False, postflight=False)
    try:
        verify(stage, binary, build["treeSha256"])
        result["preflight"] = True
        print("WORKBENCH-TOKEN", index, flush=True)
        token = sys.stdin.readline(67).strip()
        with tempfile.TemporaryDirectory(dir=stage, prefix=f"cold-{index}-") as temp:
            work = Path(temp)
            result["profileId"] = work.name
            try:
                with paired("darwin", token) as bridge:
                    session(work, binary, stage, probe, build, bridge, result, out)
            finally:
                mac_postflight(binary, result)
                verify(stage, binary, build["treeSha256"])
                result["postflight"] = True
        require(not work.exists(), "profile cleanup incomplete")
        result["profileRemoved"] = True
        result["passed"] = True
    except Exception as exc:
        result["error"] = type(exc).__name__ + ": " + str(exc)[:240]
        raise
    finally:
        write(out / "engine.json", result)
    print("WORKBENCH-DONE", index, flush=True)


def prepare(stage, build_root, out, record):
    cache = (build_root / "CMakeCache.txt").read_text()
    values = {line.partition(":")[0]: line.partition("=")[2]
              for line in cache.splitlines() if not line.startswith(("#", "//")) and "=" in line}
    require(Path(values["CMAKE_HOME_DIRECTORY"]) == HERE and values["CMAKE_BUILD_TYPE"] == "Release"
            and values["CMAKE_OSX_ARCHITECTURES"] == platform.machine()
            and values["USE_SANDBOX"] == "ON"
            and all(values.get(key, "OFF") == "OFF" for key in ("TAO_BLANK_ONLY", "TAO_CPU_BLANK")),
            "expected macOS sandboxed hardware workbench")
    cef = Path(values["CEF_ROOT"])
    name = f"cef_binary_{VERSION}_{SDK}_minimal"
    archive = cef.parent.parent / (name + ".tar.bz2")
    require(cef.name == name and archive.stat().st_size == PINS[SDK][0]
            and digest(archive) == PINS[SDK][1], "wrong SDK archive")
    record["sdkSha256"] = PINS[SDK][1]
    subprocess.run(["cmake", "--build", build_root, "--parallel", "3"], check=True)
    subprocess.run(["ctest", "--test-dir", build_root, "--no-tests=error", "--output-on-failure",
                    "-R", "^surface_commands$"], check=True)
    record["engineLinkSha256"] = inspect_binary(
        build_root / "link-check/libtao_engine_check.dylib", SDK, library=True)
    (stage / "surface").symlink_to(build_root, target_is_directory=True)
    tree, binary = mac_image(stage, SDK)
    record["executables"] = inventory(tree, SDK)
    record["treeSha256"] = sign(stage, tree)
    require(not (stage / "once.pem").exists(), "unexpected signing key")
    (out / "tree.json").write_bytes(manifest(tree))
    for name in ("public.pem", "tree.sig"):
        shutil.copyfile(stage / name, out / name)
    verify(stage, binary, record["treeSha256"])
    record["signatureVerified"] = True
    return binary


def main(build_root, out, runs):
    require(sys.platform == "darwin" and os.getuid() != 0 and platform.machine() == "x86_64",
            "requires a non-root Intel Mac")
    os.umask(0o077)
    out.mkdir(mode=0o700, exist_ok=False)
    record = dict(head=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=HERE, text=True).strip(),
                  version=VERSION, machine=platform.machine(), system=platform.system(), sdk=SDK,
                  macOSBuild=subprocess.check_output(["sw_vers", "-buildVersion"], text=True).strip(),
                  runs=runs, passed=False, cefLaunched=False, signer="disposable-qa", codeSign="ad-hoc",
                  releaseEligible=False, startedUnix=time.time(),
                  inputs={p.name: digest(p) for p in HERE.iterdir() if p.is_file()})
    try:
        with tempfile.TemporaryDirectory(prefix="taomni-cef-", dir="/private/tmp") as temp:
            stage = Path(temp)
            binary = prepare(stage, build_root.resolve(strict=True), out, record)
            probe = build_probe(stage, record)
            try:
                preflight(stage, SDK, record)
            except AngleUnavailable:
                record["macosAngle"] = {"status": "unavailable", "blocksRelease": False,
                                        "reasons": record["metal"]["blockers"], "passed": False}
                return
            require(record["metal"]["kind"] == "intel" and record["metal"]["hypervisor"] is False,
                    "unsupported GPU observer or VM")
            for index in range(1, runs + 1):
                run_once(stage, binary, probe, record, out / f"cold-{index}", index)
        require(not stage.exists(), "temporary installation retained")
        record.update(passed=True, macosAngle={"status": "passed", "passed": True})
    finally:
        record["finishedUnix"] = time.time()
        write(out / "build.json", record)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build_root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--runs", type=int, choices=(1, 3), default=3)
    args = parser.parse_args()
    main(args.build_root, args.out, args.runs)
