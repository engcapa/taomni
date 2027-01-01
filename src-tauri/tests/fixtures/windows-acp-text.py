"""Build and remove the independent Windows text fixture on a hosted worker."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def main():
    if os.name != "nt" or os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("RUNNER_OS") != "Windows":
        raise RuntimeError("The hosted Windows job is required")
    metadata = subprocess.check_output(["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"])
    debug = Path(json.loads(metadata)["target_directory"]) / "debug"
    subprocess.run(["cargo", "build", "--locked", "-p", "taomni-cli"], check=True)
    sibling = debug / "deps" / "taomni-cli.exe"
    with tempfile.TemporaryDirectory(prefix="taomni-qa-text-") as temp:
        worker = Path(temp) / "peer.exe"
        subprocess.run(["rustc", "--edition", "2024", "tests/fixtures/acp-windows-text.rs", "-o", worker],
                       check=True, timeout=120)
        cli = debug / "taomni-cli.exe"
        with sibling.open("xb") as dest:
            original = os.fstat(dest.fileno())
        try:
            with cli.open("rb") as source, sibling.open("r+b") as target:
                if not os.path.samestat(original, os.fstat(target.fileno())):
                    raise RuntimeError("The paired CLI was replaced")
                shutil.copyfileobj(source, target)
            pin = dict(name="offline.qa", version="1.0", isolation="windows-lpac-text-v1",
                       workerSha256=sha256(worker), cliSha256=sha256(cli))
            if sha256(sibling) != pin["cliSha256"]:
                raise RuntimeError("The paired CLI does not match")
            print("Hosted Windows ACP fixture", json.dumps(pin), flush=True)
            env = dict(os.environ, TAOMNI_ORCH_ACP_BIN=str(worker), TAOMNI_ORCH_ACP_V2_PIN=json.dumps(pin),
                       TAOMNI_LPAC_PRIVATE_MARKER="must-not-propagate")
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_windows_text_lpac_release_and_cleanup",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_offline_follow_up_uses_the_same_process_and_fresh_turn",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_offline_document_context_preserves_the_original_turn",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_offline_turn_file_flows_only_to_the_original_program",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            pin["isolation"] = "windows-lpac-workspace-v1"
            env["TAOMNI_ORCH_ACP_V2_PIN"] = json.dumps(pin)
            print("Hosted Windows ACP snapshot fixture", json.dumps(pin), flush=True)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_windows_workspace_lpac_review_and_teardown",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_offline_acp_review_binds_ack_idle_and_physical_stop",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_offline_snapshot_context_preserves_the_original_turn",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_offline_turn_file_keeps_the_original_snapshot_unchanged",
                            "--", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration::acp_actor::text_hosted::turn_file::orchestration_native_offline_csv_dialects_keep_independent_history",
                            "--", "--exact", "--ignored", "--test-threads=1", "--show-output"],
                           check=True, env=env, timeout=300)
        finally:
            if os.path.samestat(original, sibling.stat(follow_symlinks=False)):
                sibling.unlink()


if __name__ == "__main__":
    main()
