import { strict as assert } from "node:assert";
import { test } from "node:test";
import { formatBumpPlanMarkdown, planBumpsFromChangedFiles } from "./bump-plan.mjs";

const stableModules = [{ slug: "mail" }, { slug: "mfa" }, { slug: "rdp-client" }, { slug: "taoffice-word" }];

test("maps plugin directory changes to that module only", () => {
  const plan = planBumpsFromChangedFiles(
    ["src-tauri/plugins/mail/src/lib.rs", "src-tauri/plugins/mail/module.json"],
    { stableModules },
  );
  assert.deepEqual(plan.modules.map((m) => m.slug), ["mail"]);
  assert.equal(plan.coreChanged, false);
  assert.equal(plan.globalChange, false);
});

test("maps shared crate changes through the reverse dependency closure", () => {
  const crateDirToPackage = new Map([
    ["taomni-plugin-api", "taomni-plugin-api"],
    ["taomni-mail-api", "taomni-mail-api"],
  ]);
  const dependents = new Map([
    ["taomni-plugin-api", new Set(["mail", "mfa", "rdp-client", "taoffice-word"])],
    ["taomni-mail-api", new Set(["mail"])],
  ]);
  const direct = planBumpsFromChangedFiles(["src-tauri/crates/taomni-mail-api/src/lib.rs"], {
    stableModules, crateDirToPackage, dependents,
  });
  assert.deepEqual(direct.modules.map((m) => m.slug), ["mail"]);
  assert.match(direct.modules[0].reasons[0], /shared crate taomni-mail-api/);

  // Transitive: api -> logging crate consumer -> mail plugin.
  const transitiveDependents = new Map([
    ["base-crate", new Set(["mid-crate"])],
    ["mid-crate", new Set(["mail"])],
  ]);
  const transitive = planBumpsFromChangedFiles(["src-tauri/crates/base-crate/src/lib.rs"], {
    stableModules,
    crateDirToPackage: new Map([["base-crate", "base-crate"], ["mid-crate", "mid-crate"]]),
    dependents: transitiveDependents,
  });
  assert.deepEqual(transitive.modules.map((m) => m.slug), ["mail"]);
});

test("flags global changes and core changes without inventing module bumps", () => {
  const plan = planBumpsFromChangedFiles(
    ["src-tauri/Cargo.lock", "src/components/App.tsx", "README.md"],
    { stableModules },
  );
  assert.equal(plan.globalChange, true);
  assert.deepEqual(plan.globalFiles, ["src-tauri/Cargo.lock"]);
  assert.equal(plan.coreChanged, true);
  assert.deepEqual(plan.modules, []);
});

test("reports provisional changes as excluded instead of bump candidates", () => {
  const plan = planBumpsFromChangedFiles(["src-tauri/plugins/hello-plugin/src/main.rs"], {
    stableModules,
    provisionalSlugs: ["hello-plugin"],
  });
  assert.deepEqual(plan.modules, []);
  assert.deepEqual(plan.excludedProvisional.map((m) => m.slug), ["hello-plugin"]);
});

test("markdown lists reasons per module", () => {
  const plan = planBumpsFromChangedFiles(["src-tauri/plugins/mfa/module.json"], { stableModules });
  const markdown = formatBumpPlanMarkdown(plan, { tag: "v1.2.3", head: "abc123" });
  assert.match(markdown, /Auto-detected bump plan since `v1\.2\.3`/);
  assert.match(markdown, /`mfa`/);
  assert.match(markdown, /plugin file changed: src-tauri\/plugins\/mfa\/module\.json/);
});
