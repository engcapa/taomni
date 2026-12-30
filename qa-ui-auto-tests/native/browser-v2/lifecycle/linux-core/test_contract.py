"""No desktop, production files or external servers are used by these checks."""

import copy
from pathlib import Path
import unittest

from open_contract import (
    PAGES, PENDING, SAMPLES, Site, birth, bodies, clipboard, digest, editor_ready, inspect_dialog, inspect_editor,
    inspect_receipt, safe_images,
)


class Content(unittest.TestCase):
    def test_separate_html_and_htm_contain_exactly_one_literal_reference_each(self):
        cold, warm = bodies(41377)
        self.assertNotEqual(cold, warm)
        self.assertEqual([Path(path).suffix for path in PAGES], [".html", ".htm"])
        for name, data in zip(PAGES, (cold, warm), strict=True):
            self.assertIn(" %20 #", name)
            self.assertEqual(data.count(b'http://127.0.0.1:41377/asset'), 1)
            self.assertIn(b"<script>", data)

    def test_recorded_request_even_when_well_formed_is_not_a_positive_control(self):
        with Site() as site:
            self.assertEqual(site.accepted, 1)
            site.control()
            with self.assertRaises(ValueError):
                site.no_traffic()

    def test_real_image_policy_is_required(self):
        check = {"pattern": "libcef", "files": ["icudtl.dat"]}
        safe_images(check, ["libwebkit2gtk-4.1.so.0"])
        for name in ("LibCEF.so", "ICUDTL.dat"):
            with self.assertRaises(ValueError):
                safe_images(check, [name])

    def test_parent_and_start_are_read_after_the_last_process_name_parenthesis(self):
        fields = ["R", "151"] + ["0"] * 17 + ["8765", "0"]
        self.assertEqual(birth(171, "171 (WebKit) helper) " + " ".join(fields)), (151, 8765))
        for pid, state, start in ((172, "R", "88"), (171, "Z", "92"), (171, "S", "0")):
            fields[0], fields[19] = state, start
            with self.assertRaises(ValueError):
                birth(pid, "171 (worker) " + " ".join(fields))

    def test_accessibility_matches_tab_source_and_clean_editor_without_trimming(self):
        page = PAGES[0]
        data = b"<b>1</b>\n"
        rows = [{"tab": page, "selected": True, "bounds": [15, 45, 112, 25]},
                {"editor": digest(data + b"\n"), "bounds": [80, 140, 640, 420]},
                {"saveEnabled": False}]
        self.assertTrue(editor_ready(rows, page, data))
        self.assertFalse(editor_ready(rows[:-1], page, data))
        for bad in (
            [{**rows[0], "selected": False}, *rows[1:]],
            [rows[0], dict(rows[1], editor=digest(data.rstrip())), rows[2]],
            [rows[0], dict(rows[1], editor=digest(b"c")), rows[2]],
            [rows[0], rows[1], {"saveEnabled": True}],
            [rows[0], rows[1], {"saveEnabled": 0}],
            [*rows, rows[0]], [*rows, rows[1]], [*rows, rows[2]],
        ):
            with self.subTest(rows=bad):
                self.assertFalse(editor_ready(bad, page, data))

    def test_sentinel_can_wait_for_clipboard_but_never_accepts_a_different_copy(self):
        expected = b"<a>1</a>\n"
        responses = iter([PENDING, PENDING, expected])
        self.assertEqual(clipboard(expected, lambda: next(responses), lambda: None), digest(expected))
        for wrong in (b"", b"c", expected[:-1], expected + b"\n", PENDING):
            with self.subTest(response=wrong), self.assertRaises(ValueError):
                clipboard(expected, lambda: wrong, lambda: None)

    def example(self):
        pages = [digest(b) for b in bodies(50377)]
        facts = {"app": 411, "window": 39934, "applicationCount": 1, "mappedImages": 173,
                 "contentChildren": 2, "networkChildren": 1}
        samples = [dict(facts, phase=phase, source=pages[index]) for phase, index in SAMPLES]
        return {"binary": "d" * 64, "profile": "com.taomni.app", "port": 50377,
                "files": pages, "measurements": samples, "connections": [1, 1, 2],
                "handoffExit": 0, "choices": ["Cancel", "Exit"], "exit": 0, "remaining": 0}

    def test_replay_requires_original_process_content_and_both_exit_choices(self):
        good = self.example()
        inspect_receipt(good, "d" * 64, "com.taomni.app")
        for field, invalid in [
            ("profile", "com.taomni.app.qa"), ("exit", 119), ("exit", False),
            ("handoffExit", -9), ("binary", "c" * 64), ("files", good["files"][::-1]),
            ("remaining", 1), ("choices", ["Exit"]), ("connections", [1, 2, 3]),
            ("connections", [True, True, 2]), ("port", 0), ("port", 40123),
            ("measurements", good["measurements"][:-1]),
        ]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                inspect_receipt(dict(good, **{field: invalid}), "d" * 64, "com.taomni.app")
        for field, invalid in [
            ("source", good["files"][0]), ("app", 45), ("window", 1321),
            ("phase", "cold"), ("networkChildren", 0), ("contentChildren", 0),
            ("applicationCount", 2), ("mappedImages", -1), ("networkChildren", True),
        ]:
            bad = copy.deepcopy(good)
            bad["measurements"][1][field] = invalid
            with self.subTest(field=field), self.assertRaises(ValueError):
                inspect_receipt(bad, "d" * 64, "com.taomni.app")

    def test_replay_rechecks_cold_then_both_tabs_and_the_two_exit_choices(self):
        data = bodies(43166)
        editor = [{"editor": digest(data[0])}, {"saveEnabled": False}]
        first = {"tab": PAGES[0], "selected": True}
        second = {"tab": PAGES[1], "selected": False}
        inspect_editor([first, *editor], 0, data, cold=True)
        inspect_editor([first, second, *editor], 0, data, cold=False)
        for rows in ([first, *editor], [first, first, second, *editor], [second, *editor]):
            with self.assertRaises(ValueError):
                inspect_editor(rows, 0, data, cold=False)
        dialog = [["dialog", "Exit", []], ["button", "Cancel", []], ["button", "Exit", []]]
        inspect_dialog(dialog)
        for rows in (dialog[:-1], dialog[1:], dialog + dialog, [["button", "Yes", []]]):
            with self.assertRaises(ValueError):
                inspect_dialog(rows)
