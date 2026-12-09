import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

export function parseSha256Sums(text) {
  const entries = [];
  for (const line of text.split(/\r?\n/)) {
    const match = /^([a-f0-9]{64})\s+(.+)$/.exec(line.trim());
    if (match) entries.push({ name: basename(match[2].replace(/^.*\s/, "")), sha256: match[1] });
  }
  return entries;
}

export function listAssets(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((name) => statSync(join(dir, name)).isFile())
    .sort()
    .map((name) => ({ name, size: statSync(join(dir, name)).size }));
}

export function buildReleaseRecord({
  repo = "",
  tag = "",
  version = "",
  sourceSha = "",
  runId = "",
  runAttempt = "",
  runnerImage = "",
  runnerImageVersion = "",
  jobs = [],
  assets = [],
  generatedAt = new Date().toISOString(),
}) {
  return {
    schema: "taomni.release-record.v1",
    generatedAt,
    repository: repo,
    tag,
    version,
    sourceSha,
    runId: String(runId),
    runAttempt: String(runAttempt),
    runner: { image: runnerImage, imageVersion: runnerImageVersion },
    jobs: jobs.map((job) => ({
      id: job.id ?? null,
      name: job.name ?? "",
      conclusion: job.conclusion ?? null,
      runnerName: job.runner_name ?? null,
      startedAt: job.started_at ?? null,
      completedAt: job.completed_at ?? null,
    })),
    assets: assets.map((asset) => ({
      name: asset.name,
      size: asset.size ?? null,
      sha256: asset.sha256 ?? null,
    })),
  };
}

function parseCliArgs(argv) {
  const opts = { assetsDirs: [], jobsJson: "", out: "release-record.json" };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--assets-dir") opts.assetsDirs.push(argv[++i] ?? "");
    else if (arg === "--jobs-json") opts.jobsJson = argv[++i] ?? "";
    else if (arg === "--out") opts.out = argv[++i] ?? "release-record.json";
    else throw new Error(`Unknown argument: ${arg}`);
  }
  return opts;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const opts = parseCliArgs(process.argv.slice(2));
  const jobs = opts.jobsJson && existsSync(opts.jobsJson)
    ? (JSON.parse(readFileSync(opts.jobsJson, "utf8")).jobs ?? [])
    : [];
  let assets = [];
  for (const dir of opts.assetsDirs) {
    if (!dir) continue;
    const dirAssets = listAssets(dir);
    const sumsPath = join(dir, "SHA256SUMS");
    if (existsSync(sumsPath)) {
      const byName = new Map(parseSha256Sums(readFileSync(sumsPath, "utf8")).map((e) => [e.name, e.sha256]));
      for (const asset of dirAssets) asset.sha256 = byName.get(asset.name) ?? null;
      for (const [name, sha256] of byName) {
        if (!dirAssets.some((a) => a.name === name)) dirAssets.push({ name, size: null, sha256 });
      }
    }
    assets.push(...dirAssets);
  }
  const record = buildReleaseRecord({
    repo: process.env.GH_REPO || process.env.GITHUB_REPOSITORY || "",
    tag: process.env.TAG || "",
    version: (process.env.TAG || "").replace(/^v/, ""),
    sourceSha: process.env.RELEASE_SOURCE || process.env.GITHUB_SHA || "",
    runId: process.env.GITHUB_RUN_ID || "",
    runAttempt: process.env.GITHUB_RUN_ATTEMPT || "",
    runnerImage: process.env.ImageOS || "",
    runnerImageVersion: process.env.ImageVersion || "",
    jobs,
    assets,
  });
  writeFileSync(opts.out, `${JSON.stringify(record, null, 2)}\n`, "utf8");
  console.log(`Wrote ${opts.out}: ${record.assets.length} assets, ${record.jobs.length} jobs.`);
}
