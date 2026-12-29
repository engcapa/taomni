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
