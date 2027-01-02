"""Windows comparison receipts and foreground diagnostic-owner regressions."""
from __future__ import annotations

import ctypes
import json
import os
from contextlib import ExitStack, nullcontext
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, call, patch
import uuid

from qa_ui_auto.fixtures import browser_compat
from qa_ui_auto.fixtures.browser_compat import chrome_reference as chrome
from qa_ui_auto.fixtures.browser_compat import native_consent as native
from qa_ui_auto.fixtures.browser_compat import windows_admission as admission
from qa_ui_auto.fixtures.browser_compat import windows_consent as consent
from qa_ui_auto.fixtures.browser_compat import windows_trace as trace
from qa_ui_auto.fixtures.browser_compat import windows_aliases as aliases
from qa_ui_auto.fixtures.browser_compat import route_environment
from qa_ui_auto.steps import StepError


INSTANCE = r"ROOT\NET\0021"


class AliasTests(unittest.TestCase):
    def test_pac_fetches_are_separate_from_the_single_positive_control(self):
        case = Mock(pac_requests=3)
        case.lab.proxies.connects = ["system", "http", "socks"]
        route_environment.windows_pac_evidence(case)
        case.record.assert_called_once_with("windows-pac", {"fetches": 3, "proxyConnections": 1})

    def test_adapter_is_exclusive_to_hosted_windows_controlled_runs(self):
        for system, hosted, public in (("nt", False, ""), ("nt", True, "1"), ("posix", True, "")):
            with self.subTest(system=system, hosted=hosted, public=public), \
                    patch.object(aliases, "os", SimpleNamespace(name=system, getenv=lambda _: public)), \
                    patch.object(aliases, "hosted", return_value=hosted), \
                    patch.object(aliases, "_new_adapter") as create, self.assertRaises(StepError):
                try:
                    aliases.install(Mock())
                finally:
                    create.assert_not_called()

    def test_invalid_device_identifiers_do_not_reach_the_shell(self):
        with patch.object(aliases, "powershell") as run:
            for invalid in (r"PCI\NET\0001", INSTANCE + "'", INSTANCE + "\n", "1", "ROOT", ""):
                for op in (aliases._attach, aliases._removed):
                    with self.subTest(invalid=invalid), self.assertRaises(StepError):
                        op(invalid)
            run.assert_not_called()

    def test_assignment_is_unique_route_free_and_checked_before_each_write(self):
        with patch.object(aliases, "powershell", return_value="ready") as run:
            aliases._attach(INSTANCE)
            script = run.call_args.args[0]
            self.assertIn(INSTANCE, script)
            self.assertIn("PnPDeviceID -eq $instance", script)
            self.assertIn("InterfaceGuid -ne $owner.InterfaceGuid", script)
            self.assertIn("New-NetIPAddress -InterfaceIndex (OwnedIndex)", script)
            self.assertIn("IsSigned", script)
            self.assertIn("InfName -ne 'netloop.inf'", script)
            self.assertIn("0.0.0.0/0", script)
            self.assertIn("::/0", script)
            self.assertIn("AddressState -eq 'Preferred'", script)
            self.assertIn("'" + aliases.IP + "'=32", script)
            self.assertIn("'" + aliases.V6 + "'=128", script)
            for forbidden in ("-InterfaceIndex 1", "New-NetRoute", "Set-NetAdapter", "Set-NetFirewall",
                              "CheckNetIsolation", "Set-NetIPInterface", "-DefaultGateway"):
                self.assertNotIn(forbidden, script)
            for reply in ("", "failure-12", "ready\nready", "raw driver detail"):
                run.return_value = reply
                with self.assertRaises(StepError) as failure:
                    aliases._attach(INSTANCE)
                self.assertNotIn("raw driver detail", str(failure.exception))
                with self.assertRaises(StepError):
                    aliases._removed(INSTANCE)

    def _scenario(self, failure=None):
        handles = {}
        events = []
        with TemporaryDirectory() as folder, ExitStack() as scope:
            root = Path(folder).resolve()
            (root / "INF").mkdir()
            (root / "INF/netloop.inf").touch()

            def locate(buffer, _):
                buffer.value = str(root)
                return len(str(root))

            def function(_, name, *args):
                return {"IsUserAnAdmin": lambda: failure != "admin", "GetSystemWindowsDirectoryW": locate,
                        "SetupDiCreateDeviceInfoList": lambda *_: 71, "SetupSetNonInteractiveMode": lambda _: 0}[name]

            def require(_, api, types, *args):
                events.append(api)
                if api == "SetupDiGetINFClassW":
                    args[2].value = "Net"
                    if failure != "class":
                        ctypes.memmove(args[1], aliases.NET_CLASS.bytes_le, 16)
                elif api == "SetupDiSetDeviceRegistryPropertyW":
                    self.assertEqual(args[3][:], "*MSLOOP\0\0")
                elif api == "SetupDiCallClassInstaller":
                    self.assertEqual(args[0], 0x19)
                    handles["id"] = args[1], args[2]
                elif api == "SetupDiGetDeviceInstanceIdW":
                    args[2].value = INSTANCE
                elif api == "SetupDiSetDeviceInstallParamsW":
                    params = args[2]._obj
                    self.assertEqual(params.path, str(root / "INF/netloop.inf"))
                    self.assertEqual(params.flags, 0x810000)
                elif api == "SetupDiEnumDriverInfoW":
                    driver = args[4]._obj
                    driver.kind = aliases.SPDIT_COMPATDRIVER
                    driver.provider = "Other" if failure == "driver" else "Microsoft"
                elif api in {"DiInstallDevice", "DiUninstallDevice"}:
                    self.assertEqual(args[1:3], handles["id"])
                    self.assertEqual(args[-2], 0)
                    if api == "DiInstallDevice" and failure == "restart":
                        args[-1]._obj.value = 1

            scope.enter_context(patch.object(aliases, "os", SimpleNamespace(
                name="nt", environ={"SystemRoot": str(root)}, getenv=lambda _: "")))
            scope.enter_context(patch.object(aliases, "hosted", return_value=True))
            scope.enter_context(patch.object(aliases.ct, "WinDLL", create=True))
            scope.enter_context(patch.object(aliases, "_function", function))
            scope.enter_context(patch.object(aliases, "_require", require))

            def shell(script):
                if "'removed'" in script:
                    events.append("verified-removal")
                    return "removed" if failure != "removal" else ""
                events.append("attach")
                return "failure-15" if failure == "address" else "ready"

            scope.enter_context(patch.object(aliases, "powershell", side_effect=shell))
            with self.assertRaises(StepError) if failure else nullcontext():
                with ExitStack() as owned:
                    aliases.install(owned)
                    self.assertNotIn("DiUninstallDevice", events)
        return events

    def test_only_the_created_device_is_removed_even_after_partial_failure(self):
        for reason in (None, "admin", "class", "driver", "restart", "address", "removal"):
            with self.subTest(reason=reason):
                events = self._scenario(reason)
                if reason in ("admin", "class"):
                    self.assertNotIn("SetupDiCallClassInstaller", events)
                    self.assertNotIn("DiUninstallDevice", events)
                    continue
                self.assertEqual(events[-3:], ["DiUninstallDevice", "verified-removal",
                                               "SetupDiDestroyDeviceInfoList"])
                self.assertEqual(events.count("DiUninstallDevice"), 1)
                self.assertEqual("DiInstallDevice" in events, reason != "driver")
                self.assertEqual("attach" in events, reason not in ("driver", "restart"))


