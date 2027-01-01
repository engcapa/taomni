"""Physical Intel Mac observation provider for the signed offline workbench."""
from __future__ import annotations

from collections import Counter
import ctypes
import hashlib
import os
from pathlib import Path
import signal
import subprocess
import time

from blank_peer import require
from bundle_inventory import APP
from mac_exit import HelperExits, processes
from mac_graphics import sample_intel, verified_intel
from posix_observer import Census, REQUIRED

# CEF 158 uses the signed base Helper for the Metal GPU process on Intel.
# The idle GPU variant must still be present in the signed inventory.
SUFFIX = {"gpu": "", "network": "", "storage": "", "renderer": " (Renderer)"}
DENIED = {b"--no-sandbox", b"--disable-gpu-sandbox", b"--single-process",
          b"--disable-web-security", b"--in-process-gpu", b"--remote-debugging-port",
          b"--remote-debugging-pipe", b"--no-zygote-sandbox"}


class Sample(ctypes.Structure):
    _fields_ = [("birthUs", ctypes.c_uint64), ("sandbox", ctypes.c_int),
                ("writeDenied", ctypes.c_int), ("sockets", ctypes.c_int),
                ("internet", ctypes.c_int)]


def build_probe(stage: Path, record):
    source = Path(__file__).with_name("mac_census.c")
    output = stage / "mac-census.dylib"
    subprocess.run(["/usr/bin/xcrun", "clang", "-std=c17", "-O2", "-Wall", "-Wextra",
                    "-Werror", "-dynamiclib", source, "-o", output], check=True, timeout=60)
    subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none", output],
                   check=True, timeout=15)
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", output], check=True, timeout=15)
    record["probeSha256"] = hashlib.sha256(output.read_bytes()).hexdigest()
    probe = ctypes.CDLL(str(output)).sample_qa_process
    probe.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_char_p, ctypes.c_char_p,
                      ctypes.POINTER(Sample)]
    probe.restype = ctypes.c_int
    return probe


def options_valid(command, role):
    args = command.split()
    if role not in SUFFIX or DENIED.intersection(a.partition(b"=")[0] for a in args):
        return False
    types = [a for a in args if a.startswith((b"--type=", b"--utility-sub-type=",
                                             b"--service-sandbox-type="))]
    expected = {
        "gpu": [b"--type=gpu-process"],
        "renderer": [b"--type=renderer"],
        "network": [b"--type=utility", b"--utility-sub-type=network.mojom.NetworkService",
                    b"--service-sandbox-type=network"],
        "storage": [b"--type=utility", b"--utility-sub-type=storage.mojom.StorageService",
                    b"--service-sandbox-type=service"],
    }
    return sorted(types) == sorted(expected[role])


def validate_sample(row, *, helper):
    require(row["probe"] == 0 and row["birthUs"] > 0, "unidentified process or incomplete socket scan")
    require(row["internet"] == 0, "Internet socket in offline workbench")
    if helper:
        require(row["sandbox"] == 1 and row["writeDenied"] == 1, "Helper outside Seatbelt policy")
    else:
        require(row["writeDenied"] == 0, "invalid sentinel control")


