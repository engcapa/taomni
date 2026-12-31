"""Run in the non-root bwrap PID box. Only the verified blank frame leaves it."""
from __future__ import annotations

from contextlib import ExitStack
from dataclasses import asdict
import hashlib
import json
import os
from pathlib import Path
import socket
import stat
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, "/observer")
import blank_peer
import broker_peer
import control_channels
import fixed_zygote
import iris_session
import linux_graphics
import role_namespaces
import role_proof
import retirement
import sandbox_observer as sandbox
from sandbox_observer import require


WORK = Path("/work")
IRIS = "/opt/iris/gallium/targets/dri/libgallium-25.2.8.so"
EGL = "/opt/iris/egl/libEGL_mesa.so.0.0.0"
EXTRA = {IRIS, EGL, "/usr/lib/llvm-18/lib/libLLVM.so.1"}
LAUNCHES = {"launch gpu", "launch network", "launch renderer", "launch storage", "launch zygote"}
LIMIT = 1_600_000


def verify_images(row):
    found = {}
    for line in (Path("/proc") / str(row["pid"]) / "maps").read_text().splitlines():
        fields = line.split(maxsplit=5)
        if len(fields) != 6 or "x" not in fields[1] or fields[5] not in EXTRA:
            continue
        path = Path(fields[5])
        meta = path.lstat()
        require(fields[1] == "r-xp" and stat.S_ISREG(meta.st_mode) and not meta.st_mode & 0o022
                and tuple(int(v, 16) for v in fields[3].split(":")) ==
                (os.major(meta.st_dev), os.minor(meta.st_dev)) and int(fields[4]) == meta.st_ino
                and 0 < meta.st_size < 512 * 1024 * 1024, "unexpected driver mapping")
        with path.open("rb") as stream:
            found[path.name] = hashlib.file_digest(stream, "sha256").hexdigest()
    require(row["otherExecutableFiles"] == len(found) and
            {Path(IRIS).name, Path(EGL).name} <= found.keys(), "incomplete driver inventory")
    return found


