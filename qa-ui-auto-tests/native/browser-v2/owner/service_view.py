"""Corroborate the two wait-only CEF guardians. This is never admission."""
from __future__ import annotations

import base64
import os
import struct
from pathlib import Path

import offline_traffic
import role_namespaces
import service_scope
import thread_evidence
import sandbox_observer
from sandbox_observer import CLIENT, MAX_COMMAND_BYTES, PROC, checked_arguments, processes, require


SERVICES = ("gpu-process", "network")


def clean(item: dict, floor: int) -> None:
    require(role_namespaces.valid(item) and role_namespaces.valid_scope(item)
            and item["uidMatches"] is item["gidMatches"] is True
            and item["imageKnown"] is True and item["mappedExpectedCef"] is True
            and item["noNewPrivileges"] is True and item["capable"] is False
            and item["loaderOverride"] is False and item["identityScope"] == "single"
            and item["inheritedControl"] is item["inheritedInternal"] is item["controlVariable"] is False
            and item["seccomp"] == 2 and item["filters"] > floor and item["privateNet"] and item["privateUser"]
            and offline_traffic.silent(item["traffic"]) and not thread_evidence.validate(item),
            "unverified service")


def chain(rows: list[dict], role: str, browser: int, floor: int, *, angle=False, hardware=False) -> tuple[dict, dict]:
    """A guard also has the service arguments. Distinguish them by kernel facts."""
    services = [r for r in rows if r["role"] == role and r["pidInit"] is True]
    require(role in SERVICES and len(services) == 1, "expected one inner service")
    inner = services[0]
    guards = [r for r in rows if r["pid"] == inner["parent"] and r["parent"] == browser]
    require(len(guards) == 1, "missing direct guardian")
    guard = guards[0]
    require([r for r in rows if r["parent"] == guard["pid"]] == [inner],
            "unverified guardian child")
    for item in guard, inner:
        clean(item, floor)
    # Chromium may exec /proc/self/exe. The ordinary observer deliberately
    # leaves that raw argv unclassified. Only a live, same-image check of
    # *all* original arguments against the inner process can corroborate
    # the pidfd. Never assign this process the child's role.
    require(not (hardware and angle), "conflicting graphics profiles")
    expected = ["--use-angle"] if hardware else ([] if angle else ["--use-gl"])
    require(guard["role"] in (role, "unknown") and guard["brokerHint"] == ""
            and guard["unsafeSwitches"] == inner["unsafeSwitches"] == expected
            and guard["argumentCount"] == inner["argumentCount"] and inner["argumentFormat"] == "title",
            "wrong guardian arguments")
    if hardware:
        # Keep the generic policy's veto. This separate observation also
        # requires an exact, live comparison against the raw guardian argv.
        require(inner["softwareDriverRequested"] is False and not inner["displayProbeCommand"]
                and not inner["displayNetworkCommand"] and
                (role != "network" or inner["serviceSandbox"] == "network"), "wrong service profile")
    elif angle:
        require(inner["displayProbeCommand"] is False and inner["displayNetworkCommand"] is False,
                "unexpected display mode")
        if role == "gpu-process":
            require(inner["gpuFailureFatal"] is True and inner["softwareDriverRequested"] is True
                    and inner["runtimeImages"] == ["libcef.so", "libvk_swiftshader.so", "libvulkan.so.1",
                                                   "taomni_cef_qa"], "unconfirmed windowless GPU")
        else:
            require(inner["serviceSandbox"] == "network", "wrong service policy")
    elif role == "gpu-process":
        require(inner["displayProbeCommand"] is True, "wrong GPU entry")
    else:
        require(inner["displayNetworkCommand"] is True and inner["serviceSandbox"] == "network",
                "wrong network entry")
    require(guard["argumentFormat"] == "argv" and guard["pidDepth"] == 1
            and guard["filters"] == floor + 1 and guard["threads"]["total"] == 1 and guard["fdCount"] == 1
            and guard["start"] <= inner["start"] and inner["pidDepth"] == 2
            and inner["pidInit"] is True, "invalid guardian scope")
    for other in rows:
        if other is guard:
            continue
        for key in ("user", "net"):
            require(other["namespaceGroups"][key] != guard["namespaceGroups"][key], "shared guardian group")
        if other is not inner and other["parent"] != inner["pid"]:
            require(all(other["namespaceGroups"][k] != inner["namespaceGroups"][k]
                        for k in ("pid", "user", "net")), "shared service group")
    return guard, inner


