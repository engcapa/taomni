import assert from "node:assert/strict";
import { test } from "node:test";
import { selectCandidate } from "../../scripts/verify-release-candidate.mjs";
import { selectRehearsalCandidate } from "./candidate_rehearsal.mjs";

const source = "1".repeat(40);
const repository = "engcapa/taomni";
const runId = "42";
const version = "0.6.2";
const module = { slug: "taoffice-video", id: "taomni-plugin-taoffice-video", status: "provisional",
  version: "0.3.1", description: "Prepare local media playback", entry: { host: "media" },
  platforms: ["darwin-aarch64", "darwin-x86_64", "linux-x86_64", "windows-x86_64"] };
const producer = { id: 42, head_sha: source, path: ".github/workflows/release.yml", event: "workflow_dispatch",
  status: "completed", conclusion: "success", run_attempt: 1,
  repository: { full_name: repository }, head_repository: { full_name: repository } };
const names = ["ubuntu-22.04", "windows-2022", "macos-aarch64", "macos-x86_64", "ubuntu-22.04-arm", "windows-11-arm"]
  .map(target => `taomni-${version}-${target}`).concat(`modular-candidate-updater-${runId}`,
    module.platforms.map(platform => `module-signed-${module.slug}-${platform}-${runId}`));
const artifacts = names.map((name, index) => ({ id: 100 + index, name, expired: false }));
const inputs = { producer, artifacts, source, repository, runId, version, modules: [module] };

test("selects all provisional candidate targets while keeping production selection strict", () => {
  const original = structuredClone(inputs);
  assert.throws(() => selectCandidate(inputs), /Invalid stable release manifest/);
  const result = selectRehearsalCandidate(inputs);
  assert.equal(result.packages.length, 4);
  assert.equal(result.rehearsalOnly, true);
  assert.deepEqual(result.moduleStatuses, { "taoffice-video": "provisional" });
  assert(result.packages.every(item => item.status === "provisional" && item.nativeHost));
  assert.deepEqual(inputs, original);
});

test("retains the successful exact-source producer and unique artifact requirements", () => {
  for (const producer of [{ ...inputs.producer, head_sha: "2".repeat(40) },
    { ...inputs.producer, conclusion: "failure" }]) {
    assert.throws(() => selectRehearsalCandidate({ ...inputs, producer }));
  }
  assert.throws(() => selectRehearsalCandidate({ ...inputs, artifacts: artifacts.slice(0, -1) }));
  assert.throws(() => selectRehearsalCandidate({ ...inputs, artifacts: [...artifacts, artifacts.at(-1)] }));
  assert.throws(() => selectRehearsalCandidate({ ...inputs,
    artifacts: artifacts.map((item, index) => index === 5 ? { ...item, id: artifacts[0].id } : item) }));
});

test("rejects unknown states, duplicate modules and unsupported platforms", () => {
  for (const modules of [[], [module, module], [{ ...module, status: "unreviewed" }],
    [{ ...module, platforms: ["unknown"] }], [{ ...module, id: "taomni-plugin-other" }]]) {
    assert.throws(() => selectRehearsalCandidate({ ...inputs, modules }));
  }
});
