"""Independent role checks for the Linux Iris process set.

The generic gate remains in force. The controlled display has a smaller
scope: check every role before it can see even the first blank image.
Never interpret an opaque title as a kernel-verified broker identity.
"""
from __future__ import annotations

from collections import Counter
from itertools import islice
import os
import time

import broker_scope
import control_channels
import iris_session
import mapped_system
import offline_traffic
import role_namespaces
import sandbox_observer as sandbox
import service_view
import thread_evidence
from sandbox_observer import require


COUNTS = Counter({"browser": 1, "gpu-process": 1, "network": 1, "zygote": 2,
                  "storage": 1, "renderer": 3, "unknown": 4})
CORE = ["libcef.so", "taomni_cef_qa"]
GPU = ["libcef.so", "libvulkan.so.1", "taomni_cef_qa"]


def row_policy(row, label, startup, topology="direct"):
    browser = label in ("browser", "supervisor")
    images = ["taomni_cef_host_qa"] if label == "supervisor" else GPU if label == "gpu-process" else CORE
    worker = startup and label == "zygote" and row["pidInit"] is False
    guardian = label.endswith("-guardian")
    broker = label.endswith("-broker")
    angle = guardian or label in ("storage", "network", "gpu-process")
    identity = "controller" if browser else "single"
    require(all(type(row[field]) is int and row[field] > 0 for field in ("pid", "parent", "start"))
            and all(row[field] is True for field in
                    ("uidMatches", "gidMatches", "imageKnown", "mappedExpectedCef", "noNewPrivileges"))
            and row["loaderOverride"] is False and row["controlVariable"] is browser
            and row["runtimeImages"] == images
            and control_channels.consistent(row, topology)
            and offline_traffic.silent(row["traffic"]), "incomplete role credentials or traffic")
    require(role_namespaces.valid(row) and role_namespaces.valid_scope(row)
            and row["identityScope"] == identity and row["privatePid"] is (not (browser or guardian))
            and row["privateUser"] is (not browser) and row["privateNet"] is (not browser)
            and row["capabilitySet"] == ("sys-admin" if worker else "none")
            and row["capable"] is worker
            and row["threads"]["privileged"] == int(worker)
            and thread_evidence.validate(row) == ({"thread-privileges"} if worker else set()),
            "wrong credentials, namespace or filter")
    require(row["argumentFormat"] == ("argv" if browser or guardian else "title")
            and row["brokerHint"] == ("broker" if broker else "")
            and row["serviceSandbox"] == {"network": "network", "storage": "utility"}.get(label, "")
            and row["unsafeSwitches"] == (["--use-angle"] if angle else [])
            and row["unsafeOption"] is angle and row["softwareDriverRequested"] is False
            and row["displayProbeCommand"] is False and row["displayNetworkCommand"] is False,
            "unexpected process arguments")
    if browser:
        require(row["argumentCount"] == 1, "browser arguments")
    if broker:
        require(row["argumentCount"] == 2 and 4 <= row["fdCount"] <= 32, "broker arguments or extra descriptor")


def browser_policy(row, browser, floor, startup):
    require(row["pid"] == browser and type(row["filters"]) is int
            and row["filters"] == floor + int(not startup)
            and row["seccomp"] == (2 if row["filters"] else 0)
            and not thread_evidence.validate(row), "missing browser thread protection")


