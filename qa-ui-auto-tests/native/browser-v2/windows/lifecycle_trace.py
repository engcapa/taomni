"""Review one archived Windows CEF engine lifecycle without live Windows APIs.

The live Job observer records final exit status after all the censuses. Do not
remove those fields to simulate a live Job or infer release from the timeline.
"""
from __future__ import annotations

import math
import re

from candidate import CLIENT, EXE, QA_IMAGES, VENDOR, VERSION, bootstrap, require
from engine_protocol import (
    CONTROL_MS, WORKBENCH_MS, HEARTBEAT_MS, LAUNCHES, check_candidate, check_child_tokens,
    check_process_roles, check_shutdown,
)
from probe_modes import ENGINE_MODES, ENGINE_RELAY, INSTALL_MODES, ISOLATED, OFFSCREEN, STANDARD_SIGNED, WORKBENCH_MODES
from startup_policy import check_comparison, check_standard_access
from receipt_archive import INVALID
from service_labels import NETWORK, UNKNOWN_LAUNCHES

DENIED = {"deny", "host-deny", "registered-deny"}
FORCED = {"stop", "host-stop"}
REJECTED = UNKNOWN_LAUNCHES | {"launch unverified-network"}
ERROR_FIELDS = {"error", "failures", "failureSnapshot", "clientError", "hostError", "lateCommand"}
MAPPED = sorted({CLIENT, "chrome_elf.dll", "libcef.dll"})


def unsigned(value, bits=32) -> bool:
    return type(value) is int and 0 <= value < 2**bits


def duration(value) -> bool:
    return type(value) in (int, float) and math.isfinite(value) and value >= 0


def check_window(record: dict) -> None:
    hosted = record["mode"].startswith("host-")
    require(record["layout"] == ("small-host" if hosted else "direct"), "wrong layout")
    owner = record["pid"]
    require(unsigned(owner) and owner, "invalid principal")
    browser = owner
    if hosted:
        browser = record["browserPid"]
        host = record["host"]
        require(unsigned(browser) and browser and browser != owner and host["separate"] is True
                and unsigned(host["pid"]) and host["pid"] == owner
                and unsigned(host["childPid"]) and host["childPid"] == browser
                and unsigned(host["parentPid"]) and host["parentPid"] not in {0, owner, browser},
                "invalid supervised browser")
    else:
        require("host" not in record and "browserPid" not in record, "unexpected second principal")
    if record["mode"] in OFFSCREEN:
        require("window" not in record and record["mapped"] == MAPPED, "wrong offscreen owner")
        return
    window = record["window"]
    require(window["topLevel"] is True and unsigned(window["ownerPid"]) and window["ownerPid"] == browser
            and unsigned(window["dpi"]) and window["dpi"] and unsigned(window["hwnd"], 64)
            and window["hwnd"] and record["mapped"] == MAPPED, "wrong control window or mappings")


def protocol_events(record: dict) -> list[str]:
    events = record["events"]
    require(isinstance(events, list) and events, "missing engine events")
    completed = record["controlElapsedMs"]
    limit = WORKBENCH_MS if record["mode"] in WORKBENCH_MODES else CONTROL_MS
    require(duration(completed) and completed < limit, "missing or expired control lifetime")
    ordered, seen, launches = [], set(), set()
    previous = 0
    sent_at, replies = None, 0
    for item in events:
        event, elapsed = item["event"], item["ms"]
        require(isinstance(event, str) and duration(elapsed) and previous <= elapsed <= completed,
                "invalid event order")
        previous = elapsed
        if event == "denied metrics":
            require(record["mode"] in STANDARD_SIGNED and bootstrap(VERSION) in seen
                    and event not in seen and "shutdown" not in seen, "invalid metrics denial")
            seen.add(event)
            continue
        if event in LAUNCHES:
            require(bootstrap(record.get("cef", VERSION)) in seen and "visible" not in seen
                    and ("input-sent" not in seen or (record["mode"] in WORKBENCH_MODES
                         and "interactive" in seen and event == "launch renderer"))
                    and "denied-before-fixture" not in seen
                    and event not in REJECTED, "invalid launch")
            launches.add(event)
        else:
            ordered.append(event)
            seen.add(event)
            if event == "heartbeat-sent":
                require(sent_at is None, "overlapping heartbeats")
                sent_at = elapsed
            elif event == "heartbeat":
                samples = record["heartbeatMs"]
                # The two event timestamps are inside the recorded heartbeat
                # interval. Allow rounding of both event and duration fields.
                require(sent_at is not None and isinstance(samples, list) and replies < len(samples)
                        and duration(samples[replies]) and elapsed - sent_at <= samples[replies] + 0.02
                        and samples[replies] < HEARTBEAT_MS, "heartbeat duration mismatch")
                sent_at, replies = None, replies + 1
    require(sent_at is None and replies == len(record.get("heartbeatMs", [])), "unpaired heartbeat")
    require({"launch renderer", "launch gpu", "launch network"} <= launches, "missing launch evidence")
    return ordered


