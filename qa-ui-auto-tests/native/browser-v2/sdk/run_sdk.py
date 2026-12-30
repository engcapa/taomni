"""Drive a separate Linux SDK session through the real Taomni RPC supervisor."""
from __future__ import annotations

import argparse
from contextlib import ExitStack, nullcontext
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
import cold_profile
import installer_binary
import installer_inputs
import runtime_tree
import service_scope
import sdk_seats
import service_view
import zygote_scope
from desktop_box import desktop_command
from distribution import digest, regular, require
from owner_tree import (contained, desktop, inner, read_packet, shutdown_fd, stopped, track, window)
from probe import source_digests
from run_owner import input_bytes, observation, pair, refusal, save_blank, start_time
from runtime_image import CLIENT, HOST, check_root


LOSSES = ("kill-host", "kill-engine")
CLOSES = ("close", "cycle")
REOPENS = ("cycle", *LOSSES)
ACTIONS = (*CLOSES, "kill-desktop", *LOSSES)
SCHEMA = "taomni-linux-cef-sdk-owner-v6"


def sdk_sources() -> dict:
    return {p.name: digest(p) for p in HERE.iterdir() if p.suffix in (".py", ".rs")}


def check_group(stack: ExitStack, host: int, app: int, runtime: Path, blank: dict) -> int:
    """The installed SDK binary owns the sandbox. Only its child maps libcef."""
    from owner_tree import PROC, descendants, identity, namespace, pinned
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
    # Only this private, authenticated direct engine is eligible for the
    # observer's loss control. Pin before a final check of its generation.
    browser_pid, = matches
    handle = pinned(stack, browser_pid)
    entry = PROC / str(browser_pid)
    require(blank["topology"] == "direct" and browser == blank["owner"]
            and identity(entry)[:2] == tree[browser_pid]
            and tree[browser_pid][0] == start_time(blank)
            and (entry / "exe").samefile(runtime / CLIENT)
            and tree == descendants(host) and not stopped(handle, 0), "changed SDK browser")
    return handle


def checkpoint_sha(path: Path) -> str:
    return hashlib.sha256(input_bytes(path)).hexdigest()


def retire(state: Path, retired: Path, blank: str, *, died: str | None = None,
           closed: str | None = None) -> None:
    """Rotate only our private, stopped QA engine's disposable files.

    The SDK always starts the same command with the same directories.
    Move old entries out of both mounts without following them. Never
    clear a real profile or make any selection based on engine input.
    """
    check_root(state, executable=False)
    require(state.name == "state" and state.parent.name == "input"
            and retired == state.parent.parent / "retired" and not os.path.lexists(retired)
            and checkpoint_sha(state / "blank.json") == blank, "stale recovery input")
    require(died is None or closed is None, "ambiguous terminal state")
    retired.mkdir(mode=0o700)
    flags = os.O_DIRECTORY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_RDONLY
    with ExitStack() as stack:
        old = os.open(state, flags)
        stack.callback(os.close, old)
        dest = os.open(retired, flags)
        stack.callback(os.close, dest)
        required = {"home", "config", "cache", "data", "xdg", "profile", "blank.json", "blank.png"}
        terminal = {"closed.json": closed, "died.json": died}
        for name, expected in terminal.items():
            if expected is not None:
                require(checkpoint_sha(state / name) == expected, "changed engine outcome")
                required.add(name)
        names = set(os.listdir(old))
        require(required <= names <= required | {"cef.log", "windowless.bgra"}
                and not os.listdir(dest), "unexpected QA state after shutdown")
        for name in sorted(names):
            os.rename(name, name, src_dir_fd=old, dst_dir_fd=dest)
        require(not os.listdir(old) and set(os.listdir(dest)) == names
                and os.path.samestat(os.fstat(old), state.lstat())
                and os.path.samestat(os.fstat(dest), retired.lstat())
                and checkpoint_sha(retired / "blank.json") == blank
                and all(expected is None or checkpoint_sha(retired / name) == expected
                        for name, expected in terminal.items()),
                "incomplete SDK rotation")


def switch_request(stage: str, pin: bundle.Pin, expiry: int | None, pointer: str) -> bytes:
    order = cold_profile.STAGES
    require(stage in order and pin == (bundle.CPU if stage == "upgraded" else bundle.DISPLAY)
            and (expiry is None) == (stage == "original") and pointer == bundle.pointer(pin, expiry),
            "unexpected installed SDK transition")
    # The private controller retains the exact deadline from the original
    # installation transaction. No program, path, digest or key crosses IPC.
    return b"switch/sdk/" + bytes([order.index(stage)]) + (expiry or 0).to_bytes(8, "big")


