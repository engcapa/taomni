"""Run the vendor SDK on one Ubuntu 22.04 GitHub-hosted QA desktop per explicit group."""
from __future__ import annotations

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import platform
import re
import signal
import sys
import tempfile
import uuid

import campaign as qa
import linux_public_h3 as h3
import local_session as seat
from runtime import require
from qa_ui_auto.linux_profiles import LINUX_PROFILES

IDS = qa.native(10, 33, 34, 35)
MATRICES = {
    h3.GROUP: h3.MATRIX,
    "linux-stock": ("stock", IDS),
    "linux-controlled": ("controlled", qa.native(2, 3, 4, 8, 9, 11)),
    "linux-synthetic": ("media", qa.native(5, 18, 26, 27)),
}
PROFILE = "ubuntu-22.04-x11"
OUTPUT = qa.ROOT / "qa-ui-auto-report/comparison"
IDENTITY = {
    "GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted",
    "GITHUB_EVENT_NAME": "workflow_dispatch",
    "RUNNER_OS": "Linux", "RUNNER_ARCH": "X64", "ImageOS": "ubuntu22",
}
METADATA = (*IDENTITY, "QA_GROUP", "GITHUB_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "ImageVersion")
# No tokens, inherited QA packages, credential helpers, CI output files, proxies
# or desktop session references. The build alone needs the runner toolchains.
TOOLS = {
    "PATH", "HOME", "LANG", "LC_ALL", "CI", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN",
    "CARGO_PROFILE_RELEASE_LTO", "CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "CARGO_PROFILE_DEV_DEBUG",
    "CARGO_PROFILE_TEST_DEBUG", "CARGO_INCREMENTAL", "CARGO_BUILD_JOBS", "CARGO_NET_RETRY",
    "CMAKE_BUILD_PARALLEL_LEVEL", "RUST_BACKTRACE", "PKG_CONFIG_PATH", "LIBRARY_PATH",
    "LD_LIBRARY_PATH", "LIBCLANG_PATH", "LIBGSSAPI_IMPL", "PROTOC", "PROTOC_INCLUDE",
}


def matrix(env):
    name = env.get("QA_GROUP")
    require(name in MATRICES, "Expected an explicit Linux browser matrix")
    return MATRICES[name]


def runner(env, head):
    matrix(env)
    require(all(env.get(k) == v for k, v in IDENTITY.items())
            and env.get("GITHUB_SHA") == head and re.fullmatch("[a-f0-9]{40}", head)
            and all(re.fullmatch("[1-9][0-9]*", env.get(k, "")) for k in ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"))
            and re.fullmatch("[0-9]+(?:[.][0-9]+)+", env.get("ImageVersion", "")),
            "Expected an explicit hosted Linux browser run at its checked-out commit")
    return {k: env[k] for k in METADATA}


def build_environment(env, head):
    group, _ = matrix(env)
    qa.check_scope(group, public=env["QA_GROUP"] == h3.GROUP, env=env)
    require(not any(value for key, value in env.items() if key.startswith(
        ("TAOMNI_QA_BROWSER_", "TAOMNI_CEF_", "TAOMNI_LOCAL_", "QA_BROWSER_RELEASE_"))),
        "Do not inherit a lab, package, trust pin, device snapshot or authorization")
    return {**runner(env, head), **{k: env[k] for k in TOOLS if k in env},
            "PYTHONPATH": str(qa.SCRIPTS), "PYTHONDONTWRITEBYTECODE": "1"}


def validate(plan, env):
    _, ids = matrix(env)
    require(plan["head"] == env["GITHUB_SHA"] and plan["run_id"] == env["GITHUB_RUN_ID"]
            and plan["attempt"] == env["GITHUB_RUN_ATTEMPT"] and plan["native_release"] is True
            and not plan["gaps"] and not plan["unreviewed"] and len(plan["entries"]) == len(plan["builds"]) == 1,
            "Missing, stale or incomplete Linux selection")
    entry, build = plan["entries"][0], plan["builds"][0]
    require(all(item["platform"] == "Linux" and item["mode"] == "native" and item["workers"] == 1
                and item["runner"] == "ubuntu-22.04" and item["arch"] == "X64" and item["linux_profile"] == PROFILE
                and set(item["capabilities"]) == {"display", "release"} and sorted(item["selected_ids"]) == list(ids)
                and set(item["case_digests"]) == set(ids) for item in (entry, build))
            and entry["case_digests"] == build["case_digests"]
            and entry["linux_wrapper"] == "xvfb" and entry["desktop"] == LINUX_PROFILES[PROFILE].identity(PROFILE)
            and entry["build_id"] == build["id"] and build["profile"] == "release",
            "Expected one serial Ubuntu release shard for the exact selected cases")
    return entry


def select(output, env):
    path = output / "selection.json"
    qa.run([sys.executable, "-m", "qa_ui_auto.ci", "plan", "--scope", "selected", "--head", env["GITHUB_SHA"],
            "--platforms", "linux", "--linux-profiles", PROFILE, "--modes", "native", "--shards", "1",
            "--native-release", "--exact-cases", "--case-ids", ",".join(qa.selection(*matrix(env))),
            "--output", path], env=env)
    return path, validate(json.loads(path.read_bytes()), env)


def isolated(env, home, archive):
    if env.get("QA_GROUP") == h3.GROUP:
        session = h3.isolated(env, home, archive)
        session.update(runner(env, env["GITHUB_SHA"]))
        return session
    require(not any(env.get(key) for key in ("TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_PUBLIC",
                                             "TAOMNI_QA_BROWSER_DIAGNOSTIC", "QA_NATIVE_ARTIFACT")),
            "Conflicting authorization for a controlled desktop")
    session = seat.isolated(env, home)
    session.update(runner(env, env["GITHUB_SHA"]), QA_NATIVE_ARTIFACT=str(archive),
                   TAOMNI_QA_BROWSER_DISPLAY="x11", TAOMNI_QA_BROWSER_LAB_ICE="1",
                   TAOMNI_QA_BROWSER_IME="fcitx5", FCITX_ENABLE_SYNC_MODE="1")
    return session


def verify_lab():
    from qa_ui_auto.fixtures.browser_compat import lab_access

    # linux_lab has already dropped the namespace capabilities. Recheck
    # the private interfaces, resolver namespace and X server before any QA.
    env = os.environ
    require(env.get("TAOMNI_QA_BROWSER_LAB") == str(Path("/proc/self/ns/net").stat().st_ino)
            and env.get("TAOMNI_QA_BROWSER_LAB_ICE") == "1" and lab_access.isolated_interfaces()
            and not seat.query("ip", "route", "show", "default")
            and not seat.query("ip", "-6", "route", "show", "default")
            and not env.get("TAOMNI_QA_BROWSER_PUBLIC") and not env.get("TAOMNI_QA_BROWSER_DIAGNOSTIC")
            and env.get("TAOMNI_QA_BROWSER_COMPAT") == env.get("TAOMNI_QA_BROWSER_OS_INPUT") == "1",
            "Missing route-free Linux desktop")


def desktop():
    env = os.environ
    public = env["QA_GROUP"] == h3.GROUP
    if not public:
        verify_lab()
    prefix = h3.PREFIX if public else "browser-stock-"
    stage = Path(env["TAOMNI_QA_BROWSER_COMPAT_STAGE"])
    archive = Path(env["QA_NATIVE_ARTIFACT"])
    require(stage.parent.parent == Path("/tmp") and re.fullmatch(prefix + "[a-z0-9_]{8}", stage.parent.name)
            and re.fullmatch("bv3-[a-f0-9]{32}", stage.name)
            and all(p.resolve(strict=True) == p and p.is_dir() and p.stat().st_uid == os.getuid()
                    and not p.stat().st_mode & 0o077 for p in (stage, stage.parent))
            and archive == stage.parent / "core.tar.gz" and archive.resolve(strict=True) == archive
            and archive.is_file() and archive.stat().st_nlink == 1 and archive.stat().st_uid == os.getuid(),
            "Expected the paired QA Core")
    if public:
        h3.verify_desktop(env, stage, OUTPUT)
    selected = OUTPUT / "selection.json"
    entry = validate(json.loads(selected.read_bytes()), env)
    server = seat.owned_xvfb()
    with ExitStack() as stack:
        keyring = seat.temporary_secrets(stack, OUTPUT)
        ime = None if public else seat.keyboard(stack, OUTPUT)
        # ci_execute owns LXQt/Openbox, xcompmgr, desktop qualification,
        # verified Core import and the original runner receipt. No rebuild.
        qa.run([sys.executable, qa.SCRIPTS / "ci_execute.py", "--selection", selected,
                "--entry", entry["id"], "--report", OUTPUT / "reports" / entry["id"]], env=env)
        require(server.is_running() and keyring.poll() is None and (public or ime.poll() is None),
                "A private desktop service exited during the browser run")


def execute(selected, entry, env, archive, build):
    reports = OUTPUT / "reports"
    reports.mkdir(mode=0o700)
    public = env["QA_GROUP"] == h3.GROUP
    with tempfile.TemporaryDirectory(prefix="bv3-desktop-", dir="/tmp" if public else None) as raw:
        session = isolated(env, Path(raw).resolve(), archive)
        command = ["xvfb-run", "-a", "-s",
                   "-screen 0 1920x1080x24 -nolisten tcp +extension XTEST +extension RANDR",
                   "dbus-run-session", "--", sys.executable, "-B", Path(__file__).resolve(), "--desktop"]
        if not public:
            command = [sys.executable, "-B", qa.HERE / "linux_lab.py", "--", *command]
        try:
            code = qa.run(command, env=session, check=False)
        finally:
            result = qa.run([sys.executable, "-m", "qa_ui_auto.ci", "report", "--selection", selected,
                             "--reports", reports], env=env, check=False)
    summary = json.loads((reports / "ci-summary.json").read_bytes())
    require(code == result == 0 and summary["report_ok"] and summary["passed"] and not summary["gaps"]
            and not summary["unreviewed"] and summary["build_hashes"] == {entry["build_id"]: build["binary_sha256"]},
            "Incomplete Linux qualification. Inspect the original reports and receipts")
    shard = reports / entry["id"]
    outcome = json.loads((shard / "ci-outcome.json").read_bytes())
    report = seat.verify_report(shard, matrix(env)[1], build, outcome["runner_exit_code"])
    require(report["runner_image"] == {"label": entry["runner"], "image": env["ImageOS"],
                                       "version": env["ImageVersion"], "architecture": env["RUNNER_ARCH"]},
            "Runner image does not match the browser comparison")


def main():
    release = platform.freedesktop_os_release()
    require(qa.current() == "linux-x86_64" and os.getuid() == os.geteuid() != 0
            and release.get("ID") == "ubuntu" and release.get("VERSION_ID") == "22.04",
            "Expected an unprivileged Ubuntu 22.04 x86_64 runner")
    if sys.argv[1:] == ["--desktop"]:
        runner(os.environ, qa.clean_source())
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
        return desktop()
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("output", "cache", "target"):
        parser.add_argument("--" + key, type=Path, required=True)
    args = parser.parse_args()
    tools = build_environment(os.environ, os.getenv("GITHUB_SHA", ""))
    cache, target = args.cache.resolve(), args.target.resolve()
    require(args.output.resolve() == OUTPUT and cache == Path(os.environ["RUNNER_TEMP"]).resolve() / "tao-verified-sdk"
            and target == qa.ROOT / "src-tauri/target/browser-host", "Unexpected hosted comparison roots")
    os.environ.clear()
    os.environ.update(tools)
    runner(os.environ, qa.clean_source())
    OUTPUT.mkdir(mode=0o700, parents=True, exist_ok=False)
    group, _ = matrix(tools)
    env = qa.base_env(group)
    public = tools["QA_GROUP"] == h3.GROUP
    if public:
        h3.authorization(env)
        require(not any(qa.options(group).values()), "Expected the ordinary vendor build for public HTTP/3")
    else:
        # Controlled Linux runs provision per-profile NSS inside the lab.
        env.pop("TAOMNI_QA_BROWSER_LAB")
    selected, entry = select(OUTPUT, env)
    with tempfile.TemporaryDirectory(prefix=h3.PREFIX if public else "browser-stock-", dir="/tmp") as raw:
        scratch = Path(raw).resolve()
        stage = scratch / ("bv3-" + uuid.uuid4().hex)
        with tempfile.TemporaryDirectory(prefix="browser-sdk-") as root:
            qa.assemble(group, stage, Path(root).resolve() / "build", cache, target)
        qa.qualify(stage, upgrade=False)
        record = qa.pinned_env(env, group, stage)
        qa.record_stage(group, stage, OUTPUT, record)
        env["TAOMNI_QA_BROWSER_CHROME"] = str(qa.provision(cache, scratch / "chrome"))
        if public:
            (OUTPUT / "chrome-reference.json").write_bytes((scratch / "chrome/reference.json").read_bytes())
        archive = scratch / "core.tar.gz"
        qa.run([sys.executable, qa.SCRIPTS / "ci_native_artifact.py", "--selection", selected,
                "--build", entry["build_id"], "--archive", archive], env=env)
        build = seat.verify_identity(seat.qa_binary(release=True))
        require(build["identifier"] == seat.QA_APP_ID and build["profile"] == "release"
                and build["build_inputs"]["environment"][qa.PINS["current"]] == record["current"]["pin"],
                "The QA Release Core does not match the selected browser")
        execute(selected, entry, env, archive, build)


if __name__ == "__main__":
    main()
