"""Offline contracts for the explicitly authorized stock HTTP/3 desktops."""
from __future__ import annotations

import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import campaign as qa
import desktop_public_h3 as h3

HEAD = "a" * 40
TARGETS = {
    "windows-x86_64": ("Windows", "X64", "win64", "chrome.exe"),
    "darwin-x86_64": ("macOS", "X64", "mac-x64", "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"),
    "darwin-aarch64": ("macOS", "ARM64", "mac-arm64", "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"),
}


def runner(root, target):
    system, arch, *_ = TARGETS[target]
    return dict(GITHUB_SHA=HEAD, GITHUB_ACTIONS="true", GITHUB_EVENT_NAME="workflow_dispatch",
                RUNNER_OS=system, RUNNER_ARCH=arch, RUNNER_ENVIRONMENT="github-hosted",
                GITHUB_RUN_ID="123", GITHUB_RUN_ATTEMPT="1", QA_GROUP="public-h3", RUNNER_TEMP=str(root))


def record(target):
    return dict(stockDesktop=True, mediaSource=False, dock=False, failureProbes=False,
                platform=target, source=HEAD, current={"pin": "signed-current"})


def prepare_chrome(root, target):
    _, _, kind, leaf = TARGETS[target]
    browser = root / ("chrome-" + kind) / leaf
    browser.parent.mkdir(parents=True)
    browser.write_bytes(b"offline-control")
    browser.chmod(0o700)
    proof = dict(version=h3.chrome.VERSION, platform=kind, archive=h3.chrome.ARCHIVES[kind][1],
                 executable=h3.chrome.fingerprint(browser))
    (root / "reference.json").write_text(json.dumps(proof))
    return browser