def take(package, runtime, pointer, target, resources, output, action: str, *, support, stage=None, seat=None,
         shared: cold_profile.Shared | None = None) -> dict:
    require(action in ACTIONS and (stage is None) == (shared is None)
            and (stage is None or (action == "close" and stage in cold_profile.STAGES)),
            "unexpected SDK comparison")
    if seat is not None:
        require(seat.backend in ("wayland", "xwayland") and action == "close" and stage is None
                and package.pin == bundle.CPU, "unexpected compositor comparison")
    label = "sdk-" + (seat.backend if seat is not None else (stage or action))
    mode = package.pin.mode
    osr = mode in ("windowless", "cpu-view")
    print("Taomni SDK", action, flush=True)
    runtime_tree.check_files(runtime, package.candidate)
    with tempfile.TemporaryDirectory(dir=package.root, prefix="sdk-") as temp, ExitStack() as stack:
        work = Path(temp)
        data = shared.prepare(stage, target) if shared is not None else None
        command = desktop_command(target, resources, work, runtime, support=support,
                                  sdk_version=package.pin.version, seat=seat, switch_data=data)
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
        stem = label
        try:
            if seat is not None:
                seat.start(proc.pid)
            home = shared.home if shared is not None else work / "profile"
            pid, owner_fd, view = desktop(stack, primary, proc.pid, target, home, seat=seat)
            def current():
                return seat.window(pid) if seat is not None else window(inner(pid)[-1])

            previous = 0
            for index, phase in enumerate((action, "close") if action in REOPENS else (action,)):
                if index:
                    retire(state, work / "retired", row["blank"], died=row.get("died"), closed=row.get("closed"))
                    stem += "-again"
                require(not any(state.iterdir()) and not stopped(owner_fd, 0)
                        and digest(package.module / "active.json") == pointer, "stale SDK activation")
                request = b"open/sdk"
                if index:
                    request = b"open/again" if action == "cycle" else b"reopen/sdk"
                if stage is not None:
                    request = switch_request(stage, package.pin, package.rollback_until, pointer)
                require(primary.send(request) == len(request), "short SDK request")
                require(read_packet(primary, pid, 50) == "sdk-verified", "desktop activation refused")
                print("Desktop verified installed SDK and active pointer", flush=True)
                if shared is not None:
                    profile_state = shared.verify(first=stage == "original")
                    require(read_packet(primary, pid, 3) == "sdk-profile/" + profile_state,
                            "desktop and observer disagree on Core generation")
                host, lease = contained(stack, primary, pid, sdk_runtime=runtime)
                print("Desktop bound SDK process", flush=True)
                expected = "sdk-paint" if osr else "sdk-blank"
                require(read_packet(primary, pid, 5) == expected, "SDK open not acknowledged")
                blank, sha = observation(state, output, stem, "blank", mode)
                require(start_time(blank) > previous, "stale SDK launch")
                previous = start_time(blank)
                save_blank(state, output, stem)
                if osr:
                    import windowless_frame
                    raw = windowless_frame.read_frame(state / "windowless.bgra")
                    require(hashlib.sha256(raw).hexdigest() == blank["desktopBlank"]["sourceSha256"],
                            "different frame in the desktop and engine observers")
                else:
                    require(not os.path.lexists(state / "windowless.bgra"), "unexpected windowless output")
                handles, process = track(stack, pid, target, runtime, blank, host, lease)
                browser_fd = check_group(stack, host, pid, runtime, blank)
                require(current() == view, "desktop window changed")
                launch = {"action": phase, **process, "view": view, "activation": pointer,
                          "blank": sha, "profileLocked": True, "rpcOpen": True, "desktopReadPixels": osr,
                          "desktopVerified": True,
                          "nestedZygoteSamples": zygote_scope.replay(blank, blank["desktopBlank"]["owner"]),
                          "guardsComplete": service_view.checked(blank, blank["desktopBlank"]["owner"]),
                          "fixtureReleased": False}
                print("Bound signed SDK supervisor", len(handles), "processes", flush=True)
                if phase == "kill-desktop":
                    shutdown_fd(owner_fd)
                    proc.wait(timeout=10)
                    launch["desktopGone"] = True
                else:
                    if phase in LOSSES:
                        require(primary.send(b"arm-loss") == 8 and read_packet(primary, pid, 3) == "sdk-armed",
                                "unarmed host loss")
                        require(not stopped(lease, 0) and not stopped(browser_fd, 0),
                                "unexpected early termination")
                        shutdown_fd(browser_fd if phase == "kill-engine" else lease)
                        require(read_packet(primary, pid, 13) == "sdk-lost", "unexpected restart or missing loss")
                        launch["lossDetected"] = True
                        if phase == "kill-engine":
                            require(stopped(lease, 0), "SDK host outlived failed controller")
                            died, launch["died"] = observation(state, output, stem, "died", mode)
                            pair(blank, died, "died")
                    else:
                        stop, ack = ((b"close/keep", "sdk-closed-ready") if phase == "cycle"
                                     else (b"close", "sdk-reaped"))
                        require(primary.send(stop) == len(stop) and read_packet(primary, pid, 18) == ack,
                                "missing SDK close")
                        closed, launch["closed"] = observation(state, output, stem, "closed", mode)
                        pair(blank, closed)
                    require(not stopped(owner_fd, 0) and current() == view, "desktop unavailable")
                    launch.update(desktopAvailable=True, profileReleased=True)
                require(os.path.lexists(state / "closed.json") == (phase in CLOSES)
                        and os.path.lexists(state / "died.json") == (phase == "kill-engine")
                        and not os.path.lexists(state / "lost.json"), "contradictory stop result")
                end = time.monotonic() + 8
                require(all(stopped(fd, end) for fd in handles) and sibling.poll() is None,
                        "residual processes or lost sibling")
                refusal(state, output, stem)
                launch.update(exited=len(handles), unrelatedSurvived=True)
                if index:
                    row["reopened"] = launch
                else:
                    row = launch
            require(sibling.communicate(b"live", timeout=2)[0] == b"live" and sibling.returncode == 0,
                    "unrelated process did not survive")
            if shared is not None:
                require(shared.verify() == profile_state, "profile changed while the SDK was running")
                row["profileState"] = profile_state
            if seat is not None:
                row["seat"] = seat.report()
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=10)
            support.verify(target)
            refusal(state, output, stem)
        require(0 < regular(output / (label + ".log")).st_size <= 8 * 1024**2, "unbounded desktop log")
        row["desktopLog"] = digest(output / (label + ".log"))
        if shared is not None:
            shared.finish(stage, row["profileState"])
    require(digest(package.module / "active.json") == pointer, "changed active pointer")
    runtime_tree.check_files(runtime, package.candidate)
    return row


