"""Exercise the real Linux desktop runtime as the owner of an isolated signed QA engine."""
from __future__ import annotations

from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

import build_owner
import broker_scope
import service_view
import service_scope
import windowless_frame
from desktop_box import desktop_command
from owner_tree import contained, desktop, inner, read_packet, shutdown_fd, stopped, track, window
from distribution import digest, regular, require
from runtime_image import check_root
from runtime_tree import materialized, check_tree
from signed_package import REVIEWED, ROOT, check_install, installer, signed_run
import installer_binary
import installer_inputs
from probe import source_digests
from receipt_replay import parse
import offline_traffic
import offline_profile
from control_clock import CONTROL_MS, HEARTBEAT_MS
from control_review import milliseconds, valid_frame
from x11_surface import HEIGHT, WHITE, WIDTH, png


def blank_image() -> bytes:
    return png(WHITE * (WIDTH * HEIGHT))


def require_surface(data: dict):
    frame = data["desktopBlank"]
    expected = blank_image()
    if data.get("mode") in windowless_frame.MARKERS:
        windowless_frame.check(frame, expected)
    else:
        require(valid_frame(frame, False) and frame["sha256"] == hashlib.sha256(expected).hexdigest()
                and frame["bytes"] == len(expected) and 0 <= frame["x"] and 0 <= frame["y"],
                "not the expected white QA surface")
    identities = [(r["pid"], r["start"]) for sample in data["samples"]
                  for r in sample["roles"] if r["role"] == "browser"]
    require(len(identities) == 3 and len(set(identities)) == 1
            and identities[0][0] == frame["owner"] and type(identities[0][1]) is int
            and identities[0][1] > 0, "missing window owner or changed browser")


def input_bytes(path: Path, limit: int = 1024**2 - 1) -> bytes:
    """Read a bounded, unchanged file belonging to this private observation."""
    def stamp(info):
        require(info.st_uid == os.getuid() and info.st_nlink == 1 and not info.st_mode & 0o6022
                and 0 < info.st_size <= limit, "wrong QA artifact")
        return info.st_dev, info.st_ino, info.st_ctime_ns, info.st_size

    original = stamp(regular(path))
    flags = os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK
    with os.fdopen(os.open(path, flags), "rb") as stream:
        require(stamp(os.fstat(stream.fileno())) == original, "replaced artifact")
        data = stream.read(original[-1] + 1)
        require(len(data) == original[-1] and stamp(os.fstat(stream.fileno())) == original
                and stamp(regular(path)) == original, "changed QA artifact")
    return data


def save_blank(state: Path, output: Path, label: str):
    expected = blank_image()
    captured = input_bytes(state / "blank.png", len(expected))
    require(captured == expected, "changed desktop QA surface")
    with (output / f"{label}-blank.png").open("xb") as file:
        file.write(captured)


def observation(state: Path, output: Path, label: str, phase: str, mode: str) -> tuple[dict, str]:
    name = state / (phase + ".json")
    raw = input_bytes(name)
    data = parse(raw)
    check(data, mode, phase)
    with (output / f"{label}-{phase}.json").open("xb") as file:
        file.write(raw)
    return data, hashlib.sha256(raw).hexdigest()


def bound(rows: list, data: dict) -> bool:
    controller, entry = data["controller"], data["owner"]
    if not (type(controller) is type(entry) is int and entry > controller > 1):
        return False
    hosts = [r for r in rows if r["role"] == "supervisor"]
    clients = [r for r in rows if r["role"] == "browser"]
    if len(clients) != 1:
        return False
    if data["topology"] == "host":
        return (len(hosts) == 1 and hosts[0]["pid"] == entry and hosts[0]["parent"] == controller
                and hosts[0]["inheritedControl"] is True and clients[0]["parent"] == entry
                and clients[0]["inheritedInternal"] is True and clients[0]["inheritedControl"] is False)
    return (not hosts and clients[0]["pid"] == entry and clients[0]["parent"] == controller
            and clients[0]["inheritedControl"] is True)


TERMINAL = {
    "closed": ["close-sent", "stopped", "exited"],
    "lost": ["entry-killed", "exited", "channel-lost"],
    "died": ["entry-dead", "exited", "channel-lost"],
}


