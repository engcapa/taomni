"""Linux cold starts must use a real, offline owner and two separate synthetic stores."""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest import TestCase, main, skipUnless
from unittest.mock import MagicMock, patch

from qa_ui_auto.fixtures import browser_http, browser_pages, browser_upgrade
from qa_ui_auto.fixtures import browser_upgrade_linux as linux


class LinuxUpgrade(TestCase):
    def setUp(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.report = Path(root.name).resolve() / "run-20261229-011225-123"
        self.case = self.report / browser_upgrade.BASELINE
        self.temp = self.case / "previous-temp"
        self.temp.mkdir(parents=True, mode=0o700)

    def test_origin_is_bound_only_to_the_tracked_listener(self):
        site = browser_http.BrowserServers(self.case, "e" * 32)
        self.addCleanup(site.close)
        site.linux_upgrade = True
        origin = site.origin
        ctx = SimpleNamespace(case_dir=self.case, browser_site_servers=site)
        with patch.object(linux, "loopback_only", return_value=True), \
             patch.dict(os.environ, {"DISPLAY": ":99", "XDG_SESSION_TYPE": "x11", "WAYLAND_DISPLAY": ""}):
            linux.validate_origin(ctx, origin, partitioned=True)
            with patch.object(site, "stopping") as stopping, self.assertRaisesRegex(RuntimeError, "inactive"):
                stopping.is_set.return_value = True
                linux.validate_origin(ctx, origin, partitioned=True)
            with patch.object(site.servers[0], "owner", object()), self.assertRaisesRegex(RuntimeError, "listener"):
                linux.validate_origin(ctx, origin, partitioned=True)
            for bad in [origin + "/", origin.replace("127.0.0.1", "localhost"), "http://example.test"]:
                with self.assertRaises(RuntimeError):
                    linux.validate_origin(ctx, bad, partitioned=True)
            with self.assertRaises(RuntimeError):
                linux.validate_origin(ctx, origin, partitioned=False)
            with patch.object(linux, "loopback_only", return_value=False), self.assertRaises(RuntimeError):
                linux.validate_origin(ctx, origin, partitioned=True)
            with patch.dict(os.environ, {"WAYLAND_DISPLAY": "wayland-1"}), self.assertRaises(RuntimeError):
                linux.validate_origin(ctx, origin, partitioned=True)

    @skipUnless(hasattr(os, "getuid"), "POSIX writer directory ownership")
    def test_timeout_never_uses_a_name_or_a_foreign_driver(self):
        child = MagicMock(pid=183, returncode=None)
        child.communicate.side_effect = subprocess.TimeoutExpired("writer", 240)
        child.poll.return_value = None
        with patch.object(browser_upgrade.platform, "system", return_value="Linux"), \
             patch.object(linux, "loopback_only", return_value=True), \
             patch.object(browser_upgrade.subprocess, "Popen") as start:
            start.return_value.__enter__.return_value = child
            with self.assertRaises(subprocess.TimeoutExpired):
                browser_upgrade.run_writer(self.case, {"report": str(self.report)}, {"TEMP": str(self.temp)}, None)
            child.kill.assert_called_once_with()
            child.wait.assert_called_once_with(timeout=10)
            command = start.call_args.args[0]
            self.assertEqual(command[0], "/usr/bin/bwrap")
            self.assertIn("--unshare-pid", command)
            self.assertIn("--die-with-parent", command)
            self.assertEqual(command[command.index("--bind") + 1], str(self.report))
            self.assertNotIn("--unshare-net", command)
            self.assertEqual(command[-1], str(browser_upgrade.WRITER))

    @skipUnless(hasattr(os, "getuid"), "POSIX writer directory ownership")
    def test_writer_needs_the_current_temp_and_offline_network(self):
        with patch.object(linux, "loopback_only", return_value=False), self.assertRaises(RuntimeError):
            linux.writer_command(browser_upgrade.WRITER, self.report, self.temp)
        with patch.object(linux, "loopback_only", return_value=True):
            for temp in (self.case, self.report, self.temp / "missing"):
                with self.assertRaises(RuntimeError):
                    linux.writer_command(browser_upgrade.WRITER, self.report, temp)
            self.temp.chmod(0o755)
            with self.assertRaises(RuntimeError):
                linux.writer_command(browser_upgrade.WRITER, self.report, self.temp)
            foreign = self.report / "unrelated" / "previous-temp"
            foreign.mkdir(mode=0o700, parents=True)
            with self.assertRaises(RuntimeError):
                linux.writer_command(browser_upgrade.WRITER, self.report, foreign)

    def test_only_the_partition_control_pages_observe_synthetic_storage(self):
        nonce = "c" * 32
        for path, role in [("/one", "ordinary"), ("/three", "private")]:
            normal = browser_pages.simple_page(path, nonce)
            self.assertNotIn("localStorage", normal)
            probe = browser_pages.simple_page(path, nonce, upgrade=True)
            self.assertIn('localStorage.getItem(key) === null', probe)
            self.assertIn('localStorage.getItem(key) === value', probe)
            self.assertIn("/icons/bv2-" + role + "-", probe)
            self.assertIn('data-nonce="' + nonce + '"', probe)
            self.assertNotIn("document.cookie", probe)
        with self.assertRaises(RuntimeError):
            linux.storage_script("/one", "not-an-id")
        with self.assertRaises(RuntimeError):
            linux.storage_script("/unknown", nonce)

    def test_two_ordered_storage_observations_are_required(self):
        good = [{"path": f"/icons/bv2-{role}-separate.png", "role": "origin", "method": "GET",
                 "query": "", "status": 200, "via": "direct"} for role in ("ordinary", "private")]
        self.assertTrue(all(linux.check_markers(good).values()))
        for rows in ([], good[:-1], good[1:], good[::-1], good + good):
            with self.assertRaises(RuntimeError):
                linux.check_markers(rows)
        for change in [dict(status=404), dict(query="other"), dict(method="HEAD"), dict(role="system"),
                       dict(via="app"), dict(path="/icons/bv2-private-failure.png")]:
            with self.assertRaises(RuntimeError):
                linux.check_markers([good[0], {**good[1], **change}])

    def test_historical_request_digest_counts_the_actual_request_rows(self):
        paths = ["/one", "/icons/one.png", "/icons/bv2-ordinary-separate.png",
                 "/three", "/icons/three.png", "/icons/bv2-private-separate.png"]
        requests = [dict(role="origin", path=path, method="GET", status=200, via="direct", query="")
                    for path in paths]
        log = self.case / "browser-site.jsonl"
        for record in requests:
            for event in ("request", "response"):
                with log.open("a", encoding="utf-8") as output:
                    print(json.dumps(dict(record, event=event)), file=output)
        observation = browser_upgrade.requests(self.case, partitioned=True, linux_markers=True)
        self.assertTrue(observation["ordinaryInitiallyEmptyAndWritable"])
        self.assertTrue(observation["privateInitiallyEmptyAndWritable"])
        self.assertEqual(observation["count"], 6)
        with log.open("a", encoding="utf-8") as output:
            print(json.dumps(dict(requests[-1], event="request")), file=output)
        with self.assertRaisesRegex(RuntimeError, "ambiguous"):
            browser_upgrade.requests(self.case, partitioned=True, linux_markers=True)

    def test_incomplete_shutdown_and_private_cleanup_fail(self):
        good = dict(platform="Linux", webkitStorage=True, linuxWriterExited=True, nativeClose=True,
                    privateWindowClosed=True, privateSiteTreeAbsent=True)
        linux.verify_exit(good, partitioned=True)
        for field in good:
            with self.assertRaises(RuntimeError):
                linux.verify_exit({**good, field: False}, partitioned=True)


if __name__ == "__main__":
    main()
