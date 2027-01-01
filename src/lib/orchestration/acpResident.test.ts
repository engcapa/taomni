import { expect, it } from "vitest";
import { residentDelivery, type ResidentDelivery } from "./acpResident";

const data: ResidentDelivery = {
  generation: "profile", runId: "run", taskId: "task", dispatchId: "dispatch", attempt: 2,
  waiting: 1, recorded: 1, written: 2, recovered: 1, uncertain: 0, blocked: 0,
};
const task = {
  id: data.taskId, runId: data.runId, activeDispatchId: data.dispatchId, attemptCount: 2,
  agentId: "ACP · Gemini", state: "running", dispatchState: "active", slotHeld: true, acpResident: data,
};

it("checks the complete resident task identity, profile and v1 provider", () => {
  for (const agentId of ["ACP · Gemini", "acp-v1", "acp v1", "acp:example", "gemini", "gemini:extra"]) {
    expect(residentDelivery({ ...task, agentId }, "profile")).toEqual(data);
  }
  expect(residentDelivery(task, "restored")).toBeNull();
  for (const change of [
    { id: "new" }, { runId: "new" }, { attemptCount: 3 }, { activeDispatchId: "new" }, { activeDispatchId: null },
    { agentId: "acp-v2" }, { agentId: "acp-v2:example" }, { agentId: "acp-v3" }, { agentId: "Codex" },
    { planOnly: true }, { acpRecovery: "reconnected" }, { acpInterruption: "available" },
    { slotHeld: false }, { state: "failed" }, { dispatchState: "stopping" },
  ]) expect(residentDelivery({ ...task, ...change }, "profile")).toBeNull();
});

it("refuses inconsistent, nonnumeric or out-of-ownership counts", () => {
  for (const bad of [-1, 0.1, NaN, Infinity, 2 ** 32, null, true, "0", {}]) {
    for (const key of ["waiting", "recorded", "written", "recovered", "uncertain", "blocked"]) {
      expect(residentDelivery({ ...task, acpResident: { ...data, [key]: bad } }, "profile")).toBeNull();
    }
  }
  for (const change of [
    { recovered: 3 }, { waiting: 0, recorded: 0, written: 0, recovered: 0 },
    { extra: "never display" }, { dispatchId: "" }, { taskId: "reused" }, { runId: "other" },
  ]) expect(residentDelivery({ ...task, acpResident: { ...data, ...change } }, "profile")).toBeNull();
});

it("keeps final receipts visible without implying that a session can reopen", () => {
  const acpResident = { ...data, waiting: 0, recorded: 0, blocked: 1 };
  const terminal = { ...task, acpResident, state: "failed", activeDispatchId: null, slotHeld: false };
  expect(residentDelivery(terminal, "profile")).toEqual(acpResident);
  expect(residentDelivery({ ...terminal, state: "ready" }, "profile")).toBeNull();
  expect(residentDelivery({ ...terminal, attemptCount: 3 }, "profile")).toBeNull();
  expect(residentDelivery({ ...terminal, activeDispatchId: "other" }, "profile")).toBeNull();
});

it("keeps Codex delivery bound to the original task attempt and refuses combined adapter summaries", () => {
  const codex = { ...task, acpResident: undefined, agentId: "Codex", codexResident: data };
  for (const agentId of ["Codex", "codex:example", "openai codex", "gpt-5-codex", "o3"]) {
    expect(residentDelivery({ ...codex, agentId }, "profile")).toEqual(data);
  }
  for (const change of [
    { agentId: "Claude Code" }, { agentId: "ACP · Gemini" }, { agentId: "acp-v2" }, { agentId: "pty:codex" },
    { acpResident: data }, { acpInterruption: "available" }, { acpRecovery: "reconnected" },
    { slotHeld: false }, { state: "failed" }, { activeDispatchId: "new" }, { attemptCount: 3 },
    { codexResident: { ...data, recovered: 3 } }, { codexResident: { ...data, requestId: 7 } },
    { codexResident: { ...data, turn: "never display" } }, { codexResident: { ...data, generation: "other" } },
  ]) expect(residentDelivery({ ...codex, ...change }, "profile")).toBeNull();
});

it("requires a Claude Code attempt with a single current adapter and no raw fields", () => {
  const claude = { ...task, acpResident: undefined, agentId: "Claude Code", claudeResident: data };
  for (const agentId of ["Claude Code", "claude-code", "Claude", "claude-sonnet-4", "claude:approved"]) {
    expect(residentDelivery({ ...claude, agentId }, "profile")).toEqual(data);
  }
  for (const change of [
    { agentId: "ACP · Gemini" }, { agentId: "Codex" }, { agentId: "pty:claude" }, { agentId: "claudeX" },
    { codexResident: data }, { acpResident: data }, { acpResident: data, codexResident: data },
    { acpInterruption: "available" }, { acpRecovery: "reconnected" }, { slotHeld: false }, { state: "failed" },
    { activeDispatchId: "restored" }, { attemptCount: 3 }, { planOnly: true },
    { claudeResident: { ...data, generation: "old" } }, { claudeResident: { ...data, recovered: 3 } },
    { claudeResident: { ...data, updatedInput: {} } }, { claudeResident: { ...data, toolUseId: "private" } },
  ]) expect(residentDelivery({ ...claude, ...change }, "profile")).toBeNull();
  expect(residentDelivery({ ...task, claudeResident: data }, "profile")).toBeNull();
  expect(residentDelivery({ ...claude, agentId: "Codex", codexResident: data }, "profile")).toBeNull();
});

