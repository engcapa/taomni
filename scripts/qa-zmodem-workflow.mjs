import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { appendFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

export const ZMODEM_CASE_IDS = Object.freeze(["TC-EXPLORER-005", "TC-105"]);
export const ALLOWED_PLATFORMS = Object.freeze(["linux", "windows", "macos"]);
export const ALLOWED_MACOS_RUNNERS = Object.freeze([
  "macos-15",
  "macos-15-intel",
  "macos-26",
]);
export const DEFAULT_MACOS_RUNNER = "macos-15";

const TARGET_CASE_SET = new Set(ZMODEM_CASE_IDS);
const ALLOWED_PLATFORM_SET = new Set(ALLOWED_PLATFORMS);
const ALLOWED_MACOS_RUNNER_SET = new Set(ALLOWED_MACOS_RUNNERS);

export function parseCsvTokens(raw) {
  if (typeof raw !== "string") return [];
  return raw
    .split(",")
    .map((part) => part.trim())
    .filter((part) => part.length > 0);
}

export function resolveMacosRunner(raw) {
  const value = typeof raw === "string" ? raw.trim() : "";
  const runner = value || DEFAULT_MACOS_RUNNER;
  if (!ALLOWED_MACOS_RUNNER_SET.has(runner)) {
    throw new Error(
      `Invalid macos_runner "${runner}". Allowed values: ${ALLOWED_MACOS_RUNNERS.join(", ")}`,
    );
  }
  return runner;
}

export function runnerForPlatform(platform, macosRunner) {
  if (platform === "linux") return "ubuntu-24.04";
  if (platform === "windows") return "windows-2022";
  if (platform === "macos") return macosRunner;
  throw new Error(`Unsupported platform "${platform}"`);
}

export function selectZmodemRun({
  eventName,
  caseIds = "",
  platforms = "",
  macosRunner = "",
}) {
  const resolvedMacosRunner = resolveMacosRunner(macosRunner);
  if (eventName !== "workflow_dispatch") {
    return {
      enabled: false,
      requestedCaseIds: [],
      platforms: [],
      matrix: [],
      macosRunner: resolvedMacosRunner,
    };
  }

  const parsedCaseIds = parseCsvTokens(caseIds);
  const requestedCaseIds = [...new Set(parsedCaseIds.filter((id) => TARGET_CASE_SET.has(id)))];
  if (requestedCaseIds.length === 0) {
    return {
      enabled: false,
      requestedCaseIds: [],
      platforms: [],
      matrix: [],
      macosRunner: resolvedMacosRunner,
    };
  }

  const rawTokens = parseCsvTokens(platforms);
  if (rawTokens.length === 0) {
    throw new Error(
      `ZMODEM live transfer requested by [${requestedCaseIds.join(", ")}] but no valid platforms were specified.`,
    );
  }

  const invalid = rawTokens.filter((token) => !ALLOWED_PLATFORM_SET.has(token));
  if (invalid.length > 0) {
    throw new Error(
      `Invalid ZMODEM platform(s): ${invalid.join(", ")}. Allowed values: ${ALLOWED_PLATFORMS.join(", ")}`,
    );
  }

  const deduped = [...new Set(rawTokens)];
  const matrix = deduped.map((platform) => ({
    platform,
    runner: runnerForPlatform(platform, resolvedMacosRunner),
  }));

  return {
    enabled: true,
    requestedCaseIds,
    platforms: deduped,
    matrix,
    macosRunner: resolvedMacosRunner,
  };
}

function collectReceiptFiles(dir) {
  if (!dir || !existsSync(dir)) return [];
  const results = [];
  const stack = [dir];
  while (stack.length > 0) {
    const current = stack.pop();
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const fullPath = join(current, entry.name);
      if (entry.isDirectory()) {
        stack.push(fullPath);
      } else if (entry.isFile() && /^zmodem-receipt-.*\.json$/i.test(entry.name)) {
        results.push(fullPath);
      }
    }
  }
  return results.sort();
}