def publish(report, forward):
    frame = WORK / "view.bgra"
    with os.fdopen(os.open(frame, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as source:
        info = os.fstat(source.fileno())
        require(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid() and info.st_nlink == 1
                and info.st_size == LIMIT, "invalid paint file")
        pixels = source.read(LIMIT + 1)
        require(pixels == b"\xff" * LIMIT and os.path.samestat(info, frame.lstat()), "wrong first frame")
    frame.unlink()
    report.update(whitePixels=400000, frameSha256=hashlib.sha256(pixels).hexdigest())
    if forward:
        sys.stdout.buffer.write(b"BGRA\n" + pixels)
        sys.stdout.buffer.flush()
        require(sys.stdin.buffer.readline(8) == b"mapped\n", "missing native paint")


def exchange(stream, child, baseline, channels, report, version, forward, topology):
    membership = role_namespaces.Membership()
    peers = broker_peer.Session()
    inputs = json.loads(Path("/observer/inputs.json").read_bytes())
    expected = {k: inputs["driver"][k] for k in ("libEGL_mesa.so.0.0.0", "libgallium-25.2.8.so")}
    expected["libLLVM.so.1"] = inputs["llvm"]
    floor = baseline["filters"]
    events = report["events"]
    deadline = time.monotonic() + 30
    require(inputs["topology"] == topology, "wrong entry binding")
    wire = iris_session.Session(stream, child.pid, topology)

    def read():
        delay = deadline - time.monotonic()
        require(delay > 0 and len(events) < 64, "event deadline")
        line = wire.read(min(8, delay))
        events.append(line)
        return line

    def verify_driver(sample):
        gpu, = [r for r in sample["roles"] if r["role"] == "gpu-process" and r["pidInit"]]
        sample["driverImages"] = verify_images(gpu)
        service_broker, = [r for r in sample["roles"] if r["parent"] == gpu["pid"]]
        require(verify_images(service_broker) == sample["driverImages"] == expected
                and all(not r["otherExecutableFiles"] for r in sample["roles"] if r not in (gpu, service_broker)),
                "unaccounted executable image")
        role_proof.mappings(sample, inputs["dispatch"])

    def census(stage):
        retired = stage != "before"
        report.setdefault("rosterPolls", []).append(role_proof.settle(report["startupTree"], not retired))
        witness.check()
        sample = sandbox.observe(baseline, channels, topology, membership, retired=retired)
        if stage == "resize":
            report["samples"].append(sample)
        else:
            report[stage] = sample
        iris_session.verify({"topology": topology, "control": report["control"]}, sample["roles"], exited=False)
        peers.check(sample, browser, floor, hardware=True)
        sample["isolatedBrokerFds"] = role_proof.broker_descriptors(sample["roles"])
        role_proof.live_storage(sample["roles"])
        sample["verifiedRoles"] = role_proof.resolve(sample, browser, floor, not retired, topology)
        sample["verifiedServicePeers"] = ["gpu-process", "network"]
        if retired:
            verify_driver(sample)
        point = role_proof.capture_drm(report["startupTree"], sample, linux_graphics.fixed_sample)
        sample["drm"] = asdict(point)
        sample["localProc"] = []
        for row in sample["roles"]:
            if row["role"] not in ("gpu-process", "network") or not row["pidInit"]:
                continue
            outer = Path("/proc") / str(row["pid"])
            local = outer / "root/proc"
            flags = os.ST_RDONLY | os.ST_NOSUID | os.ST_NOEXEC | os.ST_NODEV
            require(os.statvfs(local).f_flag & flags == flags
                    and not os.path.samestat((outer / "ns/mnt").stat(), Path("/proc/self/ns/mnt").stat())
                    and os.path.samestat((outer / "ns/pid").stat(), (local / "1/ns/pid").stat())
                    and os.path.samestat((outer / "exe").stat(), (local / "1/exe").stat()),
                    "wrong service procfs")
            sample["localProc"].append(row["role"])
        require(sorted(sample["localProc"]) == ["gpu-process", "network"], "missing local procfs")
        return sample

    with ExitStack() as stack:
        witness = iris_session.Witness(stack, child, topology, channels, report)
        browser = witness.browser
        require(read() == "bootstrap " + version, "wrong CEF build")
        # Wait for the spare renderer while the view is hidden. No
        # external begin frame has been requested at this point.
        while "loaded-blank" not in events or events.count("launch renderer") < 3:
            event = read()
            require(event in LAUNCHES | {"loaded-blank", "created"}
                    and events.count(event) <= (3 if event == "launch renderer" else 1),
                    "unexpected launch or premature paint")
        require(LAUNCHES | {"created", "loaded-blank"} <= set(events)
                and events.index("created") < events.index("loaded-blank"), "missing launch or load")
        report["launchesComplete"] = time.monotonic_ns()
        role_proof.await_tree(sandbox.processes, report, topology)
        require(not (WORK / "view.bgra").exists(), "premature frame")
        before = census("before")
        role_proof.startup_tree(report, before["roles"], topology)
        fixed = fixed_zygote.FixedZygote(stack, browser, floor, before)
        original = fixed_zygote.generation(before["roles"])
        issued = time.monotonic_ns()
        fixed.seal()
        retirement.confirm(fixed, report, issued)
        wire.send("H")
        require(read() == "browser-locked", "browser thread group not sealed")

        # Keep the full startup veto, identities and initial DRM counter.
        # Hash the live GPU and broker images with both zygotes retired.
        # No authorization until all old and new checks are complete.
        report["retirement"]["hashStarted"] = time.monotonic_ns()
        verify_driver(before)
        report["retirement"]["hashFinished"] = time.monotonic_ns()

        def verified(stage):
            current = census(stage)
            fixed.verify(current)
            require(fixed_zygote.generation(current["roles"]) == original
                    and all(current[k] == before[k] for k in ("localProc", "driverImages", "systemFiles",
                                                               "verifiedRoles")), "changed process or mapping")
            current["zygoteRetired"] = True
            return linux_graphics.Graphics(**current["drm"])

        sealed = verified("sealed")
        require(sealed.continues(linux_graphics.Graphics(**before["drm"]))
                and not (WORK / "view.bgra").exists(), "unverified initial GPU or early frame")
        timing = report["frameOrder"] = [time.monotonic_ns()]
        retirement.check(report, fixed.before)
        wire.send("F")
        timing.append(time.monotonic_ns())
        require(read() == "frame-enabled" and read() == "view-size 800 500" and read() == "blank",
                "missing requested paint")
        timing.append(time.monotonic_ns())
        first = verified("firstPaint")
        require(first.continues(sealed) and first.engine_ns > sealed.engine_ns, "no GPU work for first frame")
        report["firstFrameDeltaNs"] = first.engine_ns - sealed.engine_ns
        timing.append(time.monotonic_ns())
        publish(report, forward)
        timing.append(time.monotonic_ns())

        points = []
        for width in (832, 800, 832):
            wire.send("H")
            require(read() == f"paint {width} 500" and read() == "heartbeat", "missing repaint")
            point = verified("resize")
            previous = points[-1] if points else first
            require(point.continues(previous) and point.engine_ns > previous.engine_ns,
                    "no new GPU work after resize")
            points.append(point)
        role_proof.drm_order([before, report["sealed"], report["firstPaint"], *report["samples"]], timing)
        report["engineDeltaNs"] = linux_graphics.measured_work(points)
        wire.send("Q")
        require(read() == "closed" and read() == "shutdown", "incomplete shutdown")
        witness.finish(child, wire)


def run(report, version, forward, topology):
    require(os.getuid() and not sandbox.processes() and sandbox.loopback_only()
            and not any(WORK.iterdir()) and WORK.stat().st_mode & 0o777 == 0o700, "isolation")
    baseline = sandbox.environment()
    report["baselineFilters"] = baseline["filters"]
    iris_session.topology_size(topology)
    controller, peer = socket.socketpair(type=socket.SOCK_SEQPACKET)
    with controller, peer, tempfile.TemporaryFile(dir=WORK) as errors:
        for end in (controller, peer):
            end.setsockopt(socket.SOL_SOCKET, socket.SO_PASSCRED, 1)
        channels = control_channels.pair(controller, peer)
        env = {"EGL_PLATFORM": "surfaceless", "MESA_LOADER_DRIVER_OVERRIDE": "iris",
               "__EGL_VENDOR_LIBRARY_FILENAMES": "/opt/iris/mesa.json", "MESA_SHADER_CACHE_DISABLE": "true",
               "HOME": str(WORK), "TMPDIR": str(WORK), "TAOMNI_CEF_QA_CHANNEL": str(peer.fileno())}
        child = subprocess.Popen([sandbox.HOST if topology == "host" else sandbox.CLIENT], cwd=WORK, env=env, start_new_session=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                 stderr=errors, pass_fds=(peer.fileno(),), preexec_fn=blank_peer.arm_linux)
        peer.close()
        try:
            exchange(controller, child, baseline, channels, report, version, forward, topology)
            report["handshake"] = True
        except Exception as failure:
            report["rejectedAt"] = report["events"][-1] if report["events"] else "startup"
            report["observerError"] = type(failure).__name__
            # Closing just the command direction requests a failing shutdown.
            # A rejected client never receives a normal Q acknowledgement.
            try:
                controller.shutdown(socket.SHUT_WR)
            except OSError:
                pass
            raise
        finally:
            for _ in range(100 if not report["handshake"] else 50):
                if child.poll() is not None and not sandbox.processes():
                    break
                time.sleep(.02)
            report.update(exitBeforeCleanup=child.poll(), remainingBeforeCleanup=len(sandbox.processes()))
            report["forcedCleanup"] = child.poll() is None or bool(report["remainingBeforeCleanup"])
            if report["forcedCleanup"]:
                blank_peer.cleanup(child, report)
            report["remainingAfterCleanup"] = len(sandbox.processes())
            errors.seek(0)
            limit = 512 * 1024
            data = errors.read(limit + 1)
            require(len(data) <= limit, "truncated browser diagnostic")
            sys.stderr.buffer.write(data)
            log = WORK / "cef.log"
            if log.exists():
                with os.fdopen(os.open(log, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as source:
                    meta = os.fstat(source.fileno())
                    require(stat.S_ISREG(meta.st_mode) and meta.st_uid == os.getuid() and meta.st_nlink == 1,
                            "invalid CEF log")
                    extra = source.read(limit + 1)
                    require(len(extra) <= limit and os.path.samestat(meta, log.lstat()), "truncated CEF log")
                    if extra and extra != data:
                        sys.stderr.buffer.write(extra)
                        data += b"\n" + extra
            report["errorSites"] = blank_peer.diagnostic_sites(data)
            require(all(b":ERROR:" not in line or b":ERROR:dbus/bus.cc:405]" in line
                        or b":ERROR:dbus/object_proxy.cc:572]" in line for line in data.splitlines()),
                    "unexpected CEF diagnostic")
            require(not any(v in data.lower() for v in
                            (b"gpu process exited", b"fatal:", b"crashing", b"llvmpipe", b"swrast",
                             b"swiftshader", b"called with multiple threads", b"egl_not_initialized",
                             b"error:net/disk_cache/", b"unable to create cache")),
                    "GPU, sandbox, fallback or cache failure")
            require(not report["forcedCleanup"] and not report["remainingAfterCleanup"], "incomplete exit")


if __name__ == "__main__":
    record = dict(samples=[], events=[], handshake=False)
    try:
        run(record, sys.argv[1], sys.argv[2] == "forward", sys.argv[3])
    finally:
        print(json.dumps(record), flush=True)
