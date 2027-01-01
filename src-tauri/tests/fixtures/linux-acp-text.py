"""Hosted namespace verification with a disposable CLI/Core pairing and no logins."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

CASES = (
    "orchestration_native_linux_offline_text_release_and_cleanup",
    "orchestration_native_offline_follow_up_uses_the_same_process_and_fresh_turn",
    "orchestration_native_offline_document_context_preserves_the_original_turn",
    "turn_file::orchestration_native_offline_turn_file_flows_only_to_the_original_program",
)


WORKSPACE_CASES = (
    "orchestration_native_linux_offline_workspace_locks_the_original_process",
    "orchestration_native_offline_snapshot_context_preserves_the_original_turn",
    "turn_file::orchestration_native_offline_turn_file_keeps_the_original_snapshot_unchanged",
    "turn_file::orchestration_native_offline_csv_dialects_keep_independent_history",
)


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def build_test():
    records = subprocess.check_output(
        ["cargo", "test", "--locked", "--lib", "-p", "taomni", "--no-run", "--message-format=json"],
        text=True,
    )
    paths = []
    for line in records.splitlines():
        record = json.loads(line)
        if record.get("reason") != "compiler-artifact" or not record.get("executable"):
            continue
        if record["target"]["name"] == "taomni_lib" and record["profile"]["test"]:
            paths.append(Path(record["executable"]).resolve(strict=True))
    if len(paths) != 1:
        raise RuntimeError("Expected one test binary from the same build")
    return paths[0]


def main():
    if sys.platform != "linux" or os.getenv("RUNNER_OS") != "Linux" or os.getenv("GITHUB_ACTIONS") != "true":
        raise RuntimeError("Requires isolated hosted Linux")
    tests = build_test()
    original = Path(os.environ["TAOMNI_QA_CLI"]).resolve(strict=True)
    if original != tests.parent.parent / "taomni-cli":
        raise RuntimeError("Unexpected CLI location")
    # Avoid a second copy of the large test binary or an executable in the
    # shared deps directory. The new path determines the private CLI sibling.
    with tempfile.TemporaryDirectory(dir=tests.parent.parent, prefix="acp-offline-") as temporary:
        bundle = Path(temporary)
        suite = bundle / "core-tests"
        os.link(tests, suite)
        cli = bundle / "taomni-cli"
        shutil.copyfile(original, cli)
        cli.chmod(0o700)
        worker = bundle / "peer"
        subprocess.run(
            ["rustc", "--edition", "2024", "-O", "tests/fixtures/acp-windows-text.rs", "-o", worker],
            check=True, timeout=120,
        )
        worker.chmod(0o700)
        pin = {
            "name": "offline.qa",
            "version": "1.0",
            "workerSha256": digest(worker),
            "cliSha256": digest(cli),
            "isolation": "linux-bwrap-text-v1",
        }
        if pin["cliSha256"] != digest(original):
            raise RuntimeError("CLI changed during pairing")
        for mode, cases in (("linux-bwrap-text-v1", CASES), ("linux-bwrap-workspace-v1", WORKSPACE_CASES)):
            pin["isolation"] = mode
            print("Linux ACP offline pair", json.dumps(pin), flush=True)
            env = dict(os.environ, TAOMNI_ORCH_ACP_BIN=str(worker), TAOMNI_ORCH_ACP_V2_PIN=json.dumps(pin))
            for entry in cases:
                name = "orchestration::acp_actor::text_hosted::" + entry
                result = subprocess.run(
                    [suite, "--exact", name, "--ignored", "--test-threads=1", "--show-output"],
                    check=False, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=env, timeout=300, text=True,
                )
                print(result.stdout, flush=True)
                result.check_returncode()
                if (
                    result.stdout.splitlines().count("test " + name + " ... ok") != 1
                    or "test result: ok. 1 passed; 0 failed; 0 ignored" not in result.stdout
                ):
                    raise RuntimeError("Missing native receipt for " + name)
                if digest(cli) != pin["cliSha256"] or digest(worker) != pin["workerSha256"]:
                    raise RuntimeError("The offline pair changed")


if __name__ == "__main__":
    main()
