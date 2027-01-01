"""Correlate the two Windows ETW sessions with one installed desktop run.

A counter report is local diagnostic evidence. It never grants a release gate.
An explicit route check is still a non-loopback connect in the strict result.
"""
import argparse
from hashlib import file_digest, sha256
import json
from pathlib import Path
import re


TOTALS = {
    "TC-BV2-WIN-005": (2, 2),
    "TC-BV2-WIN-006": (1, 6),
    "TC-BV2-WIN-007": (1, 2),
}
COUNTERS = {
    "traceDrained", "kernelNetwork", "ipv6RouteChecks", "observedProcesses", "retired", "tcpip",
    "kernelConnects", "kernelSends", "kernelDatagrams", "otherOutside", "connectedDatagrams",
    "tcpPosted", "udpMessages", "datagramEvents", "tcp", "udp", "dns", "outside", "malformed",
}
UDP_OWNERS = {"udpOwnerMatched", "udpOwnerConflict"}
ROUTES = {"routeClosedQuiet", "routeClosedSent", "routePending"}
SERVICES = {"networkServices", "routeServices", "serviceChecks", "socketConnects", "socketSends"}
CURRENT = COUNTERS | UDP_OWNERS | ROUTES | SERVICES


def require(value, message):
    if not value:
        raise ValueError(message)


def digest(file):
    with file.open("rb") as source:
        return file_digest(source, "sha256").hexdigest()


def counters(lines, *, diagnostic=False):
    rows = [json.loads(line) for line in lines if line.startswith("{")]
    require(len(rows) == 1, "Missing or ambiguous ETW counters")
    row, = rows
    # Keep old failed observations readable. Never infer payload ownership
    # from a previous observer that only recorded the ETW header.
    require(set(row) in (COUNTERS, COUNTERS | UDP_OWNERS, COUNTERS | UDP_OWNERS | ROUTES, CURRENT),
            "Unexpected counter schema")
    for name, value in row.items():
        if name == "kernelNetwork" and diagnostic:
            require(type(value) is bool, "Invalid kernel coverage")
        elif name in {"traceDrained", "kernelNetwork", "retired", "tcpip"}:
            require(value is True, f"Missing coverage for {name}")
        else:
            require(type(value) is int and value >= 0, "Invalid counter")
    require(row["malformed"] == 0 and row["outside"] == row["otherOutside"] + row["ipv6RouteChecks"],
            "Malformed or inconsistent ETW counters")
    if UDP_OWNERS <= row.keys():
        require(row["udpMessages"] == row["udpOwnerMatched"] + row["udpOwnerConflict"],
                "Inconsistent UDP owner totals")
    if SERVICES <= row.keys():
        require(row["routeServices"] <= row["networkServices"] <= row["observedProcesses"]
                and row["routeServices"] <= row["serviceChecks"] <= row["ipv6RouteChecks"]
                and bool(row["routeServices"]) == bool(row["serviceChecks"])
                and row["socketConnects"] >= row["ipv6RouteChecks"],
                "Inconsistent network service totals")
    if not row["kernelNetwork"]:
        require(not any(row[k] for k in ("kernelConnects", "kernelSends", "kernelDatagrams")),
                "Unexpected counters for missing kernel session")
    return row


def observation(text, number, *, diagnostic=False):
    lines = text.splitlines()
    require(lines.count("control 0") == 1, "Expected one successful observer calibration")
    calibration = lines.index("control 0")
    baseline = counters(lines[:calibration], diagnostic=diagnostic)
    require(baseline["observedProcesses"] == 1 and baseline["outside"] == 0 and baseline["dns"]
            and baseline["tcpPosted"] and baseline["connectedDatagrams"]
            and baseline["udpMessages"] >= 2, "Incomplete DNS/TCP/UDP controls")
    if baseline["kernelNetwork"]:
        require(baseline["kernelSends"] and baseline["kernelConnects"]
                and baseline["kernelDatagrams"] >= 2, "Incomplete kernel controls")
    ready = f"ready {number}"
    require(lines.count(ready) == 1 and lines.index(ready) > calibration, "Ambiguous run number")
    start = lines.index(ready)
    end, = [i for i, line in enumerate(lines) if line.startswith(f"completed {number} ")]
    section = lines[start + 1:end]
    require(not any(line.startswith(("ready ", "completed ")) for line in section),
            "Overlapping observations")
    require(section.count("module") == 1 and section.count("engine") == 1,
            "Expected per-process reports")
    module = counters(section[section.index("module") + 1:section.index("engine")], diagnostic=diagnostic)
    engine = counters(section[section.index("engine") + 1:], diagnostic=diagnostic)
    require(baseline.keys() == module.keys() == engine.keys(), "Mixed observer versions")
    require(baseline["kernelNetwork"] == module["kernelNetwork"] == engine["kernelNetwork"],
            "Changed kernel coverage")
    if "udpOwnerMatched" in baseline:
        require(baseline["udpOwnerMatched"] >= 2 and not baseline["udpOwnerConflict"],
                "UDP positive controls are not owned by the observer")
    if "routeClosedQuiet" in baseline:
        require(baseline["routeClosedQuiet"] == 1 and baseline["routeClosedSent"] == 1
                and not baseline["routePending"], "Missing UDP socket lifetime controls")
    if "networkServices" in baseline:
        require(baseline["socketConnects"] >= 3 and baseline["socketSends"]
                and not baseline["networkServices"], "Incomplete socket controls")
    _, _, host_status, engine_status = lines[end].split()
    require(host_status in {"0", "5"} and engine_status in {"0", "5"}, "Observer did not finish")
    return module, engine, [int(host_status), int(engine_status)]