def check(data: dict, mode: str, phase: str):
    hosted = mode in ("host", "host-display-blank")
    expected = [mode if mode in ("display-blank", "host-display-blank") else "accepted"]
    if mode in windowless_frame.MARKERS:
        expected = ["display-blank"]
    if hosted:
        expected.append("engine")
    expected.extend(["initialized", "blank"])
    require(offline_profile.valid(data["offlineProfile"]), "unexpected resolver")
    times = [entry["ms"] for entry in data["timeline"]]
    require([entry["event"] for entry in data["timeline"]] == data["events"]
            and times == sorted(times) and all(milliseconds(ms, CONTROL_MS) for ms in times)
            and len(data["heartbeatMs"]) == 3
            and all(milliseconds(ms, HEARTBEAT_MS) for ms in data["heartbeatMs"]),
            "outside owner control deadline")
    for sample in data["samples"]:
        require(bound(sample["roles"], data)
                and milliseconds(sample["ms"], CONTROL_MS), "changed control owner")
        require("desktop-ownership-only" in sample["blockers"], "missing ownership veto")
        for row in sample["roles"]:
            require(("desktopHold" in row) == (row["role"] == "browser"), "wrong paused role")
            if row["role"] == "browser":
                hold = row["desktopHold"]
                require(type(hold["threads"]) is type(hold["durationNs"]) is int
                        and 1 <= hold["threads"] <= 4096 and 0 < hold["durationNs"] < 500_000_000,
                        "invalid paused snapshot")
            if row["role"] in ("supervisor", "browser"):
                require(row["imageKnown"] is True and row["mappedExpectedCef"] is True
                        and row["loaderOverride"] is False, "unverified entry image")
    require_surface(data)
    service_view.checked(data, data["desktopBlank"]["owner"])
    service_view.check_start(data, data["desktopBlank"]["owner"])
    broker_scope.check(data, data["desktopBlank"]["owner"])
    broker_scope.check_osr_services(data, data["desktopBlank"]["owner"])
    if phase in TERMINAL:
        require(phase != "died" or mode in ("display-blank", *windowless_frame.MARKERS),
                "unexpected engine death")
        require(phase != "lost" or mode in ("host-display-blank", "display-blank"),
                "wrong loss experiment")
        require(offline_profile.valid(data["endProfile"]), "unexpected final resolver")
        expected.extend(TERMINAL[phase])
        require(type(data["exitCode"]) is int and data["exitCode"] == (0 if phase == "closed" else -9)
                and data["residueBeforeCleanup"] == [] and data["residueAfterCleanup"] == []
                and offline_traffic.silent(data["endTraffic"]),
                "missing clean shutdown")
    schema = windowless_frame.SCHEMAS.get(mode, "taomni-linux-qa-blank-owner-v6")
    direct_blank = mode in ("display-blank", *windowless_frame.MARKERS)
    require(mode in ("host", "direct", "display-blank", "host-display-blank", *windowless_frame.MARKERS) and phase in ("blank", *TERMINAL)
            and data["schema"] == schema
            and data["mode"] == mode and data["events"] == expected
            and data["topology"] == ("host" if hosted else "direct")
            and data.get("displayBlankControl", False) is direct_blank
            and data.get("hostDisplayBlankControl", False) is (mode == "host-display-blank")
            and ("displayBlankControl" in data) == direct_blank
            and ("hostDisplayBlankControl" in data) == (mode == "host-display-blank")
            and data["sandboxGatePassed"] is False and data["fixtureReleased"] is False
            and data["forcedOwnerCleanup"] is False and data["pongs"] == 3
            and type(data["pongs"]) is int and len(data["samples"]) == 3
            and len(data["requestGuards"]) == 3 and all(v is True for v in data["requestGuards"])
            and not {"fixture", "frames", "gpuOrderControl", "failure"}.intersection(data)
            and offline_traffic.silent(data["startTraffic"]) and offline_traffic.silent(data["decisionTraffic"]),
            "incomplete owner observations")


def actions(mode: str) -> tuple[str, ...]:
    if mode in ("host-display-blank", "display-blank"):
        return "close", "kill", "recover"
    require(mode in ("host", "direct"), "invalid desktop mode")
    return "close", "kill"


def phases(mode: str, action: str) -> tuple[str, ...]:
    require(action in actions(mode), "unknown desktop scenario")
    return {"close": ("closed",), "kill": ("kill",), "recover": ("lost", "closed")}[action]


