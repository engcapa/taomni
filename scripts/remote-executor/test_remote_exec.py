"""Protocol and durable state tests. Never launch an SSH, systemd or job process."""
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

import remote_exec as remote


class LeaseTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "jobs.sqlite"
        self.db = remote.database(self.path)
        self.addCleanup(lambda: self.db.close())
        self.ident = "sshx-" + "a" * 32
        self.start = remote.parse([
            "start", "--exec-id", self.ident, "--run-id", "R", "--task-id", "T",
            "--dispatch-id", "D", "--epoch", "1", "--root", "/work", "--expires-ms", "10000",
        ])
        self.config = {"root": "/work", "tasks": {"T": ["/usr/bin/true"]}}

    def running(self):
        cmd, fresh = remote.reserve(self.db, self.start, self.config, 100)
        self.assertTrue(fresh)
        with self.db:
            self.db.execute("UPDATE jobs SET phase='running', launched=1 WHERE cmd=?", (cmd,))
        return cmd

    def test_duplicate_start_after_reopen_never_launches_again(self):
        cmd = self.running()
        self.db.close()
        self.db = remote.database(self.path)
        with patch.object(remote, "launch") as launch, patch.object(remote, "now", return_value=150):
            result = remote.execute(self.db, self.config, self.start)
        launch.assert_not_called()
        self.assertEqual(result, {"contract": remote.CONTRACT, "remoteExecutionId": self.ident,
                                  "remoteCommandId": cmd, "started": True})
        self.start.dispatch_id = "different"
        with self.assertRaises(ValueError):
            remote.reserve(self.db, self.start, self.config, 200)

    def test_unconfirmed_launch_blocks_second_execution(self):
        remote.reserve(self.db, self.start, self.config, 100)
        with self.assertRaises(ValueError):
            remote.reserve(self.db, self.start, self.config, 101)
        self.start.exec_id = "sshx-" + "b" * 32
        self.start.epoch = 2
        with self.assertRaises(ValueError):
            remote.reserve(self.db, self.start, self.config, 102)

    def test_reject_unmapped_task_root_and_expired_lease(self):
        for field, value in [("task_id", "other"), ("root", "/tmp"), ("expires_ms", 100),
                             ("expires_ms", remote.MAX_LEASE + 101)]:
            with patch.object(self.start, field, value), self.assertRaises(ValueError):
                remote.reserve(self.db, self.start, self.config, 100)
        self.assertEqual(self.db.execute("SELECT count(*) FROM jobs").fetchone()[0], 0)

    def test_renew_never_revives_or_shrinks(self):
        cmd = self.running()
        args = remote.parse(["renew", "--exec-id", self.ident, "--cmd-id", cmd, "--expires-ms", "20000"])
        with patch.object(args, "cmd_id", "wrong"), self.assertRaises(ValueError):
            remote.renew(self.db, args, 500)
        remote.renew(self.db, args, 500)
        with patch.object(args, "expires_ms", 19000), self.assertRaises(ValueError):
            remote.renew(self.db, args, 600)
        args.expires_ms = 30000
        with self.assertRaises(ValueError):
            remote.renew(self.db, args, 20000)

    def test_lost_start_reply_stop_requires_worker_exit_and_empty_group(self):
        cmd = self.running()
        args = remote.parse(["stop", "--exec-id", self.ident])
        with patch.object(args, "cmd_id", "other"), self.assertRaises(ValueError):
            remote.status(self.db, args)
        self.assertFalse(remote.status(self.db, args, lambda _: True)["stopped"])
        renew = remote.parse(["renew", "--exec-id", self.ident, "--cmd-id", cmd, "--expires-ms", "20000"])
        with self.assertRaises(ValueError):
            remote.renew(self.db, renew, 500)
        with self.db:
            self.db.execute("UPDATE jobs SET phase='exited',exit_code=-9 WHERE cmd=?", (cmd,))
        args.action = "status"
        self.assertFalse(remote.status(self.db, args, lambda _: False)["stopped"])
        receipt = remote.status(self.db, args, lambda _: True)
        self.assertTrue(receipt["stopped"])
        self.assertEqual(receipt["exitCode"], -9)
        self.assertEqual(receipt["remoteCommandId"], cmd)
        self.assertEqual(remote.status(self.db, args), receipt)

    def test_forced_ssh_only_accepts_the_configured_frontend_and_public_actions(self):
        executable = "/usr/local/bin/taomni-remote-exec"
        words = remote.forced_command("'" + executable + "' probe --contract '" + remote.CONTRACT + "'", executable)
        self.assertEqual(remote.parse(words).action, "probe")
        for text in [None, "", "different probe", executable + " _worker x", executable + " status\n"]:
            with self.assertRaises(ValueError):
                remote.forced_command(text, executable)

    def test_lease_cannot_outlive_the_systemd_limit(self):
        cmd = self.running()
        with self.db:
            self.db.execute("UPDATE jobs SET deadline=12000")
        args = remote.parse(["renew", "--exec-id", self.ident, "--cmd-id", cmd, "--expires-ms", "12001"])
        with self.assertRaises(ValueError):
            remote.renew(self.db, args, 6000)

    def test_worker_stops_after_expiry_using_only_the_registered_program(self):
        cmd, _ = remote.reserve(self.db, self.start, self.config, 100)
        with (
            patch.object(remote, "own_group", return_value="/user/" + remote.unit(cmd)),
            patch.object(remote, "now", side_effect=[150, 10001]),
            patch.object(remote.subprocess, "Popen") as launch,
        ):
            proc = launch.return_value
            proc.poll.return_value = None
            proc.returncode = -9
            remote.worker(self.db, self.config, cmd)
            self.assertEqual(launch.call_args.args[0], ["/usr/bin/true"])
            self.assertEqual(launch.call_args.kwargs["cwd"], self.start.root)
            self.assertFalse(launch.call_args.kwargs.get("shell", False))
            proc.kill.assert_called_once_with()
            proc.wait.assert_called_once_with(timeout=2)
        row = remote.lookup(self.db, self.ident, cmd)
        self.assertEqual((row["phase"], row["stop"], row["exit_code"]), ("exited", 1, -9))

    def test_stop_before_worker_scheduling_suppresses_launch(self):
        cmd, _ = remote.reserve(self.db, self.start, self.config, 100)
        remote.status(self.db, remote.parse(["stop", "--exec-id", self.ident]))
        with (
            patch.object(remote, "own_group", return_value="/user/" + remote.unit(cmd)),
            patch.object(remote.subprocess, "Popen") as launch,
        ):
            remote.worker(self.db, self.config, cmd)
            launch.assert_not_called()
        row = remote.lookup(self.db, self.ident)
        self.assertEqual((row["phase"], row["launched"]), ("exited", 0))

    def test_worker_refuses_changed_task_mapping(self):
        cmd, _ = remote.reserve(self.db, self.start, self.config, 100)
        self.config["tasks"]["T"] = ["/usr/bin/false"]
        with (
            patch.object(remote, "own_group", return_value="/user/" + remote.unit(cmd)),
            patch.object(remote.subprocess, "Popen") as launch,
            self.assertRaises(ValueError),
        ):
            remote.worker(self.db, self.config, cmd)
        launch.assert_not_called()

    def test_probe_contract_mismatch_and_invalid_execution_id(self):
        with self.assertRaises(ValueError):
            remote.parse(["probe", "--contract", "v0"])
        with self.assertRaises(ValueError):
            remote.parse(["status", "--exec-id", "../bogus"])


if __name__ == "__main__":
    unittest.main()