export function verifyZmodemSummary({
  eventName,
  caseIds = "",
  platforms = "",
  macosRunner = "",
  selectResult = "skipped",
  liveResult = "skipped",
  enabledOutput = "",
  selectedPlatformsOutput = "",
  selectedMacosRunnerOutput = "",
  expectedHead = "",
  receiptsDir = "",
}) {
  let expectedFromInputs = null;
  let inputError = null;
  try {
    expectedFromInputs = selectZmodemRun({
      eventName,
      caseIds,
      platforms,
      macosRunner,
    });
  } catch (err) {
    inputError = err instanceof Error ? err.message : String(err);
  }

  const enabledBySelect = enabledOutput === "true";
  const shouldRequire =
    Boolean(expectedFromInputs?.enabled) ||
    enabledBySelect ||
    (eventName === "workflow_dispatch" &&
      parseCsvTokens(caseIds).some((id) => TARGET_CASE_SET.has(id)));

  const errors = [];

  if (!shouldRequire) {
    if (selectResult !== "success" && selectResult !== "skipped") {
      errors.push(`zmodem-platforms ended with unexpected status: ${selectResult}`);
    }
    if (liveResult !== "success" && liveResult !== "skipped") {
      errors.push(`zmodem-live ended with unexpected status: ${liveResult}`);
    }
    return {
      required: false,
      ok: errors.length === 0,
      expectedPlatforms: [],
      observedPlatforms: [],
      receipts: [],
      errors,
    };
  }

  if (inputError) {
    errors.push(inputError);
  }
  if (selectResult !== "success") {
    errors.push(`zmodem-platforms job did not succeed (result=${selectResult}).`);
  }
  if (!enabledBySelect) {
    errors.push("zmodem-platforms did not enable ZMODEM execution for a requested ZMODEM case.");
  }
  if (liveResult !== "success") {
    errors.push(`zmodem-live job did not succeed (result=${liveResult}).`);
  }

  let expectedPlatforms = [];
  if (selectedPlatformsOutput) {
    try {
      const parsed = JSON.parse(selectedPlatformsOutput);
      if (Array.isArray(parsed)) {
        expectedPlatforms = parsed.filter((item) => typeof item === "string");
      } else {
        errors.push("zmodem-platforms output platforms is not a JSON array.");
      }
    } catch {
      errors.push(`Failed to parse zmodem-platforms output platforms: ${selectedPlatformsOutput}`);
    }
  } else if (expectedFromInputs?.platforms?.length) {
    expectedPlatforms = expectedFromInputs.platforms;
  }

  if (expectedPlatforms.length === 0) {
    errors.push("No expected ZMODEM platforms were resolved for a requested ZMODEM run.");
  }

  const expectedRunnerMac =
    selectedMacosRunnerOutput || expectedFromInputs?.macosRunner || DEFAULT_MACOS_RUNNER;

  const receiptFiles = collectReceiptFiles(receiptsDir);
  const receipts = [];
  const seenPlatforms = new Map();

  for (const filePath of receiptFiles) {
    let parsed;
    try {
      parsed = JSON.parse(readFileSync(filePath, "utf8"));
    } catch (err) {
      errors.push(`Invalid ZMODEM receipt JSON at ${filePath}: ${err instanceof Error ? err.message : String(err)}`);
      continue;
    }
    receipts.push({ file: filePath, ...parsed });
    const platform = parsed.platform;
    if (typeof platform !== "string" || !ALLOWED_PLATFORM_SET.has(platform)) {
      errors.push(`Receipt ${filePath} has invalid platform "${String(platform)}".`);
      continue;
    }
    if (seenPlatforms.has(platform)) {
      errors.push(`Duplicate ZMODEM receipt found for platform "${platform}".`);
      continue;
    }
    seenPlatforms.set(platform, parsed);

    if (!expectedPlatforms.includes(platform)) {
      errors.push(`Unexpected ZMODEM receipt for unrequested platform "${platform}".`);
    }
    if (parsed.passed !== true || parsed.exitCode !== 0) {
      errors.push(`ZMODEM live transfer failed on ${platform} (exitCode=${String(parsed.exitCode)}).`);
    }
    if (expectedHead && parsed.head !== expectedHead) {
      errors.push(
        `ZMODEM receipt head mismatch on ${platform}: expected ${expectedHead}, observed ${String(parsed.head)}.`,
      );
    }
    const expectedRunner = runnerForPlatform(platform, expectedRunnerMac);
    if (parsed.runner !== expectedRunner) {
      errors.push(
        `ZMODEM receipt runner mismatch on ${platform}: expected ${expectedRunner}, observed ${String(parsed.runner)}.`,
      );
    }
  }

  for (const platform of expectedPlatforms) {
    if (!seenPlatforms.has(platform)) {
      errors.push(`Missing ZMODEM live receipt for requested platform "${platform}".`);
    }
  }

  const observedPlatforms = [...seenPlatforms.keys()];

  return {
    required: true,
    ok: errors.length === 0,
    expectedPlatforms,
    observedPlatforms,
    receipts,
    errors,
  };
}

