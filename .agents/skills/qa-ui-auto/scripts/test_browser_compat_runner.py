"""Closed activation, input and receipt contracts for native browser comparisons."""
from __future__ import annotations

import importlib
import json
import os
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest
from unittest.mock import Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.fixtures import REGISTRY
from qa_ui_auto.fixtures import browser_compat as fixtures
from qa_ui_auto.fixtures.browser_compat.release import exchange
from qa_ui_auto.steps import StepError


def inputs(number):
    return SimpleNamespace(case_id=f"TC-BV2-COMPAT-{number:03}", cfg={"app": {"mode": "native"}},
                           fixtures=fixtures.required(number))


class ComparisonTests(unittest.TestCase):
    def test_linux_ime_keeps_pinyin_until_the_single_trusted_commit_and_restores_on_failure(self):
        from qa_ui_auto.fixtures.browser_compat import desktop_input, input_x11

        empty = dict(starts=0, updates=0, ends=0, exact=False, untrusted=0)
        preedit = dict(empty, starts=1, updates=4)
        commit = dict(preedit, ends=1, exact=True)
        for outcome, changed in (("single", {}), ("split", {"ends": 2}), ("untrusted", {"untrusted": 1}),
                                 ("wrong", {"exact": False}), ("pending", {"ends": 0}),
                                 ("duplicate-page", {}), ("missing-page", {})):
            with self.subTest(outcome=outcome):
                engine, sent, reads = "keyboard-us", [], []
                final = dict(commit, **changed, unexpected="sensitive-extra-field")

                def run(command, action, *args):
                    nonlocal engine
                    self.assertEqual(command, "fcitx5-remote")
                    self.assertEqual(action, "-s")
                    engine, = args

                def read(script):
                    self.assertEqual(script, desktop_input.IME)
                    reads.append(engine)
                    if len(reads) == 1:
                        return empty
                    return preedit if len(reads) == 2 else final

                def observe(operation, reason, seconds):
                    self.assertEqual(seconds, 4)
                    if not (operation() or operation()):
                        raise StepError(reason)

                lab = Mock()
                lab.seen.return_value = 2 if outcome == "duplicate-page" else 1
                if outcome == "missing-page":
                    lab.wait.side_effect = [None, None, StepError("missing exact")]
                io = object.__new__(desktop_input.Input)
                io.case = SimpleNamespace(lab=lab)
                io.port = object.__new__(input_x11.Backend)
                io.page = Mock(return_value="target")
                io.key = lambda window, key: sent.append((window, key))
                ctx = SimpleNamespace(session=SimpleNamespace(execute=read))
                with (patch.dict(os.environ, {"TAOMNI_QA_BROWSER_IME": "fcitx5"}),
                      patch.object(desktop_input.platform, "system", return_value="Linux"),
                      patch.object(desktop_input, "until", side_effect=observe),
                      patch.object(input_x11, "current_fcitx_engine", side_effect=lambda: engine),
                      patch.object(input_x11, "run", side_effect=run), patch.object(input_x11.time, "sleep")):
                    if outcome == "single":
                        result = io.ime(ctx, "second")
                        self.assertEqual(result, {"composition": commit, "realPageValue": True})
                        self.assertEqual(reads, ["keyboard-us", "pinyin", "pinyin", "keyboard-us"])
                        lab.wait.assert_any_call("second", "typing", seconds=4)
                        lab.wait.assert_any_call("second", "exact", seconds=8)
                    else:
                        with self.assertRaisesRegex(StepError, "host IME counters") as failed:
                            io.ime(ctx, "second")
                        self.assertNotIn("sensitive-extra-field", str(failed.exception))
                self.assertEqual(sent, [("target", key) for key in "xnihao "])
                self.assertEqual(engine, "keyboard-us")

    def test_only_cold_engines_get_the_verified_surface_startup_budget(self):
        # Counts include the ordinary same-engine waits, numbered from one.
        # Changed routes, identities and confirmed retirements need a new launch.
        cases = (
            (1, 4, 1250, ()), (2, 18, 880, (2, 3, 4)), (3, 5, 880, ()), (4, 7, 880, ()),
            (6, 2, 900, (1,)), (9, 3, 450, (2, 3)), (10, 1, 650, ()), (11, 7, 780, (2, 5)),
            (33, 5, 780, (2, 3, 4, 5)), (34, 5, 780, ()), (35, 11, 1800, ()),
        )
        prefix = '[data-testid="bv2-surface"][data-sandbox="enabled"]'
        for number, count, deadline, warm in cases:
            with self.subTest(number=number):
                path, = (ROOT / "qa-ui-auto-tests/cases").glob(f"TC-BV2-COMPAT-{number:03}-*.testcase.yaml")
                doc = yaml.safe_load(path.read_bytes())
                self.assertEqual(doc["timeout_sec"], deadline)
                # The runner records actual elapsed time per wait in step_timings.
                waits = [step["wait_for"] for step in doc["steps"] if "wait_for" in step]
                verified = [item for item in waits
                            if (item if isinstance(item, str) else item.get("selector", "")).startswith(prefix)]
                self.assertEqual(len(verified), count)
                for index, item in enumerate(verified, 1):
                    policy = "restrictedFixture" if index == 1 and number in (3, 4) else "chromeDefault"
                    selector = prefix + f'[data-transport="{policy}"]'
                    self.assertEqual(item, selector if index in warm else {"selector": selector, "timeout_sec": 80})

    def test_negative_routes_still_require_prompt_errors_and_no_direct_fallback(self):
        selector = '[data-testid="bv2-surface"][data-sandbox="enabled"][data-transport="chromeDefault"]'
        admission = {"wait_for": {"selector": selector, "timeout_sec": 80}}
        for number, expected in ((2, ["refused", "offline", "wrong"]),
                                 (34, ["refused", "offline"]), (35, ["refused", "refused"])):
            with self.subTest(number=number):
                path, = (ROOT / "qa-ui-auto-tests/cases").glob(f"TC-BV2-COMPAT-{number:03}-*.testcase.yaml")
                steps = yaml.safe_load(path.read_bytes())["steps"]
                # An error still has to appear within the default UI deadline.
                # It must be followed by the independent listener verification.
                alerts = [i for i, step in enumerate(steps)
                          if step == {"wait_for": "[data-navigation-error]"}]
                self.assertEqual([steps[i - 1] for i in alerts], [admission] * len(expected))
                self.assertEqual([steps[i + 1] for i in alerts],
                                 [{"assert_browser_compat": phase} for phase in expected])

    def test_desktop_retirement_baseline_does_not_replace_the_comparison_clock(self):
        from qa_ui_auto.fixtures.browser_compat import desktop
        for closed, retired in ((0, 0), (1, 0), (0, 1)):
            panel = {"closed": closed, "retired": retired, "session": "private-session"}
            owner = inputs(8)
            tree = SimpleNamespace(roots={"first": (Path("first"), 1)}, host=object(), proof=lambda: {"verified": True})
            clock = SimpleNamespace(monotonic=Mock(side_effect=[20.0, 20.125, 20.5]))
            with (self.subTest(closed=closed, retired=retired), tempfile.TemporaryDirectory() as raw,
                  patch.dict(os.environ, {"TAOMNI_QA_BROWSER_COMPAT": "1",
                                         "TAOMNI_QA_BROWSER_PUBLIC": "", "TAOMNI_QA_BROWSER_DIAGNOSTIC": ""}),
                  patch.object(fixtures, "time", clock), patch("platform.system", return_value="Linux"),
                  patch.object(fixtures, "Package", return_value=SimpleNamespace(descriptor={"verified": True})),
                  patch.object(desktop, "prepare"), patch.object(desktop, "sample", return_value=tree),
                  patch.object(desktop.recovery, "ready", return_value=panel),
                  patch.object(desktop, "painted", return_value={"mount": "original"})):
                owner.case_dir = raw
                case = fixtures.Comparison(owner, 8)
                case.ready.extend(owner.fixtures[1:])
                case.lab = Mock()
                ctx = SimpleNamespace(fixture_context=owner, case_dir=raw, session=Mock())
                ctx.session.execute.return_value = "tauri://localhost"
                if closed or retired:
                    with self.assertRaisesRegex(StepError, "unexpected retirement counters"):
                        case.perform(ctx, "first", False)
                    self.assertEqual(case.events, [])
                else:
                    case.perform(ctx, "first", False)
                    self.assertEqual(case.events, ["first"])
                    case.atlas = tree
                    desktop.identities(case, ctx, "identity-closed")
                    self.assertIs(case.panel, panel)
                rows = [json.loads(line) for line in case.report.read_text(encoding="utf-8").splitlines()]
                self.assertEqual([(row["phase"], row["elapsedMs"]) for row in rows],
                                 [("inputs", 125), ("first", 500)])
                self.assertNotIn("private-session", repr(rows))
                if closed or retired:
                    self.assertEqual(rows[1]["result"], {"failed": "StepError"})

    def test_unix_watchdog_must_match_the_exact_desktop_host_group_and_birth(self):
        from qa_ui_auto.fixtures.browser_compat import monitor
        from qa_ui_auto.provenance import digest_file
        desktop = Mock(pid=111)
        host = Mock(pid=222)
        host.parent.return_value = desktop
        guard = Mock(pid=333)
        guard.parent.return_value = host
        guard.children.return_value = []
        other = Mock(pid=444)
        other.parent.return_value = host
        other.exe.return_value = str(ROOT / "untrusted")
        host.children.return_value = [other, guard]
        desktop.create_time.return_value = 123.75
        argv = ["taomni-plugin-watchdog", "--plugin-watchdog", "222", "111", "123", "750000"]
        guard.cmdline.return_value = argv
        with tempfile.TemporaryDirectory() as directory, patch.object(monitor, "LINUX", False), \
             patch.object(monitor, "WINDOWS", False), patch.object(monitor, "alive", return_value=True), \
             patch.object(os, "getpgid", create=True, return_value=222) as group, \
             patch.object(os, "getsid", create=True, return_value=222):
            binary = Path(directory).resolve() / "desktop"
            binary.write_bytes(b"verified image")
            desktop.exe.return_value = guard.exe.return_value = str(binary)
            package = SimpleNamespace(binary=binary, descriptor={"coreSha256": digest_file(binary)})
            def children():
                return monitor.engine_children(package, (desktop, host))
            self.assertEqual(children(), [other])
            with self.assertRaisesRegex(StepError, "outside a leased engine tree"):
                monitor.engine_tree(package, other, {})
            for invalid in (argv[:2] + ["999"] + argv[3:], argv[:-1] + ["0"], argv + ["--extra"]):
                guard.cmdline.return_value = invalid
                with self.assertRaises(StepError):
                    children()
            guard.cmdline.return_value = argv
            group.return_value = 999
            with self.assertRaises(StepError):
                children()
            group.return_value = 222
            guard.children.return_value = [other]
            with self.assertRaises(StepError):
                children()
            guard.children.return_value = []
            host.children.return_value = [guard, guard]
            with self.assertRaises(StepError):
                children()
            host.children.return_value = [guard]
            guard.parent.return_value = other
            with self.assertRaises(StepError):
                children()
            guard.parent.return_value = host
            binary.write_bytes(b"unverified replacement")
            with self.assertRaises(StepError):
                children()

    @unittest.skipUnless(os.name == "posix", "POSIX file and descriptor identity")
    def test_linux_watchdog_requires_matching_core_writer_and_read_only_fd_three(self):
        from qa_ui_auto.fixtures.browser_compat.monitor import ownership_pipe
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            desktop, guard = Mock(pid=1), Mock(pid=2)
            for pid, fd, mode in (("1", "42", "02000001"), ("2", "3", "00")):
                base = root / pid
                (base / "fd").mkdir(parents=True)
                (base / "fdinfo").mkdir()
                (base / "fdinfo" / fd).write_text(f"flags:\t{mode}\n")
                (base / "fd" / fd).symlink_to("pipe:[501]")
            writer = root / "1/fd/pipe:[501]"
            writer.touch()
            reader = root / "2/fd/pipe:[501]"
            reader.hardlink_to(writer)
            with patch.object(Path, "iterdir", return_value=[root / "1/fd/42"]):
                ownership_pipe(desktop, guard, root)
            for path, mode in (("1/fdinfo/42", "00"), ("2/fdinfo/3", "01")):
                previous = (root / path).read_text()
                (root / path).write_text(f"flags:\t{mode}\n")
                with patch.object(Path, "iterdir", return_value=[root / "1/fd/42"]), self.assertRaises(StepError):
                    ownership_pipe(desktop, guard, root)
                (root / path).write_text(previous)
            reader.unlink()
            reader.touch()
            with patch.object(Path, "iterdir", return_value=[root / "1/fd/42"]), self.assertRaises(StepError):
                ownership_pipe(desktop, guard, root)
            (root / "1/fd/42").unlink()
            with patch.object(Path, "iterdir", return_value=[root / "1/fd/42"]), self.assertRaises(StepError):
                ownership_pipe(desktop, guard, root)

    def test_relay_preserves_exact_resolver_and_transport_switches(self):
        from qa_ui_auto.fixtures.browser_compat.monitor import check_relay_args
        for linux, ip in [(False, "127.0.0.1"), (True, "10.0.2.2")]:
            dns = f"--host-resolver-rules=EXCLUDE {ip}, MAP * ~NOTFOUND"
            flags = [dns, "--disable-quic", "--force-webrtc-ip-handling-policy=disable_non_proxied_udp"]
            check_relay_args(flags, linux)
            if linux:
                check_relay_args(dns.split() + flags[1:], True)
            for arg in [dns, "--enable-quic", "--no-proxy-server", "--proxy-server=direct://",
                        "--host-resolver-rules=EXCLUDE *", "--disable-quic=0", "--force-webrtc-ip-handling-policy=default"]:
                with self.assertRaises(StepError):
                    check_relay_args(flags + [arg], linux)

    def test_every_case_has_its_ordered_observations_and_exact_role(self):
        files = sorted((ROOT / "qa-ui-auto-tests/cases").glob("TC-BV2-COMPAT-0*-*.testcase.yaml"))
        self.assertTrue(files)
        for path in files:
            doc = yaml.safe_load(path.read_bytes())
            num = fixtures.CASES[doc["id"]]
            with self.subTest(case=num):
                self.assertEqual(doc["modes"], ["native"])
                platforms = {"Linux", "macOS"} if num == 19 else {"macOS", "Windows", "Linux"}
                self.assertEqual(set(doc["native_platforms"]), platforms)
                self.assertEqual(tuple(doc["fixtures"]), fixtures.required(num))
                for name in doc["fixtures"]:
                    self.assertIn(name, REGISTRY)
                module = importlib.import_module(fixtures.__name__ + "." + fixtures.SCENARIOS[num][0])
                actions = tuple(("!" if k == "browser_compat_action" else "") + v
                                for step in doc["steps"] for k, v in step.items()
                                if k in ("assert_browser_compat", "browser_compat_action"))
                self.assertGreater(len(actions), 2)
                self.assertEqual(actions, tuple(module.plan(num)))
                # The handler receives the bare name after Comparison.perform
                # checks the prefix. A shared name would hide one branch.
                commands = {name[1:] for name in actions if name.startswith("!")}
                self.assertEqual(commands.intersection(actions), set())

    def test_rollback_waits_for_the_reverified_store_target_before_leaving_settings(self):
        from qa_ui_auto import native_steps

        path = next((ROOT / "qa-ui-auto-tests/cases").glob("TC-BV2-COMPAT-013-*.testcase.yaml"))
        steps = yaml.safe_load(path.read_bytes())["steps"]
        restored = steps.index({"browser_compat_action": "restore-previous"})
        button = '[data-testid="module-action-rollback-tao-browser"]:enabled:not([aria-busy=true])'
        clicked = steps.index({"click": button}, restored)
        finish = steps.index({"fill": {"selector": '[data-testid="settings-search-input"]',
                                       "value": "browser proxy"}}, clicked)

        def check_store(target="0.2.1", *, failed=False, delay=12.0, visible=True):
            # A slow signature verification keeps the old 0.2.0 target disabled.
            # A refused rollback re-enables it too, so readiness alone cannot pass.
            elapsed = 0.0

            def advance(seconds):
                nonlocal elapsed
                elapsed += seconds

            def state(session, selector):
                if selector == '[data-testid="module-store-error"]':
                    return failed, failed
                if selector != button or elapsed < delay:
                    return False, False
                return True, visible

            clock = SimpleNamespace(time=lambda: elapsed, monotonic=lambda: elapsed, sleep=advance)
            ctx = SimpleNamespace(session=Mock())
            ctx.session.text.side_effect = lambda sel: (
                f"Rollback to {target}" if state(ctx.session, sel)[0] else "Rollback to 0.2.0")
            with (patch.object(native_steps, "time", clock),
                  patch.object(native_steps, "observe_element_state", state)):
                for step in steps[clicked + 1:finish]:
                    (verb, args), = step.items()
                    getattr(native_steps, "_do_" + verb)(ctx, args)
            self.assertGreaterEqual(elapsed, delay)

        check_store()
        for options in ({"target": "0.2.0"}, {"target": "0.2.10"}, {"failed": True},
                        {"delay": float("inf")}, {"visible": False}):
            with self.subTest(options=options), self.assertRaises(StepError):
                check_store(**options)

    def test_distinct_public_and_diagnostic_opt_ins_are_not_interchangeable(self):
        for n in fixtures.SCENARIOS:
            for auth in ([], ["PUBLIC"], ["DIAGNOSTIC"], ["PUBLIC", "DIAGNOSTIC"]):
                expected = ["PUBLIC"] if n == 12 else ["DIAGNOSTIC"] if n in (6, 7) else []
                with self.subTest(n=n, auth=auth), patch.dict(os.environ, {
                    "TAOMNI_QA_BROWSER_" + key: "1" for key in ["COMPAT", *auth]
                }, clear=True):
                    if auth == expected:
                        self.assertEqual(fixtures.authorized(inputs(n)), n)
                    else:
                        with self.assertRaises(StepError):
                            fixtures.authorized(inputs(n))
        with patch.dict(os.environ, {"TAOMNI_QA_BROWSER_PUBLIC": "1"}, clear=True), \
                self.assertRaises(StepError):
            fixtures.authorized(inputs(12))

    def test_actions_cannot_be_replayed_as_an_observation_or_before_a_receipt(self):
        with tempfile.TemporaryDirectory() as raw, patch.dict(os.environ, {
            "TAOMNI_QA_BROWSER_COMPAT": "1", "TAOMNI_QA_BROWSER_PUBLIC": "1"
        }, clear=True):
            instance = fixtures.Comparison.__new__(fixtures.Comparison)
            owner = instance.owner = inputs(12)
            instance.number = 12
            instance.ready = owner.fixtures[1:]
            instance.case_dir = Path(raw).resolve()
            instance.plan = ("observed", "!interrupt")
            instance.events = []
            instance.module = Mock()
            ctx = SimpleNamespace(fixture_context=owner, case_dir=raw, session=Mock())
            with patch("platform.system", return_value="Linux"):
                ctx.session.execute.return_value = "tauri://localhost"
                with self.assertRaises(StepError):
                    instance.perform(ctx, "interrupt", True)
                instance.events.append("observed")
                with self.assertRaises(StepError):
                    instance.perform(ctx, "interrupt", False)
                with self.assertRaises(StepError):
                    instance.perform(ctx, "observed", False)
            instance.module.run.assert_not_called()

    def test_a_replacement_path_is_not_a_repair_target(self):
        with tempfile.TemporaryDirectory() as raw:
            path = Path(raw).resolve() / "file"
            path.write_bytes(b"abc")
            info = path.stat()
            key = info.st_dev, info.st_ino
            exchange(path, b"abc", b"!bc", key)
            path.rename(path.with_suffix(".saved"))
            path.write_bytes(b"!bc")
            with self.assertRaises(StepError):
                exchange(path, b"!bc", b"abc", key)
            self.assertEqual(path.read_bytes(), b"!bc")


