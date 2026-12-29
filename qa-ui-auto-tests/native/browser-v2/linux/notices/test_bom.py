"""Synthetic checks for the isolated Linux file and DT_NEEDED inventory."""
from __future__ import annotations

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from jsonschema import ValidationError
from referencing.exceptions import Unresolvable

from distribution import LIBRARIES, canonical
from notices import bom, check_bom
from runtime_image import CLIENT, EXECUTABLES, HOST, IMAGES


ENTRY = {"bytes": 13, "sha256": "f" * 64}
SCHEMA = {
    "$id": "https://example.invalid/bom",
    "type": "object",
    "required": ["bomFormat"],
    "properties": {"bomFormat": {"const": "CycloneDX"}},
}


class ComponentTests(unittest.TestCase):
    def setUp(self):
        self.paths = {name: "Release/" + name for name in LIBRARIES}
        self.paths.update({name: "Resources/" + name for name in ("locales/a.pak", "locales/b.pak")})
        self.sdk = {source: ENTRY for source in self.paths.values()}
        self.images = {
            name: {"needed": ["libc.so.6"], "glibc": "2.34", "runpath": []}
            for name in IMAGES
        }
        self.images[CLIENT]["needed"].append("libcef.so")
        self.images[CLIENT]["runpath"].append("$ORIGIN")
        self.record = {
            "files": {name: ENTRY for name in [*self.paths, *EXECUTABLES]},
            "images": self.images,
            "compiler": {"version": "14.2.0", "tools": {
                bom.CXX: "a" * 64, "/usr/bin/ld": "b" * 64,
            }},
            "sources": {"client.cc": "c" * 64, "host.cc": "d" * 64},
        }

    def generate(self) -> dict:
        return bom.build_document(self.record, self.sdk, self.paths, "e" * 64)

    def test_each_shipped_path_has_its_own_component_even_for_equal_bytes(self):
        document = self.generate()
        components = {item["bom-ref"]: item for item in document["components"]}
        self.assertEqual(len(components), len(document["components"]))
        bundled = {ref for ref, node in components.items() if node["group"] == bom.FILE_GROUP}
        self.assertEqual(bundled, {"runtime/" + name for name in self.record["files"]})
        self.assertEqual(set(document["dependencies"][0]["dependsOn"]), bundled)
        for ref in bundled:
            self.assertEqual(components[ref]["hashes"], [{"alg": "SHA-256", "content": "f" * 64}])
        self.assertEqual(document["compositions"][0]["aggregate"], "incomplete")
        self.assertNotIn("licenses", components["runtime/libcef.so"])

    def test_client_imports_bundled_cef_host_does_not_and_os_abi_is_external(self):
        doc = self.generate()
        graph = {row["ref"]: set(row["dependsOn"]) for row in doc["dependencies"]}
        self.assertEqual(graph["runtime/" + CLIENT], {"runtime/libcef.so", "abi/libc.so.6"})
        self.assertEqual(graph["runtime/" + HOST], {"abi/libc.so.6"})
        external, = [row for row in doc["components"] if row["group"] == bom.ABI_GROUP]
        self.assertNotIn("version", external)
        self.assertNotIn("hashes", external)
        self.assertNotIn(external["bom-ref"], graph[bom.ROOT_REF])
        refs = {row["bom-ref"] for row in doc["components"]}
        self.assertTrue(all(targets <= refs for targets in graph.values()))

    def test_source_build_tool_and_ordered_credit_provenance(self):
        data = self.generate()["metadata"]
        props = {row["name"]: row["value"] for row in data["component"]["properties"]}
        self.assertEqual(props["taomni:qa:orderedCreditsSha256"], "e" * 64)
        self.assertEqual(props["taomni:qa:sourceSha256:client.cc"], "c" * 64)
        self.assertEqual(props["taomni:qa:redistributionReview"], "pending")
        tools = {row["name"]: row for row in data["tools"]["components"]}
        self.assertNotIn("version", tools["/usr/bin/ld"])
        self.assertEqual(tools[bom.CXX]["version"], "14.2.0")

    def test_stable_under_different_directory_and_import_enumeration_order(self):
        baseline = canonical(self.generate())
        self.record["files"] = dict(reversed(self.record["files"].items()))
        self.images[CLIENT]["needed"].reverse()
        self.record["images"] = dict(reversed(self.images.items()))
        self.assertEqual(canonical(self.generate()), baseline)

    def test_missing_extra_and_substituted_payloads_rejected(self):
        files = self.record["files"]
        with patch.dict(files), self.assertRaisesRegex(ValueError, "partition"):
            del files["locales/a.pak"]
            self.generate()
        with patch.dict(files, {"chrome-sandbox": ENTRY}), self.assertRaisesRegex(ValueError, "partition"):
            self.generate()
        with patch.dict(self.paths, {HOST: "Release/libcef.so"}), self.assertRaisesRegex(ValueError, "partition"):
            self.generate()
        with patch.dict(files, {"libcef.so": {**ENTRY, "bytes": 14}}), self.assertRaisesRegex(ValueError, "SDK"):
            self.generate()

    def test_require_every_elf_table_and_unique_imports(self):
        with patch.dict(self.images), self.assertRaisesRegex(ValueError, "ELF image"):
            del self.images[HOST]
            self.generate()
        self.images[CLIENT]["needed"].append("libcef.so")
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.generate()


class VerificationTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()

    def test_unreviewed_wheel_and_oversized_report_fail_before_decoding(self):
        path = self.root / "wheel"
        path.write_bytes(b"not a wheel")
        with self.assertRaisesRegex(ValueError, "unreviewed schema wheel"):
            check_bom.schema(path)
        path.write_bytes(b"x" * (1024**2 + 1))
        with self.assertRaisesRegex(ValueError, "bounded"):
            check_bom.read_small(path)

    def test_wrong_schema_and_invalid_bom_rejected(self):
        doc = {"$schema": SCHEMA["$id"], "bomFormat": "CycloneDX"}
        check_bom.validate(doc, SCHEMA)
        with self.assertRaises(ValidationError):
            check_bom.validate({**doc, "bomFormat": "other"}, SCHEMA)
        with self.assertRaisesRegex(ValueError, "identifier"):
            check_bom.validate({**doc, "$schema": "file:///never"}, SCHEMA)

    def test_no_out_of_band_schema_retrieval(self):
        spec = {"$id": SCHEMA["$id"], "$ref": "https://example.invalid/not-local"}
        with self.assertRaises(Unresolvable):
            check_bom.validate({"$schema": spec["$id"]}, spec)

    def test_recompute_before_accepting_even_schema_valid_output(self):
        baseline = {"$schema": SCHEMA["$id"], "bomFormat": "CycloneDX"}
        report = self.root / "bom.json"
        with patch.object(check_bom, "audit", return_value=baseline), patch.object(
            check_bom, "schema", return_value=SCHEMA,
        ):
            report.write_bytes(canonical(baseline) + b"\n")
            self.assertEqual(len(check_bom.verify(self.root, self.root, report)), 64)
            for altered in (canonical(baseline), canonical({**baseline, "changed": True}) + b"\n"):
                report.write_bytes(altered)
                with self.assertRaisesRegex(ValueError, "differs"):
                    check_bom.verify(self.root, self.root, report)


if __name__ == "__main__":
    unittest.main()