def pair(before: dict, after: dict, phase: str = "closed") -> None:
    require(phase in TERMINAL, "unrecognized terminal state")
    events = TERMINAL[phase]
    require(after["events"] == before["events"] + events
            and after["timeline"][:-3] == before["timeline"]
            and all(after[k] == v for k, v in before.items() if k not in ("events", "timeline")),
            "mismatched stop receipt")


def start_time(data: dict) -> int:
    records = [(row["pid"], row["start"]) for sample in data["samples"] for row in sample["roles"]
               if row["pid"] == data["owner"]]
    require(len(records) == 3 and len(set(records)) == 1 and type(records[0][1]) is int
            and records[0][1] > 0, "unconfirmed launch generation")
    return records[0][1]


def refusal(state: Path, output: Path, stem: str):
    refused = state / "refused.json"
    if os.path.lexists(refused):
        raw = input_bytes(refused, 1024**2)
        with (output / (stem + "-refused.json")).open("xb") as artifact:
            artifact.write(raw)
        raise ValueError("engine controller refused desktop run")


def take(package, runtime, target, resources, output, mode: str, action: str, *, support) -> dict:
    label = mode + "-" + action
    print("Desktop", label, flush=True)
    pointer = check_install(package, updated=False)
    check_tree(runtime, package)
    with tempfile.TemporaryDirectory(dir=package.root, prefix="desktop-") as temp, ExitStack() as stack:
        work = Path(temp)
        cmd = desktop_command(target, resources, work, runtime, support=support)
        state = work / "input/state"
        stem = label
        sibling = subprocess.Popen(["/usr/bin/cat"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   cwd="/", env={})
        stack.enter_context(sibling)
        primary, peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_SEQPACKET | socket.SOCK_CLOEXEC)
        stack.callback(primary.close)
        stack.callback(peer.close)
        primary.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        output_log = stack.enter_context((output / (label + ".log")).open("xb"))
        proc = subprocess.Popen(cmd, env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"},
                                stdin=peer, stdout=output_log, stderr=subprocess.STDOUT)
        peer.close()
        try:
            pid, owner_fd, view = desktop(stack, primary, proc.pid, target, work / "profile")
            print("Verified Taomni QA main window", view["width"], view["height"], flush=True)
            row = {"mode": mode, "action": action, "view": view, "launches": [],
                   "activation": pointer, "fixtureReleased": False}
            previous = 0
            for index, phase in enumerate(phases(mode, action)):
                if index:
                    state = work / "recovery"
                    stem += "-again"
                require(not any(state.iterdir()) and not stopped(owner_fd, 0)
                        and digest(package.module / "active.json") == pointer,
                        "not a fresh generation")
                request = b"reopen" if index else b"open/" + mode.encode("ascii")
                require(primary.send(request) == len(request), "short launch request")
                root, lease = contained(stack, primary, pid)
                print("Bound isolated process handle", flush=True)
                require(read_packet(primary, pid, 55) == "blank", "desktop rejected startup")
                blank, sha = observation(state, output, stem, "blank", mode)
                require(start_time(blank) > previous, "stale launch after loss")
                previous = start_time(blank)
                save_blank(state, output, stem)
                handles, process = track(stack, pid, target, runtime, blank, root, lease)
                require(window(inner(pid)[-1]) == view, "desktop window changed before teardown")
                print("Verified desktop ownership", process["tracked"], phase, flush=True)
                launch = {"blank": sha, "phase": phase, **process}
                if phase == "kill":
                    shutdown_fd(owner_fd)
                    proc.wait(timeout=10)
                else:
                    request, answer = ((b"entry-loss", "loss-reaped") if phase == "lost"
                                       else (b"close", "reaped"))
                    require(primary.send(request) == len(request) and read_packet(primary, pid, 18) == answer,
                            "missing desktop stop receipt")
                    finished, launch[phase] = observation(state, output, stem, phase, mode)
                    pair(blank, finished, phase)
                    require(not stopped(owner_fd, 0) and window(inner(pid)[-1]) == view,
                            "desktop unavailable after plugin teardown")
                for name in ("closed", "lost"):
                    require(os.path.lexists(state / (name + ".json")) == (phase == name),
                            "unexpected stop receipt")
                deadline = time.monotonic() + 8
                require(all(stopped(fd, deadline) for fd in handles) and sibling.poll() is None,
                        "residual process or lost sibling")
                launch["exited"] = len(handles)
                require(not os.path.lexists(state / "refused.json"), "contradictory result")
                row["launches"].append(launch)
            require(sibling.communicate(b"live", timeout=2)[0] == b"live"
                    and sibling.returncode == 0, "unrelated process was interrupted")
            row["unrelatedSurvived"] = True
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=10)
            support.verify(target)
            refusal(state, output, stem)
        row["desktopLog"] = digest(output / (label + ".log"))
    require(digest(package.module / "active.json") == pointer, "changed active pointer")
    check_tree(runtime, package)
    return row