class DisplayTest(unittest.TestCase):
    def test_compositor_requires_visible_xdg_shell_and_measured_client_area(self):
        from qa_ui_auto.fixtures.browser_compat.input_wayland import views, client_rect
        node = {"shell": "xdg_shell", "pid": 42, "visible": True,
                "rect": {"x": 20, "y": 30}, "window_rect": {"x": 0, "y": 2, "width": 900, "height": 700}}
        tree = {"nodes": [dict(node, shell="xwayland"), dict(node, visible=False)],
                "floating_nodes": [{"nodes": [node]}]}
        self.assertEqual(list(views(tree)), [node])
        self.assertEqual(client_rect(node), (20, 32, 900, 700))
        node["rect"]["y"] = 400
        with self.assertRaises(StepError):
            client_rect(node)

    def test_gpu_ozone_confirmation_is_not_inferred_from_a_wayland_environment(self):
        from qa_ui_auto.fixtures.browser_compat.posix_metrics import verify_display
        for backend, ozone in (("wayland", "wayland"), ("xwayland", "x11"), ("x11", "x11")):
            args = ["--ozone-platform=" + ozone]
            self.assertEqual(verify_display(args, backend), {"seat": backend, "ozone": ozone})
            for bad in ([], args * 2, ["--ozone-platform=headless"], ["--ozone-platform=auto"]):
                with self.assertRaises(StepError):
                    verify_display(bad, backend)


