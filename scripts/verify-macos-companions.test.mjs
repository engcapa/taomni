import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { companionReceipt } from "./verify-macos-companions.mjs";

const env = {
  GITHUB_ACTIONS: "true", GITHUB_SHA: "a".repeat(40), GITHUB_RUN_ID: "36", GITHUB_RUN_ATTEMPT: "2",
  ImageOS: "macos15", ImageVersion: "20261201.2", MACOS_SIGNING_MODE: "self-signed",
  MACOS_SIGNING_CERT_SHA1: "A".repeat(40), MACOS_NOTARIZE: "false", APPLE_PASSWORD: "never-record",
};

function base() {
  const measurement = (value) => ({ bytes: 17, sha256: value.repeat(64) });
  const programs = { taomni: measurement("0"), "taomni-cli": measurement("1"), "taomni-agent-check": measurement("2") };
  const result = { kind: "macos.app-sandbox.v1", ok: true, helperOnly: true, processGroup: true,
    sandbox: true, allowedRead: true, deniedRead: true, deniedWrite: true, deniedLoopback: true, cleaned: true };
  return {
    arch: "arm64", runnerArch: "arm64", target: "aarch64-apple-darwin", version: "1.2.3-test.1+build",
    copies: [programs, structuredClone(programs), structuredClone(programs)],
    image: { name: "Taomni_1.2.3_aarch64.dmg", ...measurement("3"), before: "3".repeat(64) },
    archive: { name: "Taomni.app.tar.gz", ...measurement("4"), before: "4".repeat(64) },
    status: 3, notarized: false, quarantine: "absent",
    check: { arch: "arm64", source: env.GITHUB_SHA, binary: measurement("1").sha256,
      target: measurement("2").sha256, executed: true, results: [{ ...result }, { ...result }] },
  };
}

test("preserves a negative Gatekeeper assessment alongside a signed matching payload and two checks", () => {
  const input = base();
  for (const copy of input.copies) copy["taomni-cli"].path = "/Users/never-record";
  const receipt = companionReceipt(input, env);
  assert.equal(receipt.runner.attempt, "2");
  assert.equal(receipt.source, env.GITHUB_SHA);
  assert.equal(receipt.version, input.version);
  assert.equal(receipt.target, input.target);
  assert.equal(receipt.signing.certificateSha1, env.MACOS_SIGNING_CERT_SHA1);
  assert.equal(receipt.mountedApp.accepted, false);
  assert.equal(receipt.mountedApp.gatekeeperExit, 3);
  assert.equal(receipt.mountedApp.notarizedSource, false);
  assert.equal(receipt.helper.results.length, 2);
  assert.equal(receipt.image.sha256, input.image.sha256);
  assert.equal(receipt.updater.sha256, input.archive.sha256);
  assert.equal(receipt.programs["taomni-cli"].sha256, input.check.binary);
  assert.doesNotMatch(JSON.stringify(receipt), /never-record/);
});

test("Intel built on ARM cannot claim a native run, or reuse one from another machine", () => {
  const fields = { arch: "x86_64", target: "x86_64-apple-darwin" };
  const check = { arch: fields.arch, source: env.GITHUB_SHA, executed: false, reason: "different-runner-architecture" };
  const input = { ...base(), ...fields, check };
  assert.deepEqual(companionReceipt(input, env).helper, { executed: false, reason: check.reason });
  for (const extra of [{ results: [] }, { reason: "failed" }, { executed: true }]) {
    assert.throws(() => companionReceipt({ ...input, check: { ...check, ...extra } }, env));
  }
  assert.throws(() => companionReceipt({ ...input, runnerArch: "x86_64" }, env));
  assert.throws(() => companionReceipt({ ...input, check: { ...base().check, arch: "x86_64" } }, env));
  assert.equal(companionReceipt({ ...input, runnerArch: "x86_64",
    check: { ...base().check, arch: "x86_64" } }, env).helper.executed, true);
});

