"""Select a single isolated Browser comparison. No implicit public or diagnostic runs."""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import uuid

from build import ROOT, build, read_receipt, clean_source, run_fixture
from runtime import current, require
from chrome import provision
import desktop_public_h3 as h3

SCRIPTS = ROOT / ".agents/skills/qa-ui-auto/scripts"
HERE = Path(__file__).resolve().parent
PINS = {"current": "TAOMNI_CEF_COMPAT_PIN", "upgrade": "TAOMNI_CEF_COMPAT_UPGRADE_PIN",
        "legacy": "TAOMNI_CEF_COMPAT_LEGACY_PIN"}
PUBLIC = tuple(f"TC-BV2-PUBLIC-{n:03}" for n in range(1, 4))
DRAFT = "TC-BV2-DRAFT-002"


def native(*numbers):
    return tuple(f"TC-BV2-COMPAT-{n:03}" for n in numbers)


# Source inspection requires a real Chromium HTTP cache. The Linux
# comparison kit has a separate, disposable cache policy. Exercise the
# ordinary vendor SDK and keep the full set of source-reader assertions.
def source_group(system):
    return "stock" if system == "Linux" else "controlled"


SOURCE_GROUP = source_group(platform.system())
GROUPS = {
    "controlled": (DRAFT, *native(2, 3, 4, 8, 9),
                   *(native(10) if SOURCE_GROUP == "controlled" else ()),
                   *native(11, 14, 15, 16, 17, 21, 22, 23, 24, 25, 30)),
    "migration": native(1),
    "media": native(5, 18, 26, 27),
    "stock": (*native(20, 33, 34, 35), *(native(10) if SOURCE_GROUP == "stock" else ())),
    "diagnostic": native(6, 7),
    "public-h3": ("TC-BV2-PUBLIC-004",),
    "public": (*PUBLIC, *native(12)),
    "rollback": native(13),
    "dock": native(9),
    "relay": native(19),
    "restricted": tuple(f"TC-BV2-WIN-{n:03}" for n in range(4, 8)),
}
# The Windows comparison enrolls only endpoints that the private origin
# lab binds locally. The public group must never use the lab's UDP peers.
PEERS = ",".join(f"{protocol}@{address}:{port}" for address in (
    "93.184.216.34", "[2606:2800:220:1:248:1893:25c8:1946]"
) for protocol, port in (("h3", 38574), ("ice", 38576), ("turn", 38577), ("ice", 38578)))


def selection(group, include=()):
    ids = GROUPS[group]
    require(not include or (len(include) == len(set(include)) and set(include) <= set(ids)),
            "Selected case outside the requested isolated group")
    return tuple(include) or ids


def check_scope(group, *, public=False, diagnostic=False, env=None):
    env = os.environ if env is None else env
    require(public == (group in ("public", "public-h3")) and diagnostic == (group == "diagnostic"),
            "Only one group is allowed. Confirm public or diagnostic access separately")
    for key in ("TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_DIAGNOSTIC",
                "TAOMNI_QA_BROWSER_COMPAT_STAGE", "TAOMNI_CEF_DATAGRAM_AUTHORITIES",
                "TAOMNI_QA_BROWSER_ETW", "TAOMNI_QA_BROWSER_ETW_SHA256",
                "TAOMNI_CEF_WEB_COMPARISON", "TAOMNI_CEF_COMPARISON_CONTROLS",
                "TAOMNI_CEF_WORKBENCH_PIN", "TAOMNI_CEF_WORKBENCH_SNAPSHOT",
                "TAOMNI_QA_BROWSER_PUBLIC_SNAPSHOT", "QA_NATIVE_ARTIFACT", *PINS.values()):
        require(not env.get(key), f"Remove inherited authorization or build input {key}")
    require(group != "restricted" or current() == "windows-x86_64", "Legacy workbench needs Windows x64")


