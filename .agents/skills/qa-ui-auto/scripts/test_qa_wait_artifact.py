from contextlib import chdir
import importlib.util
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

import yaml

from qa_ui_auto.ci_signed_inputs import input_paths

ROOT = Path(__file__).resolve().parents[4]
SPEC = importlib.util.spec_from_file_location(
    "qa_wait_artifact", ROOT / ".github/actions/qa-wait-artifact/wait_artifact.py")
wait = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(wait)
MAIL, = wait.packages("linux-x86_64", "key", ["signed-mail"])
READY = {"name": MAIL.name, "id": 42, "expired": False}


def job(name, conclusion=None):
    return {"name": name, "status": "completed" if conclusion else "in_progress", "conclusion": conclusion}


def reply(code, data=None, tag="tag"):
    head = f'HTTP/2.0 {code} Test\nETag: "{tag}"\r\n\r\n'.encode()
    return subprocess.CompletedProcess([], int(code != 200), head + (json.dumps(data).encode() if data else b""), b"")


def exported_inputs():
    entry = yaml.safe_load((ROOT / ".github/workflows/qa-ui-auto-entry.yml").read_text())["jobs"]["entry"]
    script = next(s["run"] for s in entry["steps"] if s.get("id") == "module_platform")
    program = script.split("\n", 1)[1].rsplit("\nPY", 1)[0]
    with TemporaryDirectory() as tmp, chdir(tmp), patch.dict(os.environ, GITHUB_ENV="env", GITHUB_OUTPUT="out"):
        exec(compile(program, "module_platform", "exec"), {})
        pairs = [line.split("=", 1) for line in Path("env").read_text().splitlines()]
        return {key: Path(path).relative_to(Path.cwd()) for key, path in pairs}