def check_protocol(record: dict) -> None:
    mode = record["mode"]
    hosted = mode.startswith("host-")
    prefix = [f"host-child {record['browserPid']}"] if hosted else []
    prefix += [bootstrap(record.get("cef", VERSION)), "profile-ready"]
    events = protocol_events(record)
    if mode in ENGINE_MODES:
        from route_proof import check_routes
        check_routes(record, events)
        return
    if mode in OFFSCREEN:
        prefix.append("offscreen")
        require(events[:3] == prefix and sorted(events[3:5]) == ["blank", "frame blank"],
                "missing blank paint or document")
        prefix += events[3:5]
    else:
        prefix += [f"window {record['window']['hwnd']}", "blank"]
    require(events[:len(prefix)] == prefix, "invalid bootstrap order")
    events = events[len(prefix):]
    if mode in DENIED:
        require(events == ["denied-before-fixture"] and not {"release", "fixture", "heartbeatMs"} & record.keys(),
                "denial occurred after release")
        return

    # CEF can report either loading signal first. During loading the supervisor
    # may request another heartbeat before both have arrived or paint succeeds.
    require(events[:3] == ["heartbeat-sent", "heartbeat", "released"], "missing initial acknowledgement")
    if mode in OFFSCREEN:
        split = events.index("input-sent")
        if mode in WORKBENCH_MODES:
            start = events.index("interactive")
            end = events.index("workbench-close")
            instant = next(item["ms"] for item in record["events"] if item["event"] == "interactive")
            metrics = record["workbench"]
            require(instant < CONTROL_MS and split < start < end and events[end + 1:end + 2] == ["closed"]
                    and all(e in {"heartbeat", "heartbeat-sent"} for e in events[start + 1:end])
                    and all(unsigned(metrics[key], 64) for key in
                            ("frames", "bytes", "acks", "commands", "tabsOpened", "peakTabs", "privateTabs"))
                    and metrics["privateTabs"] <= metrics["tabsOpened"]
                    and 0 < metrics["acks"] <= metrics["frames"] <= metrics["acks"] + 1
                    and metrics["bytes"] == metrics["frames"] * 1600000
                    and 1 <= metrics["peakTabs"] <= min(8, metrics["tabsOpened"])
                    and metrics["tabsOpened"] <= min(255, metrics["commands"])
                    and len(metrics["ackMs"]) == min(512, metrics["acks"])
                    and all(duration(value) for value in metrics["ackMs"]), "invalid workbench exchange")
            events = events[:start] + events[end + 1:]
        closing = events.index("closed")
        require(3 < split < closing and events[closing:] == ["closed", "shutdown", "normal-exit"],
                "incorrect input or close order")
        for section, required in ((events[3:split], ["frame page", "loaded", "script-ready"]),
                                  (events[split + 1:closing], ["frame input", "input-ready"])):
            signals = [event for event in section if event not in {"heartbeat", "heartbeat-sent"}]
            require(sorted(signals) == required and section.count("heartbeat") == section.count("heartbeat-sent"),
                    "incomplete offscreen interaction")
        return
    painted = events.index("visible")
    signals = set()
    for event in events[3:painted]:
        if event not in {"heartbeat-sent", "heartbeat"}:
            require(event in {"loaded", "script-ready"} and event not in signals, "unexpected loading event")
            signals.add(event)
    require(len(signals) == 2, "incomplete fixture")

    tail = events[painted + 1:]
    if mode in FORCED:
        require(tail == ["forced-exit"], "invalid forced stop")
    elif mode == "host-crash":
        require(tail == ["host-crashed-job-empty"], "invalid crash control")
    else:
        seen = set()
        for event in tail[:2]:
            check_shutdown(event, "closing", seen)
            seen.add(event)
        expected = ["host-exit 0", "normal-exit"] if hosted else ["normal-exit"]
        require(len(seen) == 2 and tail[2:] == expected, "missing normal shutdown")