def exercise(app_root: Path, cache: Path, output: Path, *, display_only=False):
    require(os.getuid() != 0 and output.resolve() == output, "private output required")
    output.mkdir(mode=0o700)
    check_root(output, executable=False)
    sources = source_digests()
    files = build_owner.sources(app_root)
    info = {"schema": "taomni-linux-owner-v6", "inventory": REVIEWED, "sources": sources,
            "runs": [], "sandboxGatePassed": False, "fixtureReleased": False,
            "displayOnly": display_only, "cleanup": False, "complete": False}
    root = None
    failures = []
    try:
        info["guardKernel"] = service_scope.run()
        print("Checking desktop release and linking isolated owner", flush=True)
        app, _ = build_owner.desktop(app_root)
        with tempfile.TemporaryDirectory(dir=cache, prefix="owner-") as folder:
            target, info["desktop"], support = build_owner.build(app_root, cache, Path(folder))
            print("Verifying matching installer and package", flush=True)
            runner, info["installer"] = installer_binary.build(ROOT / "src-tauri", output)
            info["installer"]["inputs"] = installer_inputs.compiled(ROOT, runner.file, sources)
            require(sources == source_digests() and files == build_owner.sources(app_root),
                    "inputs changed during build")
            with signed_run(cache) as package:
                root = package.root
                info.update(base=package.base, update=package.update,
                            qaPublicKeySha256=hashlib.sha256(package.public.encode()).hexdigest())
                info["install"] = installer(package, output, "install", runner)
                try:
                    with materialized(package, updated=False) as runtime:
                        modes = ([] if display_only else ["host", "direct"]) + ["host-display-blank", "display-blank"]
                        for mode in modes:
                            for action in actions(mode):
                                require(digest(target) == info["desktop"]["owner"]
                                        and files == build_owner.sources(app_root)
                                        and sources == source_digests(), "changed desktop")
                                try:
                                    result = take(package, runtime, target, app.parent / "resources",
                                                  output, mode, action, support=support)
                                except (ValueError, TimeoutError, subprocess.TimeoutExpired) as failure:
                                    # The remaining ownership controls are independent. Never
                                    # retry or report a failed capture as a successful row.
                                    print("Refusal", mode, action, str(failure)[:128], flush=True)
                                    failures.append({"mode": mode, "action": action,
                                                     "class": type(failure).__name__})
                                    check_tree(runtime, package)
                                    check_install(package, updated=False)
                                else:
                                    info["runs"].append(result)
                        if failures:
                            info["refused"] = failures
                            raise ValueError("one or more desktop ownership controls failed")
                finally:
                    info["uninstall"] = installer(package, output, "remove", runner)
                    require(not any(os.path.lexists(package.module / name)
                                    for name in ("versions", "runtime"))
                            and (package.module / "data/sentinel").read_bytes() == b"keep",
                            "incomplete removal")
        require(sources == source_digests() and files == build_owner.sources(app_root),
                "owner inputs changed")
        info["complete"] = True
    finally:
        info["cleanup"] = root is not None and not os.path.lexists(root)
        with (output / "receipt.json").open("x") as file:
            json.dump(info, file, sort_keys=True, indent=2)
    require(info["cleanup"], "leftover profile")
    print("Receipt", digest(output / "receipt.json"), flush=True)


if __name__ == "__main__":
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("desktop", "cache", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--display-only", action="store_true")
    args = parser.parse_args()
    os.umask(0o077)
    exercise(args.desktop, args.cache, args.output, display_only=args.display_only)
