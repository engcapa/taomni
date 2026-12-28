// Hosted signed-bundle verification, after the independent certificate,
// architecture, entitlement and updater comparison gates have succeeded.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { lstatSync, readFileSync, realpathSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export function verifyCheck(raw) {
  const report = JSON.parse(raw);
  const required = ["ok", "helperOnly", "processGroup", "sandbox", "allowedRead",
    "deniedRead", "deniedWrite", "deniedLoopback", "cleaned"];
  if (!report || report.kind !== "macos.app-sandbox.v1"
    || !required.every((key) => report[key] === true)
    || Object.keys(report).length !== required.length + 1) {
    throw new Error("The macOS App Sandbox helper did not establish all required controls.");
  }
  return report;
}

function fingerprint(path) {
  const info = lstatSync(path);
  if (!info.isFile() || info.nlink !== 1 || (info.mode & 0o111) === 0 || (info.mode & 0o6022) !== 0
    || path !== realpathSync(path)) throw new Error("Unsafe macOS isolation companion.");
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

export function checkSignedApp(app, arch, env, runtime = process, execute = execFileSync) {
  if (env.GITHUB_ACTIONS !== "true" || runtime.platform !== "darwin"
    || !["self-signed", "developer-id"].includes(env.MACOS_SIGNING_MODE)
    || !/^[a-f0-9]{40}$/.test(env.GITHUB_SHA ?? "") || !["arm64", "x86_64"].includes(arch)) {
    throw new Error("A signed, hosted macOS build is required.");
  }
  if ((runtime.arch === "x64" ? "x86_64" : runtime.arch) !== arch) {
    return { source: env.GITHUB_SHA, arch, executed: false, reason: "different-runner-architecture" };
  }
  const base = realpathSync(resolve(app));
  const cli = join(base, "Contents/MacOS/taomni-cli");
  const helper = join(base, "Contents/Helpers/taomni-agent-check");
  const binary = fingerprint(cli);
  const target = fingerprint(helper);
  const results = [];
  for (let i = 0; i < 2; i++) {
    const raw = execute(cli, ["orchestration", "isolation-check", "--json"], {
      encoding: "utf8", maxBuffer: 4096, timeout: 15000,
      stdio: ["ignore", "pipe", "pipe"], cwd: "/",
      env: { HOME: env.HOME, TMPDIR: env.RUNNER_TEMP, PATH: "/usr/bin:/bin", LANG: "C" },
    });
    results.push(verifyCheck(raw));
  }
  if (binary !== fingerprint(cli) || target !== fingerprint(helper)) {
    throw new Error("The macOS isolation companions changed during verification.");
  }
  return { source: env.GITHUB_SHA, arch, binary, target, executed: true, results };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log(JSON.stringify(checkSignedApp(process.argv[2], process.argv[3], process.env)));
}
