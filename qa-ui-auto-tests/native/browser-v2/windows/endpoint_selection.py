"""Review Windows CEF 158 local source selection, separately from strict ETW.

Read original operator and runner evidence, never a precomputed verdict. This
is an offline loopback QA check. It cannot grant network or release permissions.
"""
import argparse
import json
from pathlib import Path

from endpoint_receipt import CURRENT, TOTALS, digest, inspect_run, require


def assess(item):
    """Only the exact AFD probe may account for a strict non-loopback veto."""
    host, engine = item["module"], item["engine"]
    hosts, launches = TOTALS[item["case"]]
    watch = item["watch"]
    checks = engine["ipv6RouteChecks"]
    problems = []
    if not (item["installation"] and item["connections"] and watch.get("observerVerified") is True
            and watch["kernelNetwork"] and item["run"] in watch["runs"]):
        problems.append("missing-bound-evidence")
    # Recheck positive evidence independently. Unknown counter versions,
    # missing providers and any new veto must never be silently accepted.
    for role, row, minimum in (("host", host, hosts), ("engine", engine, launches * 5)):
        if set(row) != CURRENT:
            problems.append(role + "-missing-controls")
            continue
        if (not all(row[name] is True for name in ("traceDrained", "kernelNetwork", "retired", "tcpip"))
                or row["observedProcesses"] < minimum or row["malformed"]
                or not all(row[name] for name in ("kernelConnects", "kernelSends", "socketSends", "tcpPosted", "tcp"))
                or row["socketConnects"] <= row["ipv6RouteChecks"]):
            problems.append(role + "-incomplete-coverage")
        if any(row[k] for k in ("dns", "kernelDatagrams", "connectedDatagrams", "datagramEvents",
                                "udpMessages", "udpOwnerMatched", "udpOwnerConflict")):
            problems.append(role + "-dns-or-udp")
        if row["otherOutside"] or row["outside"] != row["ipv6RouteChecks"]:
            problems.append(role + "-other-endpoint")
        if (row["routePending"] or row["routeClosedSent"]
                or row["routeClosedQuiet"] != row["ipv6RouteChecks"]):
            problems.append(role + "-incomplete-or-sending-socket")
    if host["outside"] or host.get("networkServices"):
        problems.append("unexpected-host-probe")
    if item["connections"]:
        required = item["connections"]["module"]
        if min(host["kernelConnects"], host.get("socketConnects", 0)) < required:
            problems.append("host-origin-coverage")
    if (engine.get("networkServices") != launches or engine["kernelConnects"] < launches
            or engine.get("serviceChecks") != checks
            or not (int(bool(checks)) <= engine.get("routeServices", -1) <= min(launches, checks))):
        problems.append("unverified-network-service")
    if checks:
        if (item["processStatus"] != [0, 5] or item["strict"] or watch["exitCode"] != 5
                or item["gaps"] != ["engine-ipv6-route-check", "strict-observer"]):
            problems.append("unexplained-strict-result")
    elif item["processStatus"] != [0, 0] or not item["strict"] or item["gaps"]:
        problems.append("unexplained-strict-result")
    if item["case"].endswith("005") and not item.get("osInput"):
        problems.append("missing-input-evidence")
    if item["case"].endswith("007") and not item.get("secureWorkers"):
        problems.append("missing-worker-evidence")
    result = "local-source-selection" if checks else "strict-loopback"
    return {"finding": "unresolved" if problems else result, "gaps": problems,
            "engineChecks": checks, "closedQuiet": engine.get("routeClosedQuiet"),
            "networkServices": engine.get("networkServices"), "attributed": engine.get("serviceChecks")}


def review(records):
    """Keep all three desktop cases and the complete trace in the same review."""
    require(records, "No original observations")
    first = records[0]
    reasons = []
    if (len(records) != len(TOTALS) or {row["case"] for row in records} != set(TOTALS)
            or len({row["run"] for row in records}) != len(records)
            or {row["run"] for row in records} != set(first["watch"]["runs"])):
        reasons.append("incomplete-or-duplicate-runs")
    for name in ("watch", "trace", "desktop", "installation"):
        if any(row[name] != first[name] for row in records):
            reasons.append("mixed-" + name)
    assessments = [assess(row) for row in records]
    if any(row["gaps"] for row in assessments):
        reasons.append("unresolved-observation")
    if not any(row["engineChecks"] for row in assessments):
        reasons.append("source-selection-not-exercised")
    return {"scope": "Windows x64 CEF 158.0.7 isolated loopback QA",
            "localSelectionVerified": not reasons, "gaps": reasons,
            "allObservedRunsStrict": all(row["strict"] for row in records),
            "runs": [{**record, "sourceSelection": result}
                     for record, result in zip(records, assessments, strict=True)]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("trace", type=Path)
    parser.add_argument("selection", type=Path)
    parser.add_argument("runs", type=Path, nargs="+")
    parser.add_argument("--observer", required=True, type=Path)
    parser.add_argument("--desktop", required=True, type=Path)
    args = parser.parse_args()
    data = args.trace.read_bytes()
    plan = json.loads(args.selection.read_bytes())
    desktop = args.desktop.resolve(strict=True)
    observer = digest(args.observer)
    results = [inspect_run(run.resolve(strict=True), data, plan, desktop=desktop, observer_hash=observer,
                           diagnostic=True) for run in args.runs]
    report = review(results)
    print(json.dumps(report, sort_keys=True, indent=2))
    return 0 if report["localSelectionVerified"] else 5


if __name__ == "__main__":
    raise SystemExit(main())
