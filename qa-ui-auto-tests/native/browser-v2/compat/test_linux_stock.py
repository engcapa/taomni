"""Hosted Linux stock contracts without creating a network, browser or CI run."""
from __future__ import annotations

from copy import deepcopy
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import linux_stock as stock
from runtime import posix_compilers

HEAD = "a" * 40
ENV = dict(GITHUB_SHA=HEAD, GITHUB_ACTIONS="true", GITHUB_EVENT_NAME="workflow_dispatch",
           RUNNER_OS="Linux", RUNNER_ARCH="X64", RUNNER_ENVIRONMENT="github-hosted",
           ImageOS="ubuntu22", ImageVersion="20261213.390.1", GITHUB_RUN_ID="135",
           GITHUB_RUN_ATTEMPT="2", QA_GROUP="linux-stock")


def selection():
    shared = dict(platform="Linux", mode="native", workers=1, runner="ubuntu-22.04",
                  arch="X64", linux_profile="ubuntu-22.04-x11", capabilities=["display", "release"],
                  selected_ids=list(stock.IDS), case_digests=dict.fromkeys(stock.IDS, "d" * 64))
    entry = dict(shared, id="job", linux_wrapper="xvfb", build_id="core",
                 desktop=stock.LINUX_PROFILES[stock.PROFILE].identity(stock.PROFILE))
    build = dict(deepcopy(shared), id="core", profile="release")
    return dict(entries=[entry], builds=[build], head=HEAD, run_id="135", attempt="2",
                native_release=True, gaps=[], unreviewed=[])