class WindowsOwnershipTests(unittest.TestCase):
    def test_windows_shutdown_requires_original_browser_handle_and_zero_status(self):
        from qa_ui_auto.fixtures.browser_compat.windows_identity import ExitWitness, confirmed_exits

        def sample(status):
            witness = ExitWitness.__new__(ExitWitness)
            witness.handle = Mock()
            witness.handle.exit_code.return_value = status
            witness.release = Mock(alive=True)
            return witness

        roots = {"root": {"browser": 1}}
        witness = sample(0)
        self.assertEqual(confirmed_exits({"root": witness}, roots), {"windowsExit": {"observed": 1, "exitCode": 0}})
        witness.release.assert_called_once()
        for statuses in [{}, {"stale": sample(0)}, {"root": sample(1)}, {"root": sample(None)}]:
            with self.assertRaises(StepError):
                confirmed_exits(statuses, roots)
        with self.assertRaises(StepError):
            confirmed_exits({"root": sample(0)}, {"root": {"browser": 2}})

    def test_windows_tree_requires_exact_marker_base_generation_and_unique_profile(self):
        import json
        import uuid
        from qa_ui_auto.fixtures.browser_compat import windows_identity as win

        with tempfile.TemporaryDirectory() as raw:
            parent = Path(raw).resolve()
            owner, generation = uuid.uuid4(), str(uuid.uuid4())
            root = parent / ("TaomniCefQA-" + owner.hex)
            root.mkdir()
            marker = root / ".taomni-runtime-owner"
            primary = parent / "data"
            private = primary / "volatile" / str(uuid.uuid4())
            roots = {1: (primary, None), 2: (private, None)}
            record = {"owner": str(owner), "generation": generation, "marker": "second",
                      "base": "engine", "launch": "work", "container": "empty"}
            identities = {root: "engine", root / "launch": "work",
                          primary / ".cef-owner": "first", private / ".cef-owner": "second"}
            with patch.object(win, "file_key", side_effect=lambda path, _: identities[path]):
                marker.write_text(json.dumps(record))
                self.assertEqual(win.bind(root, roots, generation), 2)
                for field in ["base", "launch", "generation", "owner", "marker"]:
                    with self.subTest(field=field), self.assertRaises(StepError):
                        marker.write_text(json.dumps({**record, field: str(uuid.uuid4())}))
                        win.bind(root, roots, generation)
                marker.write_text(json.dumps(record))
                identities[primary / ".cef-owner"] = "second"
                with self.assertRaises(StepError):
                    win.bind(root, roots, generation)

    def test_windows_diagnostic_and_ordinary_token_receipts_are_not_interchangeable(self):
        from dataclasses import replace
        from qa_ui_auto.fixtures.browser_compat.windows_identity import Token, evidence

        host = Token(b"user", b"logon", 1, 8192, False, False, False, False)
        self.assertEqual(evidence(host, host, "browser", False), "browser-owner")
        for role in ["renderer", "gpu", "network", "storage"]:
            self.assertEqual(evidence(host, host, role, True), "interactive-unsandboxed")
            with self.assertRaises(StepError):
                evidence(host, host, role, False)
        for changes in [dict(container=True), dict(restricted=True), dict(ui_access=True),
                        dict(logon=b"other"), dict(session=2), dict(user=b"other"), dict(elevated=True)]:
            with self.subTest(changes=list(changes)), self.assertRaises(StepError):
                evidence(replace(host, **changes), host, "renderer", True)
        network = replace(host, level=4096, container=True)
        renderer = replace(host, level=0, restricted=True)
        self.assertEqual(evidence(network, host, "network", False), "low-appcontainer")
        self.assertEqual(evidence(renderer, host, "renderer", False), "restricted")
        for token, role in [(network, "renderer"), (renderer, "network"), (network, "gpu")]:
            with self.assertRaises(StepError):
                evidence(token, host, role, False)
        for role in ("audio", "video", "zygote"):
            with self.assertRaises(StepError):
                evidence(host, host, role, True)


if __name__ == "__main__":
    unittest.main()
