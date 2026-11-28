import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { composeModulesManifest, MODULE_PLATFORMS } from "../../scripts/compose-modules-manifest.mjs";
import { selectCandidate, verifyTagRefs } from "../../scripts/verify-release-candidate.mjs";

const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));

export function selectRehearsalCandidate(inputs) {
  // Reuse the production producer/core checks. Provisional module selection is
  // confined to this read-only QA entry and never changes a package manifest.
  const selection = selectCandidate({ ...inputs, modules: [] });
  const ids = new Set([...selection.core, selection.updater].map(item => item.id));
  const slugs = new Set();
  selection.packages = inputs.modules.flatMap(manifest => {
    const { slug, id, status, version, platforms } = manifest;
    if (!/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(slug) || id !== `taomni-plugin-${slug}`
        || !["stable", "provisional"].includes(status) || slugs.has(slug)
        || !/^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?$/.test(version)
        || !manifest.description?.trim() || !Array.isArray(platforms) || !platforms.length
        || new Set(platforms).size !== platforms.length
        || platforms.some(platform => !MODULE_PLATFORMS.includes(platform))) {
      throw new Error(`Invalid candidate module manifest for ${slug}`);
    }
    slugs.add(slug);
    return platforms.map(platform => {
      const name = `module-signed-${slug}-${platform}-${inputs.runId}`;
      const matches = inputs.artifacts.filter(artifact => artifact.name === name && artifact.expired === false);
      if (matches.length !== 1 || !Number.isSafeInteger(matches[0].id) || matches[0].id < 1 || ids.has(matches[0].id)) {
        throw new Error(`Expected exactly one immutable candidate artifact ${name}`);
      }
      ids.add(matches[0].id);
      return { id: matches[0].id, name, slug, moduleId: id, platform, version,
        nativeHost: Boolean(manifest.entry?.host), status };
    });
  });
  if (!slugs.size) throw new Error("Choose candidate modules for catalog verification");
  selection.modules = [...slugs].sort();
  selection.rehearsalOnly = true;
  selection.moduleStatuses = Object.fromEntries(inputs.modules.map(({ slug, status }) => [slug, status]));
  return selection;
}

function main([operation, directory, output, published], env) {
  if (operation === "select") {
    const modules = JSON.parse(env.MODULE_SELECTION).map(slug => readJson(join("src-tauri/plugins", slug, "module.json")));
    const selection = selectRehearsalCandidate({ producer: readJson(join(directory, "producer.json")),
      artifacts: readJson(join(directory, "artifacts.json")).flatMap(page => page.artifacts),
      repository: env.GITHUB_REPOSITORY, source: env.CANDIDATE_SOURCE,
      runId: env.CANDIDATE_RUN, version: env.VERSION, modules });
    verifyTagRefs(readFileSync(join(directory, "tag-refs.txt"), "utf8"), env.TAG, selection.sourceSha);
    writeFileSync(join(directory, "selection.json"), JSON.stringify(selection, null, 2) + "\n");
    appendFileSync(env.GITHUB_OUTPUT, [
      `core_artifacts=${selection.core.map(({ id }) => id).join(",")}`,
      `updater_artifact=${selection.updater.id}`,
      `module_artifacts=${selection.packages.map(({ id }) => id).join(",")}`,
    ].join("\n") + "\n");
  } else if (operation === "compose") {
    const baseline = readJson(published);
    if (!Number.isSafeInteger(baseline.sequence) || baseline.sequence < 1) throw new Error("Invalid published sequence");
    const sequence = Math.max(Number(env.GITHUB_RUN_NUMBER || "1"), baseline.sequence + 1);
    composeModulesManifest({ artifactsDir: directory, outputDir: output, tag: env.TAG,
      repository: env.GITHUB_REPOSITORY, coreApiVersion: baseline.coreApiVersion,
      sequence, updatedAt: env.MODULE_UPDATED_AT, allowProvisional: true });
  } else {
    throw new Error("Use select DIR or compose ARTIFACTS OUTPUT PUBLISHED_CATALOG");
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main(process.argv.slice(2), process.env);
}