def identity(rows):
    return tuple((row["pid"], row["start"], row["parent"],
                  *(row["namespaceGroups"][k] for k in ("pid", "user", "net"))) for row in rows)


def same_arguments(guard: bytes, service: bytes, argc: int) -> bool:
    if not (type(argc) is int and 1 < argc <= 1024
            and 0 < len(guard) <= MAX_COMMAND_BYTES and 0 < len(service) <= MAX_COMMAND_BYTES):
        return False
    before = guard.rstrip(b"\0").split(b"\0")
    # Compare the entire title to the independently delimited guardian
    # argv. Never split an opaque value into invented option boundaries.
    try:
        args = checked_arguments([v.decode("ascii") for v in before], False)
    except ValueError:
        return False
    return (len(args) == argc and before[0] in (CLIENT.encode(), b"/proc/self/exe")
            and all(arg and arg.isprintable() for arg in args)
            and service.rstrip(b"\0") == b" ".join([CLIENT.encode(), *before[1:]]))


def raw(entry: Path) -> bytes:
    with (entry / "cmdline").open("rb") as stream:
        return stream.read(MAX_COMMAND_BYTES + 1)


def early_gpu_request(command: bytes) -> bool:
    """Pinned Chromium 5ff9b21a serializes GpuPreferences with Mojo.

    The fifth packed bool after the eight-byte struct header requests
    sandbox startup before GL. This is intent only. Never retain the
    switch value or infer that a particular filter was installed.
    """
    if not (0 < len(command) <= MAX_COMMAND_BYTES):
        return False
    args = command.rstrip(b"\0").split(b"\0")[1:]
    values = [arg for arg in args if arg.lstrip(b"-").partition(b"=")[0] == b"gpu-preferences"]
    prefix = b"--gpu-preferences="
    if len(values) != 1 or not values[0].startswith(prefix):
        return False
    encoded = values[0][len(prefix):]
    if not 0 < len(encoded) <= 8192:
        return False
    try:
        data = base64.b64decode(encoded, validate=True)
    except ValueError:
        return False
    if len(data) < 16 or len(data) % 8 or base64.b64encode(data) != encoded:
        return False
    size, version = struct.unpack_from("<II", data)
    return version == 0 and 16 <= size <= len(data) and size % 8 == 0 and bool(data[8] & 0x10)


def hardware_request(command: bytes, role: str) -> bool:
    if role not in SERVICES or not 0 < len(command) <= MAX_COMMAND_BYTES:
        return False
    try:
        argv = checked_arguments(command.rstrip(b"\0").decode("ascii").split("\0"), False)
    except ValueError:
        return False
    if (not argv or argv[0] not in (CLIENT, "/proc/self/exe")
            or sandbox_observer.classify(argv[1:], CLIENT)[0] != role
            or sandbox_observer.unsafe_switches(argv) != ["--use-angle"]):
        return False
    expected = {"--use-gl=angle", "--use-angle=gl-egl"}
    if role == "gpu-process":
        expected.add("--gpu-sandbox-failures-fatal=yes")
    values = [v for v in argv if v.lstrip("-").startswith(
        ("use-gl", "use-angle", "gpu-sandbox-failures-fatal", "disable-gpu", "use-vulkan"))]
    return len(values) == len(expected) and set(values) == expected


def live(guard: dict, service: dict, *, early=False, hardware=False):
    entries = [PROC / str(row["pid"]) for row in (guard, service)]
    local = role_namespaces.read(PROC / "self")
    before = [role_namespaces.read(entry) for entry in entries]
    for _ in range(2):
        tasks = processes()
        require({p for p, row in tasks.items() if row[1] == guard["pid"]} == {service["pid"]},
                "changed guardian children")
        for entry, row, observed in zip(entries, (guard, service), before, strict=True):
            require(tasks[row["pid"]][:2] == (row["start"], row["parent"])
                    and tasks[row["pid"]][2] not in ("X", "Z")
                    and os.path.samestat(Path(CLIENT).lstat(), (entry / "exe").stat())
                    and role_namespaces.read(entry) == observed, "changed guardian membership")
        require(before[0]["pid"] == local["pid"] and before[1]["pid"] != local["pid"]
                and all(len({local[k], before[0][k], before[1][k]}) == 3 for k in ("user", "net")),
                "changed private namespace")
        require((entries[0] / "comm").read_bytes() == b"tao-pid-guard\n", "missing guardian name")
        service_scope.held(entries[0], service["pid"])
        command = raw(entries[0])
        if hardware:
            require(hardware_request(command, service["role"]), "invalid hardware request")
        if early:
            require(early_gpu_request(command), "early GPU sandbox not requested")
        require(same_arguments(command, raw(entries[1]), service["argumentCount"]),
                "guardian arguments changed")


