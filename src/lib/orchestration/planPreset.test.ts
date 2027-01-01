import { expect, it } from "vitest";
import { catalogPins } from "./agentCatalog";
import { blockedPlanPreset } from "./planPreset";
import { planScope } from "./runPlan";

const run = { id: "one", leadAgent: "Codex" };
const first = { runId: "one", planOnly: true, agentId: "Codex", state: "ready" as const };
const later = { ...first, state: "pending" as const };
const context = { capabilities: ["local.inspect", "run.plan"], windowLabel: "main", ptyPresets: [], acpV2Peer: null };
const scope = (leadAgent: string) => planScope({ leadAgent, projectId: "/work/repo", objective: "Check public examples", baseRef: "main" }, context);
const previous = (leadAgent: string, agentId = leadAgent) => blockedPlanPreset({
  runs: [{ ...run, leadAgent }], tasks: [first, { ...later, agentId }],
}, run.id);

it("treats only registered passive labels as unavailable in both new and saved plans", () => {
  expect(catalogPins.size).toBe(42);
  for (const [id, [name, protocol]] of catalogPins) {
    for (const label of [id, name]) {
      if (protocol === "builtin" && label === name) {
        expect(scope(name)).toEqual(["worktree:read"]);
        expect(previous("Codex", name)).toBe("orchestration.catalogPlanLocalOnly");
        continue;
      }
      if (!["builtin", "pty", "acp_v2"].includes(protocol)) {
        expect(scope(label)).toEqual(["worktree:read"]);
        expect(previous(label)).toBeUndefined();
        continue;
      }
      const issue = protocol === "builtin" ? "orchestration.catalogPlanLocalOnly" : protocol === "pty"
        ? "orchestration.catalogPlanTerminalOnly" : "orchestration.catalogPlanPreviewOnly";
      for (const variant of [label, "  " + label.toUpperCase() + "  ", "\u0085" + label]) {
        expect(scope(variant)).toBeNull();
        expect(previous(variant, "Codex")).toBe(issue);
        expect(previous("Codex", variant)).toBe(issue);
      }
    }
  }
});

it("does not interpret a model, version or configured peer as a whole catalog label", () => {
  for (const agent of ["Claude Code:cline", "codex:aider", "codex:builtin-llm", "gemini:qwen-code",
    "acp:acp-v2-preview", "acp-v2", "acp-v2:preview", "pty:custom-pty", "DeepSeek API",
    "gpt-5.1-codex", "claude-sonnet-4-5", "custom:example"]) {
    expect(previous(agent)).toBeUndefined();
  }
  for (const alias of ["ＡＩＤＥＲ", "ＧitHub Copilot CLI", "Ｔaomni Built-in", "Taomni Built-in ", "ＡＣＰ v2 Preview"]) {
    expect(scope(alias)).toBeNull();
    expect(previous(alias)).toBeDefined();
  }
});

it("examines only each unfinished plan stage in the requested run", () => {
  const invalid = { ...later, agentId: "Cline" };
  const tasks = [first, { ...invalid, state: "cancelled" as const }, { ...invalid, runId: "two" }, { ...invalid, planOnly: false }];
  const state = { runs: [run, { id: "two", leadAgent: "ACP v2 Preview" }], tasks };
  expect(blockedPlanPreset(state, run.id)).toBeUndefined();
  expect(blockedPlanPreset(state, "two")).toBe("orchestration.catalogPlanPreviewOnly");
  expect(blockedPlanPreset({ ...state, tasks: [...tasks, invalid] }, run.id)).toBe("orchestration.catalogPlanTerminalOnly");
});
