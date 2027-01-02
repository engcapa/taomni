"""Project only the fixed schema emitted by the signed POSIX QA host."""
from __future__ import annotations

import json
import re
from pathlib import Path

from .package import check, read, target

TRAFFIC = ["denied", "link", "dns", "proxy", "webTcp", "quic", "ice", "turn", "rtc"]
PHASES = {"entry", "handshake", "isolation", "bootstrap", "context", "census", "live", "shutdown"}
REAP_HINTS = {"reap-sigterm", "reap-sigpipe", "reap-sigsys", "reap-sigsegv", "reap-sigabrt", "reap-sigtrap",
              "reap-sigkill", "reap-signal", "reap-one", "reap-nonzero", "reap-mismatch"}
BOOT_STAGES = {"boot-initialize", "boot-initialized", "boot-context-callback",
               "boot-request-callback", "boot-bind-session"}
INIT_FAILURES = {"boot-fail-initialize", "boot-fail-profile-in-use", "boot-fail-process-notified"}
BOOT_FAILURES = INIT_FAILURES | {
    "boot-fail-create-context", "boot-fail-context-binding", "boot-fail-context-isolation",
    "boot-fail-background-pref", "boot-fail-proxy-pref", "boot-fail-context-verification",
}
NOTICES = {
    "zygote-launch", "zygote-startup", "zygote-fork", "namespace", "sandbox", "child-launch",
    "security-state", "file-broker", "seccomp", "gpu-init", "gpu-process", "gpu-policy",
    "network-service", "cef-fatal", "initialization", "x11-display", "wayland",
}


def counts(values, length):
    return (isinstance(values, list) and len(values) == length
            and all(type(v) is int and 0 <= v < 2**64 for v in values))


def project(raw):
    row = json.loads(raw)
    check(isinstance(row, dict) and set(row) == {"schema", "platform", "phase", "diagnostic", "admitted",
                                                "failure", "notices", "exitCode", "retired", "evidence", "binding"}
          and re.fullmatch("[0-9a-f]{64}", row["binding"])
          and row["schema"] == 1 and row["platform"] == target() and row["phase"] in PHASES
          and all(type(row[key]) is bool for key in ("diagnostic", "admitted", "retired"))
          and (row["exitCode"] is None or type(row["exitCode"]) is int and 0 <= row["exitCode"] < 256)
          and (row["failure"] is None or re.fullmatch("[a-z-]{1,80}", row["failure"]))
          and isinstance(row["notices"], list)
          and all(isinstance(note, str) and note in NOTICES | REAP_HINTS | BOOT_STAGES | BOOT_FAILURES
                  for note in row["notices"]), "Unexpected POSIX retirement receipt")
    boot = [note for note in row["notices"] if note in BOOT_STAGES | BOOT_FAILURES]
    if boot:
        keys = set(boot)
        check(row["platform"] == "linux-x86_64" and row["phase"] == "bootstrap"
              and not row["admitted"] and not row["diagnostic"] and row["exitCode"] != 0
              and bool(row["failure"]) and "boot-initialize" in keys and len(boot) == len(keys)
              and len(keys & BOOT_FAILURES) <= 1 and not ("boot-initialized" in keys and keys & INIT_FAILURES),
              "Unbound Linux bootstrap hints")
    hints = [note for note in row["notices"] if note in REAP_HINTS]
    if hints:
        check(len(hints) == 1 and row["platform"] == "linux-x86_64"
              and row["exitCode"] == 105 and bool(row["failure"]),
              "Unbound Linux reaper hint")
    proof = row["evidence"]
    if proof is not None:
        check(isinstance(proof, dict) and isinstance(proof.get("intent"), list)
              and len(proof["intent"]) == 7 and all(counts(pair, 2) for pair in proof["intent"]),
              "Incomplete child accounting")
        if row["platform"] == "linux-x86_64":
            check(set(proof) == {"intent", "namespaceSdk", "trafficOrder", "inbound", "outbound"}
                  and type(proof["namespaceSdk"]) is bool and proof["trafficOrder"] == TRAFFIC
                  and all(counts(proof[key], len(TRAFFIC)) for key in ("inbound", "outbound")),
                  "Incomplete Linux packet accounting")
        else:
            check(set(proof) == {"intent"}, "Unexpected macOS process evidence")
    return row


def collect(home: Path):
    base = home / "data/.qa-browser-metrics"
    if not base.exists():
        return []
    check(base.is_dir() and base.resolve(strict=True) == base, "Unowned retirement evidence")
    files = sorted(base.iterdir())
    check(len(files) <= 256, "Excessive POSIX retirement evidence")
    records = []
    for path in files:
        check(re.fullmatch("[0-9a-f-]{36}\\.json", path.name), "Unrecognized retirement evidence")
        records.append(project(read(path, 8192)))
    return records


def arguments(proc):
    image = proc.exe()
    entry = Path("/proc", str(proc.pid))
    executable = entry / "exe"
    raw = (entry / "cmdline").read_bytes()
    check(0 < len(raw) <= 128 * 1024, "Unknown Linux engine command")
    # Chromium's CHILD_ALLOW_SELF uses the existing executable descriptor.
    # Inspect the child's procfs link and inode, never our own /proc/self.
    check(image and executable.readlink() == Path(image) and executable.samefile(image),
          "Linux process no longer runs the exact installed file")
    command = raw.decode("utf-8").rstrip("\0")
    program = "/proc/self/exe" if command.startswith("/proc/self/exe\0--type=") else image
    check(command.startswith(program), "The command differs from the signed image")
    rest = command[len(program):]
    if not rest:
        return [image]
    check(rest.startswith(("\0", " ")), "Ambiguous process title")
    args = rest[1:].split("\0") if rest.startswith("\0") else rest[1:].split()
    check(all(arg and "\0" not in arg and arg != "--" and (not arg.startswith("-")
              or arg.startswith("--")) for arg in args), "Ambiguous process parameters")
    return [image, *args]


def private_role(proc, args, role):
    base = Path("/proc", str(proc.pid))
    comm = (base / "comm").read_text().strip()
    if comm == "tao-pid-guard":
        check(role in ("gpu", "network") and len(list((base / "fd").iterdir())) == 1
              and (base / "fd/3").readlink() == Path("anon_inode:[pidfd]"),
              "Unexpected service guardian")
        children = proc.children()
        check(len(children) == 1 and f"Pid:\t{children[0].pid}\n" in (base / "fdinfo/3").read_text(),
              "Service ownership mismatch")
        return role + "-guard"
    if role in ("broker", "utility-broker", "gpu-process-broker"):
        from .monitor import classify
        parent = classify(arguments(proc.parent()))
        check(parent in ("gpu", "network") and len(args) == 2
              and (role == "broker" or ("gpu" if role == "gpu-process-broker" else "network") == parent),
              "Unattributed broker")
        return parent + "-broker"
    return role


def verify_display(args, backend):
    platform = [arg.split("=", 1)[1] for arg in args if arg.startswith("--ozone-platform=")]
    check(backend in ("x11", "xwayland", "wayland") and
          platform == (["wayland"] if backend == "wayland" else ["x11"]),
          "CEF and the isolated compositor use different backends")
    return {"seat": backend, "ozone": platform[0]}


def verify_tree(nodes):
    for root, roles in nodes.items():
        check(all(roles[name] == 1 for name in ("gpu-guard", "network-guard", "gpu-broker", "network-broker"))
              and roles["zygote"] == 2, "Missing service guardian, syscall broker or zygote")
