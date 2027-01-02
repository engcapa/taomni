"""Checks of the local HTML observation contract, separate from app QA evidence."""
from copy import deepcopy
import errno
import json
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

import yaml

from qa_ui_auto.fixtures.html_network_test import Servers, check_listeners, check_reserved_port, fixture_files
from qa_ui_auto.html_offline_observation import (
    NATIVE, PARENT, OBSERVATIONS, READ, STATES, await_macos_startup, check_lifecycle, matches,
    verify_controls, verify_interval, verify_receiver,
)
from qa_ui_auto.html_preview_observation import (
    INSTALL, read_events, validate_observe,
)
from qa_ui_auto.steps import StepError


def focused():
    return dict(
        installed=True, native=True, calls=0, externalOpens=0, dialog=False, allowed=False, web=False,
        tabs=1, frames=1, route="default.html", owner="first", generation=3, active=True,
        offline=True, logOpen=True, loaded=True, local=True, opaque=True, authorMarker=False,
    )


class OfflineObservations(unittest.TestCase):
    @patch("qa_ui_auto.html_offline_observation.time")
    def test_macos_startup_preserves_denials_and_requires_quiet_before_entry(self, clock):
        ticks = 0

        def advance(seconds):
            nonlocal ticks
            ticks += round(seconds * 1000)

        clock.sleep.side_effect = advance
        clock.monotonic.side_effect = lambda: ticks / 1000
        with tempfile.TemporaryDirectory() as tmp:
            server = Servers(Path(tmp), "startup")
            try:
                check_listeners(server)
                until = time.monotonic() + 2
                while len(controls := read_events(server.log)) < 10 and time.monotonic() < until:
                    time.sleep(.01)
            finally:
                server.close()
        denied = dict(event="forbidden-connect", service="release", route="app", path="443")
        marker = dict(event="preview-boundary")
        ready = Mock()

        def burst():
            return controls + [denied] * (3 if ticks >= 4400 else 0)

        await_macos_startup(burst, ready)
        self.assertGreaterEqual(ticks, 4900)
        self.assertGreater(ready.call_count, 1)
        self.assertEqual(verify_interval(burst() + [marker], "native"), 3)
        with self.assertRaisesRegex(StepError, "new traffic"):
            verify_interval(burst() + [marker, denied], "native")
        await_macos_startup(lambda: controls, ready)
        with self.assertRaisesRegex(StepError, "unexpected network"):
            await_macos_startup(lambda: controls + [dict(denied, route="custom")], ready)
        with self.assertRaisesRegex(StepError, "history changed"):
            await_macos_startup(Mock(side_effect=[controls + [denied], controls]), ready)
        with self.assertRaisesRegex(StepError, "lost focus"):
            await_macos_startup(burst, Mock(side_effect=[None, StepError("lost focus")]))
        with self.assertRaisesRegex(StepError, "did not settle"):
            await_macos_startup(lambda: controls + [denied] * (ticks // 200), ready)

    def test_unsupported_acceptconn_requires_bound_non_listening_socket(self):
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            unsupported = Mock(wraps=reserved)
            unsupported.getsockopt.side_effect = OSError(errno.ENOPROTOOPT, "unsupported")
            check_reserved_port(unsupported)
            self.assertIsNone(reserved.gettimeout())
            reserved.listen()
            with self.assertRaisesRegex(RuntimeError, "unexpectedly listens"):
                check_reserved_port(unsupported)
            self.assertIsNone(reserved.gettimeout())
            with socket.create_connection(reserved.getsockname(), timeout=5):
                with self.assertRaisesRegex(RuntimeError, "accepted a connection"):
                    check_reserved_port(unsupported)
            self.assertIsNone(reserved.gettimeout())

    def test_unavailable_endpoint_rejects_uncertain_results(self):
        endpoint = Mock()
        endpoint.getsockopt.side_effect = OSError(errno.EBADF, "closed")
        with self.assertRaises(OSError):
            check_reserved_port(endpoint)
        endpoint.getsockopt.side_effect = OSError(errno.ENOPROTOOPT, "unsupported")
        endpoint.getsockname.return_value = ("192.0.2.1", 30004)
        with self.assertRaisesRegex(RuntimeError, "loopback"):
            check_reserved_port(endpoint)
        endpoint.getsockname.return_value = ("127.0.0.1", 30004)
        endpoint.accept.side_effect = TimeoutError("no answer")
        with self.assertRaises(TimeoutError):
            check_reserved_port(endpoint)

    def test_control_matrix_rejects_missing_evidence_and_any_new_listener_event(self):
        with tempfile.TemporaryDirectory() as tmp:
            server = Servers(Path(tmp), "receipt")
            try:
                check_listeners(server)
                until = time.monotonic() + 2
                while len(records := read_events(server.log)) < 10 and time.monotonic() < until:
                    time.sleep(.01)
                verify_controls(records)
                self.assertEqual(len(records), 10)
                marker = {"event": "preview-boundary"}
                denied = {"event": "forbidden-connect", "route": "app", "path": "443"}
                self.assertEqual(verify_interval(records + [marker], "browser"), 0)
                self.assertEqual(verify_interval(records + [denied, marker], "native"), 1)
                for more in ([], [marker, denied], [marker, marker], [records[0], marker],
                             [{**denied, "route": "custom"}, marker], [{**denied, "path": "80"}, marker]):
                    with self.assertRaises(StepError):
                        verify_interval(records + more, "native")
                with self.assertRaises(StepError):
                    verify_interval(records + [denied, marker], "browser")
                for i, record in enumerate(records):
                    with self.subTest(row=i):
                        with self.assertRaises(StepError):
                            verify_controls(records[:i] + records[i+1:])
                        with self.assertRaises(StepError):
                            verify_controls(records + [record])
                        for field in ("route", "path", "forwarded", "event"):
                            changed = deepcopy(records)
                            changed[i][field] = "other"
                            with self.assertRaises(StepError):
                                verify_controls(changed)
                        if record["event"] == "request":
                            for field in ("auth", "cookie"):
                                changed = deepcopy(records)
                                changed[i][field] = True
                                with self.assertRaises(StepError):
                                    verify_controls(changed)
                for event in ("forbidden-connect", "stream-started", "cancelled", "request"):
                    with self.assertRaises(StepError):
                        verify_controls(records + [{"route": "origin", "path": "/slow/stream", "event": event}])
            finally:
                server.close()

    def test_files_exercise_passive_loading_even_with_an_inert_author(self):
        origin = "http://127.0.0.1:43210"
        sample = fixture_files(origin, "test")
        self.assertEqual(sample, fixture_files(origin, "test"))
        self.assertIn((origin + "/document/background.png").encode(), sample["assets/local.css"])
        for name in ("default", "custom", "none", "invalid", "security", "scripts", "slow"):
            document = sample[name + ".html"].decode()
            for suffix in ("image.png", "remote.css"):
                self.assertIn(origin + "/" + name + "/" + suffix, document)
            for target in ("assets/local.js", "assets/local.css", "assets/pixel.png", "HTML_QA", 'id="boundary"'):
                self.assertIn(target, document)
        self.assertIn(b'escape/boundary.css', sample["security.html"])
        self.assertIn(b'127.0.0.1:43210/slow/stream', sample["slow.html"])

    def test_absent_transport_capability_or_untrusted_state_is_never_a_pass(self):
        ui = focused()
        self.assertTrue(matches(ui, "native", "default"))
        self.assertFalse(matches(ui, "browser", "default"))
        self.assertFalse(matches(ui, "native", "slow"))
        for field, value in list(ui.items()):
            changed = dict(ui)
            del changed[field]
            with self.subTest(missing=field):
                self.assertFalse(matches(changed, "native", "default"))
            changed[field] = not value if type(value) is bool else (0 if value else 1)
            with self.subTest(changed=field):
                self.assertFalse(matches(changed, "native", "default"))
        closed = dict(ui, tabs=0, frames=0, closed=True)
        self.assertTrue(matches(closed, "native", None))
        for field in ("tabs", "frames", "calls", "externalOpens", "allowed", "dialog"):
            self.assertFalse(matches(dict(closed, **{field: 1}), "native", None))

    def test_system_receiver_must_exist_belong_to_this_case_and_have_no_calls(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            log = root / "browser-system-urls.log"
            manifest = root / "browser-site-fixture.json"
            source = dict(mode="native", schema="qa.browser-site.v2", systemUrlLog=str(log))
            manifest.write_text(json.dumps(source), encoding="utf8")
            with self.assertRaises(OSError):
                verify_receiver(root, "native")
            log.write_bytes(b"")
            verify_receiver(root, "native")
            for key in source:
                manifest.write_text(json.dumps({**source, key: "other"}), encoding="utf8")
                with self.assertRaises(StepError):
                    verify_receiver(root, "native")
            manifest.write_text(json.dumps(source), encoding="utf8")
            log.write_bytes(b"unrelated\n")
            with self.assertRaises(StepError):
                verify_receiver(root, "native")

    def test_native_back_and_forward_do_not_rebind_and_reopen_must_rotate(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / NATIVE
            root.mkdir()
            old = focused()
            for phase in ["default", "next", "back", "slow", "closed"]:
                (root / f"html-offline-{phase}.json").write_text(json.dumps({
                    "phase": phase, "mode": "native", "passed": True, "view": old,
                }), encoding="utf8")
            for phase in ["next", "back", "forward"]:
                check_lifecycle(root, phase, old, "native")
                for changed in (dict(owner="new"), dict(generation=4)):
                    with self.assertRaises(StepError):
                        check_lifecycle(root, phase, {**old, **changed}, "native")
            for changed in (old, dict(old, generation=4), dict(old, owner="new")):
                with self.assertRaises(StepError):
                    check_lifecycle(root, "reopened", changed, "native")
            check_lifecycle(root, "reopened", dict(old, owner="new", generation=5), "native")
            with self.assertRaises(StepError):
                check_lifecycle(root, "reopened", old, "browser")

    def test_observer_is_registered_only_for_the_exact_reviewed_phase_order(self):
        skill = Path(__file__).resolve().parents[1]
        root = skill.parents[2]
        schema = json.loads((skill / "schema/testcase.schema.json").read_text("utf8"))
        for case in [NATIVE, PARENT]:
            path, = (root / "qa-ui-auto-tests/cases").glob(f"{case}-*.yaml")
            data = yaml.safe_load(path.read_text("utf8"))
            observed = [s["assert_html_network"]["state"] for s in data["steps"] if "assert_html_network" in s]
            self.assertEqual(observed, ["offline-ready"] + ["offline-" + step for step in STATES[case]])
            self.assertTrue(set(observed) <= OBSERVATIONS)
            for name in observed:
                self.assertIn(name, json.dumps(schema))
                validate_observe({"state": name})
            # Local documents default to enabled scripts and network. Both security cases
            # must seed the offline policy in a reset profile before starting the listeners.
            self.assertEqual(data["fixtures"], ["reset_db", "offline_local_html", "browser_site", "html_network_test"])
            self.assertFalse(any("native_linux_html_origin" in s for s in data["steps"]))
        with self.assertRaises(StepError):
            validate_observe({"state": "offline-other"})

    def test_observers_record_only_command_names_and_preserve_original_transports(self):
        node = shutil.which("node")
        self.assertIsNotNone(node)
        code = r"""
const strict=require('node:assert/strict');
const calls=[];
const native=function(...args){calls.push([this,...args]);return 42};
const ipc={postMessage:native};
global.window={fetch:native,open:native,__TAURI_INTERNALS__:{},chrome:{webview:ipc}};
strict.equal(eval(process.argv[1]),true);
new Function("return " + process.argv[2]);
const passive=window.__QA_HTML_PASSIVE__;
const privateURL="http://127.0.0.1:43210/private";
const payload={request:{op:"prepare",href:privateURL,token:"PRIVATE-VALUE"}};
const body={body:JSON.stringify(payload)};
strict.equal(window.fetch("http://ipc.localhost/core_web_link",body),42);
strict.equal(calls[0][0],window);
strict.equal(calls[0][2],body);
strict.equal(ipc.postMessage({cmd:"core_web_link",payload}),42);
strict.equal(calls[1][0],ipc);
strict.equal(calls[1][1].payload,payload);
strict.equal(ipc.postMessage(JSON.stringify({cmd:"open_external_url",payload:{url:privateURL}})),42);
strict.equal(window.open(privateURL),42);
window.fetch("ipc://localhost/core_web_link",{body:JSON.stringify({request:{op:"read"}})});
ipc.postMessage({cmd:"core_web_link",payload:{request:{op:"save"}}});
ipc.postMessage({cmd:"unrelated"});
strict.equal(calls.length,7);
const report=passive.read();
strict.deepEqual(report.calls.map(x=>x.command),["core_web_link","core_web_link","open_external_url","window.open"]);
strict.equal(report.covered,true);
strict.equal(report.intact,true);
strict.equal(JSON.stringify(report).includes(privateURL),false);
strict.equal(JSON.stringify(report).includes("PRIVATE-VALUE"),false);
window.open=native;
strict.equal(passive.read().intact,false);
"""
        result = subprocess.run([node, "-e", code, INSTALL, READ], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
