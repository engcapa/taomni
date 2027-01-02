"""Public network opt-in for the native, signed browser workspace only."""
import base64
import json
import os
from pathlib import Path
import platform
import re
import shutil
import time
from urllib.parse import urlsplit

from native_build import ROOT, QA_APP_ID, verify_identity
from tauri_webdriver import native_binary
from .backup_policy import isolated_data_root
from .browser_cef_surface import ORIGIN
from .browser_public_report import write_report
from ..provenance import digest_file
from ..steps import StepError

CASE = "TC-BV2-PUBLIC-001"
SITES = {
    "baidumap": "https://map.baidu.com/",
    "tencentcloud": "https://cloud.tencent.com/",
    "baidu": "https://www.baidu.com/",
    "bing": "https://cn.bing.com/",
    "gov": "https://www.gov.cn/",
    "xinhua": "https://www.news.cn/",
    "cctv": "https://www.cctv.com/",
    "people": "https://www.people.com.cn/",
    "ithome": "https://www.ithome.com/",
    "bilibili": "https://www.bilibili.com/",
    "jd": "https://www.jd.com/",
    "ctrip": "https://www.ctrip.com/",
    "weather": "https://www.weather.com.cn/",
    "rail": "https://www.12306.cn/index/",
    "boc": "https://www.boc.cn/",
    "pku": "https://www.pku.edu.cn/",
    "museum": "https://www.dpm.org.cn/",
    "runoob": "https://www.runoob.com/",
    "cnblogs": "https://www.cnblogs.com/",
    "gitee": "https://gitee.com/",
}
# Use a fresh process and profile for each previously observed renderer crash.
# A failed renderer must never share a later test's lease or be counted in
# the 20-site summary.
REGRESSIONS = {
    "TC-BV2-PUBLIC-002": {"amap": "https://www.amap.com/"},
    "TC-BV2-PUBLIC-003": {"aliyun": "https://www.aliyun.com/"},
}
MATRICES = {CASE: SITES, **REGRESSIONS}
ALL_SITES = {key: url for matrix in MATRICES.values() for key, url in matrix.items()}

# Cross-host redirects are explicit. Never accept arbitrary suffixes, a search
# result for a mistyped URL, or a different origin behind a captive portal.
REDIRECTS = {
    "bing": ("www.bing.com", "bing.com"),
    "xinhua": ("www.xinhuanet.com",),
    "amap": ("amap.com",),
    "baidumap": ("ditu.baidu.com",),
    "ctrip": ("you.ctrip.com",),
    "gitee": ("www.gitee.com",),
    # The Windows hosted run 53265685025 independently retained both
    # branded international landing pages and their complete HTTPS origins.
    "jd": ("corporate.jd.com",),
    "aliyun": ("www.alibabacloud.com",),
}


def install_platform(owner):
    """Stage an independently installed package. Core re-verifies all proofs."""
    base = ROOT / "qa-ui-auto-report/_local"
    raw = os.environ.get("TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT", "")
    digest = os.environ.get("TAOMNI_QA_BROWSER_PUBLIC_SHA256", "")
    if not re.fullmatch(r"bv2-package-[a-f0-9]{16}", raw) or not re.fullmatch("[a-f0-9]{64}", digest):
        raise StepError("Need an installed platform snapshot and its archive SHA-256")
    identity = verify_identity(native_binary(owner.cfg))
    if identity["identifier"] != QA_APP_ID or identity["profile"] != "release":
        raise StepError("Expected an isolated release binary")
    source = base / raw / "installed" / QA_APP_ID / "plugins/tao-browser"
    dest = isolated_data_root(owner) / "plugins/tao-browser"
    if (os.path.lexists(dest) or dest.resolve() != dest or source.resolve(strict=True) != source
            or {p.name for p in source.iterdir()} != {"active.json", "versions"}):
        raise StepError("Expected a clean installed module without runtime or user data")
    for path in source.rglob("*"):
        if path.resolve() != path or not (path.is_dir() or path.is_file() and path.stat().st_nlink == 1):
            raise StepError("Indirect module entry")
    version = json.loads((source / "active.json").read_bytes())["activeVersion"]
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?", version):
        raise StepError("Invalid active version")
    active = source / "versions" / version
    manifest = json.loads((active / "module.json").read_bytes())
    proof = active / ".taomni-trust"
    if (manifest["id"] != "taomni-plugin-tao-browser" or manifest["version"] != version
            or "network.egress" not in manifest["permissions"]
            or not (proof / "signature.minisig").is_file()
            or digest_file(proof / "package.taomni-plugin") != digest):
        raise StepError("Expected an installed network-capable browser with retained signed proof")
    shutil.copytree(source, dest)
    owner.workbench_marker = dest / "data/.cef-owner"
    return digest


