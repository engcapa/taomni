import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { listStableModules } from "./release-version-utils.mjs";

const GLOBAL_EXACT = new Set([
  "Cargo.lock",
  "src-tauri/Cargo.lock",
  "rust-toolchain.toml",
  "rust-toolchain",
  ".github/workflows/release.yml",
  ".github/workflows/release-modules.yml",
  ".github/workflows/release-modules-batch.yml",
  "scripts/appimage-runtime/Dockerfile",
]);

const CORE_PREFIXES = [
  "src/",
  "src-tauri/src/",
  "src-tauri/crates/taomni-plugin-api/frontend/",
  "mobile-web/",
];

function isGlobalChange(path) {
  return GLOBAL_EXACT.has(path) || path.startsWith("scripts/appimage-runtime/");
}

function isCoreChange(path) {
  if (path === "package.json" || path === "pnpm-lock.yaml") return true;
  if (/^src-tauri\/tauri[^/]*\.json$/.test(path) || path === "src-tauri/Cargo.toml") return true;
  return CORE_PREFIXES.some((prefix) => path.startsWith(prefix));
}

/**
 * Pure planner: map changed files to stable modules that need a version bump.
 *
 * @param {string[]} changedFiles repo-relative paths (forward slashes)
 * @param {object} input
 * @param {{slug:string}[]} input.stableModules modules eligible for a production bump
 * @param {string[]} input.provisionalSlugs provisional modules (reported as excluded)
 * @param {Map<string,string>} input.crateDirToPackage crates directory name -> Cargo package name
 * @param {Map<string,Set<string>>} input.dependents package name -> dependent
 *        package names (crates) or plugin slugs (plugins) that depend on it
 */
