"""Offline CEF 158 Intel HD 530 OSR diagnostic. No document release or hosted claims."""
from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import stat
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path[:0] = [str(ROOT / "linux"), str(ROOT / "surface")]
import binding
import hosted_blank
import iris_session
import preflight
import seat
from sandbox_observer import require

LIBCEF = "bb53fd6cb222177012dd6ef41186ccb6abe6f19d2beabea22a2c8606bec353a3"
NODE = Path("/dev/dri/renderD128")
PCI = Path("/sys/devices/pci0000:00/0000:00:02.0")
MODULES = {
    "linux": "sandbox_observer control_channels mapped_system thread_evidence role_namespaces offline_traffic service_scope",
    "surface": "blank_peer linux_graphics",
    "linux/iris": "role_proof retirement iris_session",
    "owner": "zygote_scope service_view broker_scope fixed_zygote broker_peer",
}
MODES = ("x11", "xwayland", "wayland")
# The child reports the inside of the box only. Native presentation,
# process exit, signed inputs and admission flags belong to the caller.
OBSERVATIONS = frozenset("""
    samples events handshake control baselineFilters launchesComplete retirement startupCounts startupTree rosterPolls
    before sealed firstPaint frameOrder firstFrameDeltaNs whitePixels frameSha256
    engineDeltaNs exitBeforeCleanup remainingBeforeCleanup forcedCleanup
    remainingAfterCleanup errorSites
""".split())
REJECTIONS = {"rejectedAt", "observerError"}


def unique_fields(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "duplicate receipt field")
    return result


def decode(raw):
    def reject(_):
        raise ValueError("expected integer receipt number")
    return json.loads(raw, object_pairs_hook=unique_fields, parse_constant=reject, parse_float=reject)


def observations(raw, report):
    data = decode(raw)
    require(isinstance(data, dict) and data.keys().isdisjoint(report)
            and {"samples", "events", "handshake"} <= data.keys() <= OBSERVATIONS | REJECTIONS,
            "unexpected observer fields")
    require(isinstance(data["events"], list) and isinstance(data["samples"], list)
            and type(data["handshake"]) is bool, "invalid observations")
    if report["exit"] == 0:
        require(data.keys() == OBSERVATIONS and data["handshake"] is True, "missing observer evidence")
    return data


def device_box():
    require(os.getuid() != 0 and platform.machine() == "x86_64"
            and stat.S_ISCHR(NODE.lstat().st_mode) and NODE.lstat().st_rdev == os.makedev(226, 128)
            and Path("/sys/class/drm/renderD128/device").resolve() == PCI
            and (PCI / "vendor").read_text().strip() == "0x8086"
            and (PCI / "device").read_text().strip() == "0x1912", "wrong Intel render node")
    cmd = ["/usr/bin/bwrap", "--unshare-all", "--new-session", "--die-with-parent", "--clearenv",
           "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
           "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--dir", "/opt",
           "--dev-bind", NODE, NODE, "--ro-bind", PCI, PCI]
    for path in ("/etc/fonts", "/etc/ld.so.cache", "/etc/localtime"):
        cmd.extend(["--ro-bind", path, path])
    for path in ("/sys/dev/char/226:128", "/sys/class/drm/renderD128", "/sys/class/drm/card1",
                 "/sys/bus/pci/devices/0000:00:02.0", "/sys/dev/char/226:1"):
        require(Path(path).resolve().is_relative_to(PCI), "unexpected device link")
        cmd.extend(["--symlink", os.readlink(path), path])
    return cmd


def command(tree, driver, work, proof, topology):
    iris_session.topology_size(topology)
    cmd = [*device_box(), "--ro-bind", tree, "/opt/taomni-cef-qa",
           "--ro-bind", HERE / "observer.py", "/peer.py",
           "--bind", work, "/work", "--chdir", "/work", "--dir", "/observer",
           "--ro-bind", driver, "/opt/iris",
           "--ro-bind", proof / "iris-proof/inputs.json", "/observer/inputs.json"]
    if topology == "host":
        cmd.extend(["--ro-bind", tree / "vk_swiftshader_icd.json", "/opt/taomni-iris-host"])
    for folder, modules in MODULES.items():
        for name in modules.split():
            cmd.extend(["--ro-bind", ROOT / folder / (name + ".py"), "/observer/" + name + ".py"])
    return [*cmd, "/usr/bin/python3", "-I", "-B", "/peer.py", hosted_blank.VERSION, "forward", topology]