def setup(owner):
    if (owner.case_id not in MATRICES or tuple(owner.fixtures) != ("reset_db", "browser_public")
            or owner.cfg["app"]["mode"] != "native" or platform.system() not in ORIGIN
            or os.getenv("TAOMNI_QA_BROWSER_PUBLIC") != "1"):
        raise StepError("Public browsing requires an explicit TAOMNI_QA_BROWSER_PUBLIC=1 native run")
    if os.getenv("TAOMNI_QA_BROWSER_DIAGNOSTIC"):
        raise StepError("Run public and diagnostic sessions separately")
    if os.getenv("TAOMNI_QA_BROWSER_COMPAT_STAGE") and os.getenv("QA_BROWSER_RELEASE_SHA"):
        raise StepError("Cannot mix comparison and release package identities")
    if os.getenv("TAOMNI_QA_BROWSER_COMPAT_STAGE"):
        from .browser_compat.package import Package
        package = Package(owner, release=False)
        owner.public_digest = package.record["current"]["sha256"]
    elif os.getenv("QA_BROWSER_RELEASE_SHA"):
        from .module_signed_archive import load_artifact, platform_key
        identity = verify_identity(native_binary(owner.cfg))
        if (owner.case_id not in REGRESSIONS or identity["identifier"] != QA_APP_ID
                or identity["profile"] != "release"):
            raise StepError("Expected one of the two authorized native release regressions")
        target = platform_key()
        run_id = os.environ["QA_FIRST_RELEASE_RUN"]
        package = (Path(os.environ["QA_FIRST_RELEASE_ROOT"]) / "packages"
                   / f"module-signed-tao-browser-{target}-{run_id}" / "signed-module")
        receipt, archive, signature, _ = load_artifact(
            package, os.environ["QA_BROWSER_RELEASE_SHA"], target, "tao-browser", version=None)
        owner.public_digest = receipt["sha256"]
        owner.public_install = {"archivePath": archive.as_posix(), "detachedSignature": signature}
        owner.workbench_marker = isolated_data_root(owner) / "plugins/tao-browser/data/.cef-owner"
    elif platform.system() == "Windows":
        from .browser_windows_workbench import install_snapshot
        owner.public_digest = install_snapshot(owner)["workbench"]["sha256"]
    else:
        owner.public_digest = install_platform(owner)
    owner.public_rows = []
    owner.public_open = False
    for key, address in MATRICES[owner.case_id].items():
        owner.values["public_" + key] = address


