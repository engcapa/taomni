import unittest

from qa_ui_auto.dev_contract import evaluate, is_product_path, is_unit_test_path


class DevelopmentContractTests(unittest.TestCase):
    def test_product_change_without_case_is_advisory(self):
        result = evaluate(
            ["src-tauri/src/windowing/thread_delivery.rs"],
            case_ids={"TC-001"},
            policy_ids={"TC-001"},
        )
        self.assertTrue(result["ok"])
        self.assertEqual(len(result["warnings"]), 1)

    def test_desktop_ui_requires_a_rule_mapped_case(self):
        for path in ("src/components/editor/CodeWorkspaceTab.tsx",
                     "src-tauri/crates/taomni-plugin-api/frontend/ui/ModalSurface.tsx",
                     "src-tauri/plugins/mail/renderer/client/mail.css"):
            with self.subTest(path=path):
                result = evaluate([path], case_ids={"TC-001"}, policy_ids={"TC-001"})
                self.assertFalse(result["ok"])
                self.assertIn("UI-STANDARD", result["errors"][0])

    def test_case_change_with_matching_catalog_is_clean(self):
        result = evaluate(
            [
                "src/components/editor/CodeWorkspaceTab.tsx",
                "qa-ui-auto-tests/cases/TC-EXPLORER-012-explorer-rail-only-layout.testcase.yaml",
            ],
            case_ids={"TC-001", "TC-NEW"},
            policy_ids={"TC-001", "TC-NEW"},
        )
        self.assertTrue(result["ok"])
        self.assertEqual(result["warnings"], [])

    def test_catalog_drift_is_an_error(self):
        result = evaluate(
            ["qa-ui-auto-tests/cases/TC-NEW.testcase.yaml"],
            case_ids={"TC-001", "TC-NEW"},
            policy_ids={"TC-001"},
        )
        self.assertFalse(result["ok"])
        self.assertIn("new=['TC-NEW']", result["errors"][0])

    def test_plugin_renderer_unit_files_are_classified_separately(self):
        tests = [
            "src-tauri/plugins/tao-browser/renderer/Workbench.test.tsx",
            "src-tauri/plugins/tao-browser/renderer/channel.test.ts",
            "src-tauri/plugins/mail/renderer/client/inbox.test.jsx",
            "src-tauri/plugins/mail/renderer/client/folders.test.js",
        ]
        result = evaluate(tests, case_ids={"TC-001"}, policy_ids={"TC-001"})
        self.assertTrue(result["ok"])
        self.assertEqual(result["unit_paths"], tests)
        self.assertEqual(result["product_paths"], [])

    def test_renderer_unit_does_not_exempt_a_desktop_change_or_catalog_drift(self):
        path = "src-tauri/plugins/tao-browser/renderer/Workbench.test.tsx"
        for product in ("src-tauri/plugins/tao-browser/renderer/Workbench.tsx",
                        "src-tauri/plugins/mail/renderer/client/mail.css",
                        "src-tauri/plugins/mail/renderer/client/test.tsx",
                        "src-tauri/plugins/mail/assets/fixture.test.tsx"):
            with self.subTest(product=product):
                result = evaluate([path, product], case_ids={"TC-001"}, policy_ids={"TC-001"})
                self.assertFalse(result["ok"])
                self.assertIn("UI-STANDARD", result["errors"][0])
                self.assertEqual(result["product_paths"], [product])
        drift = evaluate([path], case_ids={"TC-001"}, policy_ids=set())
        self.assertFalse(drift["ok"])
        self.assertIn("catalog", drift["errors"][0])

    def test_tests_are_not_product_files(self):
        self.assertFalse(is_product_path("src/components/editor/CodeWorkspaceTab.test.tsx"))
        self.assertTrue(is_unit_test_path("src/components/editor/CodeWorkspaceTab.test.tsx"))
        self.assertFalse(is_product_path("docs-feature/code-workspace-idea-parity/index.md"))


if __name__ == "__main__":
    unittest.main()