def check_token(row: dict, record: dict) -> None:
    require(unsigned(row["integrityRid"]) and type(row["appContainer"]) is bool
            and type(row["restricted"]) is bool, "missing token evidence")
    if row.get("service") == NETWORK:
        access = row["packageAccess"]
        standard = record["mode"] in STANDARD_SIGNED
        require(access["lpac"] is (not standard) and access["restrictedApplications"] is True
                and access["allApplications"] is standard, "inconsistent package group observation")
        if record["mode"] in INSTALL_MODES:
            require(row.get("installCapability") is True and "installCapabilityError" not in row,
                    "missing installation capability")


def check_processes(record: dict) -> None:
    sid = record["expectedNetworkSid"]
    require(re.fullmatch(r"S-1-15-2(?:-[0-9]{1,10}){7}", sid), "invalid network identity")
    rows = record["jobTimeline"]["processes"]
    require(isinstance(rows, list) and 0 < len(rows) <= 128, "incomplete history")
    check_candidate(record)
    by_pid = {row["pid"]: row for row in rows}
    for row in rows:
        check_token(row, record)
        require(unsigned(row["exitCode"]) and "liveAtStop" not in row
                and duration(row["firstMs"]) and duration(row["exitMs"])
                and row["firstMs"] <= row["exitMs"] <= record["controlElapsedMs"],
                "incomplete final Job status")
        if row.get("service") == NETWORK:
            require(row["expectedContainer"] is True, "network identity mismatch")
    owner = record["pid"]
    browser = record.get("browserPid", owner)
    hosted = browser != owner
    principal_parent = owner if hosted else None
    if hosted:
        require(record["host"]["parentPid"] not in by_pid, "unexpected host parent")
    stages = ["blank"] if record["mode"] in DENIED else ["blank", "release", "fixture"]
    if record["mode"] in ENGINE_MODES:
        stages = ["network", "gpu", "fixture", "beforeShutdown"]
        if record["mode"] == ENGINE_RELAY:
            stages.append("secure")
        else:
            stages.extend(["tabs5", "tabs20"])
    elif record["mode"] in OFFSCREEN:
        stages.append("input")
    if record["mode"] in WORKBENCH_MODES:
        stages.append("workbenchExit")
    for name in stages:
        census = record[name]
        require(isinstance(census, list) and 0 < len(census) <= len(rows), "invalid census")
        if name in {"network", "gpu"}:
            check_child_tokens(census, sid, lpac=False)
            require([item["pid"] for item in census if item["role"] == "browser"] == [browser],
                    "missing admission owner")
            service = next(item for item in census if item.get("service") == NETWORK)
            require(service.get("isolatedStartup") is True, "missing isolated startup")
            check_standard_access(service)
        else:
            check_process_roles(census, sid, lpac=record["mode"] not in STANDARD_SIGNED)
        if name != "network":
            check_comparison(record, census)
        seen = set()
        for member in census:
            check_token(member, record)
            pid, parent = member["pid"], member["parentPid"]
            require(unsigned(pid) and pid in by_pid and pid not in seen and unsigned(parent) and parent
                    and member["privateSettingsCleared"] is True, "invalid census member")
            seen.add(pid)
            require(all(member.get(key) == by_pid[pid].get(key) for key in ("role", "service", "sandbox")),
                    "census classification mismatch")
            if pid == browser:
                if principal_parent is None:
                    require(parent not in by_pid, "wrong principal parent")
                    principal_parent = parent
                require(parent == principal_parent, "inconsistent principal parent")
            else:
                require(parent == browser, "unexpected child ancestry")


