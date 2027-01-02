"""Keep local module trust out of ordinary and official QA build profiles."""
import json
import os
from pathlib import Path
import unittest
from unittest.mock import patch

import native_build
import local_module_qa as local
from qa_ui_auto.local_module_environment import PINS, require_local


class LocalModulePairTests(unittest.TestCase):
    def test_runtime_profiles_never_add_local_trust_implicitly(self):
        with patch.dict(os.environ, {}, clear=True):
            for options in ({}, {"modular_release": True}, {"signed_mail": True}):
                with native_build.tauri_config_path(**options) as (_, features):
                    self.assertNotIn(local.FEATURE, features)

    def test_local_overlay_requires_pins_and_an_isolated_modular_build(self):
        with patch.dict(os.environ, {PINS: "pins"}, clear=True):
            for options in ({}, {"signed_mail": True}, {"signed_mail": True, "modular_release": True}):
                with self.assertRaises(ValueError), native_build.tauri_config_path(**options):
                    self.fail("Unexpected overlay")
            with native_build.tauri_config_path(modular_release=True) as (path, features):
                self.assertIn(local.FEATURE, features)
                config = json.loads(path.read_bytes())
                self.assertEqual(config["identifier"], "com.taomni.app.qa")
                self.assertEqual(config["build"]["features"], features)
                self.assertFalse(any(k.startswith("legacy-") for k in features))
            self.assertFalse(path.exists())

    def test_signing_and_mixed_profiles_are_rejected(self):
        for key in ("GITHUB_ACTIONS", "CI", "TAURI_CONFIG", "TAURI_SIGNING_PRIVATE_KEY",
                    "CARGO_FEATURE_QA_RELEASE_TRUST_GATES", "TAOMNI_CEF_COMPAT_PIN",
                    "TAOMNI_CEF_WORKBENCH_PIN", "TAOMNI_CEF_COMPAT_LEGACY_PIN", PINS):
            with self.subTest(key=key), self.assertRaises(ValueError):
                require_local({key: "active"})

    def test_reused_build_requires_the_same_source_and_exact_pair(self):
        record = {"identifier": native_build.QA_APP_ID, "profile": "release", "binary_sha256": "a",
                  "source_sha256": "b", "tauri_features": [local.FEATURE],
                  "build_inputs": {"environment": {PINS: "our-pins"}}}
        with patch.object(native_build, "verify_identity", return_value=record), patch.object(
                native_build, "source_identity", return_value="b"):
            self.assertEqual(local.check_core(Path("desktop"), "our-pins"), "a")
            with self.assertRaises(ValueError):
                local.check_core(Path("desktop"), "other-pins")
            for key, bad in [("source_sha256", "stale"), ("tauri_features", []),
                             ("identifier", "com.taomni.app"), ("profile", "debug")]:
                with self.subTest(key=key), patch.dict(record, {key: bad}), self.assertRaises(ValueError):
                    local.check_core(Path("desktop"), "our-pins")

    def test_unique_native_modules_only(self):
        pin = {"slug": "hello-plugin", "platform": local.platform_key()}
        with patch.dict(os.environ, {}, clear=True):
            self.assertEqual(json.loads(local.paired_environment([pin])[PINS]), [pin])
            for invalid in ([], [pin, pin], [dict(pin, slug="tao-browser")], [dict(pin, platform="foreign")]):
                with self.assertRaises(ValueError):
                    local.paired_environment(invalid)