# Only read the native host's own controls and the pixels it received from
# CEF. No injection into remote documents, DOM access or TLS interception.
OBSERVE = """
const root = document.querySelector("[data-testid=bv2-workbench]");
if (!root) return null;
const surface = root.querySelector("section[data-document-sequence]:not([hidden])");
const canvas = surface?.querySelector("canvas");
const row = {
  tabs: root.querySelectorAll("[role=tab]").length,
  surfaces: root.querySelectorAll("canvas").length,
  empty: root.querySelector("[data-testid=bv2-address]")?.value === "",
  mount: surface?.dataset.pageMount || "",
  sandbox: surface?.dataset.sandbox || "",
  transport: surface?.dataset.transport || "",
  origin: surface?.dataset.pageOrigin || "",
  document: Number(surface?.dataset.documentSequence || 0),
  loading: surface?.getAttribute("aria-busy") !== "false",
  pageError: root.querySelector("[data-page-failure]")?.dataset.pageFailure ||
    root.querySelector("[data-navigation-error]")?.dataset.navigationError ||
    (root.querySelector("[role=alert]") ? "workbench" : ""),
  frame: Number(canvas?.dataset.frame || 0),
  colors: 0, detail: 0
};
if (row.frame && canvas.getClientRects().length) {
  row.width = canvas.width;
  row.height = canvas.height;
  const small = document.createElement("canvas");
  small.width = 320;
  small.height = 180;
  const ctx = small.getContext("2d");
  ctx.drawImage(canvas, 0, 0, 320, 180);
  const p = ctx.getImageData(0,0,320,180).data;
  const counts = new Map();
  for (let i = 0; i < p.length; i += 4) {
    const color = ((p[i]>>4)<<8) | ((p[i+1]>>4)<<4) | (p[i+2]>>4);
    counts.set(color, (counts.get(color) || 0) + 1);
  }
  row.colors = counts.size;
  row.detail = 57600 - Math.max(...counts.values());
  if (CAPTURE) row.preview = small.toDataURL("image/png").split(",")[1];
}
return row;
"""


def admitted_frame(row):
    return (row.get("mount") and row.get("transport") == "chromeDefault"
            and row.get("sandbox") == "enabled"
            and not row["error"] and row["lease"]
            and row["tabs"] == row["surfaces"] == 1 and row["frame"] > 0
            and row.get("width", 0) >= 128 and row.get("height", 0) >= 96)


def assigned_origin(key, row):
    hosts = (urlsplit(ALL_SITES[key]).hostname, *REDIRECTS.get(key, ()))
    return row["origin"].removesuffix("/") in {"https://" + host for host in hosts}


def detailed(row):
    return row["colors"] >= 6 and row["detail"] >= 150


def accepted(key, row):
    return (assigned_origin(key, row) and admitted_frame(row)
            and not row["loading"] and row["document"] > 0 and detailed(row))


def observe(ctx, capture=False):
    row = ctx.session.execute(OBSERVE.replace("CAPTURE", "true" if capture else "false"))
    if not isinstance(row, dict):
        raise StepError("The public workspace disappeared")
    # The WebDriver protocol reserves a top-level 'error' for transport failures.
    row["error"] = row.pop("pageError")
    row["lease"] = os.path.lexists(ctx.fixture_context.workbench_marker)
    return row


def continuity(first, row):
    # CEF OnRenderProcessTerminated always revokes the surface. A replacement
    # React mount is a new native owner even if the same origin paints again.
    return bool(not first or (row.get("mount") == first and not row.get("error")))


