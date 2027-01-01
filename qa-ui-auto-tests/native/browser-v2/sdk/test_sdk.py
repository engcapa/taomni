"""Negative and routing contracts for the separate SDK control."""
from __future__ import annotations

import json
import os
from pathlib import Path
import tempfile
import unittest

import host_build
import review_sdk as review
import run_sdk
import sdk_bundle
from installer_binary import PREFIX
from signed_package import CPU_VIEW, NEXT, SDK, VERSION, WINDOWLESS, manifest


def observed(action):
    row = dict(action=action, activation=sdk_bundle.initial_pointer(sdk_bundle.DISPLAY), tracked=18, exited=18, watchdog=True,
               boundToDesktop=True, entryMatched=True, cefInDesktop=False, fixtureReleased=False,
               profileLocked=True, rpcOpen=True, desktopVerified=True, unrelatedSurvived=True,
               view=dict(width=960, height=600, ownerMatched=True, viewable=True))
    if action == "kill-desktop":
        row["desktopGone"] = True
    else:
        row.update(profileReleased=True, desktopAvailable=True)
        if action in run_sdk.LOSSES:
            row["lossDetected"] = True
            if action == "kill-engine":
                row["died"] = "d" * 64
        else:
            row["closed"] = "b" * 64
    row["desktopReadPixels"] = False
    return row


