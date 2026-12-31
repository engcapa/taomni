"""Narrow local evidence checks. No real profiles, windows or network required."""

import csv
from hashlib import sha256
import io
import json
from pathlib import Path
import tempfile
import unittest

from exports import saved_files, verify_summary
from portable import CASE, CSV_NAME, HEADER, JSON_NAME, NAME, URL, validate_csv, validate_json
from run import validate_output


def json_data():
    return {
        "format": "taomni.sessions",
        "schema_version": 1,
        "exported_at": "2026-01-01T01:00:00.000Z",
        "security": {"secrets": "excluded", "includes_private_key_paths": True},
        "scope": {"folder_path": None},
        "sessions": [{
            "name": NAME, "type": "Browser", "folder_path": None, "host": URL, "port": 0,
            "username": None, "auth": {"kind": "none"}, "options": {"disableAiWrite": False}, "sort_order": 0,
        }],
    }


def csv_data(**extra):
    row = {"name": NAME, "session_type": "Browser", "host": URL, "port": "0", "auth_method": "none"}
    buf = io.StringIO(newline="")
    writer = csv.DictWriter(buf, HEADER)
    writer.writeheader()
    writer.writerow({**row, **extra})
    return buf.getvalue().encode()


class Inputs(unittest.TestCase):
    def test_json_requires_one_non_secret_unmodified_bookmark(self):
        raw = json.dumps(json_data()).encode()
        validate_json(raw)
        for bad in (
            raw.replace(b'"port": 0', b'"port": false'),
            raw.replace(b'"host":', b'"host": "", "host":'),
            raw.replace(b'"host":', b'"password": "synthetic", "host":'),
            raw.replace(b"#last", b""),
            raw.replace(b'"Browser"', b'"SSH"'),
        ):
            with self.assertRaises(ValueError):
                validate_json(bad)

    def test_csv_rejects_extra_data_or_changed_destination(self):
        raw = csv_data()
        validate_csv(raw)
        for bad in (raw + raw, csv_data(password="synthetic"), csv_data(host=URL[:-1]),
                    csv_data(startup_cmd="foo"), csv_data(session_type="SSH")):
            with self.assertRaises(ValueError):
                validate_csv(bad)

    def test_summary_matches_current_release_runner_and_case(self):
        identity = {"source_sha256": "current", "runner_sha256": "now"}
        binary = Path("/qa/taomni")
        build = {
            "profile": "release", "identifier": "com.taomni.app.qa",
            "binary_sha256": "application", "source_sha256": "current",
        }
        case = {"id": CASE, "step_count": 49, "status": "passed",
                "case_sha256": "input", "failure": None, "fixtures_skipped": []}
        summary = {
            "platform": "Linux", "mode": "native", "dry_run": False, "identity": identity,
            "identity_stable": True, "selection": {"requested": [CASE], "selected": [CASE], "not_selected": []},
            "exit_code": 0, "totals": {"total": 1, "passed": 1, "failed": 0, "skipped": 0},
            "cases": [case], "native_identity": {"binary": str(binary), **build},
        }

        def check(**updates):
            verify_summary({**summary, **updates}, binary, build, identity, "input")

        check()
        for delta in (
            {"dry_run": True}, {"identity_stable": False}, {"mode": "browser"}, {"exit_code": 1},
            {"platform": "Windows"}, {"identity": {**identity, "runner_sha256": "old"}},
            {"cases": [{**case, "case_sha256": "old"}]}, {"cases": [{**case, "fixtures_skipped": ["one"]}]},
            {"native_identity": {**summary["native_identity"], "binary_sha256": "another"}},
        ):
            with self.assertRaises(ValueError):
                check(**delta)


