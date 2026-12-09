import { strict as assert } from "node:assert";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import {
  GENERATED_END,
  GENERATED_START,
  generatedChoices,
  renderWorkflowOptions,
  syncWorkflowChoices,
} from "./gen-workflow-choices.mjs";

const repoRoot = join(import.meta.dirname, "..");

function addModule(root, slug, { status = "stable", version = "0.1.0", host = true } = {}) {
  const dir = join(root, "src-tauri/plugins", slug);
  mkdirSync(dir, { recursive: true });
  const entry = host ? { host: `taomni-plugin-${slug}`, frontend: "frontend/index.js" } : { frontend: "frontend/index.js" };
  writeFileSync(
    join(dir, "module.json"),
    JSON.stringify({ id: `taomni-plugin-${slug}`, slug, name: slug, version, status, platforms: ["linux-x86_64"], entry }, null, 2) + "\n",
  );
  if (host) {
    writeFileSync(join(dir, "Cargo.toml"), `[package]\nname = "taomni-plugin-${slug}"\nversion = "${version}"\n`);
  }
}

function createFixture(t) {
  const root = mkdtempSync(join(tmpdir(), "taomni-gen-choices-test-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  addModule(root, "mail");
  addModule(root, "taoffice-word", { host: false, version: "0.6.51" });
  addModule(root, "calculator", { status: "provisional", version: "0.1.1" });
  addModule(root, "hello-plugin", { status: "provisional", version: "0.1.0" });
  mkdirSync(join(root, ".github/workflows"), { recursive: true });
  const workflow = (options) =>
    `name: fixture\non:\n  workflow_dispatch:\n    inputs:\n      module:\n        ${GENERATED_START}\n${options.map((o) => `        - ${o}`).join("\n")}\n        ${GENERATED_END}\n      head:\n`;
  writeFileSync(join(root, ".github/workflows/bump-version.yml"), workflow(["core", "batch-custom"]));
  writeFileSync(join(root, ".github/workflows/release-modules.yml"), workflow([]));
  return root;
}

test("generates bump targets and module choices from live manifests", (t) => {
  const root = createFixture(t);
  const choices = generatedChoices(root);
  assert.deepEqual(choices.bumpTargets, ["core", "mail", "taoffice-word", "batch-custom"]);
  // calculator is a rehearsal provisional; hello-plugin fixture is excluded.
  assert.deepEqual(choices.moduleChoices, ["calculator", "mail", "taoffice-word"]);
});

test("renderWorkflowOptions only rewrites the marked region", () => {
  const text = [
    "before",
    `  ${GENERATED_START}`,
    "  - old",
    `  ${GENERATED_END}`,
    "after",
    "",
  ].join("\n");
  const rendered = renderWorkflowOptions(text, ["a", "b"]);
  assert.equal(rendered, ["before", `  ${GENERATED_START}`, "    - a", "    - b", `  ${GENERATED_END}`, "after", ""].join("\n"));
  assert.throws(() => renderWorkflowOptions("no markers\n", ["a"]), /missing generation markers/);
});

test("syncWorkflowChoices writes generated lists and --check detects staleness", (t) => {
  const root = createFixture(t);
  const checked = syncWorkflowChoices(root, { check: true });
  assert.deepEqual(checked.stale.sort(), [".github/workflows/bump-version.yml", ".github/workflows/release-modules.yml"]);

  syncWorkflowChoices(root);
  const bump = readFileSync(join(root, ".github/workflows/bump-version.yml"), "utf8");
  assert.match(bump, /- taoffice-word/);
  assert.match(bump, /- batch-custom/);
  assert.deepEqual(syncWorkflowChoices(root, { check: true }).stale, []);
});

test("live repository workflow choice lists are up to date", () => {
  const { stale } = syncWorkflowChoices(repoRoot, { check: true });
  assert.deepEqual(stale, []);
});