def https_evidence(directory, files):
    """Bind both worker challenges and the final teardown to the hashed run."""
    def read(name):
        path = directory / (name + ".json")
        require(path in files, f"Missing HTTPS evidence for {name}")
        return json.loads(path.read_bytes())

    restoration = read("https-restored")
    require(restoration.get("restored") is True and
            re.fullmatch(r"[A-F0-9]{64}", restoration.get("certificateSha256", "")),
            "Missing temporary trust restoration")
    events, workers = [], {}
    for phase, color in (("trusted", "56789a"), ("tunneled", "6789ab")):
        for request in (phase, phase + "-result"):
            if phase == "tunneled":
                events.append("connect")
            events.append(request)
        page = read("network-" + phase)
        pair = page["transportChecks"][phase]
        require(set(pair) == {"dedicated", "shared"}
                and all(v in ("absent", "blocked") for v in pair.values()),
                "Incomplete secure worker checks")
        workers[phase] = pair
        for name, state, active in ((phase, page, True), ("end-" + phase, read("network-end-" + phase), False)):
            require(state["phase"] == name and state["events"] == events
                    and state["transportChecks"] == workers and state["udpControl"] is True
                    and state["engineLease"] is active and state["surfaces"] == int(active)
                    and state["tabs"] == 1 and state["errors"] == 0
                    and state["pixel"] == (color if active else None),
                    "Inconsistent HTTPS worker, route or lifecycle evidence")
    return workers


def connection_evidence(directory, files, case):
    """Verify the complete timeline, including both sides of a local CONNECT."""
    if case.endswith("005"):
        stages = (("first", 1), ("second", 2), ("restored", 2), ("navigation", 3),
                  ("input", 3), ("closed", 3), ("reopened", 4), ("finished", 4))
        rows = [("workbench-" + phase, phase, ["1", "2", "3", "1"][:count]) for phase, count in stages]
    else:
        flow = (["invalid", "direct", "application", "independent", "refused", "recovery"]
                if case.endswith("006") else ["trusted", "tunneled"])
        rows, requests = [], []
        for phase in flow:
            requests.extend({"trusted": ["trusted", "trusted-result"],
                             "tunneled": ["connect", "tunneled", "connect", "tunneled-result"]}.get(phase, [phase]))
            for label in (phase, "end-" + phase):
                rows.append(("network-" + label, label, list(requests)))
    seen = []
    for name, phase, events in rows:
        path = directory / (name + ".json")
        require(path in files, f"Missing connection evidence for {phase}")
        state = json.loads(path.read_bytes())
        workbench = name.startswith("workbench-")
        require(state.get("phase") == phase and state.get("requests" if workbench else "events") == events,
                f"Incorrect request order at {phase}")
        # Older failed runs remain inspectable. Missing provenance never
        # satisfies current observation requirements, even for a single step.
        if "moduleConnections" not in state and "tunnelConnections" not in state:
            seen.append(None)
            continue
        host = state.get("moduleConnections")
        via = 0 if workbench else state.get("tunnelConnections")
        require(type(host) is int and type(via) is int and via == events.count("connect")
                and host + via == len(events), f"Incorrect socket ownership at {phase}")
        seen.append({"module": host, "tunnel": via})
    require(all(seen) or not any(seen), "Partial socket ownership evidence")
    return seen[-1]


