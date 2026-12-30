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
from signed_package import NEXT, SDK, VERSION, WINDOWLESS, manifest


def observed(action):
    row = dict(action=action, activation=sdk_bundle.initial_pointer(sdk_bundle.DISPLAY), tracked=18, exited=18, watchdog=True,
               boundToDesktop=True, entryMatched=True, cefInDesktop=False, fixtureReleased=False,
               profileLocked=True, rpcOpen=True, desktopVerified=True, unrelatedSurvived=True,
               view=dict(width=960, height=600, ownerMatched=True, viewable=True))
    if action == "kill-desktop":
        row["desktopGone"] = True
    else:
        row.update(profileReleased=True, desktopAvailable=True)
        if action == "kill-host":
            row["lossDetected"] = True
        else:
            row["closed"] = "b" * 64
    row["desktopReadPixels"] = False
    return row


class Desktop(unittest.TestCase):
    def test_sdk_manifest_commands_are_version_local(self):
        self.assertEqual(manifest(WINDOWLESS)["commands"], manifest(SDK)["commands"])
        self.assertEqual(manifest(SDK)["commands"], ["cefqa/open", "cefqa/close"])
        for key in ("permissions", "tabs", "backupPaths", "legacyTables", "vaultFixedKeys"):
            self.assertEqual(manifest(SDK)[key], [])
        for old in (VERSION, NEXT):
            self.assertEqual(manifest(old)["commands"], [])
        with self.assertRaises(ValueError):
            manifest("0.0.3")

    def test_three_distinct_actions_required(self):
        rows = [observed(k) for k in run_sdk.ACTIONS]
        valid = dict(schema=run_sdk.SCHEMA, complete=True, cleanup=True, fixtureReleased=False,
                     sandboxGatePassed=False, sdk=run_sdk.sdk_sources(), inventory=sdk_bundle.DISPLAY.inventory,
                     runs=rows)
        self.assertEqual(review.selection(valid), rows)
        for invalid in (dict(cleanup=1), dict(controls=[]), dict(fixtureReleased=True),
                        dict(sandboxGatePassed=True), dict(runs=rows[:2]), dict(runs=rows[::-1]),
                        dict(runs=[rows[0]] * 3), dict(inventory=sdk_bundle.REVIEWED), dict(sdk={})):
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
                          dict(lossDetected=action != "kill-host"), dict(tracked=3, exited=3)):
                with self.assertRaises(ValueError):
                    review.evidence({**row, **patch}, sdk_bundle.DISPLAY)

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