def observe(sample: dict, browser: int, floor: int, *, angle=False, osr=False) -> dict[str, bool]:
    result = dict.fromkeys(SERVICES, False)
    if osr:
        sample["earlyGpuRequest"] = False
    for role in SERVICES:
        try:
            pair = chain(sample["roles"], role, browser, floor, angle=angle)
            early = osr and role == "gpu-process"
            live(*pair, early=early)
            if early:
                sample["earlyGpuRequest"] = True
            result[role] = True
        except (OSError, ValueError, KeyError, IndexError):
            pass
    return result


def checked(data: dict, browser: int) -> bool:
    guarded = data["mode"] in ("host-display-blank", "display-blank", "windowless", "cpu-view")
    previous = {}
    for sample in data["samples"]:
        require(("pidGuards" in sample) == guarded, "wrong PID experiment")
        if not guarded:
            continue
        guards = sample["pidGuards"]
        require(guards.keys() == set(SERVICES) and all(type(v) is bool for v in guards.values()),
                "missing service checks")
        for role in SERVICES:
            if guards[role]:
                pair = chain(sample["roles"], role, browser, data["baseline"]["filters"],
                             angle=data["mode"] == "windowless")
                now = identity(pair)
                require(previous.setdefault(role, now) == now, "changed service identities")
    return guarded and len(data["samples"]) == 3 and all(
        all(s["pidGuards"].values()) for s in data["samples"])


def started(rows: list[dict], browser: int, at: float) -> dict | None:
    """A readiness hint, never a substitute for any of the three samples."""
    by_pid = {r["pid"]: r for r in rows}
    require(len(by_pid) == len(rows), "ambiguous startup process")
    result = {}
    for role in SERVICES:
        matches = [r for r in rows if r.get("roleHint") == role
                   and by_pid.get(r["parent"], {}).get("parent") == browser]
        require(len(matches) <= 1, "ambiguous service startup")
        if not matches:
            return None
        item = matches[0]
        forks = [r for r in rows if r["parent"] == item["pid"]]
        require(len(forks) <= 1, "unexpected service descendants")
        if not forks:
            return None
        for row in (by_pid[item["parent"]], item, forks[0]):
            require(row["firstMs"] <= at <= row["lastMs"] and "exit" not in row
                    and all(type(row[k]) is int and row[k] > 0 for k in ("pid", "start", "parent")),
                    "service startup history gap")
        result[role] = [item["pid"], item["start"], item["parent"]]
    return result


def await_start(history, clock, browser: int) -> dict:
    """The first blank and the first service fork are independent events."""
    import time
    from control_clock import HEARTBEAT_MS

    blank = clock.report["timeline"][-1]["ms"]
    while True:
        table = processes()
        history.sample(table)
        rows = list(history.observed.values())
        first = started(rows, browser, history.last)
        now = clock.elapsed(clock.check())
        require(0 <= now - blank < HEARTBEAT_MS, "service startup deadline")
        if first:
            return {"ms": history.last, "services": first}
        time.sleep(min(0.025, clock.remaining()))


def check_start(data: dict, browser: int) -> None:
    from control_clock import HEARTBEAT_MS
    from control_review import milliseconds

    display = data["mode"] in ("host-display-blank", "display-blank", "windowless", "cpu-view")
    require(("serviceStart" in data) == display, "unexpected service startup scope")
    if not display:
        return
    first = data["serviceStart"]
    events = [item["ms"] for item in data["timeline"] if item["event"] == "blank"]
    require(len(events) == 1, "missing blank before service startup")
    blank = events[0]
    now = first["ms"]
    require(type(now) in (int, float) and milliseconds(now - blank, HEARTBEAT_MS)
            and now <= data["samples"][0]["ms"], "service check outside startup")
    rows = data["history"]["processes"]
    expected = started(rows, browser, now)
    require(expected and first["services"] == expected
            and all(type(n) is int for key in SERVICES for n in first["services"][key]),
            "changed startup evidence")
    for sample in data["samples"]:
        for role in SERVICES:
            if sample["pidGuards"][role]:
                _, service = chain(sample["roles"], role, browser, data["baseline"]["filters"],
                                   angle=data["mode"] == "windowless")
                require(expected[role] == [service["pid"], service["start"], service["parent"]],
                        "changed service since startup")
