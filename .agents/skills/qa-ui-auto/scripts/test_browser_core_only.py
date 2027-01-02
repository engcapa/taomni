"""Closed scope, source binding and negative/positive controls for TC-BV2-009."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from threading import Lock
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

import yaml

from qa_ui_auto import browser_core_contract as contract
from qa_ui_auto import browser_core_only as runner
from qa_ui_auto import fixtures, native_steps, steps
from qa_ui_auto.fixtures import browser_core_only as fixture
from qa_ui_auto.steps import StepError
from qa_ui_auto.testcase import load_case

ROOT = fixture.ROOT
NAMES = contract.retired_commands(ROOT)
CASE = ROOT / "qa-ui-auto-tests" / "cases" / "TC-BV2-009-core-only.testcase.yaml"
BASE = "http://localhost:5000"


def write(root, name, text):
    target = root / name
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text, encoding="utf8")
    return target


def sample_source(root):
    write(root, contract.INVENTORY, (ROOT / contract.INVENTORY).read_text(encoding="utf8"))
    write(root, "src-tauri/src/lib.rs", ".invoke_handler(commands::handle)")
    write(root, "src-tauri/src/commands/mod.rs",
          'match invoke.message.command() { "core_web_link" | "core_document_policy" | '
          '"get_app_proxy_config" => viewer::handle(invoke), _ => false }')
    write(root, "src-tauri/src/commands/viewer.rs",
          "tauri::generate_handler![crate::ipc::core_document_policy, "
          "crate::ipc::core_web_link, crate::proxy::get_app_proxy_config,]")
    write(root, "src-tauri/src/windowing/mod.rs",
          'fn validate_kind(kind: &str) { match kind { "sftp" => Ok(()), '
          'other => Err("unsupported detached window kind") }\n}\n'
          'pub async fn open_detached_window(kind: String) { validate_kind(&kind)?; }')
    write(root, "src/stubs/tauri-core.ts",
          'export async function invoke(cmd) { if (cmd.startsWith("browser_")) '
          'throw new Error("unavailable"); return ["core_document_policy", "core_web_link", '
          '"get_app_proxy_config"].includes(cmd); }')
    write(root, "src/lib/nativeAppMenu.ts", 'const main = [{ id: "new-terminal" }];')
    write(root, "src-tauri/tauri.conf.json", '{"bundle":{"resources":["resources/licenses/*"]}}')


class Scratch(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.case_dir = self.root / fixture.CASE
        self.case_dir.mkdir()
        site = SimpleNamespace(
            log=write(self.case_dir, "browser-site.jsonl", ""), lock=Lock(),
            threads=[SimpleNamespace(is_alive=lambda: True)], origin="http://127.0.0.1:12345",
            origin_port=12345,
        )
        self.owner = SimpleNamespace(
            case_id=fixture.CASE, fixtures=fixture.FIXTURES, case_dir=self.case_dir,
            cfg={"app": {"mode": "browser", "base_url": BASE}},
            browser_site_servers=site, values={"browser_site_origin": site.origin},
            report_root=self.root,
        )
        self.binary = self.root / "candidate" / "taomni.exe"
        self.binary.parent.mkdir()
        self.binary.write_bytes(b"MZ\0core_web_link\0")
        self.scope = fixture.Scope("browser", self.case_dir, NAMES, BASE)
        self.identity = {
            "identifier": fixture.QA_APP_ID, "platform": "Windows", "binary": str(self.binary),
            "binary_sha256": "a" * 64, "source_sha256": "b" * 64, "profile": "release",
        }


class RegistrationTests(Scratch):
    def setUp(self):
        super().setUp()
        sample_source(self.root)

    def test_exact_inventory_includes_both_transitional_commands(self):
        self.assertEqual(len(NAMES), len(set(NAMES)))
        self.assertEqual(len(NAMES), 50)
        self.assertIn("browser_retire_empty_main", NAMES)
        self.assertIn("browser_transfer_pending", NAMES)
        checks = contract.inspect_registration(self.root, NAMES)
        self.assertEqual(set(checks["retiredRoutes"]), set(NAMES))
        self.assertEqual(checks["inventoryCount"], 48)
        self.assertEqual(checks["preflightBusinessRequests"], 0)
        self.assertTrue(all(not any(row.values()) for row in checks["retiredRoutes"].values()))
        old = self.root / contract.INVENTORY
        text = old.read_text(encoding="utf8")
        for replacement in ("browser_new", "browser_apply", "removed"):
            old.write_text(text.replace("browser_open", replacement), encoding="utf8")
            with self.assertRaises(StepError):
                contract.retired_commands(self.root)

    def test_preflight_rejects_every_regressed_route_with_no_live_dispatch(self):
        for source in ("src-tauri/src/commands/mod.rs", "src/stubs/tauri-core.ts"):
            file = self.root / source
            original = file.read_text(encoding="utf8")
            for name in NAMES:
                with self.subTest(source=source, name=name):
                    file.write_text(original + f'\n"{name}"', encoding="utf8")
                    with self.assertRaisesRegex(StepError, name):
                        contract.inspect_registration(self.root, NAMES)
            file.write_text(original, encoding="utf8")

    def test_legacy_registration_paths_and_positive_controls_cannot_disappear_silently(self):
        for file, text in (
            ("src-tauri/src/lib.rs", "mod browser;"),
            ("src-tauri/src/commands/mod.rs", "browser::commands::handles(command)"),
            ("src-tauri/src/commands/mod.rs", 'command.starts_with("browser_")'),
            ("src-tauri/src/browser/commands.rs", "fn handles() {}"),
            ("src-tauri/capabilities/browser.json", "{}"),
            ("src/stubs/commands/browser.ts", "export function invokeBrowser() {}"),
            ("src/stubs/tauri-core.ts", "invokeBrowser(cmd)"),
            ("src/lib/nativeAppMenu.ts", '{action:"browser:newTab"}'),
        ):
            with self.subTest(file=file, text=text):
                path = self.root / file
                before = path.read_text(encoding="utf8") if path.exists() else ""
                write(self.root, file, before + "\n" + text)
                with self.assertRaises(StepError):
                    contract.inspect_registration(self.root, NAMES)
                if before:
                    write(self.root, file, before)
                else:
                    path.unlink()
        for file in ("src-tauri/src/commands/viewer.rs", "src/stubs/tauri-core.ts"):
            sample_source(self.root)
            path = self.root / file
            path.write_text(path.read_text(encoding="utf8").replace("core_web_link", "wrong"), encoding="utf8")
            with self.assertRaises(StepError):
                contract.inspect_registration(self.root, NAMES)

    def test_old_window_kind_or_validation_after_an_effect_is_not_admitted(self):
        path = self.root / "src-tauri/src/windowing/mod.rs"
        original = path.read_text(encoding="utf8")
        for source in (original.replace('"sftp"', '"sftp" | "browser"'),
                       original.replace('validate_kind(&kind)', 'create_window();validate_kind(&kind)')):
            path.write_text(source, encoding="utf8")
            with self.assertRaisesRegex(StepError, "detached Browser"):
                contract.inspect_registration(self.root, NAMES)

    def test_bundle_and_adjacent_or_nested_runtime_files_are_rejected(self):
        self.assertTrue(contract.inspect_windows_package(self.binary, NAMES)["positiveMarker"])
        for filename in ("libcef.dll", "resources/pack/Chrome_Elf.dll", "runtime/sub/cef_subprocess.exe",
                         "resources/CEF/pak.pak", "bin/taomni-plugin-tao-browser.exe",
                         "assets/Resources/resources.pak", "modules/v8_context_snapshot.bin",
                         "assets/chrome_200_percent.pak", "resources/sub/ICUDTL.dat"):
            with self.subTest(filename=filename):
                path = write(self.binary.parent, filename, "not executable")
                with self.assertRaisesRegex(StepError, "CEF"):
                    contract.inspect_windows_package(self.binary, NAMES)
                path.unlink()
                while path.parent != self.binary.parent and not list(path.parent.iterdir()):
                    path = path.parent
                    path.rmdir()
        for key, sources in (
            ("resources", ["../runtime/libcef.dll"]), ("resources", {"public/*": "cef/data"}),
            ("externalBin", ["bin/cef_subprocess"]), ("resources", ["assets/v8_context_snapshot.bin"]),
        ):
            write(self.root, "src-tauri/tauri.conf.json", json.dumps({"bundle": {"resources": [], key: sources}}))
            with self.assertRaises(StepError):
                contract.inspect_registration(self.root, NAMES)

    def test_runtime_markers_need_current_positive_and_no_retired_names(self):
        for raw in (b"MZ", b"core_document_policy", b"MZcore_web_link\0browser_transfer_pending",
                    b"MZbrowser_open\0get_app_proxy_config"):
            self.binary.write_bytes(raw)
            with self.assertRaises(StepError):
                contract.inspect_windows_package(self.binary, NAMES)


class ScopeTests(Scratch):
    def test_registered_closed_case_and_verb_contract(self):
        self.assertIs(fixtures.get("browser_core_only").setup, fixture.setup)
        case = load_case(CASE)
        self.assertEqual(case.id, fixture.CASE)
        self.assertEqual(case.modes, ["browser", "native"])
        self.assertEqual(case.native_platforms, ["Windows", "Linux"])
        self.assertEqual(tuple(case.fixtures), fixture.FIXTURES)
        verbs = {"prepare_browser_core_route", "assert_browser_core_only"}
        for name in verbs:
            self.assertIn(name, native_steps.VERBS)
            self.assertIn(name, steps.REGISTRY)
        actual = [step[key] for step in case.steps for key in step if key in verbs]
        self.assertEqual(tuple(actual), fixture.FLOW)
        for i, row in enumerate(case.steps):
            if "prepare_browser_core_route" in row:
                self.assertEqual(case.steps[i + 1], {"reload_window": None})
        self.assertEqual(case.steps[-1], {"assert_no_runtime_errors": None})
        policy = ROOT / "qa-ui-auto-tests" / "ci"
        self.assertEqual(yaml.safe_load((policy / "policy.yaml").read_text(encoding="utf8"))
                         ["cases"].count(case.id), 1)
        self.assertEqual(yaml.safe_load((policy / "dependencies.yaml").read_text(encoding="utf8"))[case.id], [])

    def test_fixture_preflight_is_fail_closed_and_cannot_be_reapplied(self):
        sample_source(self.root)
        with patch.object(fixture, "ROOT", self.root):
            self.owner.fixtures = ("reset_db", "browser_core_only")
            with self.assertRaises(StepError):
                fixture.setup(self.owner)
            self.owner.fixtures = fixture.FIXTURES
            fixture.setup(self.owner)
            self.assertTrue((self.case_dir / "core-only-preflight.json").is_file())
            with self.assertRaises(StepError):
                fixture.setup(self.owner)
        with self.assertRaises(StepError):
            runner.prepare_route(self.owner, "hash")
        with self.assertRaises(StepError):
            runner.observe(self.owner, "after-clean")
        self.owner.case_id = "TC-BV2-001"
        with self.assertRaises(StepError):
            runner.observe(self.owner, "startup")

    def test_preview_only_accepts_the_loopback_app(self):
        self.assertEqual(fixture.preview_origin(BASE + "/"), BASE)
        for url in ("https://other.example", "http://localhost@other.example", "file:///app",
                    "http://user@localhost", BASE + "/?browser=test", BASE + "/x"):
            with self.assertRaises(StepError):
                fixture.preview_origin(url)

    def test_existing_legacy_data_is_never_claimed_and_tampering_is_reported(self):
        with patch.object(fixture, "isolated_data_root", return_value=self.root):
            expected = fixture.retained_marker(self.owner, create=True)
            self.assertEqual(fixture.retained_marker(self.owner), expected)
            with self.assertRaises(FileExistsError):
                fixture.retained_marker(self.owner, create=True)
            extra = write(self.root, "browser/private/other", "original")
            with self.assertRaises(StepError):
                fixture.retained_marker(self.owner)
            self.assertEqual(extra.read_text(), "original")
            extra.unlink()
            write(self.root, "browser/private/" + fixture.MARKER, "other")
            with self.assertRaises(StepError):
                fixture.retained_marker(self.owner)

    def test_unregistered_module_files_are_rejected_even_without_a_registry_entry(self):
        path = write(self.root, "plugins/tao-browser/data/old.txt", "retained")
        with patch.object(fixture, "isolated_data_root", return_value=self.root):
            with self.assertRaisesRegex(StepError, "Unexpected Browser module"):
                fixture.retained_marker(self.owner, create=True)
            self.assertEqual(path.read_text(), "retained")
            self.assertFalse((self.root / "browser").exists())

    def test_source_receipt_and_candidate_must_agree_before_creating_marker(self):
        scope = fixture.Scope("native", self.case_dir, NAMES, "http://tauri.localhost")
        with patch.object(fixture.platform, "system", return_value="Windows"), \
             patch.object(fixture, "source_identity", return_value=self.identity["source_sha256"]), \
             patch.object(fixture, "verify_identity", return_value=self.identity), \
             patch.object(fixture, "isolated_data_root", return_value=self.root):
            for key, value in (("identifier", "com.taomni.app"), ("source_sha256", "c" * 64),
                               ("binary_sha256", "d" * 64), ("profile", "debug")):
                write(self.root, "native-isolation.json", json.dumps({**self.identity, key: value}))
                with self.assertRaises(StepError):
                    fixture.candidate(self.owner, scope)
                self.assertFalse((self.root / "browser").exists())
            write(self.root, "native-isolation.json", json.dumps(self.identity))
            report = fixture.candidate(self.owner, scope)
            self.assertEqual(report["application"], fixture.QA_APP_ID)
            self.assertEqual(scope.binary_digest, self.identity["binary_sha256"])

    def test_loopback_log_requires_a_live_owner_and_zero_received_events(self):
        runner.check_site(self.owner, self.scope)
        site = self.owner.browser_site_servers
        site.log.write_text('{"event":"request"}\n', encoding="utf8")
        with self.assertRaises(StepError):
            runner.check_site(self.owner, self.scope)
        site.log.write_text("", encoding="utf8")
        site.threads = []
        with self.assertRaises(StepError):
            runner.check_site(self.owner, self.scope)

def node(source: str):
    """Evaluate only the bundled QA helpers against in-memory doubles."""
    result = subprocess.run(
        ["node", "--input-type=module", "-"],
        input=source, capture_output=True, text=True, encoding="utf8", timeout=12,
    )
    if result.returncode:
        raise AssertionError(result.stderr[:900])


class RuntimeTests(Scratch):
    def test_negative_oracle_accepts_only_exact_unknown_commands_and_empty_payloads(self):
        # No WebView, native application, Vite server or real IPC in this unit test.
        script = runner._REJECTIONS.replace(
            '(await import("/src/stubs/tauri-core.ts")).invoke', "window.mockPreview",
        )
        node('import assert from "node:assert/strict";\nconst check = ' + script + ";\n"
             + "const names = " + json.dumps([runner.CONTROL, *NAMES]) + ";\n" + """
