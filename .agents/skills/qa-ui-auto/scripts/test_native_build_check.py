"""A cheap build preflight must retain all binary reuse checks."""
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import native_build


class BuildCheckTest(unittest.TestCase):
    def test_release_optimization_changes_invalidate_binary_reuse(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "taomni"
            binary.write_bytes(b"isolated fake binary, never executed")
            with patch.object(native_build, "source_identity", return_value="source"), \
                 patch.object(native_build, "recipe_identity", return_value="recipe"), \
                 patch.object(native_build.subprocess, "check_output", return_value="tool"), \
                 patch.object(native_build.platform, "system", return_value="Linux"), \
                 patch.object(native_build, "qa_binary", return_value=binary):
                original = native_build.build_inputs(release=True, env={})
                native_build.identity_path(binary).write_text(json.dumps({
                    "identifier": native_build.QA_APP_ID,
                    "binary_sha256": native_build.binary_digest(binary), "build_inputs": original,
                }), encoding="utf-8")
                self.assertTrue(native_build.check_build(inputs=original)["reusable"])
                for name, value in (("LTO", "thin"), ("CODEGEN_UNITS", "1"), ("OPT_LEVEL", "s"), ("STRIP", "symbols")):
                    changed = native_build.build_inputs(release=True, env={f"CARGO_PROFILE_RELEASE_{name}": value})
                    result = native_build.check_build(inputs=changed)
                    self.assertFalse(result["reusable"])
                    self.assertEqual(result["changed_inputs"], ["environment"])

    def test_signed_mail_overlay_stays_in_a_file_for_windows_command_shims(self):
        original = json.loads(native_build.QA_CONFIG.read_text(encoding="utf-8"))
        with native_build.tauri_config_path(signed_mail=True) as (path, features):
            overlay = json.loads(path.read_text(encoding="utf-8"))
            self.assertNotEqual(path, native_build.QA_CONFIG)
            self.assertEqual(overlay["build"]["features"], features)
            self.assertEqual(
                features,
                [feature for feature in original["build"]["features"] if not feature.startswith("legacy-mail-")],
            )
            self.assertEqual(overlay["build"]["beforeBuildCommand"], original["build"]["beforeBuildCommand"])
        self.assertFalse(path.exists())
        self.assertEqual(json.loads(native_build.QA_CONFIG.read_text(encoding="utf-8")), original)

    def test_modular_release_has_no_legacy_features_and_its_own_recipe(self):
        options = native_build.module_build_options(["signed-mail", "modular-release"])
        self.assertEqual(options, {"signed_mail": False, "modular_release": True, "rdp_probe": False})
        with native_build.tauri_config_path(**options) as (path, features):
            overlay = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(overlay["identifier"], native_build.QA_APP_ID)
            self.assertEqual(overlay["build"]["features"], features)
            self.assertFalse(any(feature.startswith("legacy-") for feature in features))
        recipe = native_build.recipe_identity(**options)
        self.assertNotIn(recipe, [native_build.recipe_identity(), native_build.recipe_identity(signed_mail=True)])

    def test_check_never_builds_and_reports_changed_inputs_without_values(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "taomni.exe"
            binary.write_bytes(b"isolated fake binary, never executed")
            inputs = {"source_sha256": "source", "environment": {"NODE_ENV": "production"}}
            record = {"identifier": native_build.QA_APP_ID, "binary_sha256": native_build.binary_digest(binary),
                      "build_inputs": inputs, "build_duration_sec": 123}
            record_path = native_build.identity_path(binary)
            record_path.write_text(json.dumps(record), encoding="utf-8")
            original = record_path.read_bytes()
            with patch.object(native_build, "qa_binary", return_value=binary), \
                 patch.object(native_build.platform, "system", return_value="Linux"), \
                 patch.object(native_build, "build_inputs", return_value=inputs), \
                 patch.object(native_build.subprocess, "run") as compile_process, \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(native_build.main(["--check"]), 0)
                inputs = dict(inputs, environment={"NODE_ENV": "development"})
                result = native_build.check_build(inputs=inputs)
                self.assertFalse(result["reusable"])
                self.assertEqual(result["changed_inputs"], ["environment"])
                self.assertEqual(result["recorded_build_duration_sec"], 123)
                compile_process.assert_not_called()
            self.assertEqual(record_path.read_bytes(), original)

    def test_missing_or_replaced_binary_cannot_be_reused(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "taomni"
            with patch.object(native_build, "qa_binary", return_value=binary), \
                 patch.object(native_build, "build_inputs") as inputs, \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(native_build.main(["--check"]), 1)
                binary.write_bytes(b"changed binary")
                native_build.identity_path(binary).write_text(json.dumps({
                    "identifier": native_build.QA_APP_ID, "binary_sha256": "wrong"}))
                self.assertEqual(native_build.main(["--check"]), 1)
                inputs.assert_not_called()

    def test_missing_input_is_not_equivalent_to_recorded_null(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "taomni"
            binary.write_bytes(b"fake binary, never executed")
            native_build.identity_path(binary).write_text(json.dumps({
                "identifier": native_build.QA_APP_ID,
                "binary_sha256": native_build.binary_digest(binary),
                "build_inputs": {"source_sha256": "source", "optional": None},
            }), encoding="utf-8")
            with patch.object(native_build, "qa_binary", return_value=binary), \
                 patch.object(native_build.platform, "system", return_value="Linux"):
                result = native_build.check_build(inputs={"source_sha256": "source"})
            self.assertFalse(result["reusable"])
            self.assertEqual(result["changed_inputs"], ["optional"])

    def test_windows_build_reuse_requires_the_matching_helper(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "taomni.exe"
            binary.write_bytes(b"qa app")
            helper = binary.with_name("sockscap-helper.exe")
            helper.write_bytes(b"qa helper")
            vnc_key_helper = binary.with_name("taomni-vnc-key-helper.exe")
            vnc_key_helper.write_bytes(b"qa vnc key helper")
            inputs = {"source_sha256": "source"}
            record = {"identifier": native_build.QA_APP_ID, "binary_sha256": native_build.binary_digest(binary),
                      "build_inputs": inputs}
            path = native_build.identity_path(binary)
            path.write_text(json.dumps(record), encoding="utf-8")
            with patch.object(native_build, "qa_binary", return_value=binary), \
                 patch.object(native_build.platform, "system", return_value="Windows"):
                self.assertIn("identity missing", native_build.check_build(inputs=inputs)["reason"])
                record["sockscap_helper_sha256"] = native_build.binary_digest(helper)
                path.write_text(json.dumps(record), encoding="utf-8")
                self.assertIn("taomni-vnc-key-helper identity missing",
                              native_build.check_build(inputs=inputs)["reason"])
                record["vnc_key_helper_sha256"] = native_build.binary_digest(vnc_key_helper)
                path.write_text(json.dumps(record), encoding="utf-8")
                self.assertTrue(native_build.check_build(inputs=inputs)["reusable"])
                vnc_key_helper.write_bytes(b"stale vnc key helper")
                self.assertIn("taomni-vnc-key-helper differs",
                              native_build.check_build(inputs=inputs)["reason"])
                vnc_key_helper.write_bytes(b"qa vnc key helper")
                helper.write_bytes(b"stale helper")
                self.assertIn("helper differs", native_build.check_build(inputs=inputs)["reason"])
                helper.unlink()
                self.assertFalse(native_build.check_build(inputs=inputs)["reusable"])

    def test_stable_platform_and_reusable_cache_key_exclude_kernel_patch_and_include_recipe(self):
        with patch.object(native_build, "source_identity", return_value="a" * 64), \
             patch.object(native_build, "recipe_identity", return_value="b" * 64):
            key = native_build.reusable_cache_key(
                platform_key="linux", arch="X64", runner="ubuntu-22.04", profile="release",
            )
            self.assertEqual(
                key,
                f"runtime-reuse-v1-linux-x64-ubuntu-22.04-release-{'a' * 16}-{'b' * 16}",
            )
            other = native_build.reusable_cache_key(
                platform_key="linux", arch="X64", runner="ubuntu-22.04", profile="release",
            )
            self.assertEqual(key, other)
        with patch.object(native_build.platform, "platform", return_value="Linux-6.8.0-999-azure"), \
             patch.object(native_build.platform, "system", return_value="Windows"), \
             patch.object(native_build.platform, "machine", return_value="AMD64"):
            self.assertEqual(native_build.stable_platform(), "Windows-amd64")


if __name__ == "__main__":
    unittest.main()
