import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  applyZmodemToSummary,
  selectZmodemRun,
  verifyZmodemSummary,
} from "./qa-zmodem-workflow.mjs";

const workflowText = readFileSync(
  fileURLToPath(new URL("../.github/workflows/qa-ui-auto-platforms.yml", import.meta.url)),
  "utf8",
).replace(/\r\n/g, "\n");
const packageJson = JSON.parse(
  readFileSync(fileURLToPath(new URL("../package.json", import.meta.url)), "utf8"),
);

test("selectZmodemRun trims spaces, deduplicates platforms, and uses exact case ID matching", () => {
  const res = selectZmodemRun({
    eventName: "workflow_dispatch",
    caseIds: " TC-001 , TC-EXPLORER-005 , TC-105 ",
    platforms: " linux, windows , macos, linux ",
    macosRunner: "",
  });
  assert.equal(res.enabled, true);
  assert.deepEqual(res.requestedCaseIds, ["TC-EXPLORER-005", "TC-105"]);
  assert.deepEqual(res.platforms, ["linux", "windows", "macos"]);
  assert.equal(res.macosRunner, "macos-15");
  assert.deepEqual(res.matrix, [
    { platform: "linux", runner: "ubuntu-24.04" },
    { platform: "windows", runner: "windows-2022" },
    { platform: "macos", runner: "macos-15" },
  ]);
});

test("selectZmodemRun supports macOS-only and custom macos_runner", () => {
  const res = selectZmodemRun({
    eventName: "workflow_dispatch",
    caseIds: "TC-105",
    platforms: " macos , macos ",
    macosRunner: "macos-15-intel",
  });
  assert.equal(res.enabled, true);
  assert.deepEqual(res.platforms, ["macos"]);
  assert.equal(res.macosRunner, "macos-15-intel");
  assert.deepEqual(res.matrix, [{ platform: "macos", runner: "macos-15-intel" }]);
});

test("selectZmodemRun skips normal pull_request and unrelated or prefix-only case_ids", () => {
  const prRes = selectZmodemRun({
    eventName: "pull_request",
    caseIds: "TC-105",
    platforms: "linux,windows,macos",
    macosRunner: "macos-15",
  });
  assert.equal(prRes.enabled, false);
  assert.deepEqual(prRes.platforms, []);

  const prefixRes = selectZmodemRun({
    eventName: "workflow_dispatch",
    caseIds: "TC-1050,TC-EXPLORER-005-extra,TC-001",
    platforms: "linux,windows",
    macosRunner: "macos-15",
  });
  assert.equal(prefixRes.enabled, false);
  assert.deepEqual(prefixRes.matrix, []);
});

test("selectZmodemRun rejects invalid or empty platforms and invalid macos_runner", () => {
  assert.throws(
    () =>
      selectZmodemRun({
        eventName: "workflow_dispatch",
        caseIds: "TC-105",
        platforms: "linux, freebsd",
        macosRunner: "macos-15",
      }),
    /Invalid ZMODEM platform/,
  );

  assert.throws(
    () =>
      selectZmodemRun({
        eventName: "workflow_dispatch",
        caseIds: "TC-EXPLORER-005",
        platforms: " , ",
        macosRunner: "macos-15",
      }),
    /no valid platforms/i,
  );

  assert.throws(
    () =>
      selectZmodemRun({
        eventName: "workflow_dispatch",
        caseIds: "TC-105",
        platforms: "macos",
        macosRunner: "self-hosted-mac",
      }),
    /Invalid macos_runner/,
  );
});

test("verifyZmodemSummary passes when ZMODEM is not requested and does not fail unrelated summaries", () => {
  const res = verifyZmodemSummary({
    eventName: "pull_request",
    caseIds: "",
    platforms: "linux,windows,macos",
    selectResult: "skipped",
    liveResult: "skipped",
    enabledOutput: "",
  });
  assert.equal(res.required, false);
  assert.equal(res.ok, true);
  assert.deepEqual(res.errors, []);

  const unrelated = verifyZmodemSummary({
    eventName: "workflow_dispatch",
    caseIds: "TC-1050",
    platforms: "linux,windows",
    selectResult: "success",
    liveResult: "skipped",
    enabledOutput: "false",
    selectedPlatformsOutput: "[]",
  });
  assert.equal(unrelated.required, false);
  assert.equal(unrelated.ok, true);
});

