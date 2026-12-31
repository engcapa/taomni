"""Data checks shared by the live Windows supervisor and offline receipt review.

Never import a Job, process, window, token, or installation API here. A saved
Job history can be reviewed, but cannot recreate the live release census.
"""
from __future__ import annotations

from candidate import VERSION, bootstrap, require
from probe_modes import INSTALL_MODES, STANDARD_SIGNED
from service_labels import NETWORK as SERVICE, UNKNOWN_LAUNCHES

# Both the live supervisor and archived success checks use the same
# millisecond precision and exclusive upper limits.
CONTROL_MS = 25_000
WORKBENCH_MS = 180_000
HEARTBEAT_MS = 3_000
BOOTSTRAP = bootstrap(VERSION)
LAUNCHES = UNKNOWN_LAUNCHES | {"launch " + role for role in
                              ("renderer", "gpu", "storage", "network", "unverified-network")}


def check_sandbox(members: list[dict], expected_sid: str) -> None:
    check_process_roles(members, expected_sid, lpac=True)


def check_candidate(record: dict, members: list[dict] | None = None) -> None:
    """Only an explicitly selected signed CEF 158 comparison can opt out of LPAC."""
    standard = record["mode"] in STANDARD_SIGNED
    if standard:
        require(record.get("cef") == VERSION
                and not {"purpose", "releaseEligible", "originalImages"}.intersection(record),
                "invalid signed standard AppContainer comparison")
    if members is not None:
        check_process_roles(members, record["expectedNetworkSid"], lpac=not standard)
    check_process_history(record, members, lpac=not standard)


def network_token_matches(item: dict, lpac: bool) -> bool:
    if item.get("lpac") is not lpac or "lpacProbeError" in item:
        return False
    if lpac:
        return True
    return item.get("packageAccess") == {
        "allApplications": True, "restrictedApplications": True, "lpac": False,
    }


def check_process_roles(members: list[dict], expected_sid: str, *, lpac: bool) -> None:
    roles = [item["role"] for item in members]
    require(roles.count("browser") == 1 and roles.count("gpu-process") == 1 and "renderer" in roles,
            "missing or duplicate principal CEF roles")
    check_child_tokens(members, expected_sid, lpac=lpac)


def check_child_tokens(members: list[dict], expected_sid: str, *, lpac: bool) -> None:
    networks = [item for item in members if item.get("service") == SERVICE]
    require(len(networks) == 1, "expected one network service")
    network = networks[0]
    require(network["role"] == "utility" and network["sandbox"] == "network"
            and network["appContainer"] is True and network.get("containerSid") == expected_sid
            and network_token_matches(network, lpac),
            "network service not isolated in its own low-privilege AppContainer" if lpac
            else "network service not isolated in its own standard AppContainer")
    for item in members:
        role = item["role"]
        if role == "browser":
            continue
        require(role in {"renderer", "gpu-process", "utility"}, "unreviewed role " + role)
        if item is network:
            require(type(item["integrityRid"]) is int and 0 <= item["integrityRid"] <= 4096,
                    "unexpected network integrity level")
            continue
        if role == "utility":
            require(item.get("service") == "storage.mojom.StorageService"
                    and item.get("sandbox") == "service", "unreviewed utility service")
        maximum = 4096 if role == "gpu-process" else 0
        require(item["integrityRid"] <= maximum and item["restricted"],
                "insufficient effective sandbox on " + role)


def fixture_pixels(image) -> bool:
    colors = dict((rgb, count) for count, rgb in image.getcolors(1 << 20) or [])
    return (colors.get((23, 55, 86), 0) > image.width * image.height // 3
            and colors.get((93, 225, 191), 0) > 500 and colors.get((255, 255, 255), 0) > 500)


def check_shutdown(line: str, phase: str, seen: set[str], *, service_only: bool = False) -> None:
    if service_only:
        require(phase == "closing" and line == "shutdown" and line not in seen, "unexpected service shutdown")
        return
    require(phase == "closing" and line in {"closed", "shutdown"} and line not in seen
            and (line == "closed" or "closed" in seen), "unexpected client shutdown")


