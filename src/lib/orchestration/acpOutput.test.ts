import { expect, it } from "vitest";
import { queuedFollowUp, validFollowUp, outputReceipt, outputTarget, sameOutput, validOutput, type OfflineAnswer } from "./acpOutput";
import type { OrchestrationTask } from "./ipc";

const peerRef = "2".repeat(64);
const peer = { name: "offline", version: "1.2.0", peerRef, isolation: "macos-wasi-text-v1" };
const task: OrchestrationTask = {
  id: "task", runId: "run", agentId: "acp-v2", branch: "read", title: "Summarize", activeDispatchId: "dispatch",
  state: "running", attemptCount: 1, retryFailureStreak: 0, revision: "6", createdAtMs: 1, updatedAtMs: 2,
  planOnly: false, dispatchState: "active", slotHeld: false, requestedScope: ["worktree:read"], acpOutputPeerRef: peerRef,
};
const target = { generation: "gen", taskId: "task", runId: "run", dispatchId: "dispatch", revision: "6", peerRef };
const review = "3".repeat(64);
const answer = (): OfflineAnswer => ({ ...target, status: "textReady", messages: ["A", "B"], review,
  expiresAtMs: Date.now() + 299_000 });
const receipt = { ...target, status: "reportAccepted", outcome: "succeeded", review };

it("requires a first, approved, single-scope dispatch and the exact offline peer on either platform", () => {
  for (const isolation of ["linux-bwrap-text-v1", "macos-wasi-text-v1", "macos-wasi-workspace-v1", "windows-lpac-text-v1", "windows-lpac-workspace-v1"]) {
    expect(outputTarget("gen", task, { ...peer, isolation })).toEqual(target);
  }
  for (const changed of [null, {}, { ...peer, isolation: undefined }, { ...peer, peerRef: "1".repeat(64) },
    { ...peer, activeResume: true }, { ...peer, isolation: "offline" }]) {
    expect(outputTarget("gen", task, changed)).toBeNull();
  }
  expect(outputTarget("", task, peer)).toBeNull();
  expect(outputTarget("gen", undefined, peer)).toBeNull();
  const changes: Partial<OrchestrationTask>[] = [
    { planOnly: true }, { planOnly: undefined }, { attemptCount: 2 }, { requestedScope: ["worktree:write"] },
    { requestedScope: ["worktree:read", "model.request"] }, { slotHeld: true }, { slotHeld: null }, { agentId: "acp" },
    { activeDispatchId: null }, { state: "completed" }, { dispatchState: "stopping" }, { parentTaskId: "other" },
    { acpOutputPeerRef: undefined }, { acpRecovery: "reconnected" }, { acpInterruption: "idle" }, { revision: "06" },
  ];
  for (const change of changes) expect(outputTarget("gen", { ...task, ...change }, peer)).toBeNull();
});

it("rejects switched or mixed owner fields on both the original answer and the final receipt", () => {
  const valid = answer();
  expect(validOutput(valid, target)).toBe(true);
  expect(sameOutput(valid, valid)).toBe(true);
  expect(outputReceipt(receipt, valid, true)).toBe(true);
  expect(outputReceipt({ ...receipt, outcome: "failed" }, valid, false)).toBe(true);
  for (const key of [...Object.keys(target), "status", "extra"]) {
    expect(validOutput({ ...valid, [key]: "other" }, target)).toBe(false);
    expect(outputReceipt({ ...receipt, [key]: "other" }, valid, true)).toBe(false);
  }
  expect(validOutput(Object.create(valid), target)).toBe(false);
  expect(outputReceipt(receipt, valid, false)).toBe(false);
  expect(outputReceipt({ ...receipt, messages: valid.messages }, valid, true)).toBe(false);
  expect(outputReceipt({ ...receipt, review: "f".repeat(64) }, valid, true)).toBe(false);
  for (const change of [{ review: "f".repeat(64) }, { expiresAtMs: valid.expiresAtMs - 1 },
    { messages: ["B", "A"] }, { messages: ["AB"] }, { messages: ["A", "B", "C"] }]) {
    expect(sameOutput({ ...valid, ...change }, valid)).toBe(false);
  }
});

it("checks the whole message group, strict byte ceiling, credentials and live expiry", () => {
  const accepts = (change: object) => validOutput({ ...answer(), expiresAtMs: 300_001, ...change }, target, 1);
  expect(accepts({ messages: ["文".repeat(10922), "\nA"] })).toBe(true);
  expect(accepts({ messages: Array(8).fill("👍") })).toBe(true);
  for (const messages of [null, {}, [], Array(9).fill("A"), Array(3), ["文".repeat(10922), "ABC"], [""], ["A", " "],
    ["a", 4], [true], ["\u0000"], ["\u2066"], ["\ud800"], ["\u202e"], ["\ufeff"], ["\u0081"],
    ["AI", "za"], ["Bearer ", "sample123"], ["autho", "rization: secret"], ["ghp_", "sample"]]) {
    expect(accepts({ messages })).toBe(false);
  }
  for (const expiresAtMs of ["2", 1, 1.1, 300_002, NaN]) expect(accepts({ expiresAtMs })).toBe(false);
  for (const hash of [null, 3, "3".repeat(63), "F".repeat(64), "x".repeat(64)]) expect(accepts({ review: hash })).toBe(false);
});

