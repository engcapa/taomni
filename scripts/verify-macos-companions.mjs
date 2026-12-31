// Collect only public release evidence after codesign has independently
// verified the original app and both delivered copies. No app launch here.
import { createHash } from "node:crypto";
import { closeSync, constants, fstatSync, lstatSync, openSync, readFileSync, readSync } from "node:fs";
import { basename, join } from "node:path";
import { pathToFileURL } from "node:url";
import { verifyCheck } from "./verify-macos-agent-check.mjs";
import { validateTestVersion } from "./resolve-release-build.mjs";

const members = ["MacOS/taomni", "MacOS/taomni-cli", "Helpers/taomni-agent-check"];
const digest = /^[a-f0-9]{64}$/;

function requireValue(valid, message) {
  if (!valid) throw new Error(message);
}

function regularFile(path, executable = false) {
  const fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const initial = fstatSync(fd);
    const same = (info) => initial.dev === info.dev && initial.ino === info.ino
      && initial.ctimeMs === info.ctimeMs && initial.size === info.size;
    requireValue(initial.isFile() && initial.nlink === 1 && initial.size > 0
      && (!executable || ((initial.mode & 0o111) && !(initial.mode & 0o6022))),
    "Expected a single regular release file with safe permissions.");
    const hash = createHash("sha256");
    const buffer = Buffer.alloc(256 * 1024);
    let bytes = 0;
    while (bytes < initial.size) {
      const count = readSync(fd, buffer, 0, Math.min(buffer.length, initial.size - bytes), null);
      requireValue(count > 0, "Truncated release member.");
      hash.update(buffer.subarray(0, count));
      bytes += count;
    }
    requireValue(!readSync(fd, buffer, 0, 1, null) && same(fstatSync(fd)) && same(lstatSync(path)),
      "Release file changed while measuring.");
    return { bytes, sha256: hash.digest("hex") };
  } finally {
    closeSync(fd);
  }
}

function appFiles(app) {
  for (const dir of ["", "Contents", "Contents/MacOS", "Contents/Helpers"]) {
    requireValue(lstatSync(join(app, dir)).isDirectory(), "Unexpected link or missing bundle directory.");
  }
  return Object.fromEntries(members.map((name) =>
    [basename(name), regularFile(join(app, "Contents", name), true)]));
}

function artifact({ sha256, bytes }) {
  requireValue(typeof sha256 === "string" && digest.test(sha256)
    && Number.isSafeInteger(bytes) && bytes > 0, "Invalid release file measurement.");
  return { sha256, bytes };
}

function matchingPrograms(copies) {
  requireValue(copies.length === 3, "Missing macOS application.");
  return Object.fromEntries(members.map((member) => {
    const name = basename(member);
    const [first, ...rest] = copies.map((programs) => artifact(programs[name]));
    requireValue(rest.every((item) => item.bytes === first.bytes && item.sha256 === first.sha256),
      "DMG and updater must contain the signed build.");
    return [name, first];
  }));
}

function checkedHelper(check, source, arch, runnerArch, programs) {
  requireValue(check.source === source && check.arch === arch, "Wrong helper build.");
  if (arch !== runnerArch) {
    requireValue(check.executed === false && check.reason === "different-runner-architecture"
      && Object.keys(check).length === 4, "Unexpected cross-build execution evidence.");
    return { executed: false, reason: check.reason };
  }
  requireValue(check.executed === true && check.binary === programs["taomni-cli"].sha256
    && check.target === programs["taomni-agent-check"].sha256
    && Array.isArray(check.results) && check.results.length === 2,
  "Missing checks for the original CLI and helper.");
  return { executed: true, results: check.results.map((item) => verifyCheck(JSON.stringify(item))) };
}

function packageFile(item, suffix) {
  requireValue(typeof item.name === "string" && item.name.endsWith(suffix)
    && !/[/\\\r\n\0]/.test(item.name) && item.before === item.sha256,
  "Installer or updater changed while verifying its contents.");
  return { name: item.name, ...artifact(item) };
}

export function companionReceipt({
  arch, target, runnerArch, copies, check, image, archive, version, status, notarized, quarantine,
}, env) {
  const source = env.GITHUB_SHA;
  const mode = env.MACOS_SIGNING_MODE;
  const certificate = env.MACOS_SIGNING_CERT_SHA1;
  const expected = arch === "arm64" ? "aarch64" : "x86_64";
  requireValue(env.GITHUB_ACTIONS === "true" && /^[a-f0-9]{40}$/.test(source ?? "")
    && ["arm64", "x86_64"].includes(arch) && ["arm64", "x86_64"].includes(runnerArch)
    && target === expected + "-apple-darwin" && ["self-signed", "developer-id"].includes(mode)
    && /^[A-F0-9]{40}$/.test(certificate ?? "") && ["true", "false"].includes(env.MACOS_NOTARIZE),
  "Invalid macOS release identity.");
  const runner = { image: env.ImageOS, version: env.ImageVersion, arch: runnerArch, run: env.GITHUB_RUN_ID,
    attempt: env.GITHUB_RUN_ATTEMPT };
  requireValue([runner.image, runner.version].every((v) => /^[A-Za-z0-9_.-]{1,96}$/.test(v ?? ""))
    && [runner.run, runner.attempt].every((v) => /^[1-9][0-9]*$/.test(v ?? "")), "Missing runner identity.");
  requireValue(typeof version === "string" && !!version, "Missing package version.");
  validateTestVersion(version);
  requireValue(Number.isInteger(status) && status >= 0 && status < 126 && typeof notarized === "boolean"
    && (!notarized || (status === 0 && mode === "developer-id"))
    && (env.MACOS_NOTARIZE !== "true" || notarized)
    && ["present", "absent", "unknown"].includes(quarantine), "Inconsistent Gatekeeper result.");
  const programs = matchingPrograms(copies);
  const helper = checkedHelper(check, source, arch, runnerArch, programs);
  return {
    schema: "taomni.macos-companions.v1", source, target, version, runner,
    signing: { mode, certificateSha1: certificate, notarizationRequired: env.MACOS_NOTARIZE === "true" },
    mountedApp: { gatekeeperExit: status, accepted: status === 0, notarizedSource: notarized, quarantine },
    image: packageFile(image, ".dmg"), updater: packageFile(archive, ".app.tar.gz"), programs, helper,
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  requireValue(process.platform === "darwin", "The mounted installer requires macOS.");
  const [app, updater, installer, dmg, beforeDmg, beforeArchive, arch, target, dir, exit, quarantine] =
    process.argv.slice(2);
  const config = JSON.parse(process.env.TAURI_RELEASE_CONFIG);
  const version = config.version ?? JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8")).version;
  const receipt = companionReceipt({
    arch, target, version, runnerArch: process.arch === "x64" ? "x86_64" : process.arch,
    copies: [app, updater, installer].map(appFiles),
    check: JSON.parse(readFileSync(join(dir, "agent-check.json"), "utf8")),
    image: { name: basename(dmg), before: beforeDmg, ...regularFile(dmg) },
    archive: { name: basename(app) + ".tar.gz", before: beforeArchive, ...regularFile(app + ".tar.gz") },
    status: Number(exit), quarantine,
    notarized: /^source=Notarized Developer ID$/m.test(readFileSync(join(dir, "assessment.txt"), "utf8")),
  }, process.env);
  console.log(JSON.stringify(receipt, null, 2));
}
