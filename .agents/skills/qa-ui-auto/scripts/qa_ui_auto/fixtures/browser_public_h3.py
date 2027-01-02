"""Explicit public GET. A CONNECT, Alt-Svc or UDP packet alone never qualifies."""
import base64
import json
import os
from pathlib import Path
import platform
import time

from . import browser_public as public
from .browser_compat import monitor, trusted_get, windows_admission
from .browser_compat.package import Package, check, target
from .browser_compat.posix_metrics import TRAFFIC


CASE = "TC-BV2-PUBLIC-004"


def allowed(env, system=None):
    system = system or platform.system()
    if system not in public.ORIGIN:
        return False
    required = {"TAOMNI_QA_BROWSER_PUBLIC": "1", "TAOMNI_QA_BROWSER_COMPAT": "1",
                "QA_GROUP": "linux-public-h3" if system == "Linux" else "public-h3", "GITHUB_ACTIONS": "true",
                "GITHUB_EVENT_NAME": "workflow_dispatch", "RUNNER_ENVIRONMENT": "github-hosted"}
    forbidden = ("TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT",
                 "TAOMNI_QA_BROWSER_ETW", "TAOMNI_QA_BROWSER_ETW_SHA256", "TAOMNI_CEF_DATAGRAM_AUTHORITIES",
                 "QA_BROWSER_RELEASE_SHA", "TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT", "SSL_CERT_FILE", "SSL_CERT_DIR",
                 "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE", "NODE_EXTRA_CA_CERTS", "NSS_DEFAULT_DB_TYPE",
                 "CHROME_USER_DATA_DIR", "CHROME_CONFIG_HOME", "CHROMIUM_FLAGS", "SSLKEYLOGFILE")
    return (all(env.get(k) == v for k, v in required.items())
            and not any(value and (k.upper() in forbidden or k.upper().endswith("_PROXY")) for k, value in env.items())
            and all(env.get(k) for k in ("TAOMNI_QA_BROWSER_COMPAT_STAGE", "TAOMNI_QA_BROWSER_CHROME")))


def setup(owner):
    check(owner.case_id == CASE and tuple(owner.fixtures) == ("reset_db", "browser_public_h3")
          and owner.cfg["app"]["mode"] == "native"
          and allowed(os.environ), "Expected the separate hosted public HTTP/3 comparison")
    bundle = owner.get_package = Package(owner, release=False)
    check(bundle.record.get("stockDesktop", False) is (platform.system() != "Linux")
          and not bundle.record["dock"] and not bundle.record.get("failureProbes")
          and not {"upgrade", "legacy", "namespaceSdk", "ports", "relayDesktop"}.intersection(bundle.record)
          and not os.path.lexists(bundle.home / "data/.qa-restrict-fixture"),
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

    def ready(capture=False):
        row = public.observe(ctx, capture=capture)
        check(not row["error"], "Failed to load the comparison document")
        if (public.admitted_frame(row) and public.detailed(row) and row["document"] == 1
                and not row["loading"] and row["origin"].removesuffix("/") == origin.origin):
            return row

    first = monitor.until(ready, "No sandboxed public GET document", 35)
    tree = owner.get_tree = monitor.sample(owner.get_package)
    result = origin.read()
    time.sleep(.8)
    last = ready(capture=True)
    check(last and last["mount"] == first["mount"] and last["frame"] >= first["frame"]
          and monitor.alive(tree.host) and monitor.alive(tree.desktop)
          and monitor.discover(owner.get_package) == (tree.desktop, tree.host)
          and monitor.runtime_roots(owner.get_package) == tree.roots, "Replaced GET owner")
    # public.observe crops the CEF surface to 320x180, excluding the
    # address bar and its single-use token. Never persist the raw observation.
    preview = last.pop("preview", "")
    check(0 < len(preview) <= 400000, "Missing GET canvas")
    image = base64.b64decode(preview, validate=True)
    check(image.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x01@\x00\x00\x00\xb4"),
          "Invalid GET canvas dimensions")
    with (Path(ctx.case_dir) / "tao-get.png").open("xb") as out:
        out.write(image)
    row = dict(result, key="trusted-get", mount=monitor.redact(last["mount"]),
               processes=len(tree.children), frame=last["frame"], tree=tree.proof(), platform=target(),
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


def retirement(ctx, row):
    owner = ctx.fixture_context
    tree, bundle = owner.get_tree, owner.get_package
    receipt = tree.normal_exit(bundle)
    if target() == "windows-x86_64":
        admission = windows_admission.collect(bundle.home)
        check(receipt == {"windowsExit": {"observed": 1, "exitCode": 0}}
              and len(admission) == 1 and admission[0]["admitted"] and not admission[0]["diagnostic"]
              and not windows_admission.watch_failures(bundle.home)
              and not windows_admission.token_denials(bundle.home),
              "Expected one orderly Windows GET process without sandbox or token failures")
        owner.public_rows[0]["nativeExit"] = dict(receipt, windowsAdmission=admission[0], platform=target())
    else:
        public.check_posix_release(ctx, row)
        check(receipt == {"nativeExit": [owner.public_rows[0]["nativeExit"]]},
              "The retired public GET engine did not match the sampled execution")
    write(ctx, "tao-get-retirement", owner.public_rows[0]["nativeExit"])


def comparison(runtime, chrome, tao):
    check(chrome["platform"] == trusted_get.PLATFORMS[runtime] and chrome["retired"] is True
          and tao["platform"] == tao["nativeExit"]["platform"] == runtime,
          "The trusted GET pair did not run on the same platform")
    result = dict(passed=all(r["passed"] is True and r["protocols"][-1] == "h3" for r in (chrome, tao)),
                  platform=runtime, method="GET", sha256=trusted_get.SHA256, bytes=trusted_get.SIZE,
                  packetEvidence="unavailable", chrome=chrome["protocols"], tao=tao["protocols"])
    if runtime == "linux-x86_64":
        result.update(packetEvidence="linux-tap", quicPackets=packets(tao["nativeExit"]))
    return result


def run(ctx, phase):
    owner = ctx.fixture_context
    check(owner.case_id == CASE and owner.get_phase == phase and allowed(os.environ)
          and Path(ctx.case_dir).resolve() == Path(owner.case_dir).resolve()
          and ctx.session.execute("return location.origin") == public.ORIGIN[platform.system()],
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
                    and not row["error"] and not row["mount"] and not row["transport"] and not row["sandbox"]
                    and owner.get_tree.released() and not monitor.runtime_roots(owner.get_package)):
                return row
        row = monitor.until(released, "The public GET lease was not released", 24)
        retirement(ctx, row)
        teardown(owner)
        owner.get_phase = "complete"
    elif phase == "complete":
        tao, = owner.public_rows
        summary = comparison(target(), owner.get_reference, tao)
        write(ctx, "trusted-get", summary)
        check(summary["passed"], "Both signed Tao Browser and Chrome must complete an ordinary HTTP/3 GET")
        owner.get_phase = None
    else:
        check(False, "Unknown public GET phase")
    return f"Verified public GET phase {phase}"