class WaitArtifactTests(unittest.TestCase):
    def test_all_capabilities_match_callers_targets_and_input_directories(self):
        workflows = ROOT / ".github/workflows"
        jobs = yaml.safe_load((workflows / "qa-ui-auto-platforms.yml").read_text())["jobs"]
        inputs = exported_inputs()
        self.assertEqual(inputs, input_paths(Path("qa-ui-auto-report")))
        self.assertEqual(len(inputs), 21)
        self.assertIn("QA_SIGNED_LOCAL_VOICE_ROOT", inputs)
        self.assertEqual(len(wait.MODULES), 20)
        self.assertEqual(set(wait.PLATFORMS), {"linux-x86_64", "windows-x86_64", "darwin-aarch64", "darwin-x86_64"})
        for platform in wait.PLATFORMS:
            items = wait.packages(platform, "abc", list(wait.MODULES))
            self.assertEqual(len({item.name for item in items}), 20)
            for cap, item in zip(wait.MODULES, items):
                from qa_ui_auto.ci_lanes import producers
                os_name = wait.PLATFORMS[platform]
                caller = jobs[f"packages-{os_name}-independent"]
                self.assertIn(f"packages-{os_name}-independent", jobs["summarize"]["needs"])
                if os_name == "macos":
                    self.assertEqual(caller["uses"], "./.github/workflows/qa-macos-packages.yml")
                    caller = yaml.safe_load((ROOT / caller["uses"]).read_text())["jobs"]["packages"]
                self.assertEqual(caller["name"], "${{ matrix.caller }}")
                self.assertEqual(caller["with"]["module"], "${{ matrix.module }}")
                self.assertEqual(caller["with"]["artifact_key"], "${{ matrix.key }}")
                builds = [{"platform_key": os_name, "capabilities": [cap]}]
                selected = producers(builds, os_name, "abc", False)[cap]
                slug = selected["module"]
                actual = selected["caller"] + f" / Sign official {slug} ({platform})"
                self.assertEqual(wait.producer_result(item, [job(actual, "success")]), "success")
                self.assertEqual(wait.producer_result(item, [job(selected["caller"] + " / source", "failure")]), "failure")
                self.assertEqual(item.signer, f"{item.caller} / Sign official {slug} ({platform})")
                suffix = item.name.removeprefix(f"qa-modular-package-{platform}-abc")
                if cap == "signed-module":
                    self.assertEqual(suffix, "")
                else:
                    self.assertTrue(suffix.startswith("-"))
                self.assertEqual(selected["key"], "abc" + suffix)
                directory = wait.MODULES[cap][0]
                key = "LOCAL_VOICE" if directory == "voice" else directory.upper().replace("-", "_")
                self.assertEqual(item.path, inputs[f"QA_SIGNED_{key}_ROOT"])
                self.assertEqual(wait.packages(platform, "abc", [cap]), [item])
        self.assertFalse(wait.packages("linux-x86_64", "abc", ["signed-roster", "rdp"]))

    def test_only_target_signer_and_shared_failures_are_terminal(self):
        jobs = [job("signed-mail / source", "success"),
                job("signed-mail / Build unsigned mail (linux-x86_64)", "success"),
                job("signed-mail / roster-mfa-frontend", "skipped"),
                job("signed-mail / Sign official mail (darwin-aarch64)", "failure"),
                job("signed-screenshot / source", "cancelled")]
        self.assertIsNone(wait.producer_result(MAIL, jobs))
        self.assertIsNone(wait.producer_result(MAIL, jobs + [job(MAIL.signer)]))
        for state in ["failure", "cancelled", "timed_out", "skipped", "success"]:
            self.assertEqual(wait.producer_result(MAIL, jobs + [job(MAIL.signer, state)]), state)
        self.assertEqual(wait.producer_result(MAIL, [job("signed-mail", "skipped")]), "skipped")
        self.assertEqual(wait.producer_result(MAIL, [job("signed-mail / source", "failure")]), "failure")
        self.assertEqual(wait.producer_result(MAIL, [job("signed-mail / desktop-frontend / frontend", "timed_out")]),
                         "timed_out")

    def test_apple_batch_replaces_only_the_matching_deferred_darwin_signers(self):
        batch = "packages-macos-shared / Sign Apple ARM64 hosts"
        for cap in ("signed-local-rdp", "signed-calculator", "signed-taoffice-excel", "signed-taoffice-video"):
            item, = wait.packages("darwin-aarch64", "key", [cap])
            skipped = job("packages-macos-shared / " + item.signer, "skipped")
            self.assertEqual(wait.producer_result(item, [skipped, job(batch, "skipped")]), "skipped")
            self.assertIsNone(wait.producer_result(item, [skipped, job(batch)]))
            for state in ("success", "cancelled", "failure"):
                self.assertEqual(wait.producer_result(item, [skipped, job(batch, state)]), state)
            failed = job("packages-macos-shared / " + item.builder, "failure")
            self.assertEqual(wait.producer_result(item, [job(batch, "success"), skipped, failed]), "failure")
            for platform in ("darwin-x86_64", "windows-x86_64", "linux-x86_64"):
                other, = wait.packages(platform, "key", [cap])
                self.assertIsNone(wait.producer_result(other, [job(batch, "failure")]))
        mac_mail, = wait.packages("darwin-aarch64", "key", ["signed-mail"])
        self.assertIsNone(wait.producer_result(mac_mail, [job(batch, "failure")]))
        for wave in ("shared", "independent"):
            self.assertEqual(wait.producer_result(mac_mail, [
                job(f"packages-macos-{wave} / " + mac_mail.signer, "cancelled")]), "cancelled")

    def test_gh_nonzero_304_is_cached_per_page_and_retry_does_not_lose_pages(self):
        page = {"artifacts": [{"id": i} for i in range(100)]}
        responses = [reply(200, page), reply(200, {"artifacts": []}, "second"),
                     reply(304), reply(502), reply(304), reply(200, {"artifacts": [READY]})]
        client = wait.ShardArtifacts("owner/repo", "1", 60)
        with patch("subprocess.run", side_effect=responses) as run, patch.object(client, "pause") as pause:
            self.assertEqual(len(client.listing("artifacts")), 100)
            seen = client.retry(lambda: client.listing("artifacts"))
            self.assertEqual(seen, page["artifacts"] + [READY])
            self.assertIn('If-None-Match: "second"', run.call_args.args[0])
            pause.assert_called_once_with(5)
            self.assertLessEqual(run.call_args.kwargs["timeout"], 60)

    def test_batch_ignores_expired_downloads_and_rechecks_after_sign_success(self):
        client = wait.ShardArtifacts("owner/repo", "1", 60)
        other, = wait.packages("linux-x86_64", "key", ["signed-local-voice"])
        voice = dict(READY, name=other.name, id=43)
        client.listing = Mock(side_effect=[[dict(READY, expired=True), voice], [job(MAIL.signer, "success")], [READY]])
        client.download = Mock(side_effect=[subprocess.TimeoutExpired("gh", 1), None, None])
        client.pause = Mock()
        wait.wait_and_download(client, [MAIL, other])
        self.assertEqual([c.args for c in client.download.call_args_list],
                         [(voice, other.path), (voice, other.path), (READY, MAIL.path)])
        self.assertEqual([c.args[0] for c in client.listing.call_args_list], ["artifacts", "jobs", "artifacts"])

    def test_deadline_missing_and_skipped_are_failures(self):
        client = wait.ShardArtifacts("owner/repo", "1", 0)
        with self.assertRaises(TimeoutError):
            wait.wait_and_download(client, [MAIL])
        for terminal, error in [(job(MAIL.signer, "success"), "absent"), (job("signed-mail", "skipped"), "skipped")]:
            client.listing = Mock(side_effect=[[], [terminal]])
            with self.assertRaisesRegex(RuntimeError, error):
                wait.wait_and_download(client, [MAIL], grace=0)

    def test_rate_limit_is_bounded(self):
        client = wait.ShardArtifacts("owner/repo", "1", 60)
        exc = subprocess.CalledProcessError(1, "gh", output=b"HTTP/2.0 429\nRetry-After: 20\r\n\r\n")
        client.pause = Mock()
        with self.assertRaises(subprocess.CalledProcessError):
            client.retry(Mock(side_effect=exc))
        self.assertEqual([c.args for c in client.pause.call_args_list], [(20,), (20,)])


if __name__ == "__main__":
    unittest.main()