def ok():
    return dict(schema=1, stage="sockets", diagnostic=False, admitted=True, elapsedMs=6035,
                childMask=7, line=0, win32=None, wfp=0, timeout=False)


class AdmissionTests(unittest.TestCase):
    def test_socket_rejections_bind_role_and_family_but_cannot_report_success(self):
        for stage in ("socket-browser-v4", "socket-browser-v6", "socket-service-v4", "socket-service-v6"):
            watch = dict(schema=1, stage=stage, kind="refused", line=170)
            self.assertEqual(admission.project_watch(json.dumps(watch)), watch)
            blocked = dict(ok(), stage=stage, admitted=False)
            self.assertEqual(admission.project(json.dumps(blocked)), blocked)
            with self.assertRaises(StepError):
                admission.project(json.dumps(dict(blocked, admitted=True)))
        with self.assertRaises(StepError):
            admission.project_watch(json.dumps(dict(watch, stage="socket-service-127.0.0.1")))

    def test_failed_kernel_proofs_retain_only_bounded_aggregates_and_still_fail(self):
        summary = b"summary " + b" ".join([b"0"] * len(trace.SUMMARY)) + b"\n"
        counts = b" ".join([b"1"] * len(trace.METRICS))
        line = b"owner 778899 116444737000000000 1 " + counts + b"\n"
        for known, reason in (({}, "unseen"), ({778899: (99, "network")}, "lifetime"),
                              ({778899: (100, "renderer")}, "role")):
            obj = trace.Observation.__new__(trace.Observation)
            obj.process = Mock()
            obj.process.communicate.return_value = (summary + line, None)
            obj.owners, obj.case = known, Mock()
            with self.assertRaises(StepError):
                obj.finish()
            obj.case.record.assert_called_once()
            name, report = obj.case.record.call_args.args
            self.assertEqual(name, "windows-observer-rejected")
            self.assertFalse(report["accepted"])
            self.assertEqual(report["ownerChecks"], {reason: 1})
            self.assertEqual(report["packetCounts"]["unknown"], 1)
            self.assertNotIn("778899", json.dumps(report))
            self.assertNotIn("116444737000000000", json.dumps(report))
            obj.process.stdout.close.assert_called_once()
        self.assertEqual(trace.rejected(summary, {})["reason"], "no-owner")
        self.assertEqual(trace.rejected(summary + line * 2, {})["ownerChecks"]["duplicate"], 1)
        for invalid in (b"", b" " * 65537, b"\xff", summary + b"private", summary + line + b"owner name"):
            self.assertEqual(trace.rejected(invalid, {}), {"accepted": False, "reason": "invalid"})

    def test_process_trace_failure_is_preserved_alongside_windows_child_evidence(self):
        instance = Mock()
        instance.stack.close.side_effect = StepError("unmatched process")
        row = dict(schema=1, stage="child-command", line=419, kind="refused")
        with patch.object(browser_compat, "os", SimpleNamespace(name="nt")), \
                patch.object(admission, "collect", return_value=[ok()]), \
                patch.object(admission, "watch_failures", return_value=[row]), \
                patch.object(admission, "token_denials", return_value=[]), \
                self.assertRaisesRegex(StepError, "unmatched process"):
            browser_compat.teardown(SimpleNamespace(browser_comparison=instance))
        self.assertEqual(instance.record.call_args_list,
                         [call("windows-admission", [ok()]), call("windows-watch-failure", [row])])

    def test_token_denials_only_describe_fixed_categories_without_user_or_session_ids(self):
        valid = dict(schema=1, reasons=["service", "noninteractive"])
        self.assertEqual(admission.project_token(json.dumps(valid)), valid)
        for reason in admission.TOKEN_QUERIES:
            denial = dict(schema=1, reasons=[reason])
            self.assertEqual(admission.project_token(json.dumps(denial)), denial)
            with self.assertRaises(StepError):
                admission.project_token(json.dumps(dict(denial, reasons=[reason, "restricted"])))
        for invalid in ({"schema": True}, {"user": "private"}, {"reasons": []},
                        {"reasons": ["query-S-1-16-8192"]},
                        {"reasons": ["S-1-16-8192"]}, {"reasons": [["service"]]},
                        {"reasons": ["service", "service"]}, {"reasons": ["service", "query-error"]},
                        {"reasons": ["other-integrity", "elevated-medium"]}):
            with self.subTest(invalid=invalid), self.assertRaises(StepError):
                admission.project_token(json.dumps(dict(valid, **invalid)))
        with TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            self.assertEqual(admission.token_denials(home), [])
            folder = home / "data/.qa-browser-token"
            folder.mkdir(parents=True)
            (folder / f"{uuid.uuid4()}.json").write_text(json.dumps(valid), encoding="utf-8")
            self.assertEqual(admission.token_denials(home), [valid])
            self.assertEqual(admission.collect(home), [])
            self.assertEqual(admission.watch_failures(home), [])

    def test_rejects_unknown_fields_free_text_invalid_stages_and_bounds(self):
        self.assertEqual(admission.project(json.dumps(ok())), ok())
        failure = dict(ok(), admitted=False, stage="wfp-rules", wfp=0x80320011)
        self.assertEqual(admission.project(json.dumps(failure)), failure)
        for key, value in (("url", "private"), ("stage", "secret"), ("schema", True), ("elapsedMs", -1),
                           ("diagnostic", 1), ("wfp", -1), ("line", 2**32), ("childMask", 64),
                           ("stage", []), ("timeout", True), ("win32", 5)):
            with self.subTest(key=key), self.assertRaises(StepError):
                admission.project(json.dumps(dict(ok(), **{key: value})))

    def test_collection_does_not_follow_an_alias_or_open_in_progress_records(self):
        with TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            self.assertEqual(admission.collect(home), [])
            folder = home / "data/.qa-browser-metrics"
            folder.mkdir(parents=True)
            path = folder / f"{uuid.uuid4()}.json"
            path.write_text(json.dumps(ok()), encoding="utf-8")
            (folder / ".tmpRBr0j4").write_text("{", encoding="utf-8")
            self.assertEqual(admission.collect(home), [ok()])
            (folder / f"{uuid.uuid4()}.json").hardlink_to(path)
            with self.assertRaises(StepError):
                admission.collect(home)

    def test_watch_accepts_only_bounded_failure_codes_and_never_replaces_admission(self):
        row = dict(schema=1, stage="child-command", line=419, kind="refused")
        self.assertEqual(admission.project_watch(json.dumps(row)), row)
        for key, value in (("schema", True), ("schema", 2), ("url", "secret"), ("kind", "path"),
                           ("line", False), ("line", -1), ("line", 2**32), ("kind", []),
                           ("stage", "private"), ("stage", "entry"), ("stage", {})):
            with self.subTest(key=key), self.assertRaises(StepError):
                admission.project_watch(json.dumps(dict(row, **{key: value})))
        with self.assertRaises(StepError):
            admission.project_watch(json.dumps(ok()))
        with self.assertRaises(StepError):
            admission.project(json.dumps(row))
        with TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            metrics = home / "data/.qa-browser-metrics"
            metrics.mkdir(parents=True)
            (metrics / f"{uuid.uuid4()}.json").write_text(json.dumps(ok()), encoding="utf-8")
            self.assertEqual(admission.watch_failures(home), [])
            folder = home / "data/.qa-browser-watch"
            folder.mkdir()
            path = folder / f"{uuid.uuid4()}.json"
            path.write_text(json.dumps(row), encoding="utf-8")
            (folder / ".tmpRBr0j4").write_text("{", encoding="utf-8")
            self.assertEqual(admission.collect(home), [ok()])
            self.assertEqual(admission.watch_failures(home), [row])
            (folder / f"{uuid.uuid4()}.json").hardlink_to(path)
            with self.assertRaises(StepError):
                admission.watch_failures(home)


