"""Failure cases for the QA-only Chromium credits reader and file comparison."""
from __future__ import annotations

import copy
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from distribution import index_hash
from notices import inventory
from notices.credits import extract


def product(title="Fixture", body="test license") -> str:
    return (
        '<div class="product"><span class="title">' + title + '</span>'
        '<span class="homepage"><a href="https://example.invalid">homepage</a></span>'
        '<div class="license"><pre>' + body + '</pre></div></div>'
    )


def record(payload: bytes) -> dict:
    return {"bytes": len(payload), "sha256": hashlib.sha256(payload).hexdigest()}


class CreditTests(unittest.TestCase):
    def test_keep_independent_licenses_with_duplicate_names_in_document_order(self):
        docs = product("A &amp; B", "  GNU General Public License\n") + product("A &amp; B", "two")
        result = extract(docs.encode())
        first, second = result["records"]
        self.assertEqual((result["entries"], result["titles"]), (2, 1))
        self.assertEqual(result["repeated"], {"A & B": 2})
        self.assertEqual((first["ordinal"], second["ordinal"]), (1, 2))
        self.assertEqual(first["textSha256"], record(b"  GNU General Public License\n")["sha256"])
        self.assertEqual(first["mentions"], ["generalPublicLicense"])
        self.assertEqual(second["mentions"], [])
        self.assertEqual(second["textSha256"], record(b"two")["sha256"])
        self.assertEqual(result["entriesSha256"], index_hash([first, second]))
        self.assertNotEqual(result["entriesSha256"], index_hash([second, first]))

    def test_escaped_text_remains_inert_and_is_decoded_once(self):
        text = "&lt;script&gt;&amp;lt;&#xA9;"
        entry, = extract(product(body=text).encode())["records"]
        expected = record("<script>&lt;©".encode())
        self.assertEqual((entry["textBytes"], entry["textSha256"]),
                         (expected["bytes"], expected["sha256"]))

    def test_hints_include_every_match_but_count_each_phrase_once_per_record(self):
        text = ("Patent license, PATENT LICENSE. GNU Lesser General Public License. "
                "Mozilla Public License.")
        result = extract(product(body=text).encode())
        self.assertEqual(result["mentions"], {
            "patentLicense": 1, "lesserGeneralPublicLicense": 1, "mozillaPublicLicense": 1,
        })

    def test_missing_misordered_duplicate_and_nested_fields_are_rejected(self):
        example = product()
        for payload in (
            "", product("", "a"), product(body=" \t\n"), product(body="<b>markup</b>"),
            product(body="<!-- split -->text"), product(body="li\x00cense"),
            example[:-6], example.replace("</pre>", ""), example + "</div>",
            example.replace("<pre>", "<pre>old</pre><pre>"),
            example.replace("</span>", '</span><span class="title">extra</span>', 1),
            example.replace('<span class="title">Fixture</span>', ""),
            example.replace('<div class="license">', ""),
            example.replace("<pre>test license</pre>", ""), example + "<pre>extra</pre>",
            example.replace("test license", product()), example + '<div class="product"></div>',
        ):
            with self.subTest(payload=payload[:80]), self.assertRaises(ValueError):
                extract(payload.encode())
        with self.assertRaises(UnicodeDecodeError):
            extract(b"\xff" + example.encode())


class NoticePairTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name).resolve()
        self.sdk, self.runtime = root / "sdk", root / "runtime"
        data = {
            "README.txt": b"fixture readme", "LICENSE.txt": b"fixture terms",
            "CREDITS.html": product().encode(),
        }
        self.pins = {name: record(content) for name, content in data.items()}
        self.sdk_files = copy.deepcopy(self.pins)
        self.files = copy.deepcopy(self.pins)
        for tree in (self.sdk, self.runtime):
            tree.mkdir()
            for name, content in data.items():
                (tree / name).write_bytes(content)
        self.enterContext(patch.object(inventory, "PINS", self.pins))

    def compare(self):
        return inventory.verify_notices(self.sdk, self.sdk_files, self.runtime, self.files)

    def test_matching_bytes_alone_do_not_admit_an_unreviewed_credits_layout(self):
        with self.assertRaisesRegex(ValueError, "unreviewed Chromium credit layout"):
            self.compare()

    def test_even_matching_counts_do_not_admit_unreviewed_order(self):
        with patch.object(inventory, "extract", return_value={
            "titles": 480, "entries": 488, "entriesSha256": "a" * 64,
        }), self.assertRaisesRegex(ValueError, "layout"):
            self.compare()

    def test_reject_missing_or_rewritten_inventory_on_either_side(self):
        for index in (self.files, self.sdk_files):
            for name in self.pins:
                with patch.dict(index), self.assertRaisesRegex(ValueError, "inventory"):
                    del index[name]
                    self.compare()
                with patch.dict(index, {name: record(b"new")}), self.assertRaisesRegex(ValueError, "inventory"):
                    self.compare()

    def test_both_trees_must_pass_before_decoding_any_text(self):
        with patch.object(inventory, "extract", side_effect=AssertionError("early parse")):
            for tree in (self.sdk, self.runtime):
                for name in self.pins:
                    path = tree / name
                    original = path.read_bytes()
                    for new in (original[:-1], b"!" + original[1:], original + b"more"):
                        path.write_bytes(new)
                        with self.subTest(name=name), self.assertRaisesRegex(ValueError, "changed"):
                            self.compare()
                    path.write_bytes(original)

    def test_linked_notice_is_rejected_even_with_identical_content(self):
        notice = self.runtime / "README.txt"
        notice.unlink()
        notice.symlink_to(self.sdk / notice.name)
        with self.assertRaisesRegex(ValueError, "single-link"):
            self.compare()
        notice.unlink()
        notice.hardlink_to(self.sdk / notice.name)
        with self.assertRaisesRegex(ValueError, "single-link"):
            self.compare()


if __name__ == "__main__":
    unittest.main()