def options(group):
    stock = group == "stock" or (group == h3.GROUP and current() in h3.TARGETS)
    return dict(stock=stock, relay=group == "relay", dock=group == "dock", upgrade=group in ("public", "migration", "diagnostic", "rollback"),
                media=group == "media", probe=group in ("controlled", "diagnostic"),
                legacy=group == "migration" and current() == "windows-x86_64")


def base_env(group):
    env = dict(os.environ)
    env["PYTHONPATH"] = os.pathsep.join([str(SCRIPTS), env.get("PYTHONPATH", "")]).rstrip(os.pathsep)
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    if group in ("public", "public-h3"):
        env["TAOMNI_QA_BROWSER_PUBLIC"] = "1"
    elif group == "diagnostic":
        env["TAOMNI_QA_BROWSER_DIAGNOSTIC"] = "1"
    if group != "restricted":
        env["TAOMNI_QA_BROWSER_COMPAT"] = "1"
    if group not in ("public", "public-h3", "rollback", "restricted"):
        env["TAOMNI_QA_BROWSER_OS_INPUT"] = "1"
    if env.get("GITHUB_ACTIONS") == "true" and group not in ("public", "public-h3"):
        require(env.get("RUNNER_ENVIRONMENT") == "github-hosted", "Expected a disposable hosted runner")
        env["TAOMNI_QA_BROWSER_LAB"] = "disposable-runner"
    return env


def enroll_windows(group):
    if os.name == "nt" and group not in ("restricted", "public", "public-h3", "rollback", "stock", "media"):
        return PEERS
    return None


def assemble(group, stage, scratch, cache, target, kit=None):
    flags = options(group)
    require(group != "restricted", "Restricted workbench uses its original signed pair")
    authorities = enroll_windows(group)
    try:
        if group == "controlled":
            os.environ["TAOMNI_CEF_COMPARISON_CONTROLS"] = "restricted-pair-v1"
        if authorities:
            os.environ["TAOMNI_CEF_DATAGRAM_AUTHORITIES"] = authorities
        elif os.name == "nt" and group == "public":
            os.environ["TAOMNI_CEF_WEB_COMPARISON"] = "tcp-only"
        build(stage, scratch, cache, target, ports=None, assemble_only=True, kit=kit, **flags)
    finally:
        if group == "controlled":
            del os.environ["TAOMNI_CEF_COMPARISON_CONTROLS"]
        if authorities:
            del os.environ["TAOMNI_CEF_DATAGRAM_AUTHORITIES"]
        elif os.name == "nt" and group == "public":
            del os.environ["TAOMNI_CEF_WEB_COMPARISON"]
    return flags


def qualify(stage, *, upgrade):
    run_fixture(stage, False)
    if upgrade:
        run_fixture(stage, True)


def pinned_env(env, group, stage, kit=None):
    flags = options(group)
    record = read_receipt(stage, flags["upgrade"])
    require(all(record[entry] is flags[key] for entry, key in
                (("mediaSource", "media"), ("dock", "dock"), ("failureProbes", "probe")))
            and ("legacy" in record) == flags["legacy"] and ("upgrade" in record) == flags["upgrade"]
            and record.get("stockDesktop", False) is flags["stock"]
            and record.get("mediaDesktopNetwork", False) is (os.name == "nt" and flags["media"])
            and record.get("relayDesktop", False) is flags["relay"]
            and record.get("namespaceSdk") == (kit.identity if kit else None)
            and "ports" not in record, "Group does not match the comparison binaries")
    for name, env_name in PINS.items():
        if name in record:
            env[env_name] = record[name]["pin"]
    env["TAOMNI_QA_BROWSER_COMPAT_STAGE"] = str(stage)
    return record


def run(command, *, env, check=True):
    return subprocess.run(list(map(str, command)), cwd=ROOT, env=env, check=check).returncode