class ReferencePolicyTests(unittest.TestCase):
    hosted = dict(GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted", RUNNER_OS="Windows",
                  TAOMNI_QA_BROWSER_LAB="disposable-runner", TAOMNI_QA_BROWSER_COMPAT="1",
                  TAOMNI_QA_BROWSER_COMPAT_STAGE="comparison")
    image = ("DefaultBrowserSettingEnabled", 0, 4)
    wow32 = (1, chrome.CHROME_MACHINE, 0, 0x201)
    wow64 = (1, chrome.CHROME_MACHINE, 0, 0x101)

    def read(self, keys, *, subkeys=0, env=None, changed=False, preflight=None):
        seen = []
        registry = SimpleNamespace(HKEY_LOCAL_MACHINE=1, HKEY_CURRENT_USER=2, REG_DWORD=4,
                                   KEY_WOW64_32KEY=0x200, KEY_WOW64_64KEY=0x100, KEY_READ=1)

        def opened(*key):
            self.assertIn(key[3], (0x201, 0x101))
            seen.append(key)
            if key not in keys:
                raise FileNotFoundError
            return nullcontext(keys[key])

        registry.OpenKey = opened
        registry.QueryInfoKey = lambda rows: (subkeys, len(rows), 123)
        if changed:
            registry.QueryInfoKey = Mock(side_effect=[(0, 1, 123), (0, 1, 124)])
        registry.EnumValue = lambda rows, index: rows[index]
        with patch.dict(os.environ, self.hosted if env is None else env, clear=True):
            result = chrome.windows_policies(registry, preflight=preflight)
        self.assertEqual(len(set(seen)), 8)
        return result

    def test_records_both_views_independently_including_absent_or_empty_keys(self):
        marker = "machineDefaultBrowserCheckOff"
        self.assertEqual(self.read({self.wow32: []}, env={}), dict(wow32="empty", wow64="empty"))
        self.assertEqual(self.read({self.wow32: [self.image]}), dict(wow32=marker, wow64="empty"))
        self.assertEqual(self.read({self.wow64: [self.image]}), dict(wow32="empty", wow64=marker))
        self.assertEqual(self.read({self.wow32: [self.image], self.wow64: [self.image]}),
                         dict(wow32=marker, wow64=marker))

    def test_default_prompt_exception_is_exclusive_to_hosted_disposable_comparisons(self):
        for key in self.hosted:
            with self.subTest(key=key), self.assertRaisesRegex(StepError, "Managed Chrome"):
                self.read({self.wow64: [self.image]}, env=dict(self.hosted, **{key: ""}))

    def test_preflight_only_recognizes_the_owning_verified_stock_directory(self):
        with TemporaryDirectory() as raw:
            exe = Path(raw) / "tao-origin-h0_24abc" / "reference" / "chrome-win64" / "chrome.exe"
            exe.parent.mkdir(parents=True)
            exe.touch()
            env = {k: v for k, v in self.hosted.items() if not k.startswith("TAOMNI_QA_BROWSER_COMPAT")}
            env.update(QA_GROUP="stock", RUNNER_TEMP=raw, TAOMNI_QA_BROWSER_CHROME=str(exe))
            machine = {self.wow64: [self.image]}
            self.assertEqual(self.read(machine, env=env, preflight=exe)["wow64"],
                             "machineDefaultBrowserCheckOff")
            for key, value in (("QA_GROUP", "media"), ("RUNNER_OS", "Linux"),
                               ("RUNNER_ENVIRONMENT", "self-hosted"), ("RUNNER_TEMP", str(exe.parent)),
                               ("TAOMNI_QA_BROWSER_PUBLIC", "1"), ("TAOMNI_QA_BROWSER_DIAGNOSTIC", "1"),
                               ("TAOMNI_QA_BROWSER_COMPAT_STAGE", raw), ("TAOMNI_QA_BROWSER_CHROME", raw)):
                with self.subTest(key=key), self.assertRaisesRegex(StepError, "Managed Chrome"):
                    self.read(machine, env=dict(env, **{key: value}), preflight=exe)
            with self.assertRaisesRegex(StepError, "Managed Chrome"):
                self.read(machine, env=env)
            with self.assertRaisesRegex(StepError, "Managed Chrome"):
                self.read({self.wow64: [("ProxyMode", "direct", 1)]}, env=env, preflight=exe)

    def test_rejects_user_testing_subkeys_wrong_types_other_values_and_changed_keys(self):
        user = (2, *self.wow64[1:])
        testing = (1, chrome.CHROME_MACHINE + " for Testing", 0, 0x101)
        for key in (user, testing):
            with self.subTest(key=key), self.assertRaisesRegex(StepError, "Managed Chrome"):
                self.read({self.wow32: [self.image], key: [self.image]})
        for rows in ([("QuicAllowed", 0, 4)], [("UnknownPolicy", 0, 4)],
                     [self.image, ("ProxyMode", "direct", 1)], [(self.image[0], 1, 4)],
                     [(self.image[0], "0", 1)], [(self.image[0], False, 4)], [(self.image[0], 0, 11)]):
            with self.subTest(rows=rows), self.assertRaisesRegex(StepError, "Managed Chrome"):
                self.read({self.wow32: [self.image], self.wow64: rows})
        for options in (dict(subkeys=1), dict(changed=True)):
            with self.subTest(options=options), self.assertRaisesRegex(StepError, "Managed Chrome"):
                self.read({self.wow32: [self.image]}, **options)