test("verifyZmodemSummary validates full receipt set and detects missing, failed, skipped, or mismatched shards", () => {
  const root = mkdtempSync(join(tmpdir(), "taomni-zmodem-wf-"));
  try {
    const head = "7e28d24fba7858e7cafe247c410bdc36e0f1b36a";
    const winDir = join(root, "zmodem-receipt-windows-1-1");
    const macDir = join(root, "zmodem-receipt-macos-1-1");
    mkdirSync(winDir, { recursive: true });
    mkdirSync(macDir, { recursive: true });
    writeFileSync(
      join(winDir, "zmodem-receipt-windows.json"),
      JSON.stringify({ platform: "windows", runner: "windows-2022", head, exitCode: 0, passed: true }),
    );
    writeFileSync(
      join(macDir, "zmodem-receipt-macos.json"),
      JSON.stringify({ platform: "macos", runner: "macos-26", head, exitCode: 0, passed: true }),
    );

    const ok = verifyZmodemSummary({
      eventName: "workflow_dispatch",
      caseIds: "TC-105",
      platforms: "windows, macos",
      macosRunner: "macos-26",
      selectResult: "success",
      liveResult: "success",
      enabledOutput: "true",
      selectedPlatformsOutput: JSON.stringify(["windows", "macos"]),
      selectedMacosRunnerOutput: "macos-26",
      expectedHead: head,
      receiptsDir: root,
    });
    assert.equal(ok.required, true);
    assert.equal(ok.ok, true);
    assert.deepEqual(ok.observedPlatforms.sort(), ["macos", "windows"]);

    // Missing shard receipt (linux requested but absent)
    const missing = verifyZmodemSummary({
      eventName: "workflow_dispatch",
      caseIds: "TC-105",
      platforms: "linux, windows, macos",
      macosRunner: "macos-26",
      selectResult: "success",
      liveResult: "success",
      enabledOutput: "true",
      selectedPlatformsOutput: JSON.stringify(["linux", "windows", "macos"]),
      selectedMacosRunnerOutput: "macos-26",
      expectedHead: head,
      receiptsDir: root,
    });
    assert.equal(missing.ok, false);
    assert.ok(missing.errors.some((e) => e.includes('Missing ZMODEM live receipt for requested platform "linux"')));

    // Skipped live job when required
    const skippedLive = verifyZmodemSummary({
      eventName: "workflow_dispatch",
      caseIds: "TC-105",
      platforms: "windows, macos",
      macosRunner: "macos-26",
      selectResult: "success",
      liveResult: "skipped",
      enabledOutput: "true",
      selectedPlatformsOutput: JSON.stringify(["windows", "macos"]),
      selectedMacosRunnerOutput: "macos-26",
      expectedHead: head,
      receiptsDir: root,
    });
    assert.equal(skippedLive.ok, false);
    assert.ok(skippedLive.errors.some((e) => e.includes("zmodem-live job did not succeed")));

    // Failed receipt and summary JSON propagation
    writeFileSync(
      join(macDir, "zmodem-receipt-macos.json"),
      JSON.stringify({ platform: "macos", runner: "macos-26", head, exitCode: 1, passed: false }),
    );
    const failed = verifyZmodemSummary({
      eventName: "workflow_dispatch",
      caseIds: "TC-105",
      platforms: "windows, macos",
      macosRunner: "macos-26",
      selectResult: "success",
      liveResult: "failure",
      enabledOutput: "true",
      selectedPlatformsOutput: JSON.stringify(["windows", "macos"]),
      selectedMacosRunnerOutput: "macos-26",
      expectedHead: head,
      receiptsDir: root,
    });
    assert.equal(failed.ok, false);
    const summaryPath = join(root, "ci-summary.json");
    const mdPath = join(root, "summary.md");
    writeFileSync(summaryPath, JSON.stringify({ passed: true, report_ok: true, failures: [], infrastructure_errors: [] }));
    writeFileSync(mdPath, "# Summary\n");
    applyZmodemToSummary({ verification: failed, summaryJsonPath: summaryPath, summaryMdPaths: [mdPath] });
    const updated = JSON.parse(readFileSync(summaryPath, "utf8"));
    assert.equal(updated.passed, false);
    assert.equal(updated.zmodem.ok, false);
    assert.ok(updated.failures.some((f) => f.entry === "zmodem-live"));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("qa-ui-auto-platforms.yml wires zmodem selection, receipts, summarize gate, and frame tests", () => {
  assert.equal(packageJson.scripts["test:tools"], "node --test scripts/*.test.mjs");
  const zmodemSelect = workflowText.split("  zmodem-platforms:\n")[1].split("  zmodem-live:\n")[0];
  assert.match(zmodemSelect, /node scripts\/qa-zmodem-workflow\.mjs select/);
  assert.match(zmodemSelect, /QA_MACOS_RUNNER:\s*\$\{\{\s*inputs\.macos_runner\s*\}\}/);

  const zmodemLive = workflowText.split("  zmodem-live:\n")[1].split("  sftp-contracts:\n")[0];
  assert.match(zmodemLive, /needs\.zmodem-platforms\.outputs\.enabled == 'true'/);
  assert.match(zmodemLive, /runs-on:\s*\$\{\{\s*matrix\.runner\s*\}\}/);
  assert.match(zmodemLive, /add-to-path: false/);
  assert.match(zmodemLive, /Get-FileHash -Algorithm SHA256/);
  assert.match(zmodemLive, /ZM_RZ=.*lrz\.exe/);
  assert.match(zmodemLive, /ZM_SZ=.*lsz\.exe/);
  assert.doesNotMatch(zmodemLive, /set \+e/);
  assert.match(zmodemLive, /node scripts\/qa-zmodem-workflow\.mjs write-receipt/);

  const frontendContracts = workflowText.split("  frontend-contracts:\n")[1].split("  summarize:\n")[0];
  assert.match(frontendContracts, /scripts\/zmodem-frames\.test\.mjs/);
  assert.match(frontendContracts, /scripts\/qa-zmodem-workflow\.test\.mjs/);

  const summarize = workflowText.split("  summarize:\n")[1].split("  publish-issues:\n")[0];
  assert.match(summarize, /needs:\s*\[plan,\s*zmodem-platforms,\s*zmodem-live,/);
  assert.match(summarize, /node scripts\/qa-zmodem-workflow\.mjs verify/);
});