def site(error: BaseException) -> str:
    """Locate a refused observation without serializing errors or RPC data."""
    allowed = {fn.__code__ for fn in (take, desktop_command, desktop, contained, observation,
                                      read_packet, check_group, track, save_blank, retire)}
    point = "unknown"
    trace = error.__traceback__
    while trace:
        code = trace.tb_frame.f_code
        if code in allowed:
            point = f"{code.co_name}@{trace.tb_lineno}"
        trace = trace.tb_next
    return point


def exercise(desktop_root: Path, cache: Path, sdk_host: Path, output: Path, *, platform=False):
    require(os.getuid() != 0 and output.resolve() == output, "private output required")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    inputs = source_digests()
    owner = build_owner.sources(desktop_root)
    info = dict(schema=sdk_seats.SCHEMA if platform else SCHEMA, sdk=sdk_sources(), sources=inputs,
                runs=[], sandboxGatePassed=False, fixtureReleased=False, cleanup=False, complete=False)
    profile = None
    failures = []
    try:
        info["guardKernel"] = service_scope.run()
        print("Building the QA installer", flush=True)
        app, _ = build_owner.desktop(desktop_root)
        with (tempfile.TemporaryDirectory(dir=cache, prefix="sdk-owner-") as folder,
              sdk_seats.calibrate() if platform else nullcontext() as tools):
            runner, info["installer"] = installer_binary.build(ROOT / "src-tauri", output)
            info["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, inputs)
            require(inputs == source_digests() and owner == build_owner.sources(desktop_root)
                    and info["sdk"] == sdk_sources(), "changed SDK or desktop source")
            print("Signing the separate SDK package", flush=True)
            with bundle.signed(cache, sdk_host) as package:
                profile = package.root
                require(not platform or package.pin == bundle.CPU, "platform run requires the CPU SDK")
                print("Linking the QA desktop to the single signed activation", flush=True)
                target, info["desktop"], support = build_owner.build(desktop_root, cache, Path(folder), sdk_package=package)
                info["inventory"] = info["desktop"]["inventory"]
                require(info["inventory"] == package.pin.inventory, "desktop and SDK package disagree")
                info["bound"] = bundle.identity(package.pin, package.base["envelopeSha256"])
                info.update(base=package.base,
                            qaPublicKeySha256=hashlib.sha256(package.public.encode()).hexdigest())
                info["install"] = bundle.install(package, output, "install", runner)
                try:
                    with bundle.materialized(package) as (runtime, pointer):
                        for action in (sdk_seats.BACKENDS if platform else ACTIONS):
                            print("SDK comparison", action, flush=True)
                            try:
                                with (sdk_seats.observe(action, target, tools) if platform else nullcontext()) as seat:
                                    row = take(package, runtime, pointer, target, app.parent / "resources", output,
                                               "close" if platform else action, support=support, seat=seat)
                            except (OSError, ValueError, subprocess.SubprocessError) as error:
                                print("SDK refusal", action, type(error).__name__, site(error), flush=True)
                                failures.append({"action": action, "class": type(error).__name__,
                                                 "stage": site(error)})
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
    parser.add_argument("--platform", action="store_true")
    args = parser.parse_args()
    os.umask(0o077)
    exercise(args.desktop, args.cache, args.sdk_host, args.output, platform=args.platform)