const adapters = [
  {
    field: "acpResident",
    labels: ["ACP", "AcP · Gemini", "acp-gemini", "acp v1", "acp-v1", "Gemini-X", "acp:project/实验:2", " Gemini : Custom:123 "],
    invalid: ["ACP · Qwen", "ACP · Gemini preview", "acp-other", "acp-gemini-next", "acp-v2:custom",
      "acp-v1:preview", "ACP v2 Preview", "gemini-", "gemini:a b", "acp:-option", "acp:foo\u2066bar"],
  },
  {
    field: "codexResident",
    labels: ["OpenAI Codex", "openai-codex:GPT-5", "codex : ft:gpt-5:project:ID", "gpt-5.1-codex", "Codex-Mini", "o3", "O4-mini"],
    invalid: ["gpt-50", "gpt-5x", "gpt-5.", "gpt-5:preview", "o3example", "o4preview", "o3-", "codex-",
      "codex:--model", "codex:two words", "codex:abc\u202ep", "code\u212a:wrong", "codex:bad\ud800"],
  },
  {
    field: "claudeResident",
    labels: ["Claude Code:sonnet", "claude-code:org/custom:latest", "claude:MyModel", "Claude : 模型/甲:v3", "claude-sonnet-4-5"],
    invalid: ["claude:-h", "claude-", "claude-something --extra", "Claude Code:\ufeffmodel", "claude:abc\u0000next"],
  },
] as const;

it.each(adapters)("uses the exact Core provider family for $field, including qualified and namespaced models", ({ field, labels }) => {
  for (const agentId of labels) {
    for (const source of adapters) {
      const input = { ...task, agentId, acpResident: undefined, [source.field]: data };
      expect(residentDelivery(input, "profile"), agentId).toEqual(source.field === field ? data : null);
    }
  }
});

it.each(adapters)("does not treat unknown or malformed names as $field", ({ field, invalid }) => {
  for (const agentId of [...invalid, "pty:claude", "acp-v2", "acp-v2-preview", "DeepSeek API", "Taomni Built-in"]) {
    expect(residentDelivery({ ...task, agentId, acpResident: undefined, [field]: data }, "profile"), agentId).toBeNull();
  }
});

it.each(adapters)("retains only the original $field receipt between retry and claim", ({ field, labels }) => {
  const final = { ...data, waiting: 0, recorded: 0, blocked: 1, uncertain: 1 };
  const ready = {
    ...task, agentId: labels[0], acpResident: undefined, [field]: final,
    state: "ready", activeDispatchId: null, dispatchState: null, slotHeld: null,
  };
  expect(residentDelivery(ready, "profile")).toEqual(final);
  for (const state of ["failed", "cancelled", "circuit_broken", "completed"]) {
    expect(residentDelivery({ ...ready, state }, "profile")).toEqual(final);
  }
  for (const change of [
    { [field]: { ...final, waiting: 1 } }, { [field]: { ...final, recorded: 1 } },
    { attemptCount: 3 }, { activeDispatchId: "new" }, { activeDispatchId: final.dispatchId },
    { dispatchState: "active" }, { slotHeld: true }, { activeDispatchId: undefined },
    { state: "waiting_input" }, { state: "running" }, { state: "pending" }, { state: "blocked_dependency" },
    { state: "running", activeDispatchId: "new", dispatchState: "active", slotHeld: true, attemptCount: 3 },
    { acpRecovery: "reconnected" }, { planOnly: true }, { runId: "replacement" },
  ]) expect(residentDelivery({ ...ready, ...change }, "profile")).toBeNull();
  const next = { ...final, attempt: 3, dispatchId: "new", waiting: 1, written: 0, recovered: 0 };
  expect(residentDelivery({ ...ready, [field]: next, state: "running", activeDispatchId: next.dispatchId,
    dispatchState: "active", slotHeld: true, attemptCount: next.attempt }, "profile")).toEqual(next);
});

it("preserves uncertain and blocked counts while idle, stopping or fenced without reopening a pending reply", () => {
  const receipt = { ...data, waiting: 0, recorded: 0, blocked: 1, uncertain: 2 };
  for (const state of [
    { state: "running", dispatchState: "active", slotHeld: false },
    { state: "waiting_input", dispatchState: "active", slotHeld: false },
    { state: "running", dispatchState: "stopping", slotHeld: true },
    { state: "failed", dispatchState: "fenced", slotHeld: false },
  ]) {
    const row = { ...task, ...state, acpResident: receipt };
    expect(residentDelivery(row, "profile")).toEqual(receipt);
    expect(residentDelivery({ ...row, activeDispatchId: "different" }, "profile")).toBeNull();
    expect(residentDelivery({ ...row, acpResident: { ...receipt, recorded: 1 } }, "profile")).toBeNull();
    expect(residentDelivery({ ...row, acpResident: { ...receipt, waiting: 1 } }, "profile")).toBeNull();
  }
});

it("keeps Core's legacy Codex source alias for existing evidence without inferring a new provider", () => {
  const codexResident = { ...data, waiting: 0, recorded: 0 };
  const closed = { ...task, agentId: " OpenAI-Codex ", state: "completed", acpResident: undefined, codexResident,
    activeDispatchId: null, slotHeld: null, dispatchState: null };
  expect(residentDelivery(closed, "profile")).toEqual(codexResident);
  expect(residentDelivery({ ...closed, agentId: "openai codex:model" }, "profile")).toBeNull();
  expect(residentDelivery({ ...closed, agentId: "openai-codex: \u0085项目/版本:3" }, "profile")).toEqual(codexResident);
});