class MacOwner:
    platform = "darwin-x86_64"

    def __init__(self, binary, pid, digest, probe, sentinel, metal, report):
        self.binary = binary
        self.browser_pid = pid
        self.runtime_digest = digest
        self.probe = probe
        self.sentinel = sentinel
        self.metal = metal
        self.exits = HelperExits(pid, report)
        self.report = report
        self.identities = {}
        self.report.update(census=[], events=[], eventMs=[])
        self.origin = time.monotonic()

    def sample(self, pid, role):
        binary = self.binary
        if role != "browser":
            name = APP + " Helper" + SUFFIX[role]
            binary = binary.parents[1] / "Frameworks" / (name + ".app") / "Contents/MacOS" / name
        result = Sample()
        status = self.probe(self.browser_pid, pid, os.fsencode(binary),
                            os.fsencode(self.sentinel), ctypes.byref(result))
        return dict(pid=pid, role=role, probe=status,
                    **{key: getattr(result, key) for key, _ in Sample._fields_})

    def commands(self):
        rows = dict(processes(self.browser_pid, roles=True))
        require(self.browser_pid in rows, "missing browser")
        del rows[self.browser_pid]
        self.exits.snapshot(rows.items())
        return rows

    def subscribe(self):
        # Subscribe at launch as renderers can be retired before the next
        # heartbeat. An intent is not a substitute for an observed PID.
        expected = Counter(e[7:] for e in self.report["events"] if e.startswith("launch "))
        limit = time.monotonic() + 1
        seen = set()
        while True:
            rows = self.commands()
            for pid, args in rows.items():
                # macOS runs a short enrollment status query at bootstrap.
                # It must have exited before the first full census at blank.
                if "blank" not in self.report["events"] and args in {
                        b"/usr/bin/profiles status -type enrollment", b"(profiles)"}:
                    self.report.setdefault("enrollmentQueries", {})[pid] = args.decode("ascii")
                    continue
                seen.add(pid)
                helper = self.exits.helpers.get(pid)
                if not helper:
                    # ps may observe a fork before its exec has installed argv.
                    # Every such PID still needs a full sample before returning.
                    self.report.setdefault("pendingExec", {})[pid] = {
                        "argvBytes": len(args), "parentImage": args == os.fsencode(self.binary)}
                    continue
                require("missedExit" not in helper, "untracked process in CEF group")
                if "initial" in helper:
                    continue
                role = helper["role"]
                require(options_valid(args, role), "invalid Helper arguments")
                row = self.sample(pid, role)
                helper["expectedExecutable"] = APP + " Helper" + SUFFIX[role]
                if row["probe"] or row["sandbox"] != 1 or row["writeDenied"] != 1:
                    helper["lastPending"] = row
                if not row["probe"] and row["sandbox"] == 1 and row["writeDenied"] == 1:
                    validate_sample(row, helper=True)
                    helper["initial"] = row
                    self.identities[pid] = row["birthUs"]
            observed = Counter(h["role"] for h in self.exits.helpers.values() if "initial" in h)
            if expected <= observed and seen <= self.identities.keys() and rows.keys() <= self.identities.keys():
                return rows
            require(seen <= self.identities.keys() | rows.keys(), "untracked process in CEF group")
            require(time.monotonic() < limit, "missing sandboxed Helper launch")
            time.sleep(.01)

    def confirm_retirement(self, pid, command, row):
        # Chromium may retire a renderer on navigation. A zombie has no
        # executable argv and proc_pidinfo can race the kernel's exit event.
        helper = self.exits.helpers[pid]
        require(helper["role"] == "renderer" and "initial" in helper and not row["internet"]
                and (options_valid(command, "renderer") or not command
                     or (command.startswith(b"(") and command.endswith(b")") and b"--" not in command)),
                "invalid live Helper arguments or socket")
        self.exits.collect(.05)
        require(helper.get("returncode") in (0, -signal.SIGTERM), "unconfirmed renderer retirement")
        self.report.setdefault("retirements", []).append({
            "pid": pid, "ms": self.ms(), "probe": row["probe"], "waitStatus": helper["waitStatus"]})

    def observe(self):
        limit = time.monotonic() + 1
        while True:
            result = self.census()
            if result is not None:
                return result
            require(time.monotonic() < limit, "renderer was not reaped")
            time.sleep(.01)

    def census(self):
        # A new tab can fork a renderer between a heartbeat being queued
        # and its launch notification being read. Observe it now and still
        # reconcile every launch and exit at shutdown.
        rows = self.subscribe()
        samples = [self.sample(self.browser_pid, "browser")]
        record = {"ms": self.ms(), "processes": samples}
        helpers = self.exits.helpers
        for pid, command in rows.items():
            require(pid in helpers and "initial" in helpers[pid], "unexpected process in CEF group")
            role = helpers[pid]["role"]
            row = self.sample(pid, role)
            if row["probe"] or not options_valid(command, role):
                self.confirm_retirement(pid, command, row)
                return None  # Require a new, complete sample for this heartbeat.
            samples.append(row)
            if role == "gpu":
                record["metal"] = sample_intel(pid, command)
                helpers[pid]["metal"] = record["metal"]
        for row in samples:
            validate_sample(row, helper=row["pid"] != self.browser_pid)
            require(self.identities.setdefault(row["pid"], row["birthUs"]) == row["birthUs"],
                    "process identity changed")
        roles = Counter(row["role"] for row in samples[1:])
        require(REQUIRED <= roles.keys() and roles["gpu"] == roles["network"] == 1,
                "missing or duplicate service")
        record["hardware"] = verified_intel(self.metal, helpers)
        require(record["hardware"], "no signed Intel ANGLE Metal work")
        self.report["census"].append(record)
        return Census(self.platform, self.browser_pid, self.runtime_digest, "metal",
                      frozenset(roles), (), record["hardware"],
                      all(row["internet"] == 0 for row in samples), len(rows) + 1 == len(samples))

    def ms(self):
        return round((time.monotonic() - self.origin) * 1000, 2)


class RecordedSocket:
    """Preserve the closed control protocol. Never record the WebView pairing token."""

    def __init__(self, stream, owner):
        self.stream = stream
        self.owner = owner
        self.fragment = b""

    def __getattr__(self, name):
        return getattr(self.stream, name)

    def recv(self, size):
        data = self.stream.recv(size)
        *lines, self.fragment = (self.fragment + data).split(b"\n")
        for raw in lines:
            require(len(raw) <= 128 and len(self.owner.report["events"]) < 8192, "control trace bound")
            line = raw.decode("ascii")
            self.owner.report["events"].append(line)
            self.owner.report["eventMs"].append(self.owner.ms())
        if any(line.startswith(b"launch ") for line in lines):
            self.owner.subscribe()
        if b"blank" in lines:
            self.owner.observe()
        return data

    def sendall(self, data):
        if data[:1] == b"F":
            # posix_observer sends F only after validating every white pixel
            # and the first three independently sampled heartbeat replies.
            self.owner.report["whitePixels"] = 800 * 500
            self.owner.report["releaseHeartbeats"] = self.owner.report["events"].count("heartbeat")
        if data[:1] == b"Q":
            self.owner.report["quitMs"] = self.owner.ms()
        self.stream.sendall(data)