def visit(ctx, key, *, repeat=False):
    start = time.monotonic()
    deadline = start + 35
    first_frame = None
    milestones = dict(origin=None, detail=None, document=None, complete=None)
    windows = platform.system() == "Windows"
    ready = None
    first = None
    uninterrupted = True
    while True:
        row = observe(ctx)
        now = time.monotonic()
        first = first or row.get("mount")
        uninterrupted &= continuity(first, row)
        if row["error"] or now > deadline:
            break
        observed = uninterrupted and admitted_frame(row)
        if first_frame is None and observed:
            first_frame = now
            # Each cold Windows visit verifies and stages the signed CEF
            # runtime. Give the document its own bounded interval after the
            # first leased frame. No redirect or repaint restarts this clock.
            if windows:
                deadline = now + 35
        # Sample the existing host observations only. A painted origin can
        # precede OnLoadEnd by many seconds. No observation restarts the
        # deadline or substitutes for a complete, stable final document.
        complete = accepted(key, row)
        if observed and assigned_origin(key, row):
            for name, present in (("origin", True), ("detail", detailed(row)),
                                  ("document", row["document"] > 0),
                                  ("complete", complete)):
                if present and milestones[name] is None:
                    milestones[name] = round(now - start, 2)
        if complete:
            if ready is None:
                ready = now
            if now - ready >= 0.8:
                break
        else:
            ready = None
        if now >= deadline:
            break
        time.sleep(0.25)
    row = observe(ctx, capture=True)
    if windows and os.getenv("TAOMNI_QA_BROWSER_COMPAT_STAGE"):
        from .browser_compat import windows_admission
        home = ctx.fixture_context.workbench_marker.parent.parent
        row["windowsAdmission"] = windows_admission.collect(home)
        failures = windows_admission.watch_failures(home)
        if failures:
            row["windowsWatchFailures"] = failures
    uninterrupted &= bool(first and continuity(first, row))
    row["continuousSurface"] = uninterrupted
    preview = row.pop("preview", "")
    recorded = 0 < len(preview) <= 400000
    if recorded:
        with (Path(ctx.case_dir) / ("public-" + key + ("-repeat" if repeat else "") + ".png")).open("xb") as stream:
            stream.write(base64.b64decode(preview, validate=True))
    return dict(key=key, url=ALL_SITES[key], seconds=round(time.monotonic() - start, 2),
                milestoneSeconds=milestones,
                firstFrameSeconds=None if first_frame is None else round(first_frame - start, 2),
                passed=bool(first_frame is not None and ready is not None and now <= deadline and now - ready >= 0.8
                            and accepted(key, row) and recorded and uninterrupted),
                **row)


def posix_retirements(owner):
    if platform.system() not in ("Darwin", "Linux") or not os.getenv("TAOMNI_QA_BROWSER_COMPAT_STAGE"):
        return None
    from .browser_compat import posix_metrics
    return posix_metrics.collect(owner.workbench_marker.parent.parent)


def check_posix_release(ctx, row):
    owner = ctx.fixture_context
    records = posix_retirements(owner)
    if records is None:
        return
    # Each new site starts in a new native process after the previous
    # lease is gone. Refuse a missing, reused or failed shutdown even if
    # a supervisor independently proved that all descendants had exited.
    remaining = {item["binding"]: item for item in records}
    intact = all(remaining.pop(site["nativeExit"]["binding"], None) == site["nativeExit"]
                 for site in owner.public_rows[:-1])
    fresh = next(iter(remaining.values()), None)
    if (not intact or len(records) != len(owner.public_rows) or len(remaining) != 1
            or fresh["diagnostic"] or not fresh["admitted"] or not fresh["retired"]
            or fresh["failure"] is not None or fresh["exitCode"] != 0
            or fresh["phase"] != "shutdown" or not fresh["evidence"]
            or "cef-fatal" in fresh["notices"]):
        save_close_failure(ctx, owner.public_rows[-1]["key"], row)
        raise StepError("Missing unique orderly public browser retirement")
    owner.public_rows[-1]["nativeExit"] = fresh


def save_close_failure(ctx, key, row):
    # Report only the remaining ownership categories. Never persist a mount
    # identifier, exception string, site content or address from the DOM.
    if key not in ALL_SITES and not (key == "trusted-get" and ctx.fixture_context.case_id == "TC-BV2-PUBLIC-004"):
        raise StepError("Unexpected public site receipt")
    evidence = {field: bool(row.get(field)) for field in
                ("surfaces", "lease", "mount", "error", "transport", "sandbox")}
    evidence.update(singleTab=row.get("tabs") == 1, empty=row.get("empty") is True)
    if platform.system() == "Windows" and os.getenv("TAOMNI_QA_BROWSER_COMPAT_STAGE"):
        from .browser_compat import windows_admission
        home = ctx.fixture_context.workbench_marker.parent.parent
        evidence["windowsWatchFailures"] = windows_admission.watch_failures(home)
    retirements = posix_retirements(ctx.fixture_context)
    if retirements is not None:
        evidence["posixRetirements"] = retirements
    with (Path(ctx.case_dir) / ("public-" + key + "-close.json")).open("x", encoding="utf8") as out:
        json.dump(evidence, out, sort_keys=True)