class Desktop(unittest.TestCase):
    def test_sdk_manifest_commands_are_version_local(self):
        self.assertEqual(manifest(CPU_VIEW)["commands"], manifest(SDK)["commands"])
        self.assertEqual(manifest(WINDOWLESS)["commands"], manifest(SDK)["commands"])
        self.assertEqual(manifest(SDK)["commands"], ["cefqa/open", "cefqa/close"])
        for key in ("permissions", "tabs", "backupPaths", "legacyTables", "vaultFixedKeys"):
            self.assertEqual(manifest(SDK)[key], [])
        for old in (VERSION, NEXT):
            self.assertEqual(manifest(old)["commands"], [])
        with self.assertRaises(ValueError):
            manifest("0.0.3")

    def test_software_compositor_is_bound_to_its_signed_osr_build(self):
        angle = {"sdkHost": {"windowless": {}, "flags": ["qa_windowless"]}}
        cpu = {"sdkHost": {"windowless": {}, "flags": ["qa_windowless", "qa_cpu_view"]}}
        self.assertEqual(sdk_bundle.version(angle), WINDOWLESS)
        self.assertEqual(sdk_bundle.version(cpu), CPU_VIEW)
        with self.assertRaises(ValueError):
            sdk_bundle.version({"sdkHost": {"flags": ["qa_cpu_view"]}})
        pins = (sdk_bundle.DISPLAY, sdk_bundle.OFFSCREEN, sdk_bundle.CPU)
        for name in ("inventory", "archive", "version", "mode"):
            self.assertEqual(len({getattr(p, name) for p in pins}), 3)
        for pin in pins:
            row = dict(observed("close"), desktopReadPixels=pin != sdk_bundle.DISPLAY,
                       activation=sdk_bundle.initial_pointer(pin))
            review.evidence(row, pin)
            for other in pins:
                if other != pin:
                    with self.assertRaises(ValueError):
                        review.evidence(row, other)

    def test_five_distinct_actions_required(self):
        rows = [observed(k) for k in run_sdk.ACTIONS]
        valid = dict(schema=run_sdk.SCHEMA, complete=True, cleanup=True, fixtureReleased=False,
                     sandboxGatePassed=False, sdk=run_sdk.sdk_sources(), inventory=sdk_bundle.DISPLAY.inventory,
                     runs=rows)
        self.assertEqual(len(rows), 5)
        self.assertEqual(review.selection(valid), rows)
        for invalid in (dict(cleanup=1), dict(controls=[]), dict(fixtureReleased=True),
                        dict(sandboxGatePassed=True), dict(runs=rows[:2]), dict(runs=rows[::-1]),
                        dict(runs=rows[:1] + rows[2:]), dict(runs=[rows[0]] * len(rows)), dict(inventory=sdk_bundle.REVIEWED), dict(sdk={})):
            with self.assertRaises(ValueError):
                review.selection({**valid, **invalid})

    def test_loss_and_close_are_not_interchangeable(self):
        for action in run_sdk.ACTIONS:
            row = observed(action)
            review.evidence(row, sdk_bundle.DISPLAY)
            with self.assertRaises(ValueError):
                review.evidence(row, sdk_bundle.OFFSCREEN)
            with self.assertRaises(ValueError):
                review.evidence({**row, "desktopReadPixels": True}, sdk_bundle.OFFSCREEN)
            osr = dict(row, desktopReadPixels=True, activation=sdk_bundle.initial_pointer(sdk_bundle.OFFSCREEN))
            review.evidence(osr, sdk_bundle.OFFSCREEN)
            for patch in (dict(profileLocked=False), dict(desktopVerified=False), dict(rpcOpen=1), dict(watchdog=False),
                          dict(cefInDesktop=True), dict(exited=17), dict(boundToDesktop=False),
                          dict(unrelatedSurvived=False), dict(entryMatched=False), dict(activation=""),
                          dict(fixtureReleased=True), dict(desktopGone=action != "kill-desktop"),
                          dict(profileReleased=action == "kill-desktop"), dict(lost="x"),
                          dict(lossDetected=action not in run_sdk.LOSSES), dict(tracked=3, exited=3)):
                with self.assertRaises(ValueError):
                    review.evidence({**row, **patch}, sdk_bundle.DISPLAY)

    def test_cycle_requires_two_clean_lifetimes_and_one_desktop(self):
        first = dict(observed("cycle"), blank="a" * 64)
        second = dict(observed("close"), blank="c" * 64, closed="d" * 64)
        good = dict(first, reopened=second)
        self.assertEqual(review.attempts(good, sdk_bundle.DISPLAY), (good, second))
        for broken in (first, dict(good, action="close"), dict(good, lossDetected=True),
                       dict(good, reopened=dict(second, action="cycle")),
                       dict(good, reopened=dict(second, view=dict(first["view"], width=980))),
                       dict(good, reopened=dict(second, blank=first["blank"])),
                       dict(good, reopened=dict(second, closed=first["closed"])),
                       dict(good, reopened=dict(second, profileReleased=False))):
            with self.assertRaises(ValueError):
                review.attempts(broken, sdk_bundle.DISPLAY)

    def test_engine_loss_has_a_distinct_lifetime_and_terminal_record(self):
        lost = dict(observed("kill-engine"), blank="a" * 64)
        terminal = dict(observed("close"), blank="b" * 64)
        both = dict(lost, reopened=terminal)
        self.assertEqual(review.attempts(both, sdk_bundle.DISPLAY), (both, terminal))
        for record in (lost, dict(both, action="kill-host"), dict(both, died="wrong"),
                       dict(both, closed="c" * 64), dict(both, reopened=dict(terminal, died=lost["died"])),
                       {k: v for k, v in both.items() if k != "died"}):
            with self.assertRaises(ValueError):
                review.attempts(record, sdk_bundle.DISPLAY)

    def test_host_loss_requires_one_fresh_close_on_the_same_desktop(self):
        first = dict(observed("kill-host"), blank="a" * 64)
        second = dict(observed("close"), blank="c" * 64)
        both = dict(first, reopened=second)
        self.assertEqual(review.attempts(both, sdk_bundle.DISPLAY), (both, second))
        for row in (first, dict(first, reopened=None), dict(second, reopened=first),
                    dict(observed("kill-desktop"), reopened=second)):
            with self.assertRaises(ValueError):
                review.attempts(row, sdk_bundle.DISPLAY)
        for patch in (dict(action="kill-host"), dict(view=dict(second["view"], width=960 + 1)),
                      dict(blank=first["blank"]), dict(activation="x"), dict(exited=0),
                      dict(reopened=second), dict(profileReleased=False), dict(desktopLog="x")):
            with self.assertRaises(ValueError):
                review.attempts(dict(first, reopened=dict(second, **patch)), sdk_bundle.DISPLAY)

    def test_retire_only_private_dead_session_files_after_loss(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            state = root / "input/state"
            dest = root / "retired"
            state.mkdir(mode=0o700, parents=True)
            for name in ("home", "config", "cache", "data", "xdg", "profile"):
                (state / name).mkdir()
            for name in ("blank.png", "blank.json", "cef.log", "windowless.bgra"):
                (state / name).write_bytes(b"test")
            expected = run_sdk.digest(state / "blank.json")
            for name in ("closed.json", "lost.json", "died.json", "extra", "refused.json"):
                with tempfile.TemporaryDirectory(dir=root) as rejected:
                    other = Path(rejected) / "input/state"
                    import shutil
                    shutil.copytree(state, other)
                    (other / name).touch()
                    with self.assertRaises(ValueError):
                        run_sdk.retire(other, Path(rejected) / "retired", expected)
                    self.assertTrue((other / "blank.json").is_file())
            with tempfile.TemporaryDirectory(dir=root) as cycle:
                tmp = Path(cycle)
                other = tmp / "input/state"
                moved = tmp / "retired"
                shutil.copytree(state, other)
                (other / "closed.json").write_bytes(b"clean")
                receipt = run_sdk.digest(other / "closed.json")
                with self.assertRaises(ValueError):
                    run_sdk.retire(other, moved, expected, died=receipt, closed=receipt)
                self.assertFalse(moved.exists())
                run_sdk.retire(other, moved, expected, closed=receipt)
                self.assertEqual(run_sdk.digest(moved / "closed.json"), receipt)
                self.assertFalse(any(other.iterdir()))
            with tempfile.TemporaryDirectory(dir=root) as copy:
                other = Path(copy) / "input/state"
                backup = Path(copy) / "retired"
                shutil.copytree(state, other)
                terminal = other / "died.json"
                terminal.write_bytes(b"terminal")
                sha = run_sdk.digest(terminal)
                run_sdk.retire(other, backup, expected, died=sha)
                self.assertEqual(run_sdk.digest(backup / "died.json"), sha)
                self.assertFalse(any(other.iterdir()))
            with self.assertRaises(ValueError):
                run_sdk.retire(state, dest, "0" * 64)
            with self.assertRaises(ValueError):
                run_sdk.retire(state, root / "recovery", expected)
            self.assertFalse(dest.exists())
            run_sdk.retire(state, dest, expected)
            self.assertFalse(any(state.iterdir()))
            self.assertEqual(run_sdk.digest(dest / "blank.json"), expected)
            with self.assertRaises(ValueError):
                run_sdk.retire(state, dest, expected)

    def test_installer_output_must_belong_to_sdk(self):
        text = (f"running 1 test\ntest {PREFIX}install_sdk_candidate ... "
                f"TAOMNI_CEF_QA_ACTIVATED {sdk_bundle.DISPLAY.archive}\nok\n"
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n")
        review.install_log(text, "install", sdk_bundle.DISPLAY)
        with self.assertRaises(ValueError):
            review.install_log(text, "install", sdk_bundle.OFFSCREEN)
        for invalid in (text.replace("sdk", "signed"), text + text, text + "TAOMNI_CEF_QA_OTHER\n",
                        text.replace(sdk_bundle.DISPLAY.archive, sdk_bundle.DISPLAY.inventory)):
            with self.assertRaises(ValueError):
                review.install_log(invalid, "install", sdk_bundle.DISPLAY)
        with self.assertRaises(ValueError):
            review.install_log(text, "remove", sdk_bundle.DISPLAY)


class Archives(unittest.TestCase):
    def test_require_unique_cargo_outputs_and_known_sdk_link(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            deps = root / "release/deps"
            deps.mkdir(parents=True)
            rows = []
            for name in host_build.CRATES:
                path = deps / f"lib{name}-0123456789abcdef.rlib"
                path.touch(mode=0o600)
                if name == "taomni_plugin_sdk":
                    path = path.parent.parent / "libtaomni_plugin_sdk.rlib"
                    os.link(deps / "libtaomni_plugin_sdk-0123456789abcdef.rlib", path)
                source = host_build.CARGO / "crates" / name.replace("_", "-") / "Cargo.toml"
                rows.append(json.dumps(dict(reason="compiler-artifact", target={"name": name},
                                            filenames=[str(path)], manifest_path=str(source))).encode())
            correct = b"\n".join(rows)
            libs = host_build.select(correct, root)
            self.assertEqual(set(libs), set(host_build.CRATES))
            for invalid in (b"\n".join(rows[:-1]), correct + b"\n" + rows[-1],
                            correct.replace(b"taomni-plugin-api", b"other-plugin-api")):
                with self.assertRaises(ValueError):
                    host_build.select(invalid, root)
            os.link(libs["taomni_plugin_sdk"], root / "extra")
            with self.assertRaises(ValueError):
                host_build.select(correct, root)


if __name__ == "__main__":
    unittest.main()
