"""Guard the single explicitly dispatched Windows or macOS public HTTP/3 case."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re

import chrome
from runtime import ROOT, require

GROUP = "public-h3"
CASE = "TC-BV2-PUBLIC-004"
TARGETS = {
    "windows-x86_64": ("Windows", "X64", "win64"),
    "darwin-x86_64": ("macOS", "X64", "mac-x64"),
    "darwin-aarch64": ("macOS", "ARM64", "mac-arm64"),
}
# Retain the SDK, MSVC and macOS toolchain setup, not Actions credentials,
# CI output files, inherited package paths or network/trust overrides.
METADATA = {"GITHUB_ACTIONS", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "GITHUB_SHA",
            "GITHUB_EVENT_NAME", "GITHUB_REPOSITORY", "GITHUB_WORKSPACE",
            "RUNNER_ENVIRONMENT", "RUNNER_OS", "RUNNER_ARCH", "RUNNER_TEMP", "QA_GROUP"}
OVERRIDES = {"SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "REQUESTS_CA_BUNDLE",
             "NODE_EXTRA_CA_CERTS", "SSH_AUTH_SOCK", "CHROME_CONFIG_HOME", "CHROME_USER_DATA_DIR",
             "CHROMIUM_FLAGS", "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "WEBVIEW2_USER_DATA_FOLDER",
             "PYTHONPATH", "SSLKEYLOGFILE", "NSS_DEFAULT_DB_TYPE"}


def build_environment(env, target, head, cache, output, build):
    require(target in TARGETS, "Use the separate Linux public HTTP/3 dispatcher")
    system, arch, _ = TARGETS[target]
    require(env.get("GITHUB_ACTIONS") == "true" and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("GITHUB_EVENT_NAME") == "workflow_dispatch" and env.get("QA_GROUP") == GROUP
            and (env.get("RUNNER_OS"), env.get("RUNNER_ARCH")) == (system, arch)
            and env.get("GITHUB_SHA") == head and re.fullmatch("[a-f0-9]{40}", head)
            and all(re.fullmatch("[1-9][0-9]*", env.get(k, "")) for k in ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT")),
            "Expected one explicitly selected public HTTP/3 runner at its checked-out commit")
    require(not any(v for k, v in env.items() if k.upper().startswith(("TAOMNI_", "QA_BROWSER_RELEASE_"))
                    or k == "QA_NATIVE_ARTIFACT"), "Do not inherit a comparison, lab, package or authorization")
    runner = Path(env["RUNNER_TEMP"]).resolve(strict=True)
    require(cache == runner / "tao-verified-sdk" and build == ROOT / "src-tauri/target/browser-host"
            and output == (runner / "bv3" if system == "Windows" else ROOT / "qa-ui-auto-report/comparison")
            and not any(runner.glob("tao-tls-*")) and not any(runner.glob("tao-origin-*")),
            "Expected clean public comparison roots without a previous lab")
    return {k: v for k, v in env.items() if k.upper() in METADATA or not (
        k.upper() in OVERRIDES or k.upper().startswith(("ACTIONS_", "GITHUB_", "GH_", "GIT_", "QA_",
                                                       "TAOMNI_", "RUNNER_"))
        or k.upper().endswith(("_PROXY", "_TOKEN", "_PASSWORD", "_SECRET", "_PRIVATE_KEY")))}


def reference(target, browser, root):
    kind = TARGETS[target][2]
    leaf = ("chrome.exe" if kind == "win64" else
            "Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
    receipt = root / "reference.json"
    require(browser == root / ("chrome-" + kind) / leaf and os.access(browser, os.X_OK)
            and receipt.resolve(strict=True) == receipt and receipt.is_file()
            and receipt.stat().st_nlink == 1 and receipt.stat().st_size <= 1024,
            "Expected the private Chrome reference for this runner")
    raw = receipt.read_bytes()
    require(json.loads(raw) == dict(platform=kind, version=chrome.VERSION,
                                    archive=chrome.ARCHIVES[kind][1], executable=chrome.fingerprint(browser)),
            "Unexpected public HTTP/3 comparison browser")
    return raw


def verify_launch(env, ids, stage, record, reference_root, proof):
    expected = {"TAOMNI_QA_BROWSER_PUBLIC": "1", "TAOMNI_QA_BROWSER_COMPAT": "1",
                "TAOMNI_CEF_COMPAT_PIN": record["current"]["pin"],
                "TAOMNI_QA_BROWSER_COMPAT_STAGE": str(stage),
                "TAOMNI_QA_BROWSER_CHROME": env["TAOMNI_QA_BROWSER_CHROME"]}
    require(tuple(ids) == (CASE,) and env.get("QA_GROUP") == GROUP
            and record.get("stockDesktop") is True and record["source"] == env["GITHUB_SHA"]
            and {k: v for k, v in env.items() if k.startswith("TAOMNI_")} == expected
            and not env.get("QA_NATIVE_ARTIFACT")
            and reference(record["platform"], Path(expected["TAOMNI_QA_BROWSER_CHROME"]), reference_root) == proof,
            "Unexpected authority, case, build or replacement Chrome in the public HTTP/3 desktop")
