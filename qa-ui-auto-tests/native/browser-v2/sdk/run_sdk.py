"""Drive a separate Linux SDK session through the real Taomni RPC supervisor."""
from __future__ import annotations

import argparse
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

import sdk_bundle as bundle
from host_build import HERE, ROOT
sys.path.insert(0, str(HERE.parent / "owner"))

import build_owner
import installer_binary
import installer_inputs
import runtime_tree
import service_scope
import service_view
from desktop_box import desktop_command
from distribution import digest, regular, require
from owner_tree import (contained, desktop, inner, read_packet, shutdown_fd, stopped, track, window)
from probe import source_digests
from run_owner import observation, pair, refusal, save_blank
from runtime_image import CLIENT, HOST, check_root


ACTIONS = ("close", "kill-desktop", "kill-host")
SCHEMA = "taomni-linux-cef-sdk-owner-v3"


def sdk_sources() -> dict:
    return {p.name: digest(p) for p in HERE.iterdir() if p.suffix in (".py", ".rs")}


def check_group(host: int, app: int, runtime: Path, blank: dict) -> None:
    """The installed SDK binary owns the sandbox. Only its child maps libcef."""
    from owner_tree import PROC, descendants, identity, namespace
    supervisor = PROC / str(host)
    core = PROC / str(app)
    tree = descendants(host)
    children = [p for p, (_, parent) in tree.items() if parent == host]
    launchers = [p for p in children if (PROC / str(p) / "exe").samefile(core / "root/usr/bin/bwrap")]
    require(len(children) == 2 and len(launchers) == 1
            and (supervisor / "exe").samefile(runtime / HOST)
            and identity(supervisor)[1] == app and "libcef.so" not in (supervisor / "maps").read_text(),
            "unexpected host children")
    engine = descendants(launchers[0])
    depth = len(inner(host))
    browser = blank["desktopBlank"]["owner"]
    matches = []
    for pid in engine:
        entry = PROC / str(pid)
        ids = inner(pid)
        if len(ids) == depth + 1 and ids[depth] == browser:
            matches.append(pid)
            require((entry / "exe").samefile(runtime / CLIENT)
                    and "libcef.so" in (entry / "maps").read_text()
                    and all(namespace(entry, key) != namespace(core, key)
                            for key in ("user", "net", "pid")), "unisolated browser")
        # Only check key names in this private QA subtree. Never retain data.
        names = (v.partition(b"=")[0] for v in (entry / "environ").read_bytes().split(b"\0"))
        require(not any(k.startswith((b"TAOMNI_PLUGIN_", b"NEWMOB_")) for k in names),
                "leaked SDK environment")
    require(len(matches) == 1 and tree == descendants(host), "ambiguous SDK service tree")


def take(package, runtime, pointer, target, resources, output, action: str) -> dict:
    require(action in ACTIONS, "unexpected SDK comparison")
    label = "sdk-" + action
    mode = package.pin.mode
    osr = mode == "windowless"
    print("Taomni SDK", action, flush=True)
    runtime_tree.check_files(runtime, package.candidate)
    with tempfile.TemporaryDirectory(dir=package.root, prefix="sdk-") as temp, ExitStack() as stack:
        work = Path(temp)
        command = desktop_command(target, resources, work, runtime, sdk_version=package.pin.version)
        state = work / "input/state"
        sibling = stack.enter_context(subprocess.Popen(
            ["/usr/bin/cat"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd="/", env={}))
        primary, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET | socket.SOCK_CLOEXEC)
        stack.callback(primary.close)
        stack.callback(peer.close)
        primary.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        log = stack.enter_context((output / (label + ".log")).open("xb"))
        proc = subprocess.Popen(command, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"},
                                stdin=peer, stdout=log, stderr=subprocess.STDOUT)
        peer.close()
        try:
            pid, owner_fd, view = desktop(stack, primary, proc.pid, target, work / "profile")
            require(not any(state.iterdir()) and digest(package.module / "active.json") == pointer,
                    "stale SDK activation")
            require(primary.send(b"open/sdk") == 8, "short SDK request")
            require(read_packet(primary, pid, 50) == "sdk-verified", "desktop activation refused")
            print("Desktop verified installed SDK and active pointer", flush=True)
            host, lease = contained(stack, primary, pid, sdk_runtime=runtime)
            expected = "sdk-paint" if osr else "sdk-blank"
            require(read_packet(primary, pid, 5) == expected, "SDK open not acknowledged")
            blank, sha = observation(state, output, label, "blank", mode)
            save_blank(state, output, label)
            if osr:
                import windowless_frame
                raw = windowless_frame.read_frame(state / "windowless.bgra")
                require(hashlib.sha256(raw).hexdigest() == blank["desktopBlank"]["sourceSha256"],
                        "different frame in the desktop and engine observers")
            else:
                require(not os.path.lexists(state / "windowless.bgra"), "unexpected windowless output")
            handles, process = track(stack, pid, target, runtime, blank, host, lease)
            check_group(host, pid, runtime, blank)
            require(window(inner(pid)[-1]) == view, "desktop window changed")
            row = {"action": action, **process, "view": view, "activation": pointer,
                   "blank": sha, "profileLocked": True, "rpcOpen": True, "desktopReadPixels": osr,
                   "desktopVerified": True,
                   "guardsComplete": service_view.checked(blank, blank["desktopBlank"]["owner"]),
                   "fixtureReleased": False}
            print("Bound signed SDK supervisor", len(handles), "processes", flush=True)
            if action == "kill-desktop":
                shutdown_fd(owner_fd)
                proc.wait(timeout=10)
                row["desktopGone"] = True
            else:
                if action == "kill-host":
                    require(primary.send(b"arm-loss") == 8 and read_packet(primary, pid, 3) == "sdk-armed",
                            "unarmed host loss")
                    shutdown_fd(lease)
                    require(read_packet(primary, pid, 13) == "sdk-lost", "unexpected restart or missing loss")
                    row["lossDetected"] = True
                else:
                    require(primary.send(b"close") == 5 and read_packet(primary, pid, 18) == "sdk-reaped",
                            "missing SDK close")
                    closed, row["closed"] = observation(state, output, label, "closed", mode)
                    pair(blank, closed)
                require(not stopped(owner_fd, 0) and window(inner(pid)[-1]) == view, "desktop unavailable")
                row.update(desktopAvailable=True, profileReleased=True)
            require(os.path.lexists(state / "closed.json") == (action == "close")
                    and not os.path.lexists(state / "lost.json"), "contradictory stop result")
            end = time.monotonic() + 8
            require(all(stopped(fd, end) for fd in handles) and sibling.poll() is None
                    and sibling.communicate(b"live", timeout=2)[0] == b"live" and sibling.returncode == 0,
                    "residual processes or lost sibling")
            row.update(exited=len(handles), unrelatedSurvived=True)
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=10)
            refusal(state, output, label)
        require(0 < regular(output / (label + ".log")).st_size <= 8 * 1024**2, "unbounded desktop log")
        row["desktopLog"] = digest(output / (label + ".log"))
    require(digest(package.module / "active.json") == pointer, "changed active pointer")
    runtime_tree.check_files(runtime, package.candidate)
    return row