class OwnershipTests(unittest.TestCase):
    def setUp(self):
        session = "plugin-" + str(uuid.uuid4())
        self.detached = dict(hash="#plugin=" + session, label="plugin-" + session,
                             main=False, detached=True, title="Tao Browser")
        self.main = dict(hash="", label="main", main=True, detached=False, title="Taomni")

    def test_core_pair_must_have_separate_webview_labels_and_exact_native_titles(self):
        self.assertEqual(consent.title(self.detached), "Tao Browser")
        self.assertEqual(consent.title(self.main), "Taomni")
        for invalid in (dict(self.detached, title="Taomni"), dict(self.detached, main=True),
                        dict(self.detached, label="main"), dict(self.detached, hash="#plugin=plugin-stale"),
                        dict(self.main, label=self.detached["label"]), dict(self.main, hash=self.detached["hash"])):
            with self.assertRaises(StepError):
                consent.title(invalid)

    def test_verified_detached_owner_never_exempts_a_question_or_unrelated_window(self):
        ctx = Mock()
        ctx.session.execute.return_value = self.main
        case = Mock()
        case.lab.rows = []
        case.input.select.return_value = native.Window(1, 77, "Taomni")
        case.detached = 2
        gui = Mock()
        gui.GetClassName.return_value = "Tauri"
        with patch.dict(sys.modules, win32gui=gui), patch.object(native, "authorized"), \
                patch.object(native, "discover", return_value=[SimpleNamespace(pid=77)]), \
                patch.object(native, "SYSTEM_NAME", "Windows"), patch.object(native, "runtime_roots"):
            case.input.port.windows.return_value = [(1, 77, "Taomni"), (2, 77, "Tao Browser")]
            self.assertEqual(native.bind(case, ctx)["openQuestions"], 0)
            for row in [(3, 77, "Tao Browser"), (2, 78, "Tao Browser"), (2, 77, native.TITLE)]:
                case.input.port.windows.return_value = [row]
                with self.assertRaises(StepError):
                    native.bind(case, ctx)
            case.input.port.windows.return_value = [(2, 77, "Tao Browser")]
            gui.GetClassName.side_effect = ["Tauri", "#32770"]
            with self.assertRaises(StepError):
                native.bind(case, ctx)


