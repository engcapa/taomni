"""Explicit Linux public GET. A CONNECT, Alt-Svc or UDP packet alone never qualifies."""
import json
import os
from pathlib import Path
import platform
import time

from . import browser_public as public
from .browser_compat import monitor, trusted_get
from .browser_compat.package import Package, check
from .browser_compat.posix_metrics import TRAFFIC


CASE = "TC-BV2-PUBLIC-004"


def allowed(env):
    required = {"TAOMNI_QA_BROWSER_PUBLIC": "1", "TAOMNI_QA_BROWSER_COMPAT": "1",
                "QA_GROUP": "linux-public-h3", "GITHUB_ACTIONS": "true",
                "GITHUB_EVENT_NAME": "workflow_dispatch", "RUNNER_ENVIRONMENT": "github-hosted"}
    forbidden = ("TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT",
                 "QA_BROWSER_RELEASE_SHA", "TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT", "SSL_CERT_FILE", "SSL_CERT_DIR")
    return (all(env.get(k) == v for k, v in required.items()) and not any(env.get(k) for k in forbidden)
            and all(env.get(k) for k in ("TAOMNI_QA_BROWSER_COMPAT_STAGE", "TAOMNI_QA_BROWSER_CHROME")))


def setup(owner):
    check(owner.case_id == CASE and tuple(owner.fixtures) == ("reset_db", "browser_public_h3")
          and owner.cfg["app"]["mode"] == "native" and platform.system() == "Linux"
          and allowed(os.environ), "Expected the separate hosted public HTTP/3 comparison")
    bundle = owner.get_package = Package(owner, release=False)
    check(not bundle.record["dock"] and not bundle.record.get("failureProbes")
          and not {"upgrade", "legacy", "namespaceSdk", "ports"}.intersection(bundle.record),
          "Expected a single ordinary signed installation")
    owner.public_rows = []
    owner.get_phase = "installed"


def teardown(owner):
    if getattr(owner, "get_origin", None):
        owner.get_origin.close()
        owner.get_origin = None


def write(ctx, name, record):
    with (Path(ctx.case_dir) / (name + ".json")).open("x", encoding="ascii") as out:
        json.dump(record, out, sort_keys=True)


def observe_get(ctx, owner):
    origin = owner.get_origin

    def ready():
        row = public.observe(ctx)
        check(not row["error"], "Failed to load the comparison document")
        if (public.admitted_frame(row) and public.detailed(row) and row["document"] == 1
                and not row["loading"] and row["origin"].removesuffix("/") == origin.origin):
            return row

    first = monitor.until(ready, "No sandboxed public GET document", 35)
    tree = monitor.sample(owner.get_package)
    result = origin.read()
    time.sleep(.8)
    last = ready()
    check(last and last["mount"] == first["mount"] and last["frame"] >= first["frame"]
          and monitor.alive(tree.host) and monitor.alive(tree.desktop), "Replaced GET owner")
    row = dict(result, key="trusted-get", mount=monitor.redact(last["mount"]),
               processes=len(tree.children), frame=last["frame"],
               package=owner.get_package.record["current"]["sha256"])
    write(ctx, "tao-get", row)
    owner.public_rows.append(row)


def packets(receipt):
    proof = receipt["evidence"]
    check(receipt["platform"] == "linux-x86_64" and not proof["namespaceSdk"]
          and proof["trafficOrder"] == TRAFFIC, "Unexpected traffic accounting")
    index = TRAFFIC.index("quic")
    sizes = {key: proof[key][index] for key in ("inbound", "outbound")}
    check(all(type(n) is int and n > 0 for n in sizes.values()), "Missing bidirectional QUIC packets")
    return sizes


def run(ctx, phase):
    owner = ctx.fixture_context
    check(owner.case_id == CASE and owner.get_phase == phase and allowed(os.environ)
          and Path(ctx.case_dir).resolve() == Path(owner.case_dir).resolve()
          and ctx.session.execute("return location.origin") == public.ORIGIN["Linux"],
          "Wrong public GET owner, authorization or order")
    if phase == "installed":
        owner.get_reference = trusted_get.reference()
        write(ctx, "chrome-get", owner.get_reference)
        owner.get_origin = trusted_get.Origin()
        owner.values["public_trusted_get"] = owner.get_origin.address
        owner.get_phase = "trusted_get"
    elif phase == "trusted_get":
        observe_get(ctx, owner)
        owner.get_phase = "closed"
    elif phase == "closed":
        def released():
            row = public.observe(ctx)
            if (row["tabs"] == 1 and not row["surfaces"] and not row["lease"] and row["empty"]
                    and not row["error"] and not row["mount"] and not row["transport"] and not row["sandbox"]):
                return row
        row = monitor.until(released, "The public GET lease was not released", 24)
        public.check_posix_release(ctx, row)
        write(ctx, "tao-get-retirement", owner.public_rows[0]["nativeExit"])
        teardown(owner)
        owner.get_phase = "complete"
    elif phase == "complete":
        tao, = owner.public_rows
        traffic = packets(tao["nativeExit"])
        passed = tao["passed"] and owner.get_reference["passed"]
        write(ctx, "trusted-get", dict(passed=passed, method="GET", sha256=trusted_get.SHA256,
                                      bytes=trusted_get.SIZE, quicPackets=traffic,
                                      chrome=owner.get_reference["protocols"], tao=tao["protocols"]))
        check(passed, "Both signed Tao Browser and Chrome must complete an ordinary HTTP/3 GET")
        owner.get_phase = None
    else:
        check(False, "Unknown public GET phase")
    return f"Verified public GET phase {phase}"