export function planBumpsFromChangedFiles(changedFiles, { stableModules, provisionalSlugs = [], crateDirToPackage = new Map(), dependents = new Map() }) {
  const stable = new Set(stableModules.map((m) => m.slug));
  const provisional = new Set(provisionalSlugs);
  const reasons = new Map(); // slug -> Set<reason>
  const excluded = new Map();
  const globalFiles = [];
  let coreChanged = false;

  const addReason = (map, slug, reason) => {
    if (!map.has(slug)) map.set(slug, new Set());
    map.get(slug).add(reason);
  };
  const classifyPlugin = (slug, reason) => {
    if (stable.has(slug)) addReason(reasons, slug, reason);
    else if (provisional.has(slug)) addReason(excluded, slug, reason);
  };

  const closurePlugins = (packageName) => {
    const found = new Set();
    const visited = new Set([packageName]);
    const queue = [packageName];
    while (queue.length) {
      const current = queue.shift();
      for (const dependent of dependents.get(current) ?? []) {
        if (stable.has(dependent) || provisional.has(dependent)) {
          found.add(dependent);
        } else if (!visited.has(dependent)) {
          visited.add(dependent);
          queue.push(dependent);
        }
      }
    }
    return found;
  };

  for (const raw of changedFiles) {
    const path = raw.replaceAll("\\", "/").replace(/^\.\//, "");
    if (!path) continue;
    if (isGlobalChange(path)) globalFiles.push(path);

    const pluginMatch = /^src-tauri\/plugins\/([^/]+)\//.exec(path);
    if (pluginMatch) {
      classifyPlugin(pluginMatch[1], `plugin file changed: ${path}`);
      continue;
    }
    const crateMatch = /^src-tauri\/crates\/([^/]+)\//.exec(path);
    if (crateMatch) {
      const packageName = crateDirToPackage.get(crateMatch[1]) ?? crateMatch[1];
      for (const slug of closurePlugins(packageName)) {
        classifyPlugin(slug, `shared crate ${packageName} changed`);
      }
      continue;
    }
    if (isCoreChange(path)) coreChanged = true;
  }

  const toList = (map) =>
    [...map.entries()]
      .map(([slug, set]) => ({ slug, reasons: [...set].sort() }))
      .sort((a, b) => a.slug.localeCompare(b.slug));

  return {
    modules: toList(reasons),
    excludedProvisional: toList(excluded),
    coreChanged,
    globalChange: globalFiles.length > 0,
    globalFiles: [...new Set(globalFiles)].sort(),
  };
}

export function formatBumpPlanMarkdown(plan, { tag, head }) {
  const lines = [
    `### Auto-detected bump plan since \`${tag}\` (HEAD \`${head}\`)`,
    "",
    `- Core changed: ${plan.coreChanged ? "yes" : "no"}`,
    `- Global change (manual confirmation advised): ${plan.globalChange ? `yes (${plan.globalFiles.join(", ")})` : "no"}`,
    `- Stable modules to bump (${plan.modules.length}): ${plan.modules.map((m) => `\`${m.slug}\``).join(", ") || "none"}`,
    `- Provisional modules changed but excluded: ${plan.excludedProvisional.map((m) => `\`${m.slug}\``).join(", ") || "none"}`,
    "",
    "| Module | Reasons |",
    "| :--- | :--- |",
    ...plan.modules.map((m) => `| \`${m.slug}\` | ${m.reasons.map((r) => `\`${r}\``).join("<br>")} |`),
  ];
  return lines.join("\n");
}

function git(repoRoot, args) {
  return execFileSync("git", args, { cwd: repoRoot, encoding: "utf8" }).trim();
}

export function findLastReleaseTag(repoRoot) {
  const tags = git(repoRoot, ["tag", "--merged", "HEAD", "--sort=-creatordate"]).split(/\r?\n/).filter(Boolean);
  return tags.find((tag) => /^v\d+\.\d+\.\d+$/.test(tag)) ?? null;
}

function pluginSlugForManifest(repoRoot, manifestPath) {
  const normalized = manifestPath.replaceAll("\\", "/");
  const match = /src-tauri\/plugins\/([^/]+)\//.exec(normalized);
  return match ? match[1] : null;
}

export function buildCrateGraph(repoRoot) {
  const crateDirToPackage = new Map();
  const dependents = new Map();
  const addDependent = (fromPackage, label) => {
    if (!dependents.has(fromPackage)) dependents.set(fromPackage, new Set());
    dependents.get(fromPackage).add(label);
  };

  // Preferred: cargo metadata (accurate workspace/path resolution).
  try {
    const raw = execFileSync(
      "cargo",
      ["metadata", "--manifest-path", join(repoRoot, "src-tauri/Cargo.toml"), "--no-deps", "--format-version", "1", "--offline"],
      { cwd: repoRoot, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
    );
    const metadata = JSON.parse(raw);
    const packages = metadata.packages ?? [];
    const byManifestDir = new Map();
    for (const pkg of packages) {
      const dir = dirname(pkg.manifest_path);
      byManifestDir.set(dir.replaceAll("\\", "/"), pkg);
      const crateMatch = /src-tauri\/crates\/([^/]+)\/?$/.exec(dir.replaceAll("\\", "/"));
      if (crateMatch) crateDirToPackage.set(crateMatch[1], pkg.name);
    }
    for (const pkg of packages) {
      const slug = pluginSlugForManifest(repoRoot, pkg.manifest_path);
      const label = slug ?? pkg.name;
      for (const dep of pkg.dependencies ?? []) {
        if (!dep.path) continue;
        const depDir = resolve(dirname(pkg.manifest_path), dep.path).replaceAll("\\", "/");
        const depPkg = byManifestDir.get(depDir);
        if (depPkg) addDependent(depPkg.name, label);
      }
    }
    if (crateDirToPackage.size) return { crateDirToPackage, dependents };
  } catch {
    // Fall through to the regex scan.
  }

  // Fallback: scan Cargo.toml files for single-line path dependencies.
  const scan = (manifestPath, label) => {
    if (!existsSync(manifestPath)) return;
    const text = readFileSync(manifestPath, "utf8");
    for (const line of text.split(/\r?\n/)) {
      const match = /^\s*([A-Za-z0-9_-]+)\s*=.*path\s*=\s*"([^"]+)"/.exec(line);
      if (!match) continue;
      const depDir = resolve(dirname(manifestPath), match[2]);
      const crateMatch = /src-tauri\/crates\/([^/]+)$/.exec(depDir.replaceAll("\\", "/"));
      if (crateMatch) addDependent(match[1], label);
    }
  };
  const cratesDir = join(repoRoot, "src-tauri/crates");
  if (existsSync(cratesDir)) {
    for (const entry of readdirSync(cratesDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const manifestPath = join(cratesDir, entry.name, "Cargo.toml");
      if (!existsSync(manifestPath)) continue;
      const nameMatch = /^\s*name\s*=\s*"([^"]+)"/m.exec(readFileSync(manifestPath, "utf8"));
      if (nameMatch) crateDirToPackage.set(entry.name, nameMatch[1]);
      scan(manifestPath, nameMatch?.[1] ?? entry.name);
    }
  }
  const pluginsDir = join(repoRoot, "src-tauri/plugins");
  if (existsSync(pluginsDir)) {
    for (const entry of readdirSync(pluginsDir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      scan(join(pluginsDir, entry.name, "Cargo.toml"), entry.name);
    }
  }
  return { crateDirToPackage, dependents };
}

export function collectProvisionalSlugs(repoRoot) {
  const pluginsDir = join(repoRoot, "src-tauri/plugins");
  if (!existsSync(pluginsDir)) return [];
  const slugs = [];
  for (const entry of readdirSync(pluginsDir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const manifestPath = join(pluginsDir, entry.name, "module.json");
    if (!existsSync(manifestPath)) continue;
    try {
      if (JSON.parse(readFileSync(manifestPath, "utf8")).status === "provisional") slugs.push(entry.name);
    } catch { /* ignore malformed fixtures */ }
  }
  return slugs.sort();
}

export function buildBumpPlan(repoRoot, { tag: explicitTag = "", head = "HEAD" } = {}) {
  const tag = explicitTag || findLastReleaseTag(repoRoot);
  if (!tag) throw new Error("No merged vX.Y.Z release tag found; pass --tag explicitly.");
  const changedFiles = git(repoRoot, ["diff", "--name-only", `${tag}..${head}`]).split(/\r?\n/).filter(Boolean);
  const { crateDirToPackage, dependents } = buildCrateGraph(repoRoot);
  const plan = planBumpsFromChangedFiles(changedFiles, {
    stableModules: listStableModules(repoRoot),
    provisionalSlugs: collectProvisionalSlugs(repoRoot),
    crateDirToPackage,
    dependents,
  });
  const headSha = git(repoRoot, ["rev-parse", head]);
  return { tag, headSha, changedFiles, ...plan };
}

function parseCliArgs(argv) {
  const opts = { repoRoot: process.cwd(), tag: "", head: "HEAD", jsonOut: "", markdownOut: "", githubOutput: "" };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--repo-root") opts.repoRoot = resolve(argv[++i]);
    else if (arg === "--tag") opts.tag = argv[++i] ?? "";
    else if (arg === "--head") opts.head = argv[++i] ?? "HEAD";
    else if (arg === "--json-out") opts.jsonOut = argv[++i] ?? "";
    else if (arg === "--markdown-out") opts.markdownOut = argv[++i] ?? "";
    else if (arg === "--github-output") opts.githubOutput = argv[++i] ?? "";
    else throw new Error(`Unknown argument: ${arg}`);
  }
  return opts;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const opts = parseCliArgs(process.argv.slice(2));
  const plan = buildBumpPlan(opts.repoRoot, { tag: opts.tag, head: opts.head });
  const markdown = formatBumpPlanMarkdown(plan, { tag: plan.tag, head: plan.headSha });
  if (opts.jsonOut) writeFileSync(opts.jsonOut, `${JSON.stringify(plan, null, 2)}\n`, "utf8");
  if (opts.markdownOut) writeFileSync(opts.markdownOut, `${markdown}\n`, "utf8");
  if (opts.githubOutput) {
    appendFileSync(
      opts.githubOutput,
      `tag=${plan.tag}\nmodules=${plan.modules.map((m) => m.slug).join(",")}\ncore_changed=${plan.coreChanged}\nglobal_change=${plan.globalChange}\n`,
      "utf8",
    );
  }
  console.log(markdown);
}