class LinuxStockTest(unittest.TestCase):
    def test_run_must_be_explicit_and_bound_to_this_runner(self):
        self.assertEqual(stock.runner(ENV, HEAD), ENV)
        for key, bad in (("RUNNER_ENVIRONMENT", "self-hosted"), ("GITHUB_ACTIONS", ""),
                         ("GITHUB_EVENT_NAME", "push"), ("GITHUB_RUN_ID", ""),
                         ("GITHUB_RUN_ATTEMPT", "0"), ("GITHUB_SHA", "b" * 40),
                         ("RUNNER_ARCH", "ARM64"), ("ImageOS", "ubuntu24"),
                         ("ImageVersion", ""), ("QA_GROUP", "stock")):
            with self.subTest(key=key), self.assertRaises(ValueError):
                stock.runner({**ENV, key: bad}, HEAD)

    def test_controlled_selection_and_signed_stock_are_not_interchangeable(self):
        env = dict(ENV, QA_GROUP="linux-controlled")
        ids = stock.qa.native(2, 3, 4, 8, 9, 11)
        self.assertEqual(stock.matrix(env), ("controlled", ids))
        self.assertEqual(stock.runner(env, HEAD), env)
        self.assertEqual(stock.qa.selection(*stock.matrix(env)), ids)
        self.assertTrue(stock.qa.options("controlled")["probe"])
        self.assertFalse(stock.qa.options("controlled")["stock"])
        with self.assertRaises(ValueError):
            stock.validate(selection(), env)
        plan = selection()
        for item in [*plan["entries"], *plan["builds"]]:
            item.update(selected_ids=list(ids), case_digests=dict.fromkeys(ids, "d" * 64))
        self.assertEqual(stock.validate(plan, env)["id"], "job")
        with self.assertRaises(ValueError):
            stock.validate(plan, ENV)
        for invalid in ("linux-public", "linux-diagnostic", "linux-media", "controlled", ""):
            with self.assertRaises(ValueError):
                stock.runner(dict(env, QA_GROUP=invalid), HEAD)
        with patch.dict(os.environ, env, clear=True):
            self.assertEqual(posix_compilers("linux-x86_64", False),
                             ["-DCMAKE_CXX_COMPILER=g++-12", "-DCMAKE_C_COMPILER=gcc-12"])
            self.assertIn("-DCMAKE_CXX_COMPILER=clang++", posix_compilers("linux-x86_64", True))

    def test_synthetic_uses_its_own_engine_and_exact_media_cases(self):
        env = dict(ENV, QA_GROUP="linux-synthetic")
        ids = stock.qa.native(5, 18, 26, 27)
        self.assertEqual(stock.matrix(env), ("media", ids))
        self.assertEqual(stock.qa.selection(*stock.matrix(env)), ids)
        flags = stock.qa.options("media")
        self.assertEqual({k for k, on in flags.items() if on}, {"media"})
        with patch.dict(os.environ, env, clear=True):
            self.assertIn("-DCMAKE_CXX_COMPILER=g++-12", posix_compilers("linux-x86_64", False, media=True))
            self.assertIn("-DCMAKE_CXX_COMPILER=clang++", posix_compilers("linux-x86_64", False))
            with self.assertRaises(ValueError):
                posix_compilers("linux-x86_64", True, media=True)
        plan = selection()
        with self.assertRaises(ValueError):
            stock.validate(plan, env)
        for item in [*plan["entries"], *plan["builds"]]:
            item.update(selected_ids=list(ids), case_digests=dict.fromkeys(ids, "d" * 64))
        self.assertEqual(stock.validate(plan, env)["id"], "job")
        for group in ("linux-controlled", "linux-stock"):
            with self.assertRaises(ValueError):
                stock.validate(plan, dict(ENV, QA_GROUP=group))
        for substitute in (17, 19, 20):
            bad = deepcopy(plan)
            for item in [*bad["entries"], *bad["builds"]]:
                item["selected_ids"][-1] = stock.qa.native(substitute)[0]
            with self.assertRaises(ValueError):
                stock.validate(bad, env)

    def test_jammy_release_compiler_is_specific_to_hosted_stock(self):
        default = ["-DCMAKE_CXX_COMPILER=clang++", "-DCMAKE_C_COMPILER=clang"]
        with patch.dict(os.environ, ENV, clear=True):
            self.assertEqual(posix_compilers("linux-x86_64", True),
                             ["-DCMAKE_CXX_COMPILER=g++-12", "-DCMAKE_C_COMPILER=gcc-12"])
            self.assertEqual(posix_compilers("darwin-x86_64", True), default)
            self.assertEqual(posix_compilers("linux-x86_64", False), default)
            del os.environ["GITHUB_ACTIONS"]
            self.assertEqual(posix_compilers("linux-x86_64", True), default)

    def test_reject_inherited_authority_or_build_input(self):
        for key in (*stock.qa.PINS.values(), "TAOMNI_LOCAL_QA_MODULE_PINS", "QA_NATIVE_ARTIFACT",
                    "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_LAB",
                    "TAOMNI_QA_BROWSER_COMPAT_STAGE", "TAOMNI_CEF_WEB_COMPARISON", "TAOMNI_LOCAL_DRM"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                stock.build_environment({**ENV, key: "1"}, HEAD)

    def test_build_and_desktop_scrub_credentials_and_separate_trust(self):
        inherited = dict.fromkeys(("GITHUB_TOKEN", "GH_TOKEN", "GITHUB_OUTPUT", "SSH_AUTH_SOCK",
                                   "ACTIONS_RUNTIME_TOKEN", "CARGO_REGISTRY_TOKEN", "HTTPS_PROXY",
                                   "DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "LD_PRELOAD"), "private")
        build = stock.build_environment(dict(ENV, HOME="old", PATH="tools", **inherited), HEAD)
        self.assertFalse(inherited.keys() & build.keys())
        with tempfile.TemporaryDirectory() as folder:
            home = Path(folder)
            env = dict(build, TAOMNI_CEF_COMPAT_PIN="build-only", TAOMNI_QA_BROWSER_COMPAT_STAGE="paired",
                       TAOMNI_QA_BROWSER_COMPAT="1", TAOMNI_QA_BROWSER_OS_INPUT="1", **inherited)
            session = stock.isolated(env, home, home / "core.tar.gz")
            self.assertFalse(inherited.keys() & session.keys())
            self.assertEqual(stock.runner(session, HEAD), ENV)
            self.assertEqual(session["HOME"], folder)
            self.assertEqual(session["TAOMNI_QA_BROWSER_COMPAT_STAGE"], "paired")
            self.assertEqual(session["TAOMNI_QA_BROWSER_LAB_ICE"], "1")
            self.assertEqual(session["QA_NATIVE_ARTIFACT"], str(home / "core.tar.gz"))
            self.assertNotIn("TAOMNI_CEF_COMPAT_PIN", session)
            self.assertNotIn("TAOMNI_QA_BROWSER_LAB", session)
            for key in ("TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_DIAGNOSTIC",
                        "TAOMNI_QA_BROWSER_LAB", "QA_NATIVE_ARTIFACT"):
                with self.subTest(key=key), self.assertRaises(ValueError):
                    stock.isolated({**env, key: "1"}, home, home / "stale.tar.gz")

    def test_exact_release_plan_without_gpu_or_namespace_sdk(self):
        self.assertEqual(stock.IDS, stock.qa.native(10, 33, 34, 35))
        self.assertEqual(stock.validate(selection(), ENV)["id"], "job")
        for part, key, value in (("", "run_id", "134"), ("", "attempt", "1"), ("", "gaps", ["case"]),
                                 ("", "native_release", False), ("builds", "profile", "debug"),
                                 ("builds", "selected_ids", list(stock.IDS)[1:]), ("entries", "workers", 2),
                                 ("entries", "linux_wrapper", "dbus"), ("entries", "desktop", {}),
                                 ("entries", "selected_ids", [*stock.IDS, *stock.qa.native(20)]),
                                 ("entries", "case_digests", dict.fromkeys(stock.IDS, "c" * 64))):
            plan = selection()
            (plan[part][0] if part else plan)[key] = value
            with self.subTest(part=part, key=key), self.assertRaises(ValueError):
                stock.validate(plan, ENV)

    def test_raw_receipt_and_build_are_mandatory_even_if_supervisor_succeeds(self):
        entry = selection()["entries"][0]
        build = {"binary_sha256": "b" * 64}
        image = dict(label=entry["runner"], image="ubuntu22", version=ENV["ImageVersion"], architecture="X64")
        for fault in ("", "build", "skipped", "image", "receipt"):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as folder, \
                    patch.object(stock, "OUTPUT", Path(folder)), patch.object(stock.seat, "verify_report") as verify:
                def run(cmd, *, env, check):
                    self.assertFalse(check)
                    if "xvfb-run" in cmd:
                        self.assertEqual(Path(cmd[2]).name, "linux_lab.py")
                        self.assertLess(cmd.index("xvfb-run"), cmd.index("dbus-run-session"))
                        self.assertEqual(cmd[-1], "--desktop")
                        self.assertEqual(env["QA_NATIVE_ARTIFACT"], "core.tar.gz")
                        return 0
                    self.assertIn("report", cmd)
                    reports = stock.OUTPUT / "reports"
                    (reports / "job").mkdir()
                    (reports / "job/ci-outcome.json").write_text('{"runner_exit_code":0}')
                    digest = "wrong" if fault == "build" else build["binary_sha256"]
                    summary = dict(report_ok=True, passed=fault != "skipped", gaps=[], unreviewed=[],
                                   build_hashes={"core": digest})
                    (reports / "ci-summary.json").write_text(json.dumps(summary))
                    return 0
                verify.return_value = {"runner_image": {} if fault == "image" else image}
                if fault == "receipt":
                    verify.side_effect = RuntimeError("invalid receipt")
                args = (stock.OUTPUT / "selection.json", entry, ENV, Path("core.tar.gz"), build)
                with patch.object(stock.qa, "run", side_effect=run):
                    if fault:
                        with self.assertRaises((RuntimeError, ValueError)):
                            stock.execute(*args)
                    else:
                        stock.execute(*args)
                        verify.assert_called_once_with(stock.OUTPUT / "reports/job", stock.IDS, build, 0)


PUBLIC = dict(ENV, QA_GROUP="linux-public-h3")
CASE = "TC-BV2-PUBLIC-004"


def public_plan():
    plan = selection()
    for item in [*plan["entries"], *plan["builds"]]:
        item.update(selected_ids=[CASE], case_digests={CASE: "d" * 64})
    return plan


def public_build(root):
    with patch.dict(os.environ, stock.build_environment(PUBLIC, HEAD), clear=True):
        return dict(stock.qa.base_env("public-h3"), TAOMNI_CEF_COMPAT_PIN="paired",
                    TAOMNI_QA_BROWSER_COMPAT_STAGE=str(root / ("bv3-" + "a" * 32)),
                    TAOMNI_QA_BROWSER_CHROME=str(root / "chrome/chrome-linux64/chrome"))


class LinuxPublicH3Test(unittest.TestCase):
    def test_only_explicit_public_004_without_other_build_options(self):
        self.assertEqual(stock.matrix(PUBLIC), ("public-h3", (CASE,)))
        self.assertEqual(stock.qa.selection("public-h3"), (CASE,))
        with patch.object(stock.qa, "current", return_value="linux-x86_64"):
            self.assertFalse(any(stock.qa.options("public-h3").values()))
        with patch.dict(os.environ, PUBLIC, clear=True):
            self.assertIn("-DCMAKE_CXX_COMPILER=g++-12", posix_compilers("linux-x86_64", False))
            self.assertIn("-DCMAKE_CXX_COMPILER=clang++", posix_compilers("linux-x86_64", True))
            self.assertIn("-DCMAKE_CXX_COMPILER=clang++", posix_compilers("linux-x86_64", False, media=True))
        self.assertEqual(stock.validate(public_plan(), PUBLIC)["id"], "job")
        for other in ("linux-controlled", "linux-synthetic", "linux-stock"):
            with self.assertRaises(ValueError):
                stock.validate(public_plan(), dict(ENV, QA_GROUP=other))
        for wrong in ("TC-BV2-PUBLIC-001", "TC-BV2-COMPAT-006", "TC-BV2-COMPAT-002", CASE):
            plan = public_plan()
            for item in [*plan["entries"], *plan["builds"]]:
                item["selected_ids"].append(wrong)
                item["case_digests"][wrong] = "d" * 64
            with self.assertRaises(ValueError):
                stock.validate(plan, PUBLIC)

    def test_reject_inherited_scope_before_and_after_build(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            env = public_build(root)
            for key in ("TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_COMPAT", "TAOMNI_QA_BROWSER_LAB",
                        "TAOMNI_QA_BROWSER_LAB_ICE", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT",
                        "TAOMNI_CEF_DATAGRAM_AUTHORITIES", "TAOMNI_QA_BROWSER_COMPAT_STAGE",
                        "QA_BROWSER_RELEASE_SHA", "QA_NATIVE_ARTIFACT", *stock.qa.PINS.values()):
                with self.subTest(key=key), self.assertRaises(ValueError):
                    stock.build_environment({**PUBLIC, key: "1"}, HEAD)
            for key in ("TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_COMPAT", "TAOMNI_QA_BROWSER_LAB",
                        "TAOMNI_QA_BROWSER_LAB_ICE", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT",
                        "TAOMNI_CEF_COMPAT_UPGRADE_PIN", "QA_NATIVE_ARTIFACT", "SSL_CERT_FILE", "https_proxy"):
                with self.subTest(key=key), self.assertRaises(ValueError):
                    stock.isolated({**env, key: "invalid"}, root, root / "core.tar.gz")

    @unittest.skipUnless(sys.platform == "linux", "Linux temporary desktop")
    def test_private_desktop_requires_fresh_trust_and_original_chrome(self):
        with tempfile.TemporaryDirectory(prefix=stock.h3.PREFIX, dir="/tmp") as raw, \
                tempfile.TemporaryDirectory(prefix="bv3-desktop-", dir="/tmp") as folder:
            root, home = Path(raw), Path(folder)
            env = stock.isolated(public_build(root), home, root / "core.tar.gz")
            stage = Path(env["TAOMNI_QA_BROWSER_COMPAT_STAGE"])
            stage.mkdir(mode=0o700)
            chrome = stock.h3.chrome
            binary = Path(env["TAOMNI_QA_BROWSER_CHROME"])
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"fixture")
            binary.chmod(0o700)
            receipt = dict(platform="linux64", version=chrome.VERSION, archive=chrome.ARCHIVES["linux64"][1],
                           executable=chrome.fingerprint(binary))
            proof = binary.parent.parent / "reference.json"
            proof.write_text(json.dumps(receipt))
            (root / "chrome-reference.json").write_bytes(proof.read_bytes())
            (root / "core.tar.gz").touch()
            (root / "selection.json").write_text(json.dumps(public_plan()))
            with patch.dict(os.environ, env, clear=True), patch.object(stock, "OUTPUT", root), \
                    patch.object(stock, "verify_lab") as lab, patch.object(stock.seat, "keyboard") as ime, \
                    patch.object(stock.seat, "owned_xvfb") as server, patch.object(stock.qa, "run") as run, \
                    patch.object(stock.seat, "temporary_secrets") as keyring:
                keyring.return_value.poll.return_value = None
                stock.desktop()
                lab.assert_not_called()
                ime.assert_not_called()
                server.assert_called_once_with()
                keyring.assert_called_once()
                run.assert_called_once()
                self.assertEqual(run.call_args.args[0][1], stock.qa.SCRIPTS / "ci_execute.py")
                self.assertEqual(stock.runner(run.call_args.kwargs["env"], HEAD), PUBLIC)
            for key in ("TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_OS_INPUT",
                        "TAOMNI_CEF_COMPAT_PIN", "TAOMNI_QA_BROWSER_CHROME", "XDG_CONFIG_HOME", "SSL_CERT_DIR"):
                with self.subTest(key=key), self.assertRaises(ValueError):
                    stock.h3.verify_desktop({**env, key: "invalid"}, stage, root)
            (home / ".pki").mkdir()
            with self.assertRaises(ValueError):
                stock.h3.verify_desktop(env, stage, root)
            (home / ".pki").rmdir()
            binary.write_bytes(b"replacement")
            with self.assertRaises(ValueError):
                stock.h3.verify_desktop(env, stage, root)
            proof.write_text(json.dumps(dict(receipt, executable=chrome.fingerprint(binary))))
            with self.assertRaises(ValueError):
                stock.h3.verify_desktop(env, stage, root)

    @unittest.skipUnless(sys.platform == "linux", "Linux temporary desktop")
    def test_direct_xvfb_with_public_scope_and_mandatory_receipt(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(stock, "OUTPUT", Path(folder)), \
                patch.object(stock.qa, "run", return_value=0) as run:
            root = Path(folder)
            # A successful subprocess without the original reports must still fail.
            with self.assertRaises(FileNotFoundError):
                stock.execute(root / "selection.json", public_plan()["entries"][0],
                              public_build(root), root / "core.tar.gz", {})
            desktop, report = run.call_args_list
            cmd, session = desktop.args[0], desktop.kwargs["env"]
            self.assertEqual(cmd[0], "xvfb-run")
            self.assertIn("dbus-run-session", cmd)
            self.assertEqual(cmd[-1], "--desktop")
            self.assertNotIn(stock.qa.HERE / "linux_lab.py", cmd)
            self.assertIn("report", report.args[0])
            self.assertEqual(stock.runner(session, HEAD), PUBLIC)
            self.assertEqual(session["TAOMNI_QA_BROWSER_PUBLIC"], "1")
            self.assertEqual(session["TAOMNI_QA_BROWSER_COMPAT"], "1")
            self.assertEqual(session["QA_NATIVE_ARTIFACT"], str(root / "core.tar.gz"))
            self.assertFalse(set(session) & {"TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_OS_INPUT",
                                           "TAOMNI_QA_BROWSER_IME", "TAOMNI_QA_BROWSER_DIAGNOSTIC",
                                           "GTK_IM_MODULE", "TAOMNI_CEF_COMPAT_PIN"})