def plan(group, ids, output, env):
    system = platform.system()
    key = {"Darwin": "macos", "Windows": "windows", "Linux": "linux"}[system]
    runner = "macos-15-intel" if platform.machine().lower() == "x86_64" else "macos-15"
    target = output / "selection.json"
    run([sys.executable, "-m", "qa_ui_auto.ci", "plan", "--head", clean_source(), "--scope", "selected",
         "--platforms", key, "--modes", "native", "--shards", "1", "--native-release", "--exact-cases",
         "--case-ids", ",".join(ids), "--macos-runner", runner, "--output", target], env=env)
    record = json.loads(target.read_bytes())
    selected = [case for entry in record["entries"] for case in entry["selected_ids"]]
    require(not record["gaps"] and not record["unreviewed"] and sorted(selected) == sorted(ids)
            and len(record["entries"]) == 1 and "release" in record["entries"][0]["capabilities"],
            f"Missing Release cases or capabilities for {group}")
    return target, record["entries"][0]


def hosted(group, ids, output, env):
    require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and platform.system() in {"Windows", "Darwin"}, "Expected a supported disposable desktop")
    selected, entry = plan(group, ids, output, env)
    reports = output / "reports"
    command = [sys.executable, SCRIPTS / "ci_execute.py", "--selection", selected,
               "--entry", entry["id"], "--report", reports / entry["id"]]
    supervisor = 2
    try:
        if group == "restricted" and "TC-BV2-WIN-007" in ids:
            from restricted import with_controller
            supervisor = with_controller(command, env, output)
        else:
            supervisor = run(command, env=env, check=False)
    finally:
        result = run([sys.executable, "-m", "qa_ui_auto.ci", "report",
                      "--selection", selected, "--reports", reports], env=env, check=False)
    summary = json.loads((reports / "ci-summary.json").read_bytes())
    require(supervisor == result == 0 and summary["report_ok"] and summary["passed"]
            and not summary["gaps"] and not summary["unreviewed"],
            "One or more required native checks failed. See the archived comparison report")


