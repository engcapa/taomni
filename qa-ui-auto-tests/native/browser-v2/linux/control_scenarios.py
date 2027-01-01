"""Allowed disruption points and an independent review of each offline receipt."""
from __future__ import annotations

import math
import signal
import time

from control_clock import Clock, CONTROL_MS, HEARTBEAT_MS
from sandbox_observer import require
import offline_traffic
import offline_profile


STOPPED_LOSSES = ("stopped-owner-loss", "blank-stopped-owner-loss")
STOPPED_CLIENT_LOSSES = ("stopped-client-entry-loss", "blank-stopped-client-entry-loss",
                         "stopped-client-owner-loss", "blank-stopped-client-owner-loss")
MAX_THREADS = 4096


def actions(topology: str) -> tuple[str, ...]:
    require(topology in ("host", "direct"), "invalid-topology")
    losses = ("owner-loss", "entry-loss") + (("engine-loss",) if topology == "host" else ())
    client_controls = STOPPED_CLIENT_LOSSES if topology == "host" else ()
    return (*losses, *("blank-" + case for case in losses), "startup-stall",
            "heartbeat-stall", "blank-close-1", "blank-close-2", *STOPPED_LOSSES, *client_controls)


def needs_blank(case: str) -> bool:
    return case.startswith("blank-") or case == "heartbeat-stall"


def target_role(case: str) -> str:
    if case.endswith("owner-loss"):
        return "controller"
    if case.endswith("engine-loss"):
        return "client"
    return "entry"


def expected_proof(layout: str, case: str) -> list[str]:
    proof = ["accepted"]
    if layout == "host":
        proof.append("engine")
    if needs_blank(case):
        proof.extend(["initialized", "blank", "pong"])
    return proof


def expect_expiry(case: str, link, clock: Clock) -> dict:
    """Use the actual pending ping and monotonic controller deadlines."""
    require(case in ("startup-stall", "heartbeat-stall"), "invalid-timeout-case")
    heartbeat = case == "heartbeat-stall"
    reason = "heartbeat-deadline" if heartbeat else "control-deadline"
    try:
        if heartbeat:
            clock.heartbeat(link)
        else:
            link.receive(clock.remaining())
    except (TimeoutError, ValueError):
        # Socket timeouts, an early error, or a packet alone do not prove that
        # the correct controller deadline fired.
        try:
            clock.check()
        except ValueError as error:
            require(str(error) == reason, "unexpected-expiry")
            start = clock.pending if heartbeat else clock.start
            require(start is not None, "missing-pending-operation")
            return {"timeout": reason, "expiryMs": (time.monotonic_ns() - start) / 1_000_000}
        raise
    raise ValueError("unexpected-response-during-stall")


def confirmed_stop(data: dict, case: str, statuses: dict) -> bool:
    """A stopped process can neither read EOF nor perform cooperative cleanup."""
    client_stop = case in STOPPED_CLIENT_LOSSES
    fields = {"stoppedClient", "stoppedEntry", "stoppedThreads"}
    observed = fields.intersection(data)
    if case not in STOPPED_LOSSES and not client_stop:
        return not observed
    key = "stoppedClient" if client_stop else "stoppedEntry"
    pid = data["client" if client_stop else "entry"]
    count = data.get("stoppedThreads")
    status = statuses.get(str(pid))
    return (observed == {key, "stoppedThreads"} and type(data[key]) is int and data[key] == pid
            and type(count) is int and 0 < count <= MAX_THREADS
            and type(status) is int and status == -signal.SIGKILL)


def accepted(data: dict, layout: str, case: str) -> bool:
    """Confirm the expected failure and the unrelated sibling's normal exit."""
    if layout not in ("direct", "host") or case not in actions(layout):
        return False
    if (data.get("topology") != layout or data.get("action") != case or "failure" in data
            or "failureObservation" in data
            or not offline_profile.valid(data.get("offlineProfile"))
            or not offline_profile.valid(data.get("endProfile"))
            or not offline_traffic.silent(data.get("startTraffic"))
            or not offline_traffic.silent(data.get("endTraffic"))
            or data.get("authenticated") is not True or data.get("onlyLoopback") is not True
            or data.get("unrelatedSurvived") is not True or data.get("fixtureReleased") is not False
            or data.get("residueBeforeCleanup") != [] or data.get("residue") != []):
        return False
    scope = "blank-and-heartbeat" if needs_blank(case) else "authenticated-startup"
    if data.get("scope") != scope or data.get("proof") != expected_proof(layout, case):
        return False
    pids = [data.get(key) for key in ("controller", "entry", "client")]
    if any(type(pid) is not int or pid <= 2 for pid in pids):
        return False
    controller, entry, client = pids
    host = layout == "host"
    target = target_role(case)
    if (controller in (entry, client) or (entry == client) == host
            or type(data.get("target")) is not int or data["target"] != data[target] or type(data.get("processCount")) is not int
            or data["processCount"] < 2 + int(host) + 3 * int(needs_blank(case))):
        return False
    statuses = data.get("exitStatuses")
    if not isinstance(statuses, dict):
        return False
    killed = -signal.SIGKILL
    controller_loss = target == "controller"
    status = statuses.get(str(controller))
    if type(status) is not int or status != (killed if controller_loss else 0):
        return False
    if not confirmed_stop(data, case, statuses):
        return False
    # The controller alone reaps its entry while still alive. A second status
    # for that PID from the subreaper would contradict the exit report.
    if not controller_loss and str(entry) in statuses:
        return False
    if not case.endswith("-stall") and any(k in data for k in ("timeout", "paused", "expiryMs")):
        return False
    if controller_loss:
        observed = statuses.get(str(entry))
        return type(observed) is int and observed == killed and "reportedExit" not in data
    expected = 0 if case.startswith("blank-close") else 120 if target == "client" else killed
    if type(data.get("reportedExit")) is not int or data["reportedExit"] != expected:
        return False
    if case.endswith("-stall"):
        heartbeat = case == "heartbeat-stall"
        elapsed = data.get("expiryMs")
        return (data.get("paused") is True and type(elapsed) in (int, float)
                and math.isfinite(elapsed) and elapsed >= (HEARTBEAT_MS if heartbeat else CONTROL_MS)
                and data.get("timeout") == ("heartbeat-deadline" if heartbeat else "control-deadline"))
    return True