class Exports(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name).resolve()
        self.binary = self.folder / "taomni"
        self.files = self.folder / "platform-workspaces" / (CASE + "-worker") / "file-open-test"
        self.records = {}
        self.files.mkdir(parents=True)
        (self.folder / CASE).mkdir()
        self.history = self.folder / CASE / "native-file-dialogs.jsonl"

    def write(self, path, content):
        self.records[path.relative_to(self.folder).as_posix()] = {
            "bytes": len(content), "sha256": "sha256:" + sha256(content).hexdigest(),
        }
        path.write_bytes(content)

    def check(self, **updates):
        actions = []
        for index, action, name, trigger in [
            (15, "cancel", JSON_NAME, "export-taomni-sessions"),
            (20, "choose", JSON_NAME, "export-taomni-sessions"),
            (26, "choose", CSV_NAME, "export-sessions-as-csv"),
        ]:
            event = {"step_index": index, "action": action, "passed": True, "pid": 42,
                     "application": str(self.binary), "kind": "save", "title": "Save as",
                     "path": str(self.files / name), "transport": "X11 OS keyboard",
                     "trigger": f'[data-testid="context-menu-item-{trigger}"]'}
            if index == 20:
                event.update(updates)
            actions.append(json.dumps(event).encode())
        self.write(self.history, b"\n".join(actions))
        return saved_files(self.folder, self.records, self.binary)

    def test_original_dialog_order_paths_and_bytes_are_required(self):
        self.write(self.files / JSON_NAME, json.dumps(json_data()).encode())
        dest = self.files / CSV_NAME
        self.write(dest, csv_data())
        _, items = self.check()
        self.assertEqual([item.path.name for item in items], [JSON_NAME, CSV_NAME])
        for delta in (
            {"step_index": 15}, {"action": "cancel"}, {"pid": 43}, {"passed": False},
            {"application": "/other"}, {"transport": "dom"}, {"path": str(self.folder / JSON_NAME)},
        ):
            with self.assertRaises(ValueError):
                self.check(**delta)
        dest.write_bytes(csv_data().replace(b"Browser", b"browser"))
        with self.assertRaisesRegex(ValueError, "changed"):
            self.check()
        moved = dest.rename(self.folder / "copy")
        moved.write_bytes(csv_data())
        dest.symlink_to(moved)
        with self.assertRaisesRegex(ValueError, "path"):
            self.check()

    def test_incomplete_delayed_selection_or_late_dispatch_cannot_pass(self):
        out = self.folder / "desktop"
        out.mkdir()
        events = {}
        for stem, count, deliveries in (
            ("fresh", 0, 0), ("dismiss", 0, 0), ("cancel-preview", 0, 0), ("cancel-after", 0, 0),
            ("json-preview", 0, 0), ("json-after", 1, 0), ("csv-preview", 1, 0), ("csv-after", 2, 0),
            ("json-before-copy", 2, 0), ("json-copied", 2, 0), ("json-before-confirm", 2, 0),
            ("json-opened", 2, 1), ("csv-before-copy", 2, 1), ("csv-copied", 2, 1),
            ("csv-before-confirm", 2, 1), ("csv-opened", 2, 2), ("closed", 2, 2),
        ):
            events[stem] = {"bookmarks": count, "deliveries": deliveries,
                            "recent": [NAME, NAME + " (2)"][:deliveries]}
        for name in ("dismiss", "cancel", "json", "csv"):
            for suffix in ("picker", "after", "path", "preview", "dialog-copy", "dialog-open", "copied", "opened"):
                (out / f"{name}-{suffix}.png").write_bytes(b"record")
        dialogs = [{"pid": 41, "title": "Select File", "file": f, "dwellMs": 8000}
                   for f in (None, JSON_NAME, JSON_NAME, CSV_NAME)]
        log = out / "system-urls.log"
        log.write_text((URL + "\n") * 2)

        def check():
            obj = {"pid": 41, "observations": events, "dialogs": dialogs}
            (out / "checkpoints.json").write_text(json.dumps(obj))
            return validate_output(out)

        self.assertIn("csv-opened.png", check())
        for row, key, invalid in (
            (dialogs[1], "pid", 35), (dialogs[2], "dwellMs", 7999), (dialogs[3], "file", JSON_NAME),
            (events["dismiss"], "bookmarks", 1), (events["json-copied"], "deliveries", 1),
            (events["csv-copied"], "recent", [NAME + " (2)"]),
        ):
            original, row[key] = row[key], invalid
            with self.assertRaises(ValueError):
                check()
            row[key] = original
        log.write_text((URL + "\n") * 3)
        with self.assertRaisesRegex(ValueError, "handoff"):
            check()


if __name__ == "__main__":
    unittest.main()