class DialogTests(unittest.TestCase):
    bounds = (100, 50, 600, 450)

    def controls(self, *, final=False, route="Direct"):
        def item(text, x, key=""):
            return dict(kind="ControlType.Button" if key else "ControlType.Text", text=text, pid=42,
                        enabled=True, id=key, x=x, y=450 if key else 105)
        text = consent.WARNING if final else "Identity  Default\n" + consent.NORMAL
        result = [item("Confirm unsandboxed diagnostics" if final else "Start Tao Browser", 250),
                  item(text + "\n\nWeb route  " + route + "\n" + consent.ROUTE, 250),
                  item("Cancel", 155, "2")]
        if not final:
            result.append(item("Start with sandbox", 270, "101"))
        result.append(item("Disable sandbox for this session" if final else "Start unsandboxed diagnostics", 475, "102"))
        return result

    def test_each_decision_uses_exact_visible_question_and_correct_client_coordinates(self):
        for action in native.ACTIONS:
            final = action in consent.FINAL
            expected = {"ordinary": 170, "choose-off": 375, "confirm-off": 375}.get(action, 55)
            rows = self.controls(final=final)
            self.assertEqual(consent.point(rows, 42, self.bounds, action, False), (expected, 400))
        rows = self.controls(route="Fixed proxy")
        self.assertEqual(consent.point(rows, 42, self.bounds, "ordinary", True), (170, 400))
        with self.assertRaises(StepError):
            consent.point(rows, 42, self.bounds, "ordinary", False)

    def test_win32_buttons_can_supply_missing_uia_buttons_but_never_text_or_conflicting_actions(self):
        rows = self.controls()
        native_rows = [dict(r, hwnd=idx + 1) for idx, r in enumerate(rows[2:])]
        self.assertEqual(consent.point(rows[:2], 42, self.bounds, "ordinary", False, native_rows), (170, 400))
        combined = [*rows[:2], dict(rows[2], text="&Cancel"), dict(rows[3], x=271), rows[4]]
        self.assertEqual(consent.point(combined, 42, self.bounds, "ordinary", False, native_rows), (170, 400))
        for controls, native_buttons in (
            (rows[:1], native_rows),
            (rows, [*native_rows, native_rows[-1]]),
            (rows, [dict(native_rows[0], x=400)]),
            (rows, [dict(native_rows[1], id="102")]),
            (rows, [dict(native_rows[1], text="Start &unsandboxed diagnostics")]),
            (rows, [dict(native_rows[1], enabled=False)]),
            (rows, [dict(native_rows[1], pid=92)]),
            (rows, [dict(native_rows[1], y=35)]),
            (rows, [dict(native_rows[1], text="Start &&with sandbox")]),
            ([*rows, dict(rows[4], text="Disable sandbox for this session", x=320)], []),
            ([*rows[:4], dict(rows[4], text="Disable sandbox for this session")], []),
        ):
            with self.assertRaises(StepError):
                consent.point(controls, 42, self.bounds, "ordinary", False, native_buttons)

    def test_only_a_visible_enabled_owned_button_with_its_exact_caption_can_supply_a_native_point(self):
        dialog = native.Window(10, 42, "Tao Browser")
        def read(**options):
            gui = Mock()
            process = Mock()
            process.GetWindowThreadProcessId.side_effect = lambda hwnd: (
                2, 42 if hwnd == 10 else options.get("pid", 42))
            gui.GetAncestor.return_value = options.get("root", 10)
            gui.GetForegroundWindow.return_value = options.get("foreground", 10)
            gui.GetClassName.side_effect = lambda hwnd: "#32770" if hwnd == 10 else "Button"
            gui.IsWindowVisible.return_value = True
            gui.IsWindowEnabled.return_value = options.get("enabled", True)
            gui.GetDlgCtrlID.return_value = options.get("control_id", 101)
            gui.GetWindowRect.return_value = (230, 425, 310, 475)
            gui.WindowFromPoint.return_value = options.get("hit", 22)
            gui.EnumChildWindows.side_effect = lambda _, collect, arg: [
                collect(handle, arg) for handle in options.get("handles", [22])]

            def copy(hwnd, message, size, pointer, flag, timeout):
                self.assertEqual((hwnd, message, size, flag, timeout), (22, 0xD, 128, 2, 500))
                label = options.get("label", "Start &with sandbox")
                (ctypes.c_wchar * size).from_address(pointer).value = label
                return 1, len(label)
            gui.SendMessageTimeout.side_effect = copy
            with patch.dict(sys.modules, win32gui=gui, win32process=process):
                return consent.win32_buttons(dialog)

        self.assertEqual(read(), [dict(self.controls()[3], hwnd=22)])
        self.assertEqual(read(handles=[]), [])
        for values in (dict(pid=77), dict(root=11), dict(foreground=11), dict(enabled=False), dict(hit=53),
                       dict(label="Other"), dict(control_id=2), dict(handles=[22, 23])):
            with self.subTest(options=values), self.assertRaises(StepError):
                read(**values)

    def test_untrusted_or_unseen_controls_and_missing_warnings_cannot_authorize(self):
        rows = self.controls(final=True)
        for bad in (rows[:-1], rows + rows[-1:], rows[:1] + rows[2:], rows[1:],
                    [rows[0], dict(rows[1], text=rows[1]["text"].replace("exploit", "")), *rows[2:]],
                    *[rows[:-1] + [dict(rows[-1], **change)] for change in (
                        dict(id="101"), dict(pid=43), dict(x=0), dict(enabled=False), dict(text="OK"))]):
            with self.assertRaises(StepError):
                consent.point(bad, 42, self.bounds, "confirm-off", False)

    def test_visible_grouped_text_still_requires_a_full_heading_warning_and_route(self):
        rows = self.controls()
        body = "\r\n".join(r["text"] for r in rows[:2])
        grouped = [dict(rows[0], text=body), *rows[2:]]
        self.assertEqual(consent.point(grouped, 42, self.bounds, "ordinary", False), (170, 400))
        for original, changed, missing in (("Start Tao Browser", "Start Tao Browser extra", "heading"),
                                            ("Direct", "Blocked", "route"),
                                            ("Diagnostics always", "Diagnostics sometimes", "explanation")):
            bad = [dict(grouped[0], text=body.replace(original, changed)), *grouped[1:]]
            with self.assertRaisesRegex(StepError, missing) as caught:
                consent.point(bad, 42, self.bounds, "ordinary", False)
            self.assertNotIn("Default", str(caught.exception))