export function applyZmodemToSummary({
  verification,
  summaryJsonPath = "",
  summaryMdPaths = [],
}) {
  if (summaryJsonPath && existsSync(summaryJsonPath)) {
    const summary = JSON.parse(readFileSync(summaryJsonPath, "utf8"));
    summary.zmodem = {
      required: verification.required,
      ok: verification.ok,
      expected_platforms: verification.expectedPlatforms,
      observed_platforms: verification.observedPlatforms,
      receipts: verification.receipts.map((r) => ({
        platform: r.platform,
        runner: r.runner,
        head: r.head,
        passed: r.passed,
        exit_code: r.exitCode,
      })),
      errors: verification.errors,
    };
    if (!verification.ok) {
      summary.passed = false;
      summary.report_ok = false;
      summary.infrastructure_errors = summary.infrastructure_errors || [];
      summary.failures = summary.failures || [];
      for (const message of verification.errors) {
        summary.infrastructure_errors.push({ entry: "zmodem-live", message });
        summary.failures.push({
          entry: "zmodem-live",
          group_id: "zmodem-live",
          case: "zmodem-live",
          message,
        });
      }
    }
    writeFileSync(summaryJsonPath, JSON.stringify(summary, null, 2) + "\n", "utf8");
  }

  if (verification.required || !verification.ok) {
    const lines = [
      "",
      `ZMODEM live transfer: ${verification.ok ? "PASSED" : "FAILED"} ` +
        `(expected=[${verification.expectedPlatforms.join(", ")}], ` +
        `observed=[${verification.observedPlatforms.join(", ")}])`,
    ];
    for (const receipt of verification.receipts) {
      lines.push(
        `- ${receipt.platform} (${receipt.runner}, head=${receipt.head || "unknown"}): ` +
          `${receipt.passed ? "passed" : "failed"} (exit=${String(receipt.exitCode)})`,
      );
    }
    for (const err of verification.errors) {
      lines.push(`- ERROR: ${err}`);
    }
    const block = lines.join("\n") + "\n";
    for (const mdPath of summaryMdPaths) {
      if (!mdPath) continue;
      appendFileSync(mdPath, block, "utf8");
    }
  }
}

function writeGithubOutputs(entries) {
  const outputPath = process.env.GITHUB_OUTPUT;
  const lines = Object.entries(entries).map(([key, value]) => `${key}=${value}`);
  if (outputPath) {
    appendFileSync(outputPath, lines.join("\n") + "\n", "utf8");
  } else {
    process.stdout.write(lines.join("\n") + "\n");
  }
}

function runCli(argv) {
  const command = argv[0];
  if (command === "select") {
    const result = selectZmodemRun({
      eventName: process.env.QA_EVENT_NAME || "",
      caseIds: process.env.QA_CASE_IDS || "",
      platforms: process.env.QA_PLATFORMS || "",
      macosRunner: process.env.QA_MACOS_RUNNER || "",
    });
    writeGithubOutputs({
      enabled: result.enabled ? "true" : "false",
      platforms: JSON.stringify(result.platforms),
      matrix: JSON.stringify(result.matrix),
      macos_runner: result.macosRunner,
      requested_case_ids: JSON.stringify(result.requestedCaseIds),
    });
    return;
  }

  if (command === "write-receipt") {
    const outputFile = argv[1];
    if (!outputFile) {
      throw new Error("Usage: write-receipt <output-file>");
    }
    const exitCode = Number(process.env.QA_ZMODEM_EXIT_CODE ?? "1");
    const receipt = {
      platform: process.env.QA_ZMODEM_PLATFORM || "",
      runner: process.env.QA_ZMODEM_RUNNER || "",
      head: process.env.QA_ZMODEM_HEAD || "",
      runId: process.env.GITHUB_RUN_ID || "",
      runAttempt: process.env.GITHUB_RUN_ATTEMPT || "",
      exitCode,
      passed: exitCode === 0,
      timestamp: new Date().toISOString(),
    };
    const dir = join(outputFile, "..");
    mkdirSync(dir, { recursive: true });
    writeFileSync(outputFile, JSON.stringify(receipt, null, 2) + "\n", "utf8");
    return;
  }

  if (command === "verify") {
    const verification = verifyZmodemSummary({
      eventName: process.env.QA_EVENT_NAME || "",
      caseIds: process.env.QA_CASE_IDS || "",
      platforms: process.env.QA_PLATFORMS || "",
      macosRunner: process.env.QA_MACOS_RUNNER || "",
      selectResult: process.env.QA_ZMODEM_SELECT_RESULT || "skipped",
      liveResult: process.env.QA_ZMODEM_LIVE_RESULT || "skipped",
      enabledOutput: process.env.QA_ZMODEM_ENABLED || "",
      selectedPlatformsOutput: process.env.QA_ZMODEM_SELECTED_PLATFORMS || "",
      selectedMacosRunnerOutput: process.env.QA_ZMODEM_SELECTED_MACOS_RUNNER || "",
      expectedHead: process.env.QA_ZMODEM_HEAD || "",
      receiptsDir: process.env.QA_ZMODEM_RECEIPTS_DIR || "",
    });
    applyZmodemToSummary({
      verification,
      summaryJsonPath: process.env.QA_SUMMARY_JSON || "",
      summaryMdPaths: [
        process.env.QA_SUMMARY_MD || "",
        process.env.GITHUB_STEP_SUMMARY || "",
      ].filter(Boolean),
    });
    if (!verification.ok) {
      for (const err of verification.errors) {
        process.stderr.write(`ZMODEM verification failed: ${err}\n`);
      }
      process.exitCode = 1;
    }
    return;
  }

  throw new Error(`Unknown command "${command || ""}". Expected select, write-receipt, or verify.`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    runCli(process.argv.slice(2));
  } catch (err) {
    process.stderr.write(`${err instanceof Error ? err.message : String(err)}\n`);
    process.exitCode = 1;
  }
}