def resolve(sample, browser, floor, startup, topology="direct"):
    size = iris_session.topology_size(topology)
    counts = COUNTS + Counter(supervisor=int(topology == "host"))
    rows = sample["roles"]
    require(type(floor) is int and floor >= 0 and not sample["gaps"]
            and len(rows) == sample["processCount"] == len({r["pid"] for r in rows}) == size
            and Counter(r["role"] for r in rows) == counts, "unexpected process census")
    reasons = sandbox.blockers(rows, {"filters": floor}, topology, retired=not startup)
    require(reasons == sample["blockers"] and "zygote:seccomp" in reasons
            and ("zygote:sys-admin" in reasons) is startup
            and "invalid-pid-scope" not in reasons, "changed ordinary gate")
    root, = [r for r in rows if r["role"] == "browser"]
    browser_policy(root, browser, floor, startup)
    worker, = [r for r in rows if r["role"] == "zygote" and not r["pidInit"]]
    labels = {r["pid"]: r["role"] for r in rows if r["role"] != "unknown"}
    require(all(r["parent"] == worker["pid"] for r in rows if r["role"] in ("renderer", "storage")),
            "unbound renderer or storage")
    for role in broker_scope.SERVICES:
        guard, inner = service_view.chain(rows, role, browser, floor, hardware=True)
        service, broker = broker_scope.pair(rows, role, browser, floor, guarded=True, hardware=True)
        service_view.clean(broker, floor)
        require(service is inner and inner["filters"] >= floor + 2 and broker["filters"] >= floor + 3,
                "missing independent service filter")
        for row, suffix in ((guard, "guardian"), (broker, "broker")):
            require(row["role"] == "unknown" and row["pid"] not in labels, "duplicate child identity")
            labels[row["pid"]] = role + "-" + suffix
    require(sample["isolatedBrokerFds"] == sorted(pid for pid, label in labels.items()
                                                   if label.endswith("-broker")), "broker inventory mismatch")
    result = []
    for row in rows:
        label = labels[row["pid"]]
        row_policy(row, label, startup, topology)
        if label == "supervisor":
            require(row["filters"] == floor + 1 and row["seccomp"] == 2 and row["threads"]["total"] == 1
                    and row["fdCount"] == 5 and root["parent"] == row["pid"], "unexpected supervisor")
        result.append([row["pid"], row["start"], label])
    return result


def mappings(sample, dispatch):
    """Keep rejected paths in the raw census. Only three verified extra
    images may exist, only in the GPU and its forked broker. Reuse the
    ordinary system image checks for all remaining executable mappings.
    """
    labels = {pid: role for pid, _start, role in sample["verifiedRoles"]}
    files = sample["systemFiles"]
    require(dispatch and all(files[name]["sha256"] == digest for name, digest in dispatch.items()),
            "wrong GL or DRM library")
    mapped_system.check_inventory(sample, {})
    for row in sample["roles"]:
        names = row["systemImages"]
        if labels[row["pid"]] == "supervisor":
            require(not (set(names) & dispatch.keys()), "supervisor loaded graphics libraries")
        else:
            require(dispatch.keys() <= set(names), "missing graphics libraries")
        require(not any(
            tag in name.lower() for name in names for tag in
            ("swiftshader", "swrast", "lavapipe", "llvmpipe", "libvulkan_lvp")), "incorrect graphics stack")
        if labels[row["pid"]] in ("gpu-process", "gpu-process-broker"):
            require(type(row["otherExecutableFiles"]) is int and row["otherExecutableFiles"] == 3
                    and row["rejectedImageClasses"] == {"outside-system": 2, "other-system": 1}
                    and set(sample["driverImages"]) ==
                    {"libLLVM.so.1", "libgallium-25.2.8.so", "libEGL_mesa.so.0.0.0"}, "unverified driver mapping")
        else:
            require(type(row["otherExecutableFiles"]) is int and row["otherExecutableFiles"] == 0
                    and "rejectedImageClasses" not in row, "unexpected executable file")


def broker_descriptors(rows):
    # Session.check independently establishes the identity and direction of
    # the single remaining socket. No procfs, device, log or regular file.
    verified = []
    for row in rows:
        if row["brokerHint"] != "broker":
            continue
        entry = sandbox.PROC / str(row["pid"])
        handles = dict(control_channels.descriptors(entry))
        require(4 <= row["fdCount"] == len(handles) <= 32
                and all(handles.get(str(fd)) == "/dev/null" for fd in range(3))
                and sum(link == "/dev/null" for link in handles.values()) == len(handles) - 1
                and sum(bool(control_channels.SOCKET.fullmatch(link)) for link in handles.values()) == 1
                and sandbox.identity(entry)[:2] == (row["start"], row["parent"]),
                "unexpected inherited broker descriptor")
        verified.append(row["pid"])
    require(len(set(verified)) == len(verified) == 2, "missing broker inventory")
    return sorted(verified)


def live_storage(rows):
    """Reject alternate ANGLE values even when they have the same option label."""
    item, = [r for r in rows if r["role"] == "storage"]
    entry = sandbox.PROC / str(item["pid"])
    raw = service_view.raw(entry)
    require(sandbox.describe_arguments(raw, sandbox.CLIENT)["role"] == "storage",
            "changed storage title")
    args = sandbox.checked_arguments([raw.rstrip(b"\0").decode("ascii")], True)
    graphics = [arg for arg in args if arg.lstrip("-").startswith(
        ("use-gl", "use-angle", "gpu-sandbox-failures-fatal", "disable-gpu", "use-vulkan"))]
    require(sorted(graphics) == ["--use-angle=gl-egl", "--use-gl=angle"]
            and len(args) == item["argumentCount"] and raw == service_view.raw(entry)
            and sandbox.identity(entry)[:2] == (item["start"], item["parent"]), "wrong storage selection")


