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


def require(value, message):
    if not value:
        raise ValueError(message)


def digest(file):
    with file.open("rb") as source:
        return file_digest(source, "sha256").hexdigest()


def counters(lines):
    rows = [json.loads(line) for line in lines if line.startswith("{")]
    require(len(rows) == 1, "Missing or ambiguous ETW counters")
    row, = rows
    # Keep old failed observations readable. Never infer payload ownership
    # from a previous observer that only recorded the ETW header.
    require(set(row) in (COUNTERS, COUNTERS | UDP_OWNERS, COUNTERS | UDP_OWNERS | ROUTES),
            "Unexpected counter schema")
    for name, value in row.items():
        if name in {"traceDrained", "kernelNetwork", "retired", "tcpip"}:
            require(value is True, f"Missing coverage for {name}")
        else:
            require(type(value) is int and value >= 0, "Invalid counter")
    require(row["malformed"] == 0 and row["outside"] == row["otherOutside"] + row["ipv6RouteChecks"],
            "Malformed or inconsistent ETW counters")
    if UDP_OWNERS <= row.keys():
        require(row["udpMessages"] == row["udpOwnerMatched"] + row["udpOwnerConflict"],
                "Inconsistent UDP owner totals")
    return row


def observation(text, number):
    lines = text.splitlines()
    require(lines.count("control 0") == 1, "Expected one successful observer calibration")
    calibration = lines.index("control 0")
    baseline = counters(lines[:calibration])
    require(baseline["observedProcesses"] == 1 and baseline["outside"] == 0 and baseline["dns"]
            and baseline["kernelSends"] and baseline["kernelConnects"] and baseline["tcpPosted"]
            and baseline["connectedDatagrams"] and baseline["kernelDatagrams"] >= 2
            and baseline["udpMessages"] >= 2, "Incomplete DNS/TCP/UDP controls")
    ready = f"ready {number}"
    require(lines.count(ready) == 1 and lines.index(ready) > calibration, "Ambiguous run number")
    start = lines.index(ready)
    end, = [i for i, line in enumerate(lines) if line.startswith(f"completed {number} ")]
    section = lines[start + 1:end]
    require(not any(line.startswith(("ready ", "completed ")) for line in section),
            "Overlapping observations")
    require(section.count("module") == 1 and section.count("engine") == 1,
            "Expected per-process reports")
    module = counters(section[section.index("module") + 1:section.index("engine")])
    engine = counters(section[section.index("engine") + 1:])
    require(baseline.keys() == module.keys() == engine.keys(), "Mixed observer versions")
    if "udpOwnerMatched" in baseline:
        require(baseline["udpOwnerMatched"] >= 2 and not baseline["udpOwnerConflict"],
                "UDP positive controls are not owned by the observer")
    if "routeClosedQuiet" in baseline:
        require(baseline["routeClosedQuiet"] == 1 and baseline["routeClosedSent"] == 1
                and not baseline["routePending"], "Missing UDP socket lifetime controls")
    _, _, host_status, engine_status = lines[end].split()
    require(host_status in {"0", "5"} and engine_status in {"0", "5"}, "Observer did not finish")
    return module, engine, [int(host_status), int(engine_status)]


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
    if name.endswith("007"):
        restore = directory / name / "https-restored.json"
        require(restore in files and json.loads(restore.read_bytes())["restored"] is True,
                "Missing temporary trust restoration")
    return {"case": name, "desktop": binary["binary_sha256"], "caseDigest": case["case_sha256"],
            "summary": digest(summary), "receipt": digest(receipt), "artifacts": len(files)}


def describe(record, module, engine, statuses):
    hosts, launches = TOTALS[record["case"]]
    reasons = []
    if "udpOwnerMatched" not in module:
        reasons.append("missing-udp-owner-control")
    for role, row, minimum in (("host", module, hosts), ("engine", engine, launches * 5)):
        if row["observedProcesses"] < minimum:
            reasons.append(role + "-process-coverage")
        if not row["kernelSends"] or not row["tcpPosted"]:
            reasons.append(role + "-no-transmit-evidence")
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
    args = parser.parse_args()
    run = args.run.resolve(strict=True)
    number = re.fullmatch(r"w([1-9][0-9]{0,3})", run.parent.name)
    require(number and run.name.startswith("run-"), "Expected a numbered isolated desktop run")
    record = run_record(run, json.loads(args.selection.read_bytes()))
    data = args.trace.read_bytes()
    record["trace"] = sha256(data).hexdigest()
    evidence = describe(record, *observation(data.decode("utf-8-sig"), int(number[1])))
    print(json.dumps(evidence, sort_keys=True, indent=2))
    return 0 if evidence["strict"] else 5


if __name__ == "__main__":
    raise SystemExit(main())