def run(ctx, phase):
    owner = ctx.fixture_context
    if (owner.case_id not in MATRICES or Path(owner.case_dir).resolve() != Path(ctx.case_dir).resolve()
            or ctx.session.execute("return location.origin") != ORIGIN[platform.system()]):
        raise StepError("Wrong native public browser owner")
    if phase == "installed" and owner.case_id in REGRESSIONS:
        install = getattr(owner, "public_install", None)
        if install:
            # As with the full module profile, only the normal Core installer
            # can accept the archive and its detached signature. Enable via UI.
            ctx.session.execute("""
              window.__qaBrowserInstall = { done: false };
              window.__TAURI_INTERNALS__.invoke("plugin_install_archive", PACKAGE)
                .then(() => { window.__qaBrowserInstall = { done: true }; })
                .catch(e => { window.__qaBrowserInstall = { done: true, error: String(e) }; });
              return true;
            """.replace("PACKAGE", json.dumps(install)))
            while True:
                ctx.session.deadline.remaining()
                result = ctx.session.execute("return { result: window.__qaBrowserInstall };")["result"]
                if result and result.get("done"):
                    if result.get("error"):
                        raise StepError(result["error"])
                    break
                time.sleep(0.25)
            del owner.public_install
        return "Installed browser archive " + owner.public_digest
    rows = owner.public_rows
    sites = MATRICES[owner.case_id]
    folder = Path(ctx.case_dir)
    if owner.public_open:
        if phase != "closed":
            raise StepError("Close the previous document first")
        started = time.monotonic()
        until = started + 24
        while True:
            row = observe(ctx)
            if (row["tabs"] == 1 and not row["surfaces"] and not row["lease"]
                    and row["empty"] and not row["error"] and not row.get("mount")
                    and not row.get("transport") and not row.get("sandbox")):
                break
            if time.monotonic() > until:
                save_close_failure(ctx, rows[-1]["key"], row)
                raise StepError(f"Browser did not release the tab and profile after {rows[-1]['key']}")
            time.sleep(0.2)
        check_posix_release(ctx, row)
        # Preserve each verified close even if a later site prevents the
        # aggregate report. The receipt does not confer a navigation pass.
        site = rows[-1]
        if site["key"] not in sites:
            raise StepError("Unexpected release target")
        receipt = dict(key=site["key"], released=True, seconds=round(time.monotonic() - started, 3))
        if "nativeExit" in site:
            receipt["nativeExit"] = site["nativeExit"]
        path = folder / ("public-" + site["key"] + "-release.json")
        with path.open("x", encoding="utf8") as stream:
            json.dump(receipt, stream, sort_keys=True)
        owner.public_open = False
        site.update(released=True, releaseSeconds=receipt["seconds"])
        return "Closed the native surface and released the profile"
    if len(rows) < len(sites):
        if phase != tuple(sites)[len(rows)]:
            raise StepError("Out-of-order public browser check")
        row = visit(ctx, phase)
        rows.append(row)
        owner.public_open = True
        with (folder / ("public-" + phase + ".json")).open("x", encoding="utf8") as stream:
            json.dump(row, stream)
        return f"Recorded {phase} successful={row['passed']} in {row['seconds']}s"
    if phase != "complete" or len(rows) != (20 if owner.case_id == CASE else 1):
        raise StepError("Incomplete public site matrix")
    failed = [row["key"] for row in rows if not (row["passed"] and row.get("released"))]
    record = dict(platform=platform.system(), package=owner.public_digest, sites=rows, failed=failed)
    with (folder / "public-matrix.json").open("x", encoding="utf8") as stream:
        json.dump(record, stream, indent=2)
    write_report(folder, record)
    if failed:
        raise StepError("Public navigation failed for " + ", ".join(failed))
    return f"Verified {len(rows)} HTTPS documents, native surfaces and profile releases"