def exercise(desktop_root: Path, cache: Path, sdk_host: Path, output: Path):
    require(os.getuid() != 0 and output.resolve() == output, "private output required")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    inputs = source_digests()
    owner = build_owner.sources(desktop_root)
    info = dict(schema=SCHEMA, sdk=sdk_sources(), sources=inputs,
                runs=[], sandboxGatePassed=False, fixtureReleased=False, cleanup=False, complete=False)
    profile = None
    failures = []
    try:
        info["guardKernel"] = service_scope.run()
        print("Building the QA installer", flush=True)
        app, _ = build_owner.desktop(desktop_root)
        with tempfile.TemporaryDirectory(dir=cache, prefix="sdk-owner-") as folder:
            runner, info["installer"] = installer_binary.build(ROOT / "src-tauri", output)
            info["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, inputs)
            require(inputs == source_digests() and owner == build_owner.sources(desktop_root)
                    and info["sdk"] == sdk_sources(), "changed SDK or desktop source")
            print("Signing the separate SDK package", flush=True)
            with bundle.signed(cache, sdk_host) as package:
                profile = package.root
                print("Linking the QA desktop to the single signed activation", flush=True)
                target, info["desktop"] = build_owner.build(desktop_root, cache, Path(folder), sdk_package=package)
                info["inventory"] = info["desktop"]["inventory"]
                require(info["inventory"] == package.pin.inventory, "desktop and SDK package disagree")
                info["bound"] = bundle.identity(package.pin, package.base["envelopeSha256"])
                info.update(base=package.base,
                            qaPublicKeySha256=hashlib.sha256(package.public.encode()).hexdigest())
                info["install"] = bundle.install(package, output, "install", runner)
                try:
                    with bundle.materialized(package) as (runtime, pointer):
                        for action in ACTIONS:
                            try:
                                row = take(package, runtime, pointer, target, app.parent / "resources", output, action)
                            except (OSError, ValueError, subprocess.SubprocessError) as error:
                                print("SDK refusal", action, type(error).__name__, flush=True)
                                failures.append({"action": action, "class": type(error).__name__})
                                runtime_tree.check_files(runtime, package.candidate)
                                require(bundle.check_install(package) == pointer, "changed SDK on failure")
                            else:
                                info["runs"].append(row)
                        if failures:
                            info["refused"] = failures
                            raise ValueError("incomplete SDK desktop comparison")
                finally:
                    info["uninstall"] = bundle.install(package, output, "remove", runner)
                    require(not any(os.path.lexists(package.module / name) for name in ("versions", "runtime"))
                            and (package.module / "data/sentinel").read_bytes() == b"keep",
                            "SDK removal did not preserve retained data")
        require(inputs == source_digests() and owner == build_owner.sources(desktop_root)
                and info["sdk"] == sdk_sources(), "changed SDK inputs")
        info["complete"] = True
    finally:
        info["cleanup"] = profile is not None and not os.path.lexists(profile)
        with (output / "receipt.json").open("x") as out:
            json.dump(info, out, sort_keys=True, indent=2)
    require(info["cleanup"], "leftover SDK test profile")
    print("Receipt", digest(output / "receipt.json"), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("desktop", "cache", "sdk_host", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    exercise(args.desktop, args.cache, args.sdk_host, args.output)
