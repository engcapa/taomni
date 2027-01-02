"""Verify the downloaded desktop entry point using two disposable repositories."""
from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import tao_v3


@contextmanager
def working(folder):
    previous = Path.cwd()
    try:
        os.chdir(folder)
        yield
    finally:
        os.chdir(previous)


class SyncTest(unittest.TestCase):
    def test_switch_fast_forward_dirty_and_divergent_checkouts(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            upstream, client = root / "server", root / "client"
            git = tao_v3.git

            def commit(value):
                Path("tracked").write_text(value, encoding="ascii")
                git("add", "tracked")
                git("-c", "user.name=test", "-c", "user.email=test@example.invalid",
                    "-c", "commit.gpgsign=false", "commit", "-m", value)
                return git("rev-parse", "HEAD")

            def local_git(*args):
                if args == ("remote", "get-url", "origin"):
                    return "git@github.com:engcapa/taomni.git"
                return git(*args)

            git("init", "-b", "main", str(upstream))
            with working(upstream):
                commit("initial")
                git("switch", "-c", tao_v3.BRANCH)
                first = commit("one")
                git("switch", "main")
            git("clone", "--single-branch", "--branch", "main", str(upstream), str(client))
            with working(client), patch.object(tao_v3, "git", local_git):
                report = {}
                tao_v3.synchronize(report)
                self.assertEqual(report["commit"], first)
                with working(upstream):
                    git("switch", tao_v3.BRANCH)
                    second = commit("two")
                tao_v3.synchronize(report)
                self.assertEqual(report["commit"], second)
                git("switch", "main")
                Path("tracked").write_text("personal", encoding="ascii")
                with self.assertRaises(ValueError):
                    tao_v3.synchronize({})
                self.assertEqual(Path("tracked").read_text(), "personal")
                self.assertEqual(git("branch", "--show-current"), "main")
                commit("personal")
                git("switch", tao_v3.BRANCH)
                local = commit("ahead")
                with self.assertRaises(subprocess.CalledProcessError):
                    tao_v3.synchronize({})
                self.assertEqual(git("rev-parse", "HEAD"), local)
