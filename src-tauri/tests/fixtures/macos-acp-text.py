"""Native hosted fixture for private, self-signed QA bundles. Never uses a release identity."""
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import secrets
import shutil
import subprocess
import tempfile
import uuid

CASE = "orchestration_native_macos_signed_wasi_text_release_and_cleanup"
WORKSPACE_CASE = "orchestration_native_macos_signed_wasi_workspace_review_and_teardown"
TURN_FILE = "orchestration_native_offline_turn_file_flows_only_to_the_original_program"
TURN_WORKSPACE = "orchestration_native_offline_turn_file_keeps_the_original_snapshot_unchanged"
CSV_HISTORY = "orchestration::acp_actor::text_hosted::turn_file::orchestration_native_offline_csv_dialects_keep_independent_history"
DOCUMENT_FOLLOW = "orchestration_native_offline_document_context_preserves_the_original_turn"
SNAPSHOT_FOLLOW = "orchestration_native_offline_snapshot_context_preserves_the_original_turn"
FOLLOW_CASE = "orchestration_native_offline_follow_up_uses_the_same_process_and_fresh_turn"
OUTPUT_CASE = "orchestration_native_offline_acp_review_binds_ack_idle_and_physical_stop"


def run(*args, **options):
    return subprocess.run(args, check=True, text=True, timeout=options.pop("timeout", 120), **options)


def output(*args):
    return run(*args, stdout=subprocess.PIPE).stdout.strip()


def fingerprint(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def build():
    run("cargo", "build", "--locked", "-p", "taomni-cli", timeout=900)
    run("cargo", "build", "--locked", "-p", "taomni-agent-isolation", "--features", "mac-helper",
        "--bin", "taomni-agent-check", timeout=900)
    debug = Path(json.loads(output("cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"))["target_directory"]) / "debug"
    built = run("cargo", "test", "--locked", "--lib", "--no-run", "--message-format=json-render-diagnostics",
                stdout=subprocess.PIPE, timeout=5400)
    rows = [json.loads(line) for line in built.stdout.splitlines() if line.startswith("{")]
    paths = [Path(row["executable"]) for row in rows if row.get("executable")
             and row.get("profile", {}).get("test") and row.get("target", {}).get("name") == "taomni_lib"]
    if len(paths) != 1:
        raise RuntimeError("Missing core test executable")
    return paths[0], debug / "taomni-cli", debug / "taomni-agent-check"


def sign_temporary(root, test, cli, helper):
    # Limit all keychain writes and certificate use to this disposable runner.
    # Never add a trust anchor, change the login keychain or use external keys.
    identity = "Taomni Isolated QA " + uuid.uuid4().hex
    keychain = root / "qa.keychain-db"
    key = root / "temporary.key"
    cert = root / "temporary.pem"
    bundle = root / "temporary.p12"
    password = secrets.token_hex(32)
    print("::add-mask::" + password, flush=True)
    openssl = Path(output("brew", "--prefix", "openssl@3")) / "bin/openssl"
    run(openssl, "req", "-newkey", "rsa:3072", "-x509", "-nodes", "-days", "1",
        "-subj", "/CN=" + identity, "-addext", "basicConstraints=critical,CA:false",
        "-addext", "keyUsage=critical,digitalSignature", "-addext", "extendedKeyUsage=critical,codeSigning",
        "-out", cert, "-keyout", key, stderr=subprocess.DEVNULL)
    run(openssl, "pkcs12", "-export", "-legacy", "-in", cert, "-inkey", key, "-out", bundle,
        "-passout", "stdin", input=password + "\n")
    run("security", "create-keychain", "-p", password, keychain)
    try:
        run("security", "unlock-keychain", "-p", password, keychain)
        run("security", "import", bundle, "-k", keychain, "-P", password, "-T", "/usr/bin/codesign")
        run("security", "set-key-partition-list", "-S", "apple-tool:,apple:,codesign:", "-s", "-k", password,
            keychain, stdout=subprocess.DEVNULL)
        base = ["codesign", "--force", "--timestamp=none", "--keychain", keychain, "--sign", identity]
        run(*base, "--identifier", "com.taomni.app.qa.cli", cli)
        run(*base, "--entitlements", "crates/taomni-agent-isolation/Entitlements.plist", helper)
        app = test.parents[2]
        run(*base, app)
        run("codesign", "--verify", "--strict", "--deep", app)
    finally:
        run("security", "delete-keychain", keychain)


def verify(root, artifacts):
    contents = root / "Offline QA.app/Contents"
    binaries = contents / "MacOS"
    helpers = contents / "Helpers"
    binaries.mkdir(parents=True)
    helpers.mkdir()
    test = binaries / "taomni-qa"
    cli = binaries / "taomni-cli"
    helper = helpers / "taomni-agent-check"
    for source, dest in zip(artifacts, [test, cli, helper], strict=True):
        shutil.copyfile(source, dest)
        dest.chmod(0o755)
    (contents / "Info.plist").write_bytes(plistlib.dumps(dict(
        CFBundleExecutable=test.name, CFBundleIdentifier="com.taomni.app.qa",
        CFBundlePackageType="APPL", CFBundleVersion="1", CFBundleName="Offline QA",
    )))
    sign_temporary(root, test, cli, helper)
    worker = root / "demo.wasm"
    run("rustc", "--edition=2024", "-O", "--target", "wasm32-unknown-unknown",
        "--crate-type=cdylib", "-Cstrip=debuginfo", "tests/fixtures/acp-wasi.rs", "-o", worker)
    worker.chmod(0o400)
    pin = dict(name="wasi.qa", version="1.0", isolation="macos-wasi-text-v1",
               workerSha256=fingerprint(worker), cliSha256=fingerprint(cli))
    report = dict(source=os.environ["GITHUB_SHA"], architecture=platform.machine(), helper=fingerprint(helper),
                  host=fingerprint(test), identity="disposable-qa")
    workspace = dict(pin, isolation="macos-wasi-workspace-v1")
    for case, profile in [(CASE, pin), (FOLLOW_CASE, pin), (DOCUMENT_FOLLOW, pin), (TURN_FILE, pin),
                          (WORKSPACE_CASE, workspace), (OUTPUT_CASE, workspace), (SNAPSHOT_FOLLOW, workspace),
                          (TURN_WORKSPACE, workspace), (CSV_HISTORY, workspace)]:
        print(json.dumps(dict(report, pin=profile, case=case)), flush=True)
        selection = ["--exact", case] if case == CSV_HISTORY else [case]
        run(test, *selection, "--ignored", "--test-threads=1", "--show-output", timeout=180, env={
            "HOME": os.environ["HOME"], "TMPDIR": str(root), "GITHUB_ACTIONS": "true",
            "PATH": "/usr/bin:/usr/sbin:/bin", "TAOMNI_ORCH_ACP_BIN": str(worker),
            "TAOMNI_ORCH_ACP_V2_PIN": json.dumps(profile),
        })
        if (fingerprint(helper) != report["helper"] or fingerprint(cli) != profile["cliSha256"]
                or fingerprint(test) != report["host"] or fingerprint(worker) != profile["workerSha256"]):
            raise RuntimeError("QA companions changed during the test")


def main():
    if os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("RUNNER_OS") != "macOS" or platform.system() != "Darwin":
        raise RuntimeError("The hosted macOS job is required")
    with tempfile.TemporaryDirectory(prefix="taomni-qa-wasi-") as folder:
        verify(Path(folder).resolve(), build())


if __name__ == "__main__":
    main()