def check_history(record: dict, live: list[dict] | None = None) -> None:
    check_process_history(record, live, lpac=True)


def check_process_history(record: dict, live: list[dict] | None, *, lpac: bool) -> None:
    # Fast child exits may not leave a process in the live census. A process
    # already observed running outside its sandbox invalidates the run even if
    # a later replacement has a correct token. The live census is still required.
    trace = record.get("jobTimeline", {})
    require(not trace.get("readerError") and not trace.get("truncated") and not trace.get("unmatchedExits"),
            "incomplete Job observation")
    require(not any(event["event"] in UNKNOWN_LAUNCHES | {"launch unverified-network"}
                    for event in record["events"]), "unverified service launch in Job history")
    # The Job observer can be updating its entries on a second thread.
    # Evaluate a snapshot and fail closed on missing or incomplete samples.
    rows = [item.copy() for item in trace.get("processes", ())]
    by_pid = {item.get("pid"): item for item in rows}
    require(rows and len(rows) == len(by_pid)
            and all(type(pid) is int and 0 < pid < 2**32 for pid in by_pid),
            "missing or reused process ID in Job history")
    hosted = record.get("layout") == "small-host"
    browser = record.get("browserPid") if hosted else record.get("pid")
    require([item["pid"] for item in rows if item.get("role") == "browser"] == [browser]
            and [item["pid"] for item in rows if item.get("role") == "host"]
            == ([record.get("pid")] if hosted else []), "wrong principal in Job history")
    for item in rows:
        require(item.get("role") in {"host", "browser", "renderer", "gpu-process", "utility"}
                and "integrityRid" in item and not item.get("tokenError")
                and not item.get("sampleError") and not item.get("openError"),
                "unclassified process in Job history")
        status = item.get("exitCode", 0)
        require(type(status) is int and 0 <= status < 0x80000000 and item.get("exitNotice") != "abnormal",
                "abnormal exit in Job history")
        if item["role"] != "utility":
            require("service" not in item and "sandbox" not in item, "ambiguous role in Job history")
        if item["role"] in {"renderer", "gpu-process", "utility"} and item.get("service") != SERVICE:
            # Chromium may lower the integrity level again after the loader
            # starts. All these primary tokens must already be restricted.
            # The separate live census still requires untrusted renderer
            # and storage integrity at blank, release and first paint.
            require(item.get("restricted") is True and 0 <= item["integrityRid"] <= 4096,
                    "unrestricted or elevated child in Job history")
        if item.get("role") == "utility":
            if item.get("service") == SERVICE:
                require(item.get("sandbox") == "network" and item.get("appContainer") is True
                        and item.get("containerSid") == record["expectedNetworkSid"]
                        and network_token_matches(item, lpac)
                        and 0 <= item["integrityRid"] <= 4096,
                        "unverified network service in Job history")
                if record.get("mode") in INSTALL_MODES:
                    require(item.get("installCapability") is True and "installCapabilityError" not in item,
                            "missing installation capability in Job history")
            else:
                require(item.get("service") == "storage.mojom.StorageService"
                        and item.get("sandbox") == "service", "unreviewed utility in Job history")
    if live is None:
        return
    live_pids = {item.get("pid") for item in live}
    require(len(live_pids) == len(live), "duplicate live member in Job census")
    for item in live:
        if record.get("mode") in INSTALL_MODES and item.get("service") == SERVICE:
            require(item.get("installCapability") is True, "missing live installation capability")
        observed = by_pid.get(item.get("pid"))
        require(observed is not None and "exitCode" not in observed and "exitNotice" not in observed
                and all(observed.get(key) == item.get(key) for key in ("role", "service", "sandbox")),
                "live census disagrees with Job history")
    if hosted:
        require("exitCode" not in by_pid[record["pid"]] and "exitNotice" not in by_pid[record["pid"]],
                "host already exited in Job history")
        live_pids.add(record["pid"])
    require(all(pid in live_pids or "exitCode" in item for pid, item in by_pid.items()),
            "Job member disappeared without exit status")