def check_exit(record: dict) -> None:
    mode = record["mode"]
    history = {row["pid"]: row["exitCode"] for row in record["jobTimeline"]["processes"]}
    code = history[record["pid"]]
    if mode in FORCED | DENIED:
        require(code == 92 and "exitCode" not in record, "unexpected Job termination")
    else:
        require(unsigned(record["exitCode"]) and code == record["exitCode"]
                and code == (94 if mode == "host-crash" else 0), "wrong principal exit")
    if mode == "host-window":
        require(unsigned(record["childExitCode"]) and history[record["browserPid"]] == record["childExitCode"] == 0,
                "wrong browser exit")
    else:
        require("childExitCode" not in record, "unexpected child receipt")
    require(record["remainingBeforeCleanup"] == record["remainingAfterCleanup"] == [],
            "unexpected cleanup of live processes")


def check_profile(record: dict) -> None:
    if record["mode"] in ISOLATED:
        require(record["startupDirectoryIntact"] is True, "network startup directory changed")
    profile = record["networkProfile"]
    require(profile["observed"] is True and profile["requested"] is True
            and profile["defaultCreated"] is True and profile["stateBesideExecutable"] is False
            and (profile["failedLaunchVersion"] is None or
                 (type(profile["failedLaunchVersion"]) is int and profile["failedLaunchVersion"] == 0)),
            "invalid network profile")
    state = record["appContainerLifecycle"]
    require(state["restored"] is True and all(state[phase][key] is False
            for phase in ("before", "afterCleanup") for key in ("registered", "folder")),
            "unconfirmed container cleanup")
    after = [state["afterExit"][key] for key in ("registered", "folder")]
    require(all(type(item) is bool for item in after), "invalid final container observation")
    if any(after):
        require(state["removeResult"] == "0x00000000", "unexpected profile removal result")
    if record["mode"] in {*INSTALL_MODES, "registered-deny"}:
        require(record["createResult"] == "0x00000000" and state["beforeProcess"]["registered"] is True
                and state["beforeProcess"]["folder"] is True, "missing pre-created profile")
    else:
        require("createResult" not in record and "beforeProcess" not in state, "wrong profile control")


def check_access(record: dict) -> None:
    require(record["codeIntact"] is True, "runtime integrity unconfirmed")
    if record["mode"] in INSTALL_MODES:
        access = record["installationAccess"]
        readers = access["readerRx"]
        require("networkCodeAccess" not in record and access["capability"] == "lpacChromeInstallFiles"
                and type(access["verifiedFiles"]) is int and access["verifiedFiles"] == 237
                and access["publicNamesSha256"] == "d909a15911895e8fd78d09d1fe0839e1a15a1c285545da8b24ee0026aa8165e1"
                and set(readers) == {"normal", "low"}, "wrong installation observation")
        for reader in readers.values():
            require(reader.keys() == {".", EXE, *MAPPED} and all(value is True for value in reader.values()),
                    "incomplete installation readers")
    else:
        code = record["networkCodeAccess"]
        require("installationAccess" not in record and code.keys() == QA_IMAGES | {
            VENDOR, "icudtl.dat", "resources.pak", "v8_context_snapshot.bin"
        } and all(item["networkRxOnly"] is True and item["userReadable"] is True for item in code.values()),
                "incomplete code access")


def review_success(record: dict) -> list[str]:
    """Check independent obligations, preserving diagnostic failures separately."""
    issues = []
    if "purpose" in record or "releaseEligible" in record or "originalImages" in record:
        issues.append("sdkControl")
    if record.get("phase") != "completed" or ERROR_FIELDS & record.keys():
        issues.append("completion")
    for name, check in (("window", check_window), ("protocol", check_protocol), ("processes", check_processes),
                        ("exit", check_exit), ("profile", check_profile), ("codeAccess", check_access)):
        try:
            check(record)
        except INVALID:
            issues.append(name)
    return issues
