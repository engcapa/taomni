"""Windows host regression with inert processes and no certificate trust changes."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
import platform
import subprocess

from ..console_process import console_kwargs
from native_build import ROOT
from ..browser_core_contract import retired_commands
from ..browser_core_windows import observe_core
from ..deadline import remaining_timeout
from ..provenance import source_identity
from ..steps import StepError
from .browser_core_only import ORIGINS, Scope, candidate, retained_marker

CASE = "TC-BV2-WIN-004"
FLOW = ("startup", "restart", "jobs")
REQUIRED = (
    "installed::runtime::recovery::tests::vetoes_running_image_and_an_open_or_replaced_owner",
    "installed::runtime::recovery::tests::rejects_foreign_marker_paths_and_nonempty_profiles",
    "installed::runtime::recovery::processes::retiring_process_requires_a_complete_census_after_access_denied",
    "installed::census::tests::require_unique_hardware_and_network_roles",
    "installed::sockets::tests::windows_endpoint_policy_excludes_other_jobs_and_fails_closed",
    "installed::sockets::tests::windows_endpoint_sampling_observes_real_tcp_and_rejects_udp",
    "integration::process_loss_disconnects_both_pages_and_only_explicit_reopen_gets_a_fresh_job",
    "integration::zero_exit_without_terminal_reply_is_still_a_protocol_failure",
    "integration::rejected_exit_blocks_later_page_tickets_and_preserves_the_owner_marker",
    "integration::relay::application_proxy_handshake_and_hostname_survive_the_control_pipe_and_stop_on_close",
    "job::tests::cef_paths_round_trip_without_loss_or_device_names",
    "job::tests::only_the_enrolled_live_child_can_receive_an_approval",
    "job::tests::reject_unsigned_image_before_preparing_or_starting_a_process",
    "job::trust::tests::verify_inbox_signature_offline_and_reject_wrong_handle_or_unsigned_image",
    "tests::native_binding_requires_the_sdk_generation_and_cannot_be_replaced",
    "tests::approve_only_sends_the_local_ephemeral_ticket_and_never_the_upstream",
)


def directory(owner) -> Path:
    target = Path(owner.case_dir).absolute()
    if (owner.case_id != CASE or tuple(owner.fixtures) != ("reset_db", "browser_windows_host")
            or owner.cfg["app"]["mode"] != "native" or platform.system() != "Windows"
            or platform.machine() != "AMD64" or not target.is_dir() or target.resolve() != target
            or target.name != CASE or target.parent != Path(owner.report_root).absolute()):
        raise StepError("Expected the isolated Windows x64 browser host case")
    return target


def setup(owner):
    target = directory(owner)
    if hasattr(owner, "browser_windows_host"):
        raise StepError("Duplicate Windows host fixture")
    scope = Scope("native", target, retired_commands(ROOT), ORIGINS["Windows"])
    proof = candidate(owner, scope)
    with (target / "host-core-preflight.json").open("x", encoding="utf8") as stream:
        json.dump(proof, stream)
    owner.browser_windows_host = (scope, proof["sourceSha256"])


def run_jobs(target: Path, source: str) -> dict:
    if source_identity(ROOT) != source:
        raise StepError("Browser sources changed before the Windows host tests")
    # Fixed crate, feature and filter. Never run commands supplied by cases.
    command = [
        "cargo", "test", "--locked", "--lib", "-p", "taomni-plugin-tao-browser",
        "--features", "windows-cef-candidate", "pages::windows::", "--",
        "--test-threads=1", "--format", "pretty", "--color", "never",
    ]
    result = subprocess.run(command, cwd=ROOT / "src-tauri", capture_output=True,
                            timeout=remaining_timeout(450), **console_kwargs())
    lines = result.stdout.decode("utf8", "replace").splitlines()
    tests = [f"pages::windows::{name}" for name in REQUIRED]
    passed = [name for name in tests if lines.count(f"test {name} ... ok") == 1]
    record = {
        "sourceSha256": source, "passed": passed, "expected": tests,
        "exitCode": result.returncode, "outputSha256": hashlib.sha256(result.stdout).hexdigest(),
        "diagnosticsSha256": hashlib.sha256(result.stderr).hexdigest(),
        "process": "inert unit-test executable", "cef": False,
    }
    with (target / "host-jobs.json").open("x", encoding="utf8") as stream:
        json.dump(record, stream, sort_keys=True)
    saved = json.loads((target / "host-jobs.json").read_bytes())
    if (saved != record or saved["cef"] is not False or len(set(tests)) != 16
            or result.returncode or passed != tests or source_identity(ROOT) != source
            or not any(line.startswith("test result: ok.") for line in lines)):
        raise StepError("Missing or failed Windows browser host test. Inspect host-jobs.json")
    return record


def run(ctx, phase):
    owner = getattr(ctx, "fixture_context", None)
    if not hasattr(owner, "browser_windows_host"):
        raise StepError("Missing browser host fixture")
    scope, source = owner.browser_windows_host
    target = directory(owner)
    if (scope.directory != target or Path(ctx.case_dir).absolute() != target
            or ctx.cfg["app"]["mode"] != "native" or scope.current >= len(FLOW)
            or FLOW[scope.current] != phase):
        raise StepError("Unexpected Windows host phase or scope")
    core = observe_core(ctx.session, scope.binary_digest)
    identity = (core["pid"], core["created"])
    if phase == "restart" and identity == scope.application:
        raise StepError("QA Core did not restart")
    if phase == "jobs":
        if identity != scope.application:
            raise StepError("QA Core changed before the Windows Job tests")
        run_jobs(target, source)
        core = observe_core(ctx.session, scope.binary_digest)
        if (core["pid"], core["created"]) != identity:
            raise StepError("QA Core changed during the Windows Job tests")
    evidence = {"core": core, "retained": retained_marker(owner)}
    with (target / f"host-{phase}-core.json").open("x", encoding="utf8") as stream:
        json.dump(evidence, stream)
    scope.current += 1
    scope.application = identity
    return f"Windows browser host and isolated Core verified at {phase}"
