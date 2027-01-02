"""Match Windows packet counts to the signed live engine and its real peers."""
from __future__ import annotations

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import re
import subprocess

from ...provenance import digest_file
from ...steps import StepError
from .monitor import process_key, redact
from .package import check, obj, HOST

SUMMARY = ("drained retired kernel tcpip processes services malformed dns udpMessages matched conflicts "
           "connects sends datagrams routeChecks quiet sent pending serviceChecks").split()
REJECTIONS = ("unknownLoopback unknownMapped unknownPort53 unknownTcp443 unknownUdp443 "
              "unknownTcp80 unknownTcp unknownUdp").split()
METRICS = ("loopback origin origin6 h3 h3v6 stun stun6 turn turn6 rtc rtc6 unknown "
           "connects sends datagrams bytes").split() + REJECTIONS
BROKER_STAGES = ("requests decodedRequests knownPeers paths posted decodedPosts "
                 "kernelConnects kernelSends kernelPaths otherCaller sameTcb samePath "
                 "sameOwner sameConnection sameBytes sameTime sameThread linked duplicates stale overflow "
                 "postV0 postV1 postV2 postUnsupported postTcb noConnectionId outOfOrder postAfterSend lateSend").split()


def values(text, size):
    fields = text.split(" ")
    check(len(fields) == size and all(re.fullmatch(r"0|[1-9][0-9]{0,19}", field) for field in fields),
          "Unexpected Windows packet counter")
    return list(map(int, fields))


def split_records(lines):
    positions = [i for i, text in enumerate(lines) if text.startswith("broker-stages ")]
    if not positions:
        return lines, {}, []
    check(len(positions) == 1, "Duplicate broker counters")
    start, = positions
    stages = dict(zip(BROKER_STAGES, values(lines[start][14:], len(BROKER_STAGES))))
    links = []
    for text in lines[start + 1:]:
        check(text.startswith("broker "), "Unrecognized broker record")
        links.append(values(text[7:], 8))
    return lines[:start], stages, links


def broker_links(links, stages, known, parents, senders):
    """Corroborate both ETW lifetimes with the independent signed census."""
    proof = []
    seen = set()
    totals = {}
    for browser, birth, service, started, local, origin, origin6, size in links:
        owner, caller = known.get(browser), known.get(service)
        check(browser in senders and service not in seen and owner and caller and
              owner[1] == "browser" and caller[1] == "network" and birth < started and
              abs(birth / 1e7 - 11644473600 - owner[0]) < .002 and
              abs(started / 1e7 - 11644473600 - caller[0]) < .002 and
              parents and parents.get(service) == (browser, owner[0]),
              "Unverified Windows socket handoff")
        count = local + origin + origin6
        check(count and size >= count, "Empty Windows socket handoff")
        seen.add(service)
        total = totals.setdefault(browser, Counter())
        total.update(loopback=local * 2, origin=origin * 2, origin6=origin6 * 2,
                     sends=count, connects=count, bytes=size)
        check(all(value <= senders[browser][key] for key, value in total.items()),
              "Broker evidence exceeds captured owner events")
        proof.append(dict(owner=senders[browser]["owner"], service=redact((service, caller[0])),
                          loopback=local, origin=origin, origin6=origin6, bytes=size))
    check(stages.get("linked", 0) == sum(total["sends"] for total in totals.values()),
          "Mismatched Windows socket handoff totals")
    return proof


def parse(raw, known, parents=None):
    check(0 < len(raw) <= 65536, "Unbounded observer result")
    lines = raw.decode("ascii").splitlines()
    check(len(lines) >= 2 and lines[0].startswith("summary "), "Missing Windows event summary")
    summary = dict(zip(SUMMARY, values(lines[0][8:], len(SUMMARY))))
    peers = []
    senders = {}
    records, stages, links = split_records(lines[1:])
    for text in records:
        check(text.startswith("owner "), "Unrecognized Windows event record")
        pid, birth, network, *row = values(text[6:], len(METRICS) + 3)
        target = known.get(pid)
        check(target and pid not in senders and abs((birth / 1e7 - 11644473600) - target[0]) < .002,
              "Kernel event does not match a verified engine process lifetime")
        check((target[1], network) in (("network", 1), ("browser", 0)),
              "An unexpected sandbox role emitted network traffic")
        peers.append(dict(owner=redact((pid, target[0])), role=target[1], **dict(zip(METRICS, row))))
        senders[pid] = peers[-1]
    check(senders, "Missing Windows network owners")
    return dict(summary=summary, peers=peers, brokerStages=stages,
                links=broker_links(links, stages, known, parents, senders))


def rejected(raw, known):
    """Aggregate only counters when no live, signed owner could be proved."""
    result = {"accepted": False, "reason": "invalid"}
    if not 0 < len(raw) <= 65536:
        return result
    try:
        lines = raw.decode("ascii").splitlines()
        if not lines or not lines[0].startswith("summary "):
            return result
        summary = dict(zip(SUMMARY, values(lines[0][8:], len(SUMMARY))))
        counters = Counter()
        reasons = Counter()
        seen = set()
        records, stages, _ = split_records(lines[1:])
        for line in records:
            if not line.startswith("owner "):
                return result
            pid, birth, network, *row = values(line[6:], len(METRICS) + 3)
            target = known.get(pid)
            if pid in seen:
                reason = "duplicate"
            elif not target:
                reason = "unseen"
            elif abs((birth / 1e7 - 11644473600) - target[0]) >= .002:
                reason = "lifetime"
            elif (target[1], network) not in (("network", 1), ("browser", 0)):
                reason = "role"
            else:
                reason = "matched"
            seen.add(pid)
            reasons[reason] += 1
            counters.update(dict(zip(METRICS, row)))
    except (UnicodeError, StepError):
        return result
    return dict(accepted=False, reason="owners" if seen else "no-owner", summary=summary,
                ownerChecks=dict(reasons), packetCounts=dict(counters), brokerStages=stages)


