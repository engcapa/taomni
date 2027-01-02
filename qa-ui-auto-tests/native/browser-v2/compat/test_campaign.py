"""Verify dispatch boundaries without launching a desktop, changing trust or sending packets."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
import hashlib
import json
import os
from pathlib import Path, PureWindowsPath
import sys
import tempfile
import unittest
from unittest.mock import patch

import yaml

sys.path.insert(0, str(Path(__file__).resolve().parent))
import campaign as qa
import local_session
import restricted


class CampaignTest(unittest.TestCase):
    def test_windows_secondary_profile_fits_and_uploads_only_the_comparison(self):
        workflow = yaml.safe_load((qa.ROOT / ".github/workflows/qa-tao-browser-compat.yml").read_bytes())
        steps = workflow["jobs"]["native"]["steps"]
        launch, = (s for s in steps if s.get("if") == "runner.os == 'Windows'"
                   and "campaign.py" in s.get("run", ""))
        self.assertIn("--output (Join-Path $env:RUNNER_TEMP 'bv3')", launch["run"])
        uploads = [s for s in steps if s.get("uses") == "actions/upload-artifact@v4"
                   and s["with"]["name"].startswith("tao-browser-")]
        self.assertEqual(len(uploads), 2)
        windows, = (s["with"] for s in uploads if s["if"] == "always() && runner.os == 'Windows'")
        mac, = (s["with"] for s in uploads if s["if"] == "always() && runner.os == 'macOS'")
        self.assertEqual(windows["name"], mac["name"])
        self.assertIs(windows["include-hidden-files"], True)
        private = ("native-appdata", "native-appconfig", "native-appcache", "_workdirs")
        for upload, base in ((windows, "${{ runner.temp }}/bv3"), (mac, "qa-ui-auto-report/comparison")):
            self.assertEqual(upload["path"].splitlines(), [base + "/", *(f"!{base}/**/{d}/**" for d in private)])

        # The second identity owns a separate Chromium root as well as its
        # per-identity request context. Include the terminating NUL.
        run = "reports/windows-native/run-20270102-113528-959311500/native-appdata"
        identity = "00000000-0000-4000-8000-000000000001"
        cache = PureWindowsPath(run, "com.taomni.app.qa/plugins/tao-browser/data/engines",
                                identity, "cef", identity, "Site Characteristics Database/000003.log")
        old = PureWindowsPath("D:/a/taomni/taomni/qa-ui-auto-report/comparison")
        self.assertGreater(len(str(old / cache)) + 1, 260)
        self.assertLessEqual(len(str(PureWindowsPath("D:/a/_temp/bv3") / cache)) + 1, 260)

    def test_windows_temp_report_goes_directly_to_the_runner_and_its_verifier(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp).resolve() / "bv3"
            reports = output / "reports"
            reports.mkdir(parents=True)
            selection = output / "selection.json"
            entry = {"id": "windows-native"}
            env = {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}
            for passed in (True, False):
                summary = dict(report_ok=True, passed=passed, gaps=[], unreviewed=[])
                (reports / "ci-summary.json").write_text(json.dumps(summary), encoding="utf-8")
                with (patch.object(qa.platform, "system", return_value="Windows"),
                      patch.object(qa, "plan", return_value=(selection, entry)),
                      patch.object(qa, "run", return_value=0) as run):
                    if passed:
                        qa.hosted("media", qa.GROUPS["media"], output, env)
                    else:
                        with self.assertRaisesRegex(ValueError, "required native checks failed"):
                            qa.hosted("media", qa.GROUPS["media"], output, env)
                execute, verify = (c.args[0] for c in run.call_args_list)
                self.assertEqual(execute[1:], [qa.SCRIPTS / "ci_execute.py", "--selection", selection,
                                               "--entry", "windows-native", "--report", reports / "windows-native"])
                self.assertEqual(verify[1:], ["-m", "qa_ui_auto.ci", "report", "--selection", selection,
                                              "--reports", reports])

    def test_source_reader_requires_ordinary_cache_and_one_matching_package(self):
        for system, group in (("Linux", "stock"), ("Darwin", "controlled"), ("Windows", "controlled")):
            with self.subTest(system=system):
                self.assertEqual(qa.source_group(system), group)
        group = qa.source_group(qa.platform.system())
        other = "controlled" if group == "stock" else "stock"
        self.assertEqual(qa.selection(group, qa.native(10)), qa.native(10))
        with self.assertRaises(ValueError):
            qa.selection(other, qa.native(10))
        self.assertEqual(qa.options(group)["stock"], group == "stock")

    def test_groups_cover_all_native_cases_and_never_share_diagnostic_or_public(self):
        names = {name for group, ids in qa.GROUPS.items() if group != "dock" for name in ids}
        expected = {*qa.native(*range(1, 28), 30, 33, 34, 35), *qa.PUBLIC, "TC-BV2-PUBLIC-004", qa.DRAFT}
        expected.update(f"TC-BV2-WIN-{n:03}" for n in range(4, 8))
        self.assertEqual(names, expected)
        self.assertEqual(sum(len(ids) for k, ids in qa.GROUPS.items() if k != "dock"), len(names))
        for group, ids in qa.GROUPS.items():
            for cid in ids:
                path, = (qa.ROOT / "qa-ui-auto-tests/cases").glob(cid + "-*.testcase.yaml")
                case = yaml.safe_load(path.read_bytes())
                self.assertIn("native", case["modes"])
                self.assertEqual(group == "diagnostic", "browser_compat_diagnostic" in case["fixtures"])
                self.assertEqual(group in ("public", "public-h3"), bool({"browser_public", "browser_public_h3", "browser_compat_interruption"}
                                                          & set(case["fixtures"])))
            with self.assertRaises(ValueError):
                qa.selection(group, [ids[0], ids[0]])
        with self.assertRaises(ValueError):
            qa.selection("controlled", [qa.PUBLIC[0]])

    def test_authorization_cannot_leak_between_processes(self):
        with patch.object(qa, "current", return_value="windows-x86_64"):
            for group in qa.GROUPS:
                options = {"diagnostic": group == "diagnostic", "public": group in ("public", "public-h3")}
                qa.check_scope(group, **options, env={})
                for flag in ("diagnostic", "public"):
                    with self.assertRaises(ValueError):
                        qa.check_scope(group, env={}, **{**options, flag: not options[flag]})
                for forbidden in (*qa.PINS.values(), "TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_DIAGNOSTIC",
                                  "TAOMNI_CEF_DATAGRAM_AUTHORITIES", "TAOMNI_CEF_COMPARISON_CONTROLS",
                                  "TAOMNI_CEF_WORKBENCH_PIN"):
                    with self.assertRaises(ValueError):
                        qa.check_scope(group, env={forbidden: "prior"}, **options)

    def test_signed_install_keeps_the_real_unoptimized_installer_and_all_negative_checks(self):
        import build
        for fixture in ("install_signed_engine", "verify_upgrade_and_retained_uninstall"):
            command = build.fixture_command(fixture)
            self.assertEqual(command[:4], ["cargo", "test", "--lib", "--locked"])
            self.assertEqual(command[4:8], ["--config", "profile.test.package.minisign-verify.opt-level=3",
                                           "--config", 'profile.test.package."sha2@0.11.0".opt-level=3'])
            self.assertEqual(command[8:], [build.FIXTURE + fixture, "--", "--exact", "--ignored",
                                           "--nocapture", "--test-threads", "1"])
        with self.assertRaises(ValueError):
            build.fixture_command("other")

    def test_restriction_is_compiled_only_for_the_controlled_build(self):
        key = "TAOMNI_CEF_COMPARISON_CONTROLS"
        for name in qa.GROUPS.keys() - {"restricted"}:
            observed = []
            with patch.dict(os.environ, {}, clear=True), patch.object(
                    qa, "build", side_effect=lambda *_a, **_k: observed.append(os.environ.get(key))):
                qa.assemble(name, None, None, None, None)
                self.assertEqual(observed, ["restricted-pair-v1" if name == "controlled" else None])
                self.assertNotIn(key, os.environ)

    def test_relay_only_accepts_dedicated_stock_stage(self):
        record = {"mediaSource": False, "failureProbes": False, "dock": False, "current": {"pin": "primary"}}
        with patch.object(qa, "read_receipt", return_value=record):
            with self.assertRaises(ValueError):
                qa.pinned_env({}, "relay", "stage")
            record["relayDesktop"] = True
            self.assertEqual(qa.pinned_env({}, "relay", "stage"), record)
            for name in ("namespaceSdk", "mediaSource", "ports", "failureProbes", "dock"):
                with patch.dict(record, {name: True}), self.assertRaises(ValueError):
                    qa.pinned_env({}, "relay", "stage")

    def test_stock_route_never_reuses_a_probe_or_relay_package(self):
        record = {"mediaSource": False, "failureProbes": False, "dock": False, "current": {"pin": "test"}}
        with patch.object(qa, "read_receipt", return_value=record):
            with self.assertRaises(ValueError):
                qa.pinned_env({}, "stock", "stage")
            record["stockDesktop"] = True
            self.assertEqual(qa.pinned_env({}, "stock", "stage"), record)
            for key in ("namespaceSdk", "mediaSource", "ports", "failureProbes", "dock", "relayDesktop"):
                with patch.dict(record, {key: True}), self.assertRaises(ValueError):
                    qa.pinned_env({}, "stock", "stage")
        with patch.object(qa.os, "name", "nt"):
            self.assertFalse(qa.enroll_windows("stock"))

    def test_media_uses_desktop_ice_only_on_windows_without_becoming_a_stock_or_restricted_pack(self):
        record = {"mediaSource": True, "failureProbes": False, "dock": False, "current": {"pin": "media"}}
        with patch.object(qa, "read_receipt", return_value=record):
            with patch.object(qa.os, "name", "nt"):
                self.assertIsNone(qa.enroll_windows("media"))
                self.assertEqual(qa.enroll_windows("controlled"), qa.PEERS)
                with self.assertRaises(ValueError):
                    qa.pinned_env({}, "media", "stage")
                record["mediaDesktopNetwork"] = True
                self.assertEqual(qa.pinned_env({}, "media", "stage"), record)
                for group in qa.GROUPS.keys() - {"media"}:
                    with self.assertRaises(ValueError):
                        qa.pinned_env({}, group, "stage")
                for key in ("stockDesktop", "ports", "legacy", "namespaceSdk", "upgrade",
                            "relayDesktop", "failureProbes", "dock"):
                    with patch.dict(record, {key: True}), self.assertRaises(ValueError):
                        qa.pinned_env({}, "media", "stage")
                with patch.dict(record, {"mediaSource": False}), self.assertRaises(ValueError):
                    qa.pinned_env({}, "media", "stage")
            with patch.object(qa.os, "name", "posix"):
                with self.assertRaises(ValueError):
                    qa.pinned_env({}, "media", "stage")
                del record["mediaDesktopNetwork"]
                self.assertEqual(qa.pinned_env({}, "media", "stage"), record)

    def test_type_checked_stage_prevents_synthetic_media_or_faults_in_a_release(self):
        with patch.object(qa, "read_receipt") as read:
            record = {"mediaSource": False, "failureProbes": False, "dock": False,
                      "current": {"pin": "first"}, "upgrade": {"pin": "next"}}
            read.return_value = record
            env = {}
            qa.pinned_env(env, "public", "stage")
            self.assertEqual(env[qa.PINS["current"]], "first")
            self.assertEqual(env[qa.PINS["upgrade"]], "next")
            for key in ("mediaSource", "failureProbes", "dock", "ports", "legacy", "relayDesktop", "stockDesktop"):
                read.return_value = {**record, key: True}
                with self.assertRaises(ValueError):
                    qa.pinned_env({}, "public", "stage")
        self.assertFalse(qa.enroll_windows("public"))
        self.assertFalse(qa.enroll_windows("restricted"))

    def test_private_linux_runner_never_inherits_personal_sessions_or_github_credentials(self):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw).resolve()
            session = local_session.isolated({
                "PATH": "/bin", "HOME": "personal", "DISPLAY": ":0", "WAYLAND_DISPLAY": "user",
                "DBUS_SESSION_BUS_ADDRESS": "unix:path=host", "HTTP_PROXY": "private",
                "GITHUB_TOKEN": "personal", "XAUTHORITY": "private", "SSH_AUTH_SOCK": "private",
                "IBUS_ADDRESS": "unix:path=user", "TAOMNI_QA_BROWSER_IME": "ibus",
                "TAOMNI_QA_BROWSER_DIAGNOSTIC": "1", "TAOMNI_QA_BROWSER_COMPAT_STAGE": "fixture",
            }, root)
            self.assertEqual(session["HOME"], str(root))
            self.assertEqual(session["TAOMNI_QA_BROWSER_DIAGNOSTIC"], "1")
            for forbidden in ("DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "HTTP_PROXY",
                              "GITHUB_TOKEN", "XAUTHORITY", "SSH_AUTH_SOCK", "IBUS_ADDRESS",
                              "TAOMNI_QA_BROWSER_IME"):
                self.assertNotIn(forbidden, session)

    def test_ibus_must_use_the_owned_display_and_a_controlled_comparison(self):
        with patch.object(local_session.platform, "system", return_value="Linux"), \
                patch.object(local_session.os, "getuid", return_value=1000, create=True), \
                patch.dict(os.environ, {}, clear=True), patch.object(local_session.subprocess, "run") as run:
            for group in ("public", "diagnostic", "migration", "rollback"):
                with self.assertRaisesRegex(RuntimeError, "IME"):
                    local_session.execute(group, qa.GROUPS[group], Path("output"), {}, ime="ibus")
            run.assert_not_called()
            local_session.execute("controlled", qa.native(8), Path("output"),
                                  {"IBUS_ADDRESS": "user"}, ime="ibus")
            args = run.call_args.args[0]
            self.assertLess(args.index("xvfb-run"), args.index("dbus-run-session"))
            session = run.call_args.kwargs["env"]
            self.assertNotIn("IBUS_ADDRESS", session)
            self.assertNotIn("FCITX_ENABLE_SYNC_MODE", session)
            self.assertEqual((session["GTK_IM_MODULE"], session["QT_IM_MODULE"], session["XMODIFIERS"]),
                             ("ibus", "ibus", "@im=ibus"))

    def test_fcitx_keeps_one_delivered_return_without_disabling_the_input_method(self):
        with patch.object(local_session.platform, "system", return_value="Linux"), \
                patch.object(local_session.os, "getuid", return_value=1000, create=True), \
                patch.dict(os.environ, {}, clear=True), patch.object(local_session.subprocess, "run") as run:
            for group, ids in [("core", ["TC-BV2-007"]), ("controlled", qa.native(8))]:
                local_session.execute(group, ids, Path("output"), {"FCITX_ENABLE_SYNC_MODE": "0"})
                session = run.call_args.kwargs["env"]
                self.assertEqual(session["GTK_IM_MODULE"], "fcitx")
                self.assertEqual(session["FCITX_ENABLE_SYNC_MODE"], "1")
                self.assertEqual(session["TAOMNI_QA_BROWSER_IME"], "fcitx5")

    @unittest.skipUnless(sys.platform == "linux", "Linux Secret Service")
    def test_local_keyring_requires_its_own_bus_and_private_runtime(self):
        with tempfile.TemporaryDirectory() as raw:
            home = Path(raw).resolve()
            with patch.dict(os.environ, local_session.isolated({}, home), clear=True), \
                    patch.object(local_session, "query", return_value="(true,)"), \
                    patch.object(local_session, "owned") as owned:
                with self.assertRaisesRegex(RuntimeError, "credential provider"):
                    local_session.temporary_secrets(None, home)
                owned.assert_not_called()
                os.environ["XDG_RUNTIME_DIR"] = str(home)
                with self.assertRaisesRegex(RuntimeError, "private QA"):
                    local_session.temporary_secrets(None, home)
                owned.assert_not_called()

    @unittest.skipUnless(sys.platform == "linux", "Linux procfs")
    def test_self_exec_is_only_the_exact_procfs_image_and_an_argv_boundary(self):
        import psutil
        from qa_ui_auto.fixtures.browser_compat import posix_metrics
        from qa_ui_auto.steps import StepError
        process = psutil.Process()
        image = process.exe()
        argv = b"/proc/self/exe\0--type=gpu-process\0"
        with patch.object(Path, "read_bytes", return_value=argv):
            self.assertEqual(posix_metrics.arguments(process), [image, "--type=gpu-process"])
            with patch.object(Path, "samefile", return_value=False):
                with self.assertRaises(StepError):
                    posix_metrics.arguments(process)
        for other in (b"/proc/self/exe --type=renderer", b"/proc/2/exe\0--type=renderer",
                      b"/proc/self/exe1\0--type=gpu-process", b"/proc/self/exe"):
            with patch.object(Path, "read_bytes", return_value=other):
                with self.assertRaises(StepError):
                    posix_metrics.arguments(process)

    def test_related_regressions_remain_separate_from_comparison_packages(self):
        import local_regression as local
        for cid in local.REGISTERED:
            case, = (row for path in (qa.ROOT / "qa-ui-auto-tests/cases").glob(cid + "*.testcase.yaml")
                     if (row := yaml.safe_load(path.read_bytes()))["id"] == cid)
            self.assertIn("native", case["modes"])
            self.assertFalse(set(case["fixtures"]).intersection({"browser_public", "browser_compat_diagnostic"}))
            self.assertFalse(any(cid in ids for ids in qa.GROUPS.values()))
        given = {"TAOMNI_QA_BROWSER_V0613": "first", "TAOMNI_QA_BROWSER_PRE_V2": "other"}
        self.assertEqual(local.environment(local.CORE, given), {})
        self.assertEqual(local.environment(["TC-BV2-UPGRADE-001"], given),
                         {"TAOMNI_QA_BROWSER_V0613": "first"})
        for cid in [qa.PUBLIC[0], qa.DRAFT, *local.PROTOTYPES, *local.HISTORICAL]:
            with self.assertRaises(RuntimeError):
                local.environment([cid], {})

    def test_manual_dispatch_is_opt_in_and_uses_the_standard_runner(self):
        root = qa.ROOT / ".github/workflows"
        workflow = yaml.safe_load((root / "qa-native.yml").read_bytes())
        options = workflow.get(True, workflow.get("on"))["workflow_dispatch"]["inputs"]
        choose = options["browser_compat_group"]
        self.assertEqual(choose["default"], "none")
        linux = {"trusted-h3", "linux-contracts", "linux-stock", "linux-controlled", "linux-synthetic", "linux-public-h3"}
        self.assertTrue(linux.isdisjoint(qa.GROUPS))
        self.assertEqual(set(choose["options"]), set(qa.GROUPS) | linux | {"none", "windows-contracts"})
        self.assertEqual(set(options["browser_compat_target"]["options"]),
                         {"all", "ubuntu-22.04", "windows-2025", "macos-15", "macos-15-intel"})
        self.assertIn("workflow_dispatch", workflow["jobs"]["browser-compatibility"]["if"])
        self.assertIn("browser_compat_group == 'none'", workflow["jobs"]["native"]["if"])
        sub = yaml.safe_load((root / "qa-tao-browser-compat.yml").read_bytes())
        self.assertEqual(list(sub.get(True, sub.get("on"))), ["workflow_call"])
        self.assertEqual(sub["permissions"], {"contents": "read"})
        stock = sub["jobs"]["linux-stock"]
        self.assertEqual(stock["if"], "inputs.group == 'linux-stock' || inputs.group == 'linux-controlled' || inputs.group == 'linux-synthetic' || inputs.group == 'linux-public-h3'")
        self.assertEqual(stock["needs"], "select")
        self.assertEqual(stock["runs-on"], "ubuntu-22.04")
        self.assertEqual(stock["env"]["QA_GROUP"], "${{ inputs.group }}")
        commands = "\n".join(step.get("run", "") for step in stock["steps"])
        self.assertEqual(commands.count("/linux_stock.py"), 1)
        for job in (stock, sub["jobs"]["native"]):
            preflight = "\n".join(s.get("run", "") for s in job["steps"] if "if" not in s)
            self.assertEqual(preflight.count("discover -s .agents/skills/qa-ui-auto/scripts -p 'test_browser_compat_*.py'"), 1)
            self.assertEqual(preflight.count("unittest test_browser_public test_browser_fixture_scope"), 1)
        for forbidden in ("--authorize-", "campaign.py", "runner_trust", "--namespace-kit"):
            self.assertNotIn(forbidden, commands)
        checks = sub["jobs"]["linux-checks"]
        self.assertEqual(checks["needs"], "select")
        self.assertEqual(checks["runs-on"], "ubuntu-22.04")
        self.assertEqual(checks["if"], "inputs.group == 'trusted-h3' || inputs.group == 'linux-contracts'")
        self.assertEqual(sub["jobs"]["native"]["if"],
                         "inputs.group != 'windows-contracts' && inputs.group != 'trusted-h3' && inputs.group != 'linux-contracts' && inputs.group != 'linux-stock' "
                         "&& inputs.group != 'linux-controlled' && inputs.group != 'linux-synthetic' && inputs.group != 'linux-public-h3'")
        self.assertEqual(sub["jobs"]["native"]["strategy"]["max-parallel"], 1)
        contracts = "\n".join(s.get("run", "") for s in checks["steps"] if s.get("if") == "inputs.group == 'linux-contracts'")
        self.assertIn("bash .github/actions/tao-browser-runtime/install-slirp.sh", contracts)
        self.assertIn("cargo test --locked -p taomni-plugin-tao-browser --features linux-stock-comparison --lib", contracts)
        self.assertIn('test -r "/proc/$$/task/$$/children"', contracts)
        self.assertIn("tracing_requires_both_the_comparison_verifier_and_its_qa_profile ... ok", contracts)
        self.assertIn("events_have_only_a_fixed_phase_and_monotonic_elapsed_milliseconds ... ok", contracts)
        self.assertIn("only_the_pinned_dead_leaf_can_retire_before_its_parent_reaps_it ... ok", contracts)
        self.assertIn("even_a_pinned_leaf_cannot_retire_after_a_failure_or_signal ... ok", contracts)
        for step in checks["steps"]:
            run = step.get("run", "")
            self.assertNotIn("campaign.py", run)
            self.assertNotIn("--authorize-diagnostic", run)
            if "--authorize-public" in run:
                self.assertEqual(step["if"], "inputs.group == 'trusted-h3'")
                self.assertIn("trusted_h3.py --authorize-public", run)
        self.assertEqual(sum("--authorize-public" in s.get("run", "") for s in checks["steps"]), 1)
        steps = sub["jobs"]["native"]["steps"]
        launches = {step["if"]: step for step in steps if "campaign.py" in step.get("run", "")}
        self.assertEqual(set(launches), {"runner.os == 'macOS'", "runner.os == 'Windows'"})
        win = launches["runner.os == 'Windows'"]
        self.assertEqual(win["shell"], "pwsh")
        self.assertIn("'public' { $authorization += '--authorize-public' }", win["run"])
        self.assertIn("'public-h3' { $authorization += '--authorize-public' }", win["run"])
        self.assertIn("'diagnostic' { $authorization += '--authorize-diagnostic' }", win["run"])
        driver = next(s for s in steps if "cargo install tauri-driver" in s.get("run", ""))
        self.assertEqual(driver["shell"], "pwsh")
        self.assertIn("VCToolsInstallDir", driver["run"])
        mac = launches["runner.os == 'macOS'"]
        stage = next(s for s in steps if "bundle-krb5-macos.sh stage" in s.get("run", ""))
        self.assertEqual(stage["if"], "runner.os == 'macOS'")
        self.assertLess(steps.index(stage), steps.index(mac))
        for item in launches.values():
            self.assertEqual(item["run"].count("--authorize-public"), 2)
            self.assertEqual(item["run"].count("--authorize-diagnostic"), 1)
        launch = mac["run"]
        self.assertIn("public) args+=(--authorize-public)", launch)
        self.assertIn("public-h3) args+=(--authorize-public)", launch)
        self.assertIn("diagnostic) args+=(--authorize-diagnostic)", launch)
        self.assertNotIn("TAOMNI_QA_BROWSER_DIAGNOSTIC", sub["jobs"]["native"]["env"])

    def test_https_controller_consumes_only_a_fresh_exact_loopback_leaf(self):
        from cryptography import x509
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import ec
        from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID
        import ipaddress
        key = ec.generate_private_key(ec.SECP256R1())
        def generate(name="localhost", net="127.0.0.1", minutes=10, ca=False):
            now = datetime.now(timezone.utc)
            subject = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, name)])
            return (x509.CertificateBuilder().subject_name(subject).issuer_name(subject)
                    .public_key(key.public_key()).serial_number(x509.random_serial_number())
                    .not_valid_before(now - timedelta(minutes=1)).not_valid_after(now + timedelta(minutes=minutes))
                    .add_extension(x509.BasicConstraints(ca=ca, path_length=None), critical=True)
                    .add_extension(x509.KeyUsage(True, False, False, False, False, False, False, False, False), True)
                    .add_extension(x509.ExtendedKeyUsage([ExtendedKeyUsageOID.SERVER_AUTH]), True)
                    .add_extension(x509.SubjectAlternativeName([
                        x509.DNSName("localhost"), x509.IPAddress(ipaddress.ip_address(net))]), False)
                    .sign(key, hashes.SHA256()).public_bytes(serialization.Encoding.DER))
        raw = generate()
        self.assertEqual(restricted.leaf(raw)[1], hashlib.sha256(raw).hexdigest().upper())
        for invalid in (raw + b"junk", generate(name="another"), generate(net="127.0.0.2"),
                        generate(minutes=20), generate(ca=True)):
            with self.assertRaises(ValueError):
                restricted.leaf(invalid)
        with self.assertRaises(ValueError):
            restricted.isolated({"GITHUB_ACTIONS": "true"})


if __name__ == "__main__":
    unittest.main()