def await_tree(read, report, topology="direct"):
    size = iris_session.topology_size(topology)
    # No opportunistic retries of a rejected census. Until every launch
    # has materialized, require monotonic growth and stable parentage.
    seen = {}
    counts = report["startupCounts"] = []
    deadline = time.monotonic() + 2
    while time.monotonic() < deadline:
        live = read()
        require(all(row[2] not in ("X", "Z") for row in live.values()), "exited startup process")
        current = {pid: row[:2] for pid, row in live.items()}
        require(1 <= len(current) <= size and seen.items() <= current.items(), "startup churn")
        if current == seen and len(current) == size:
            report["startupTree"] = [[pid, *current[pid]] for pid in sorted(current)]
            return
        if current != seen:
            counts.append(len(current))
        seen = current
        time.sleep(.08)
    raise ValueError("incomplete startup process tree")


def roster(tree):
    """Read only membership for scheduling. Never substitute this for a role census."""
    live = sandbox.processes()
    require(sorted([pid, *v[:2]] for pid, v in live.items()) == tree
            and all(v[2] not in ("Z", "X") for v in live.values()), "changed tree while settling")
    result = []
    for pid, _, _ in tree:
        for kind, limit in (("task", thread_evidence.LIMIT), ("fd", control_channels.MAX_HANDLES)):
            with os.scandir(sandbox.PROC / str(pid) / kind) as entries:
                names = sorted(item.name for item in islice(entries, limit + 1))
            require(0 < len(names) <= limit and all(name.isdecimal() for name in names), "invalid roster")
            result.append(names)
    return result


def settle(tree, startup):
    # The last child launch can precede GPU worker creation. Watch the
    # task/fd rosters before starting ONE full observation. Never retry a
    # failed lookup, replace a rejected census, or pause a running process.
    required = 9 if startup else 3
    previous = None
    consecutive = 0
    for count in range(1, 41):
        current = roster(tree)
        consecutive = consecutive + 1 if current == previous else 1
        if consecutive == required:
            return count
        previous = current
        time.sleep(.05)
    raise ValueError("unstable task or descriptor roster")


def capture_drm(tree, sample, read):
    # The previous readiness observation is stale after hashing every
    # driver mapping. Schedule the one DRM sweep against fresh rosters.
    # A close during that sweep still invalidates the entire attempt.
    rows = sample["roles"]
    require(sorted([row["pid"], row["start"], row["parent"]] for row in rows) == tree,
            "changed process before DRM observation")
    sample["drmRosterPolls"] = settle(tree, False)
    start = time.monotonic_ns()
    point = read(rows)
    end = time.monotonic_ns()
    require(start < end and point.driver == "i915" and point.render_minor == 128,
            "unconfirmed GPU device or measurement time")
    sample["drmWindow"] = [start, end]
    return point


def drm_order(samples, frame_order):
    require(len(samples) == 6, "incomplete DRM windows")
    for sample in samples:
        polls = sample["drmRosterPolls"]
        window = sample["drmWindow"]
        require(type(polls) is int and 3 <= polls <= 40 and isinstance(window, list) and len(window) == 2
                and all(type(t) is int and t > 0 for t in window), "missing DRM readiness evidence")
    # The pre-frame counter must predate F. The first-frame counter must
    # follow the callback but precede delivery to the native display.
    timeline = [*samples[0]["drmWindow"], *samples[1]["drmWindow"], *frame_order[:3],
                *samples[2]["drmWindow"], *frame_order[3:]]
    for sample in samples[3:]:
        timeline.extend(sample["drmWindow"])
    require(all(a < b for a, b in zip(timeline, timeline[1:])), "out-of-order GPU measurement")


def startup_tree(report, rows, topology="direct"):
    counts = report["startupCounts"]
    require(isinstance(counts, list) and counts and counts[-1] == iris_session.topology_size(topology)
            and all(type(count) is int and count > 0 for count in counts)
            and sorted(set(counts)) == counts
            and report["startupTree"] == sorted([r["pid"], r["start"], r["parent"]] for r in rows),
            "changed startup identity")