def record_stage(group, stage, output, record):
    proof = {"group": group, "source": record["source"], "runtime": record["platform"],
             "dock": record["dock"], "mediaSource": record["mediaSource"],
             "failureProbes": record["failureProbes"], "trust": "disposable comparison key",
             "relayDesktop": record.get("relayDesktop", False),
             "stockDesktop": record.get("stockDesktop", False),
             "mediaDesktopNetwork": record.get("mediaDesktopNetwork", False),
             "namespaceSdk": record.get("namespaceSdk"),
             "versions": {k: {name: v for name, v in record[k].items() if name != "pin"}
                          for k in PINS if k in record}}
    for item in ["install_signed_engine", "verify_upgrade_and_retained_uninstall"]:
        if "upgrade" in record or item == "install_signed_engine":
            path = stage / (item + ".json")
            require(path.is_file(), "Missing installation evidence")
            shutil.copyfile(path, output / path.name)
    (output / "inputs.json").write_text(json.dumps(proof, indent=2), encoding="utf-8")
    shutil.copyfile(stage / "cef-index.json", output / "cef-index.json")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("group", choices=GROUPS)
    parser.add_argument("--authorize-public", action="store_true")
    parser.add_argument("--authorize-diagnostic", action="store_true")
    parser.add_argument("--include", action="append", default=[])
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--target", type=Path, required=True)
    parser.add_argument("--reference", type=Path)
    parser.add_argument("--namespace-kit", type=Path, help="Separate Linux namespace sandbox comparison")
    parser.add_argument("--kit-sha256", help="Expected local assembly receipt SHA-256")
    parser.add_argument("--iris", action="store_true", help="Select the independent Intel Iris comparison")
    parser.add_argument("--ime", choices=("fcitx5", "ibus"), default="fcitx5",
                        help="Choose a dedicated Linux IME for physical input checks")
    parser.add_argument("--display", choices=("x11", "xwayland", "wayland"), default="x11",
                        help="Repeat a local controlled comparison on this exact presentation backend")
    parser.add_argument("--reuse-stage", type=Path, help="Existing verified local stage at this exact commit")
    parser.add_argument("--local", action="store_true", help="Isolated Linux session on the developer's host")
    args = parser.parse_args()
    group = args.group
    check_scope(group, public=args.authorize_public, diagnostic=args.authorize_diagnostic)
    ids = selection(group, args.include)
    require((args.local and sys.platform == "linux" and not os.getenv("GITHUB_ACTIONS")) or
            (not args.local and os.getenv("GITHUB_ACTIONS") == "true" and
             os.getenv("RUNNER_ENVIRONMENT") == "github-hosted" and not args.reuse_stage and not args.reference),
            "Keep the local and hosted campaigns separate")
    require((args.display == "x11" and args.ime == "fcitx5") or
            args.local and group in {"controlled", "media", "dock"},
            "Alternate local displays require a controlled native group")
    if group == h3.GROUP:
        require(not args.local and current() in h3.TARGETS and ids == (h3.CASE,),
                "Use the isolated public HTTP/3 dispatcher")
    kit = None
    if args.namespace_kit or args.kit_sha256 or args.iris:
        require(args.namespace_kit and args.kit_sha256 and args.local and group not in {"restricted", "relay", "stock"},
                "The Linux namespace launcher requires a local signed comparison")
        from linux_sdk import Kit
        kit = Kit(args.namespace_kit, args.kit_sha256, iris=args.iris)
    output = args.output.resolve()
    cache, target = args.cache.resolve(), args.target.resolve()
    if group == h3.GROUP:
        tools = h3.build_environment(os.environ, current(), clean_source(), cache, output, target)
        os.environ.clear()
        os.environ.update(tools)
    env = base_env(group)
    output.mkdir(mode=0o700, parents=True, exist_ok=False)
    temp = Path(tempfile.gettempdir()).resolve()
    run_id = uuid.uuid4().hex
    stage = args.reuse_stage.resolve(strict=True) if args.reuse_stage else temp / ("bv3-" + run_id)
    print("Preparing", group, current(), clean_source(), stage, flush=True)
    with tempfile.TemporaryDirectory(dir=temp, prefix="browser-qa-") as work:
        scratch = Path(work)
        probe_valid = True
        if group == "restricted":
            from restricted import workbench
            workbench(scratch, cache, env, output)
        else:
            if not args.reuse_stage:
                # No installer, launched engine or test may depend on a loose
                # object from the SDK or the temporary upgrade checkout.
                with tempfile.TemporaryDirectory(dir=temp, prefix="browser-sdk-") as build_root:
                    flags = assemble(group, stage, Path(build_root) / "build", cache, target, kit)
                qualify(stage, upgrade=flags["upgrade"])
            record = pinned_env(env, group, stage, kit)
            record_stage(group, stage, output, record)
            if sys.platform == "darwin":
                from macos_metal import capture
                probe_valid = capture(scratch, output, record)
        if os.name == "nt" and any(case in native(2, 3, 4, 33, 34, 35) for case in ids):
            from windows_trace import observer
            observer(scratch, output, env)
        if group == h3.GROUP or any(case in native(3, 4, 35) for case in ids):
            browser = args.reference or provision(cache, scratch / "chrome")
            env["TAOMNI_QA_BROWSER_CHROME"] = str(browser.resolve(strict=True))
            if group == h3.GROUP:
                proof = h3.reference(current(), browser, scratch / "chrome")
                (output / "chrome-reference.json").write_bytes(proof)
        # Complete the verified build before starting temporary trust, OS
        # input, the isolated display, or the network namespace.
        run([sys.executable, SCRIPTS / "native_build.py", "--release"], env=env)
        if args.local:
            from local_session import execute
            execute(group, ids, output, env, display=args.display, ime=args.ime)
        else:
            if group == h3.GROUP:
                h3.verify_launch(env, ids, stage, record, scratch / "chrome", proof)
            hosted(group, ids, output, env)
        # Neither a failed probe nor missing hardware can skip the desktop.
        require(probe_valid, "Incomplete macOS Metal control. See macos-metal.json")


if __name__ == "__main__":
    main()
