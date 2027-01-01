import contextlib
import io
import json
from unittest.mock import patch
from pathlib import Path
import tempfile
import unittest
import zipfile

from refresh_qa_durations import collect_durations, main, merge_durations


def summary(platform, mode, cases):
    return {"dry_run": False, "platform": platform, "mode": mode, "cases": cases}


class RefreshDurationsTests(unittest.TestCase):
    def test_collects_passed_medians_from_directories_and_zip_artifacts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            report = root / "reports" / "shard-1"
            report.mkdir(parents=True)
            (report / "summary.json").write_text(json.dumps(summary("Linux", "browser", [
                {"id": "A", "status": "passed", "duration_sec": 10.0},
                {"id": "A", "status": "passed", "duration_sec": 20.0},
                {"id": "B", "status": "failed", "duration_sec": 300.0},
            ])), encoding="utf-8")
            archive_path = root / "artifact.zip"
            with zipfile.ZipFile(archive_path, "w") as archive:
                archive.writestr("run/summary.json", json.dumps(summary("Darwin", "native", [
                    {"id": "C", "status": "passed", "duration_sec": 40.0},
                    {"id": "C", "status": "skipped", "duration_sec": 1.0},
                ])))
            entries, runs = collect_durations([root / "reports", archive_path])
            self.assertEqual(runs, 2)
            self.assertEqual(entries["linux-browser"], {"A": [10.0, 20.0]})
            self.assertEqual(entries["macos-native"], {"C": [40.0]})

    def test_merge_preserves_existing_weights_and_rounds_medians(self):
        existing = {"baseline_run": 1, "entries": {"linux-browser": {"OLD": 5.0, "A": 1.0}}}
        merged = merge_durations(existing, {"linux-browser": {"A": [10.0, 20.0, 30.004]}})
        self.assertEqual(merged["baseline_run"], 1)
        self.assertEqual(merged["entries"]["linux-browser"], {"OLD": 5.0, "A": 20.0})

    def test_keeps_linux_desktops_dual_display_and_signed_mail_separate(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sample = {"id": "A", "status": "passed", "duration_sec": 12}
            for profile, server in [("ubuntu-22.04-vnc", "Xtigervnc"), ("ubuntu-24.04-xvfb", "Xorg dummy")]:
                folder = root / profile
                folder.mkdir()
                doc = summary("Linux", "native", [sample])
                doc["desktop_identity"] = {"profile": profile, "display_server": server}
                (folder / "summary.json").write_text(json.dumps(doc))
            name = "qa-linux-native-signed-mail-shard-2-" + "a" * 32 + ".zip"
            with zipfile.ZipFile(root / name, "w") as archive:
                archive.writestr("run-1/summary.json", json.dumps(summary("Linux", "native", [sample])))
            entries, count = collect_durations([root])
            self.assertEqual(count, 3)
            self.assertEqual(set(entries), {"linux-ubuntu-22.04-vnc-native", "linux-native-dual-display",
                                            "linux-native-signed-mail"})

    def test_no_samples_bad_input_or_interrupted_write_preserves_destination(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stderr(io.StringIO()):
            root = Path(tmp)
            report, output = root / "summary.json", root / "weights.json"
            output.write_text('{"entries": {}}')
            original = output.read_bytes()

            def rejects(path):
                with self.assertRaises(SystemExit) as caught:
                    main(["--reports", str(path), "--output", str(output)])
                self.assertEqual(caught.exception.code, 2)
                self.assertEqual(output.read_bytes(), original)

            rejects(report)
            report.write_text("invalid json")
            rejects(report)
            broken = root / "broken.zip"
            broken.write_bytes(b"invalid zip")
            rejects(broken)
            invalid = [{"id": "A", "status": "passed", "duration_sec": n}
                       for n in [float("nan"), float("inf"), True, 0, -1]]
            invalid += [{"status": "passed", "duration_sec": 1}, {"id": "X", "status": "failed", "duration_sec": 1}]
            report.write_text(json.dumps(summary("Linux", "browser", invalid)))
            rejects(report)
            report.write_text(json.dumps(summary("Linux", "browser", [{"id": "A", "status": "passed", "duration_sec": 1}])))
            with patch.object(Path, "replace", side_effect=OSError("disk full")):
                rejects(report)
            self.assertEqual(set(root.iterdir()), {output, report, broken})

    def test_main_writes_merged_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            report = root / "summary.json"
            report.write_text(json.dumps(summary("Windows", "browser", [
                {"id": "TC-1", "status": "passed", "duration_sec": 12.5},
            ])), encoding="utf-8")
            output = root / "durations.json"
            output.write_text(json.dumps({"entries": {"windows-browser": {"OLD": 1.0}}}), encoding="utf-8")
            self.assertEqual(main(["--reports", str(report), "--output", str(output)]), 0)
            document = json.loads(output.read_text(encoding="utf-8"))
            self.assertEqual(document["entries"]["windows-browser"]["TC-1"], 12.5)
            self.assertEqual(document["entries"]["windows-browser"]["OLD"], 1.0)


if __name__ == "__main__":
    unittest.main()