it("rejects ambiguous follow-up instructions and never changes the decision after an owner poll", () => {
  const current = { ...answer(), conversation: { turn: 2, canFollow: true } };
  expect(validOutput(current, target)).toBe(true);
  expect(sameOutput({ ...current, conversation: { canFollow: true, turn: 2 } }, current)).toBe(true);
  expect(sameOutput({ ...current, conversation: { turn: 2, canFollow: false } }, current)).toBe(false);
  expect(sameOutput({ ...current, conversation: { turn: 3, canFollow: true } }, current)).toBe(false);
  for (const bad of [null, [], {}, "2", 2, { turn: 1, canFollow: true, file: true }, { turn: 2 },
    { turn: "2", canFollow: true }, { turn: 1, canFollow: 1 }, { turn: 8, canFollow: true },
    { turn: 9, canFollow: false }, { turn: -1, canFollow: true }, { turn: 0, canFollow: true }]) {
    expect(validOutput({ ...current, conversation: bad }, target)).toBe(false);
  }
});

it("requires the exact next turn, review and a bounded future queue deadline", () => {
  const current = { ...answer(), conversation: { turn: 2, canFollow: true } };
  const now = Date.now();
  const next = { ...target, review, status: "followQueued", turn: 3, expiresAtMs: now + 120_000 };
  expect(queuedFollowUp(next, current, now)).toBe(true);
  expect(queuedFollowUp(next, answer(), now)).toBe(false);
  expect(queuedFollowUp(next, { ...current, expiresAtMs: now + 1 }, now)).toBe(false);
  expect(queuedFollowUp(next, { ...current, conversation: { turn: 2, canFollow: false } }, now)).toBe(false);
  for (const key of [...Object.keys(next), "answer", "attachment", "confirmed", "extra"]) {
    expect(queuedFollowUp({ ...next, [key]: "x" }, current, now)).toBe(false);
  }
  for (const mutation of [{ expiresAtMs: now }, { expiresAtMs: now + 120_001 }, { turn: 2 }, { turn: 4 }]) {
    expect(queuedFollowUp({ ...next, ...mutation }, current, now)).toBe(false);
  }
});

it("restricts the new prompt independently of the answer and counts UTF-8 bytes", () => {
  expect(validFollowUp("Explain one public item")).toBe(true);
  expect(validFollowUp("字".repeat(682) + "OK")).toBe(true);
  for (const value of ["", "a ", " a", "a\nb", "a\tb", "a\u2028b", "\ud800", "a\u200fb", "a\u202db", "字".repeat(683),
    "token=example", "vault:example", "https://user:private@example.org", "bearer PRIVATE", "https://example.org?sig=abcd"]) {
    expect(validFollowUp(value)).toBe(false);
  }
});

it("requires one immutable disclosure across the answer, polling and a context follow-up receipt", () => {
  const original = { kind: "snapshot" as const, files: 2, release: "a".repeat(64) };
  const view = { ...answer(), conversation: { turn: 2, canFollow: true, original } };
  const now = Date.now();
  const receipt = { ...target, status: "followQueued", review, turn: 3, expiresAtMs: now + 120000, original };
  expect(validOutput(view, target, now)).toBe(true);
  expect(sameOutput(view, view)).toBe(true);
  expect(queuedFollowUp(receipt, view, now)).toBe(true);
  const plain = { ...view, conversation: { turn: 2, canFollow: true } };
  expect(sameOutput(view, plain)).toBe(false);
  expect(sameOutput(plain, view)).toBe(false);
  expect(queuedFollowUp(receipt, plain, now)).toBe(false);
  const { original: _removed, ...ordinary } = receipt;
  expect(queuedFollowUp(ordinary, view, now)).toBe(false);
  for (const change of [
    { release: "" }, { release: "0".repeat(64) }, { release: "G".repeat(64) }, { kind: "document" }, { kind: "unknown" },
    { files: 0 }, { files: 1 }, { files: "3" }, { files: 2.5 }, { files: 9 }, { path: "unrelated" }, { text: "private" },
  ]) {
    const invalid = { ...original, ...change };
    expect(validOutput({ ...view, conversation: { ...view.conversation, original: invalid } }, target)).toBe(false);
    expect(queuedFollowUp({ ...receipt, original: invalid }, view, now)).toBe(false);
  }
  for (const changed of [{ ...original, files: 8 }, { ...original, release: "d".repeat(64) },
    { ...original, kind: "document" as const, files: 1 }]) {
    const fresh = { ...view, conversation: { ...view.conversation, original: changed } };
    expect(validOutput(fresh, target)).toBe(true);
    expect(sameOutput(fresh, view)).toBe(false);
    expect(queuedFollowUp({ ...receipt, original: changed }, view, now)).toBe(false);
  }
});