def verify(root, tree):
    payload = hosted_blank.manifest(tree)
    require(payload == (root / "manifest.json").read_bytes() and
            json.loads(payload)["libcef.so"][-1] == LIBCEF, "changed runtime or SDK")
    subprocess.run(["/usr/bin/openssl", "dgst", "-sha256", "-verify", root / "public.pem",
                    "-signature", root / "tree.sig"], input=payload, check=True, stdout=subprocess.DEVNULL)
    return hashlib.sha256(payload).hexdigest()


def driver_manifest(driver):
    inventory = json.loads(hosted_blank.manifest(driver))
    require(driver.resolve() == driver and driver.stat().st_mode & 0o777 == 0o700
            and all((v == ["dir", 0o700]) if v[0] == "dir" else
                    (v[0] == "file" and v[1] in (0o400, 0o500, 0o600)) for v in inventory.values()),
            "unsealed driver permissions")
    require(set(inventory) == {"egl", "gallium", "gallium/targets", "gallium/targets/dri", "gbm",
                               "egl/libEGL_mesa.so.0.0.0", "gallium/targets/dri/libgallium-25.2.8.so",
                               "gbm/libgbm.so.1", "mesa.json"} and
            json.loads((driver / "mesa.json").read_bytes()) ==
            {"file_format_version": "1.0.0", "ICD": {"library_path": "/opt/iris/egl/libEGL_mesa.so.0.0.0"}},
            "unexpected driver bundle")
    return {Path(k).name: v[-1] for k, v in inventory.items() if v[0] == "file"}


START = ["launch gpu", "launch network", "launch zygote", "launch storage", "created", "loaded-blank",
         "launch renderer", "launch renderer", "launch renderer"]
TAIL = ["browser-locked", "frame-enabled", "view-size 800 500", "blank",
        "paint 832 500", "heartbeat", "paint 800 500", "heartbeat", "paint 832 500", "heartbeat",
        "closed", "shutdown"]


def check_events(events):
    require(isinstance(events, list) and len(events) == 1 + len(START) + len(TAIL)
            and events[0] == "bootstrap " + hosted_blank.VERSION and events[-len(TAIL):] == TAIL
            and Counter(events[1:-len(TAIL)]) == Counter(START)
            and events.index("created") < events.index("loaded-blank"), "incomplete or premature frame events")


def check(report):
    for field in ("exit", "exitBeforeCleanup", "remainingBeforeCleanup", "remainingAfterCleanup"):
        require(type(report[field]) is int, "invalid exit or cleanup counter")
    require(report["exit"] == 0, "observer rejected run, inspect the matching log")
    check_events(report["events"])
    require(not ({"failure", "frameWithheld", "rejectedAt", "observerError"} & report.keys())
            and set(report["errorSites"]) <= {"bus.cc:405", "object_proxy.cc:572"},
            "contradictory outcome or CEF error")
    require(report["handshake"] is report["unchanged"] is True and
            report["remainingBeforeCleanup"] == report["remainingAfterCleanup"] == report["exitBeforeCleanup"] == 0
            and report["forcedCleanup"] is False and report["documentReleased"] is False
            and report["releaseEligible"] is False and report["seatClosed"] is report["windowClosed"] is True
            and report["nativeFrame"]["sha256"] == report["frameSha256"] and report["engineDeltaNs"] > 0
            and report["events"][-2:] == ["closed", "shutdown"] and len(report["samples"]) == 3,
            "missing work, frame or exit")
    require(type(report["engineDeltaNs"]) is int, "invalid GPU work counter")
    order = report["frameOrder"]
    require(isinstance(order, list) and len(order) == 5 and all(type(t) is int and t > 0 for t in order)
            and all(b > a for a, b in zip(order, order[1:])), "premature frame")
    protected = [report["sealed"], report["firstPaint"], *report["samples"]]
    require(type(report["firstFrameDeltaNs"]) is int and report["firstFrameDeltaNs"] > 0
            and report["firstFrameDeltaNs"] ==
            report["firstPaint"]["drm"]["engine_ns"] - report["sealed"]["drm"]["engine_ns"],
            "no new first-frame work")
    for sample in [report["before"], *protected]:
        iris_session.verify(report, sample["roles"])
        for name in ("libgallium-25.2.8.so", "libEGL_mesa.so.0.0.0"):
            require(sample["driverImages"][name] == report["driver"][name], "driver changed")
        require(sample["verifiedServicePeers"] == ["gpu-process", "network"] and not sample["gaps"]
                and "zygote:seccomp" in sample["blockers"], "missing role checks")
    require("zygote:sys-admin" in report["before"]["blockers"]
            and all(s["zygoteRetired"] is True and "zygote:sys-admin" not in s["blockers"] for s in protected),
            "incomplete retirement")