def verify(proof, number):
    summary = proof["summary"]
    check(all(summary[key] == 1 for key in ("drained", "retired", "kernel", "tcpip"))
          and not any(summary[key] for key in ("malformed", "conflicts", "sent", "pending"))
          and summary["services"] and summary["processes"] >= len(proof["peers"])
          and summary["routeChecks"] == summary["quiet"] == summary["serviceChecks"]
          and summary["udpMessages"] == summary["matched"], "Lost Windows event, owner or route selection")
    totals = Counter()
    for row in proof["peers"]:
        totals.update({k: row[k] for k in METRICS})
        check(not row["unknown"] and not any(row[k] for k in REJECTIONS)
              and row["connects"] + row["sends"] ==
              row["loopback"] + row["origin"] + row["origin6"]
              and row["datagrams"] == sum(row[k] for k in METRICS[3:11]),
              "Unattributed Windows peer or datagram")
    # A broker trace is diagnostic until the cross-process control has
    # demonstrated this runner's field semantics independently.
    check(all(totals[k] == summary[k] for k in ("connects", "sends", "datagrams"))
          and totals["connects"] and totals["sends"] and totals["bytes"]
          and any(row["role"] == "network" and row["sends"] for row in proof["peers"]),
          "Missing kernel sends for the sandboxed network service")
    if number == 2:
        check(totals["loopback"] and totals["origin"] and totals["origin6"] and not totals["datagrams"],
              "Incomplete Windows relay and dual-stack HTTP comparison")
    if number in (3, 4, 35):
        check(totals["datagrams"] and summary["matched"], "Missing attributed UDP transmission")
    if number == 3:
        check(totals["h3"] and totals["h3v6"] and totals["datagrams"] == totals["h3"] + totals["h3v6"],
              "Missing dual-stack HTTP/3 endpoint evidence")
    if number == 4:
        check(not totals["h3"] and not totals["h3v6"]
              and all(totals[k] + totals[k + "6"] for k in ("stun", "turn", "rtc")),
              "Missing ICE, TURN or selected-pair endpoint evidence")
    if number == 33:
        check(all(totals[k] for k in ("loopback", "origin", "origin6")) and not totals["datagrams"],
              "The ordinary desktop route did not reach both families and the local web server")
    if number == 34:
        check(totals["loopback"] and not any(totals[k] for k in ("origin", "origin6", "datagrams")),
              "An ordinary desktop web socket escaped its fixed proxy")
    if number == 35:
        check(totals["h3"] and totals["h3v6"]
              and all(totals[k] + totals[k + "6"] for k in ("stun", "turn", "rtc")),
              "The ordinary desktop route lacks HTTP/3, STUN, TURN or selected-pair datagrams")


class Observation:
    def __init__(self, case):
        self.case = case
        self.owners = {}
        self.parents = {}
        self.process = None
        case.stack.callback(self.finish)
        case.package.trace = self
        if not os.getenv("TAOMNI_QA_BROWSER_ETW"):
            return
        path = Path(os.environ["TAOMNI_QA_BROWSER_ETW"])
        check(os.name == "nt" and os.getenv("RUNNER_ENVIRONMENT") == "github-hosted"
              and os.getenv("TAOMNI_QA_BROWSER_LAB") == "disposable-runner"
              and path.name == "bv2-endpoint-observer.exe" and path.resolve(strict=True) == path
              and digest_file(path) == os.environ["TAOMNI_QA_BROWSER_ETW_SHA256"],
              "Missing the calibrated Windows observer")
        index = obj(case.package.stage / "cef-index.json")
        folder = "g-" + index["files"]["taomni_browser.exe"]["sha256"][:12]
        self.process = subprocess.Popen([path, "--compare", folder, case.package.directory("current") / HOST],
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        def ready():
            for _ in range(12):
                line = self.process.stdout.readline(1024)
                if not line or line.strip() == b"ready":
                    return bool(line)
            return False
        with ThreadPoolExecutor(1) as pool:
            try:
                check(pool.submit(ready).result(timeout=25), "ETW session could not start")
            except TimeoutError:
                self.process.kill()
                raise

    def observe(self, proc, role):
        pid, birth = process_key(proc)
        check(self.owners.setdefault(pid, (birth, role)) == (birth, role),
              "Windows observer saw a reused process ID or inconsistent role")
        if role == "network":
            parent = proc.parent()
            check(parent is not None, "Windows network service lost its parent")
            key = process_key(parent)
            check(self.parents.setdefault(pid, key) == key, "Windows network service changed parents")

    def finish(self):
        if self.process is None:
            self.case.record("windows-observer", dict(gap="unavailable-or-uncalibrated"))
            check(False, "Windows kernel observer unavailable. No elevation attempted")
        try:
            output, _ = self.process.communicate(b"Q", timeout=12)
            code = self.process.returncode
            try:
                proof = parse(output, self.owners, getattr(self, "parents", None))
            except (StepError, UnicodeError):
                self.case.record("windows-observer-rejected", rejected(output, self.owners))
                raise
            self.case.record("windows-observer", dict(code=code, **proof))
            verify(proof, self.case.number)
            if self.case.number == 35:
                from .stock_network import windows_paths
                windows_paths(proof, self.case.lifetimes)
            check(code == 0, "Windows kernel observer failed")
        finally:
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait(timeout=3)
            self.process.stdout.close()