test("required notarization needs an affirmative assessment and the notarized source", () => {
  const signed = { ...env, MACOS_SIGNING_MODE: "developer-id", MACOS_NOTARIZE: "true" };
  const input = { ...base(), status: 0, notarized: true, quarantine: "present" };
  assert.equal(companionReceipt(input, signed).mountedApp.accepted, true);
  for (const extra of [{ status: 3 }, { status: -1 }, { status: 127 }, { notarized: false }, { quarantine: "cleared" }]) {
    assert.throws(() => companionReceipt({ ...input, ...extra }, signed));
  }
  assert.throws(() => companionReceipt(input, env));
});

for (const program of Object.keys(base().copies[0])) {
  test("requires identical bytes in all three copies of " + program, () => {
    for (const index of [0, 1, 2]) {
      for (const change of [{ sha256: "b".repeat(64) }, { bytes: 18 }, { bytes: 0 }, { sha256: undefined }]) {
        const input = base();
        Object.assign(input.copies[index][program], change);
        assert.throws(() => companionReceipt(input, env));
      }
    }
  });
}

test("binds the native check to both programs, the source, the architecture and every control", () => {
  for (const change of [{ arch: "x86_64" }, { binary: "f".repeat(64) }, { target: "e".repeat(64) },
    { source: "b".repeat(40) }, { executed: false }, { results: [] }]) {
    const input = base();
    Object.assign(input.check, change);
    assert.throws(() => companionReceipt(input, env));
  }
  for (const index of [0, 1]) {
    const input = base();
    input.check.results[index].deniedLoopback = false;
    assert.throws(() => companionReceipt(input, env));
  }
});

test("does not accept changed packages, missing originals, wrong targets or unsafe filenames", () => {
  const input = base();
  for (const key of ["image", "archive"]) {
    for (const change of [{ before: "5".repeat(64) }, { name: "elsewhere/" + input[key].name },
      { name: "agent-check.json" }, { bytes: -1 }]) {
      assert.throws(() => companionReceipt({ ...input, [key]: { ...input[key], ...change } }, env));
    }
  }
  for (const extra of [{ copies: input.copies.slice(1) }, { version: "stale" }, { runnerArch: "arm" },
    { arch: "arm" }, { target: "x86_64-apple-darwin" }]) {
    assert.throws(() => companionReceipt({ ...input, ...extra }, env));
  }
});

test("requires a hosted runner identity and a pinned certificate", () => {
  for (const key of Object.keys(env).filter((key) => key !== "APPLE_PASSWORD")) {
    assert.throws(() => companionReceipt(base(), { ...env, [key]: "" }));
  }
  assert.throws(() => companionReceipt(base(), { ...env, MACOS_SIGNING_MODE: "adhoc" }));
});

test("only exposes the receipt after read-only verification and successful volume cleanup", () => {
  const gate = readFileSync(new URL("./verify-macos-release-bundle.sh", import.meta.url), "utf8");
  const verification = gate.slice(gate.indexOf("verify_image() ("));
  assert.match(verification, /hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "\$mount" "\$image"/);
  assert.match(verification, /trap cleanup_image EXIT/);
  assert.match(verification, /hdiutil detach "\$mount" \|\| exit 1/);
  assert.doesNotMatch(verification, /rm -rf|xattr -(c|d)|spctl --disable/);
  for (const expected of ["verify_agent_helper", "verify_companion", "verify_certificate_signature", "verify_separate_installer",
    "verify_test_fixture_absent", "verify-macos-runtime-paths.sh", "spctl --assess", "stapler validate"]) {
    assert.ok(verification.indexOf(expected) > 0 && verification.indexOf(expected) < verification.indexOf("verify-macos-companions.mjs"));
  }
  assert.ok(verification.indexOf("verify_image \"") > verification.indexOf("verify-macos-companions.mjs"));
  assert.match(verification, /verify_image "[\s\S]*cp "\$verification_dir\/macos-agent-companion.json" "\$output\/"/);
});