def transcript(folder):
    """Pin the exact outcome files separately from the pre-launch signature."""
    expected = {"preflight.json"} | {f"{mode}-{run}.{suffix}" for mode in MODES
                                     for run in (1, 2, 3) for suffix in ("json", "log")}
    require({p.name for p in folder.iterdir()} == expected, "incorrect batch contents")
    files = {name: binding.digest(folder / name) for name in sorted(expected)}
    return hashlib.sha256(json.dumps(files, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def receive(cmd, send, log, report):
    with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, env=seat.ENV) as run:
        try:
            # The single frame is the only cross-box payload. CEF never sees
            # server addresses, display credentials, or the GTK client.
            first = run.stdout.readline(1_048_576)
            if first == b"BGRA\n":
                pixels = run.stdout.read(1_600_000)
                require(len(pixels) == 1_600_000 and pixels.count(255) == len(pixels), "invalid OSR frame")
                send(pixels)
                run.stdin.write(b"mapped\n")
                run.stdin.flush()
                first = run.stdout.readline(1_048_576)
            report["exit"] = run.wait(timeout=5)
            require(first and not run.stdout.read(1), "missing or excess observer output")
            observed = observations(first, report)
            require(report["exit"] != 0 or "nativeFrame" in report, "no native display acknowledgement")
            report.update(observed)
        finally:
            seat.terminate(run)


def timeout(_number, _frame):
    raise TimeoutError("matrix launch exceeded deadline")


def revision():
    source = subprocess.check_output(["git", "-C", HERE, "rev-parse", "HEAD"], text=True).strip()
    dirty = subprocess.check_output(["git", "-C", HERE, "status", "--porcelain", "--", ROOT], text=True)
    require(not dirty, "commit the Linux probe before measuring")
    return source


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("tree", "proof", "driver", "weston", "output"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--pin", required=True)
    parser.add_argument("--topology", choices=("direct", "host"), required=True)
    args = parser.parse_args()
    os.umask(0o077)
    args.output.mkdir(mode=0o700)
    source = revision()
    driver = driver_manifest(args.driver)
    digest = verify(args.proof, args.tree)
    inputs = binding.verify(args.proof, args.pin, source, digest, args.topology)
    require(inputs["driver"] == driver, "wrong signed driver")
    ready = preflight.probe(args.proof / "iris_preflight", args.driver, device_box(), seat.ENV)
    (args.output / "preflight.json").write_text(json.dumps(ready, indent=2) + "\n")
    require(ready["singleThread"], "Iris initialization is incompatible with the early GPU sandbox")
    signal.signal(signal.SIGALRM, timeout)
    failures = []
    for mode in MODES:
        for attempt in range(1, 4):
            name = f"{mode}-{attempt}"
            report = dict(source=source, topology=args.topology, version=hosted_blank.VERSION, treeSha256=digest, driver=driver,
                          bindingSha256=args.pin, preflight=ready, dispatch=inputs["dispatch"],
                          mode=mode, attempt=attempt, diagnosticPassed=False, releaseEligible=False,
                          documentReleased=False, adapter="8086:1912", node=str(NODE), ozone="headless")
            start = time.monotonic()
            try:
                signal.alarm(90)
                require(revision() == source and inputs == binding.verify(args.proof, args.pin, source, digest, args.topology)
                        and driver_manifest(args.driver) == driver and verify(args.proof, args.tree) == digest,
                        "changed launch inputs")
                with (args.output / (name + ".log")).open("xb") as log, tempfile.TemporaryDirectory(
                        prefix="cef158-profile-") as work, seat.display(mode, args.weston, log, report) as send:
                    receive(command(args.tree, args.driver, work, args.proof, args.topology), send, log, report)
                report["unchanged"] = (verify(args.proof, args.tree) == digest
                                       and driver_manifest(args.driver) == driver and revision() == source
                                       and inputs == binding.verify(args.proof, args.pin, source, digest, args.topology))
                check(report)
                report["diagnosticPassed"] = True
            except Exception as error:
                failures.append(name)
                report["failure"] = f"{type(error).__name__} {error}"[:300]
            finally:
                signal.alarm(0)
                report["elapsedMs"] = round((time.monotonic() - start) * 1000)
                (args.output / (name + ".json")).write_text(json.dumps(report, indent=2) + "\n")
                print(name, report["diagnosticPassed"], report.get("firstFrameDeltaNs"),
                      report.get("engineDeltaNs"), report.get("failure"), file=sys.stderr, flush=True)
    if not failures:
        print(transcript(args.output))
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