def run_record(directory, plan):
    summary = directory / "summary.json"
    receipt = directory / "runner_receipt.json"
    s, r = json.loads(summary.read_bytes()), json.loads(receipt.read_bytes())
    require(s["mode"] == "native" and s["platform"] == "Windows" and s["workers"] == 1
            and s["identity_stable"] and not s["dry_run"] and s["identity"] == plan["identity"]
            and s["exit_code"] == 0 and r["exitCode"] == 0, "Ineligible desktop run")
    case, = s["cases"]
    name = case["id"]
    require(name in TOTALS and case["status"] == "passed", "Installed case did not pass")
    task, = [e for e in plan["entries"] if name in e["selected_ids"]
             and e["mode"] == "native" and e["platform_key"] == "windows"]
    require(plan["native_release"] and task["case_digests"][name] == case["case_sha256"],
            "Stale case evidence")
    binary = s["native_identity"]
    require(binary["identifier"] == "com.taomni.app.qa" and binary["profile"] == "release"
            and binary["source_sha256"] == s["identity"]["source_sha256"],
            "Wrong native desktop identity")
    files = set()
    for a in r["artifacts"]:
        item = (directory / a["path"]).resolve(strict=True)
        require(item.is_relative_to(directory) and item.is_file() and item not in files,
                "Unexpected receipt path")
        require(a["bytes"] == item.stat().st_size and a["sha256"] == "sha256:" + digest(item),
                "Changed runner artifact")
        files.add(item)
    require(summary in files, "Summary not covered by runner receipt")
    record = {"case": name, "desktop": binary["binary_sha256"], "caseDigest": case["case_sha256"],
              "summary": digest(summary), "receipt": digest(receipt), "artifacts": len(files)}
    record["connections"] = connection_evidence(directory / name, files, name)
    if name.endswith("007"):
        record["secureWorkers"] = https_evidence(directory / name, files)
    return record


def describe(record, module, engine, statuses):
    hosts, launches = TOTALS[record["case"]]
    reasons = []
    if "connections" in record and not record["connections"]:
        reasons.append("missing-socket-owners")
    if record.get("connections"):
        minimum = record["connections"]["module"]
        if module["kernelConnects"] < minimum:
            reasons.append("host-origin-coverage")
        if "networkServices" not in module:
            reasons.append("missing-service-controls")
    if "networkServices" in module:
        if module["networkServices"] or engine["networkServices"] != launches:
            reasons.append("network-service-coverage")
        if engine["serviceChecks"] != engine["ipv6RouteChecks"]:
            reasons.append("unattributed-route-check")
    if "udpOwnerMatched" not in module:
        reasons.append("missing-udp-owner-control")
    if "routeClosedQuiet" not in module:
        reasons.append("missing-route-controls")
    if not module["kernelNetwork"] or not engine["kernelNetwork"]:
        reasons.append("missing-kernel-network")
    for role, row, minimum in (("host", module, hosts), ("engine", engine, launches * 5)):
        if row["observedProcesses"] < minimum:
            reasons.append(role + "-process-coverage")
        if not row["kernelSends"] or not row["tcpPosted"]:
            reasons.append(role + "-no-transmit-evidence")
        if "socketConnects" in row and (row["socketConnects"] <= row["ipv6RouteChecks"]
                                       or not row["socketSends"]):
            reasons.append(role + "-socket-coverage")
        if any(row[key] for key in ("dns", "kernelDatagrams", "connectedDatagrams",
                                    "udpMessages", "datagramEvents")):
            reasons.append(role + "-dns-or-udp")
        if row.get("udpOwnerConflict"):
            reasons.append(role + "-udp-owner-conflict")
        if row["otherOutside"]:
            reasons.append(role + "-outside")
        if row["ipv6RouteChecks"]:
            reasons.append(role + "-ipv6-route-check")
        if "routeClosedQuiet" in row and (row["routePending"] or row["routeClosedSent"]
                                          or row["routeClosedQuiet"] != row["ipv6RouteChecks"]):
            reasons.append(role + "-route-socket-mismatch")
    # A listening host can send replies without making a single outbound
    # connection. Keep that gap distinct from an observed non-local endpoint.
    if not module["kernelConnects"]:
        reasons.append("host-connection-coverage")
    if engine["kernelConnects"] < launches:
        reasons.append("engine-connection-coverage")
    if any(statuses):
        reasons.append("strict-observer")
    return {**record, "module": module, "engine": engine, "processStatus": statuses,
            "gaps": reasons, "strict": not reasons}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("run", type=Path)
    parser.add_argument("trace", type=Path)
    parser.add_argument("selection", type=Path)
    parser.add_argument("--diagnostic", action="store_true",
                        help="Report unprivileged traces as incomplete (exit 5), never as passing")
    args = parser.parse_args()
    run = args.run.resolve(strict=True)
    number = re.fullmatch(r"w([1-9][0-9]{0,3})", run.parent.name)
    require(number and run.name.startswith("run-"), "Expected a numbered isolated desktop run")
    record = run_record(run, json.loads(args.selection.read_bytes()))
    data = args.trace.read_bytes()
    record["trace"] = sha256(data).hexdigest()
    evidence = describe(record, *observation(data.decode("utf-8-sig"), int(number[1]),
                                              diagnostic=args.diagnostic))
    print(json.dumps(evidence, sort_keys=True, indent=2))
    return 0 if evidence["strict"] else 5


if __name__ == "__main__":
    raise SystemExit(main())