class DesktopPublicH3Test(unittest.TestCase):
    def test_exact_case_and_stock_host_without_controlled_or_tcp_only_policy(self):
        self.assertEqual(qa.selection("public-h3"), ("TC-BV2-PUBLIC-004",))
        with self.assertRaises(ValueError):
            qa.selection("public-h3", ["TC-BV2-PUBLIC-001"])
        for target in TARGETS:
            system = SimpleNamespace(name="nt" if target.startswith("windows") else "posix", environ={})
            with self.subTest(target=target), patch.object(qa, "current", return_value=target), \
                    patch.object(qa, "os", system), patch.object(qa, "build") as build:
                def assert_direct(*args, **kwargs):
                    self.assertEqual(system.environ, {})
                    self.assertIsNone(kwargs["kit"])
                    self.assertIsNone(kwargs["ports"])
                    self.assertTrue(kwargs["stock"])
                build.side_effect = assert_direct
                flags = qa.assemble("public-h3", "stage", "scratch", "cache", "target")
                build.assert_called_once()
                self.assertEqual({name for name, value in flags.items() if value}, {"stock"})
                self.assertFalse(qa.options("public")["stock"])
                with patch.object(qa, "read_receipt") as read:
                    read.return_value = record(target)
                    env = {}
                    qa.pinned_env(env, "public-h3", "stage")
                    self.assertEqual(env, {"TAOMNI_CEF_COMPAT_PIN": "signed-current",
                                           "TAOMNI_QA_BROWSER_COMPAT_STAGE": "stage"})
                    for wrong in ("stockDesktop", "failureProbes", "dock", "mediaSource", "relayDesktop",
                                  "upgrade", "legacy", "namespaceSdk", "ports", "mediaDesktopNetwork"):
                        read.return_value = {**record(target), wrong: wrong != "stockDesktop"}
                        with self.subTest(wrong=wrong), self.assertRaises(ValueError):
                            qa.pinned_env({}, "public-h3", "stage")

    def test_clean_workflow_and_platform_only_without_secrets_or_prior_lab(self):
        for target in TARGETS:
            with self.subTest(target=target), tempfile.TemporaryDirectory() as raw:
                root = Path(raw).resolve()
                env = runner(root, target)
                output = root / "bv3" if target.startswith("windows") else h3.ROOT / "qa-ui-auto-report/comparison"
                args = (target, HEAD, root / "tao-verified-sdk", output, h3.ROOT / "src-tauri/target/browser-host")
                extras = dict.fromkeys(("GH_TOKEN", "GITHUB_TOKEN", "ACTIONS_RUNTIME_TOKEN", "GITHUB_OUTPUT",
                                        "HTTPS_PROXY", "SSL_CERT_FILE", "SSLKEYLOGFILE", "NSS_DEFAULT_DB_TYPE",
                                        "CHROME_USER_DATA_DIR",
                                        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "PYTHONPATH"), "remove")
                self.assertEqual(h3.build_environment({**env, **extras}, *args), env)
                for key in ("GITHUB_EVENT_NAME", "GITHUB_ACTIONS", "RUNNER_ENVIRONMENT", "RUNNER_OS", "RUNNER_ARCH",
                            "GITHUB_SHA", "GITHUB_RUN_ATTEMPT", "QA_GROUP", "TAOMNI_CEF_WEB_COMPARISON",
                            "TAOMNI_QA_BROWSER_LAB", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT",
                            "TAOMNI_QA_BROWSER_CHROME", "QA_NATIVE_ARTIFACT", "QA_BROWSER_RELEASE_SHA"):
                    with self.subTest(key=key), self.assertRaises(ValueError):
                        h3.build_environment({**env, key: "invalid"}, *args)
                (root / "tao-tls-123-1-controlled").mkdir()
                with self.assertRaises(ValueError):
                    h3.build_environment(env, *args)

    def test_dispatch_pins_the_reference_before_and_after_the_release_build(self):
        target = "windows-x86_64"
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw).resolve()
            output = root / "bv3"
            args = ["campaign.py", "public-h3", "--authorize-public", "--output", str(output),
                    "--cache", str(root / "tao-verified-sdk"), "--target", str(h3.ROOT / "src-tauri/target/browser-host")]
            with (patch.dict(os.environ, runner(root, target), clear=True),
                  patch.object(sys, "argv", args),
                  patch.object(qa, "sys", SimpleNamespace(platform="win32", executable=sys.executable)),
                  patch.object(qa, "current", return_value=target),
                  patch.object(qa, "clean_source", return_value=HEAD),
                  patch.object(qa, "read_receipt", return_value=record(target)),
                  patch.object(qa, "build") as build, patch.object(qa, "qualify") as qualify,
                  patch.object(qa, "record_stage"), patch.object(qa, "run") as run,
                  patch.object(qa, "provision", side_effect=lambda cache, path: prepare_chrome(path, target)),
                  patch.object(qa, "hosted") as hosted):
                qa.main()
                self.assertTrue(build.call_args.kwargs["stock"])
                qualify.assert_called_once_with(build.call_args.args[0], upgrade=False)
                env = run.call_args.kwargs["env"]
                run.assert_called_once_with([sys.executable, qa.SCRIPTS / "native_build.py", "--release"], env=env)
                hosted.assert_called_once_with("public-h3", (h3.CASE,), output, env)
                self.assertEqual(json.loads((output / "chrome-reference.json").read_bytes())["platform"], "win64")
                self.assertFalse(Path(env["TAOMNI_QA_BROWSER_CHROME"]).exists())

    def test_reference_bound_to_platform_stage_and_original_proof(self):
        for target in TARGETS:
            with self.subTest(target=target), tempfile.TemporaryDirectory() as raw:
                root = Path(raw).resolve()
                browser = prepare_chrome(root, target)
                proof = h3.reference(target, browser, root)
                stage = root / "bv3-stage"
                with patch.dict(os.environ, runner(root, target), clear=True):
                    env = qa.base_env("public-h3")
                env.update(TAOMNI_QA_BROWSER_CHROME=str(browser), TAOMNI_QA_BROWSER_COMPAT_STAGE=str(stage),
                           TAOMNI_CEF_COMPAT_PIN="signed-current")
                args = ((h3.CASE,), stage, record(target), root, proof)
                h3.verify_launch(env, *args)
                for key in ("TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_COMPAT", "TAOMNI_QA_BROWSER_LAB",
                            "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_OS_INPUT", "TAOMNI_CEF_COMPAT_PIN",
                            "TAOMNI_QA_BROWSER_CHROME", "TAOMNI_CEF_WEB_COMPARISON"):
                    with self.subTest(key=key), self.assertRaises(ValueError):
                        h3.verify_launch({**env, key: "invalid"}, *args)
                browser.write_bytes(b"different")
                with self.assertRaises(ValueError):
                    h3.verify_launch(env, *args)
                (root / "reference.json").write_text(json.dumps(dict(json.loads(proof),
                    executable=h3.chrome.fingerprint(browser))))
                with self.assertRaises(ValueError):
                    h3.verify_launch(env, *args)