globalThis.window = globalThis;
window.top = window;
globalThis.location = {origin:"http://localhost:5000"};
window.__taomniExternalOpens = [];
const request = { tabId: "qa/1", identityId: "private", ephemeral: true,
  hostInstance: "26ed89a3-6170-4c9e-abd7-d299a25875e9", revision: 0, address: "https://example.invalid/" };
const probes = [request, { ...request, address: "http://127.0.0.1:38571/" },
                { ...request, windowInstance: request.hostInstance },
                { intent: "syncPreedit", windowInstance: request.hostInstance },
                { intent: "syncPreedit", windowInstance: request.hostInstance, enabled: true }]
    .map(page => ["core_browser_page", {request: page}]);
for (const index of probes.keys()) {
  for (const outcome of ["accepted", "unknown", "validation", "stale"]) {
    const calls = [];
    window.__TAURI_INTERNALS__ = { metadata: {currentWindow:{label:"main"}}, invoke: async (...args) => {
      calls.push(args);
      if (calls.length <= index) throw "LINK_DENIED";
      if (outcome === "accepted") return;
      if (outcome === "stale") throw "LINK_STALE";
      throw outcome === "unknown" ? "Command core_browser_page not found" : "invalid arguments";
    }};
    assert.deepEqual(await check(names, location.origin, true), {rejected:-1,unexpected:true});
    assert.deepEqual(calls, probes.slice(0, index + 1));
  }
}
for (const native of [true, false]) {
  for (const response of ["unknown", "accepted", "wrong-command", "denied", "validation"]) {
    const calls = [];
    const invoke = async (name, args) => {
      calls.push([name,args]);
      if (native && name === "core_browser_page") throw "LINK_DENIED";
      if (name === names[1] && response !== "unknown") {
        if (response === "accepted") return undefined;
        if (response === "wrong-command") throw "Command unrelated not found";
        if (response === "denied") throw "permission denied";
        throw "invalid arguments";
      }
      const reason = "Command " + name + " not found";
      if (native) throw reason;
      throw new Error(reason);
    };
    window.__TAURI_INTERNALS__ = {metadata:{currentWindow:{label:"main"}},invoke};
    window.mockPreview = invoke;
    const result = await check(names, location.origin, native);
    const success = response === "unknown";
    const retired = (success ? names : names.slice(0,2)).map(name => [name,{}]);
    assert.deepEqual(calls, native ? [...probes, ...retired] : retired);
    assert.deepEqual(result, success ? {rejected:names} : {rejected:1,unexpected:true});
    calls.length = 0;
    if (native) window.__TAURI_INTERNALS__.metadata.currentWindow.label = "different";
    else window.__taomniBrowserQa = {};
    assert.deepEqual(await check(names, location.origin, native), {rejected:-1,unexpected:true});
    assert.deepEqual(calls, []);
    delete window.__taomniBrowserQa;
  }
}
""")

    def test_detached_routes_require_a_new_document_and_retain_original_state(self):
        options = json.loads(runner._options(self.scope, "startup"))
        node('import assert from "node:assert/strict";\nconst evaluate = ' + runner._ROUTE + ";\n"
             + "const options = " + json.dumps(options) + ";\n" + """
globalThis.window = globalThis;
window.top = window;
window.__taomniExternalOpens = [];
globalThis.document = {querySelector: key => {
  if (key.includes("browser-") || key.includes("side-tab-browser")) return null;
  return {getClientRects: () => [true]};
}};
const actual = new Map();
globalThis.localStorage = {getItem: k => actual.get(k) ?? null, setItem:(k,v) => actual.set(k,v)};
globalThis.history = {
  state:{keep:"original"},
  replaceState(state, _, next) {
    this.state = state;
    globalThis.location = new URL(next, location);
  }
};
for (const mode of ["browser", "native"]) {
  actual.clear();
  globalThis.location = new URL(options.origin);
  window.__TAURI_INTERNALS__ = {metadata:{currentWindow:{label:"main"}}};
  const visit = phase => evaluate({...options,mode,phase});
  assert.equal(visit("startup").ready, "startup");
  for (const phase of ["hash","query","clean"]) {
    assert.equal(visit(phase).prepared, phase);
    assert.equal(visit("after-" + phase), null);
    assert.equal(history.state.keep,"original");
    assert.equal(history.state.activeSideTab, phase === "clean" ? undefined : "browser");
    if (phase === "hash") assert.equal(location.hash,"#browser=" + options.id);
    if (phase === "query") assert.equal(location.search,"?browser=" + options.id);
    if (phase === "clean") assert.equal(location.search + location.hash, "");
    delete window.__QA_CORE_ONLY_RELOAD_PENDING__;
    assert.equal(visit("after-" + phase).ready, "after-" + phase);
    if (mode === "browser") assert.equal(actual.get("taomni.browser.stub.state.v1"),options.preview);
    else assert.equal(actual.size,0);
  }
  assert.equal(visit("finished").ready,"finished");
  globalThis.location = new URL("http://unrelated.invalid");
  assert.equal(visit("hash"),null);
  globalThis.location = new URL(options.origin);
  actual.set("taomni.browser.stub.state.v1","original-user-data");
  assert.equal(visit("hash"),null);
  assert.equal(actual.get("taomni.browser.stub.state.v1"),"original-user-data");
}
""")

    def test_browser_receipts_cannot_skip_reuse_or_reorder_phases(self):
        self.owner.browser_core_only = self.scope
        page = self.owner.page = Mock()
        page.context.pages = [page]
        for phase in fixture.FLOW:
            if phase in ("hash", "query", "clean"):
                page.evaluate.side_effect = [{"prepared": phase, "path": "/"}]
                runner.prepare_route(self.owner, phase)
            else:
                page.evaluate.side_effect = [{"ready": phase, "path": "/", "routeRemoved": True},
                                             {"rejected": [runner.CONTROL, *NAMES]}]
                runner.observe(self.owner, phase)
                raw = (self.case_dir / f"core-only-{phase}.json").read_text(encoding="utf8")
                report = json.loads(raw)
                self.assertTrue(report["passed"])
                if phase in ("startup", "finished"):
                    self.assertEqual(report["dispatch"]["retiredRejected"], list(NAMES))
                    self.assertEqual(report["dispatch"]["argumentKeys"], [])
                self.assertNotIn("nativeWindows", report)
            with self.assertRaises(StepError):
                fixture.require_scope(self.owner, phase)
        self.assertEqual(self.scope.current, len(fixture.FLOW))

    def test_unexpected_windows_and_partial_rejections_cannot_pass(self):
        self.owner.browser_core_only = self.scope
        page = self.owner.page = Mock()
        page.context.pages = [page, page]
        with self.assertRaisesRegex(StepError, "Unexpected preview"):
            runner.observe(self.owner, "startup")
        report = json.loads((self.case_dir / "core-only-startup.json").read_text(encoding="utf8"))
        self.assertFalse(report["passed"])
        self.assertEqual(self.scope.current, 0)
        page.evaluate.assert_not_called()
        for names in (NAMES, NAMES[:-1], tuple(reversed(NAMES)), (runner.CONTROL, *NAMES, "extra")):
            page.evaluate.return_value = {"rejected": list(names)}
            with self.assertRaisesRegex(StepError, "exact command-not-found"):
                runner.check_rejections(self.owner, self.scope)

    def test_native_observation_is_bound_to_one_candidate_and_uses_a_fixed_read_only_registry_query(self):
        self.scope.mode = "native"
        self.scope.system = "Windows"
        self.scope.origin = fixture.ORIGINS["Windows"]
        self.scope.binary = self.binary
        self.scope.binary_digest = self.identity["binary_sha256"]
        self.owner.cfg["app"]["mode"] = "native"
        ctx = SimpleNamespace(session=Mock(application=str(self.binary)))
        log = write(self.case_dir, "browser-system-urls.log", "")
        core = {"pid": 124, "created": 33, "binarySha256": self.scope.binary_digest}
        with patch.dict(runner.os.environ, {"TAOMNI_QA_SYSTEM_URL_LOG": str(log)}), \
             patch.object(runner, "candidate_windows", return_value={"main": True}), \
             patch.object(runner, "observe_core", return_value=core) as observe, \
             patch.object(runner, "retained_marker", return_value="a" * 64), \
             patch.object(runner, "invoke", return_value={"done": True, "value": []}) as query:
            evidence = runner._native(ctx, self.owner, self.scope, "startup")
            self.assertTrue(evidence["moduleAbsent"])
            observe.assert_called_once_with(ctx.session, self.scope.binary_digest)
            query.assert_called_once_with(ctx.session, "plugin_list", {"slugs": ["tao-browser"]})
            query.return_value = {"done": True, "value": [{}]}
            with self.assertRaisesRegex(StepError, "no installed"):
                runner._native(ctx, self.owner, self.scope, "finished")
            observe.return_value = {**core, "created": 100}
            with self.assertRaisesRegex(StepError, "replaced"):
                runner._native(ctx, self.owner, self.scope, "after-hash")
            log.write_text("unexpected-handoff", encoding="utf8")
            with self.assertRaisesRegex(StepError, "external handoff"):
                runner._native(ctx, self.owner, self.scope, "finished")

    def test_native_driver_must_return_all_rejections_with_no_script_from_the_case(self):
        session = Mock()
        ctx = SimpleNamespace(session=session)
        self.scope.mode = "native"
        session.request.return_value = {"rejected": [runner.CONTROL, *NAMES]}
        self.assertEqual(runner.check_rejections(ctx, self.scope)["retiredCount"], 50)
        session.endpoint.assert_called_once_with("/execute/async")
        method, _, body = session.request.call_args.args
        self.assertEqual(method, "POST")
        self.assertEqual(body["args"], [])
        self.assertNotIn("scriptFromCase", body["script"])
        session.request.return_value = {"failed": True}
        with self.assertRaises(StepError):
            runner.check_rejections(ctx, self.scope)


if __name__ == "__main__":
    unittest.main()
