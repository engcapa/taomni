import { expect, it } from "vitest";
import { acpView } from "./acpControl";

const target = { generation: "g", taskId: "task", dispatchId: "dispatch" };
const live = { reported: true, terminals: 1, toolCalls: 1, subagents: 1, other: 0 };
const direct = { live, history: { ...live, terminals: 2 } };
const terminal = { ordinal: 1, parent: 0, kind: "terminal", attempted: false };
const tool = { ordinal: 2, parent: 0, kind: "toolCall", attempted: false };
const child = { ordinal: 3, parent: 0, kind: "subagent", attempted: true };
const unavailable = { ...live, toolCalls: 0, subagents: 0 };

function report() {
  return { ...target, status: "available", review: "70000000-0000-4000-8000-000000000001",
    expiresAtMs: Date.now() + 60_000, items: [tool, child] };
}

it("checks exact per-kind direct controls and unavailable counts after a verified mixed replay", () => {
  const partial = { ...report(), unavailable: { ...unavailable } };
  expect(acpView(partial, target, direct)).toEqual(partial);
  const verified = acpView(partial, target, direct);
  partial.unavailable.terminals = 0;
  expect(verified?.unavailable).toEqual(unavailable);
  expect(verified?.items[1].attempted).toBe(true);
  const all = { ...report(), items: [], unavailable: live };
  expect(acpView(all, target, direct)).toEqual(all);
  const full = { ...report(), items: [terminal, tool, child] };
  expect(acpView(full, target, direct)).toEqual(full);
  expect(acpView(full, target)).toEqual(full);
  expect(acpView(report(), target, direct)).toBeNull();
});

it("rejects direct controls with malformed, compensated, swapped or unnecessary unavailable counts", () => {
  for (const changed of [
    undefined, null, { ...unavailable, terminals: 0 }, { ...unavailable, terminals: 2 },
    { ...unavailable, terminals: 0, toolCalls: 1 }, { ...unavailable, reported: false },
    { ...unavailable, other: 1 }, { ...unavailable, toolCalls: 0.5 }, { ...unavailable, toolCalls: -1 },
    { ...unavailable, ordinal: 1 }, { ...unavailable, session: "sensitive" },
  ]) {
    expect(acpView({ ...report(), unavailable: changed }, target, direct)).toBeNull();
  }
  expect(acpView({ ...report(), unavailable, items: [terminal, tool, child] }, target, direct)).toBeNull();
  expect(acpView({ ...report(), items: [terminal, tool, child], unavailable: { ...unavailable, terminals: 0 } },
    target, direct)).toBeNull();
});

it("never borrows direct controls for a tree, another dispatch or unverified history", () => {
  const partial = { ...report(), unavailable };
  expect(acpView(partial, target)).toBeNull();
  expect(acpView(partial, { ...target, dispatchId: "other" }, direct)).toBeNull();
  const tree = { live, summary: { version: 1 as const, levels: 1, root: live, total: live } };
  expect(acpView(partial, target, tree)).toBeNull();
  expect(acpView(partial, target, { ...direct, ...tree })).toBeNull();
  expect(acpView({ ...partial, tree: {} }, target, direct)).toBeNull();
  for (const history of [{ ...live, other: 1 }, { ...live, reported: false }, { ...live, terminals: 30 }]) {
    expect(acpView(partial, target, { live, history })).toBeNull();
  }
  for (const changes of [{ ordinal: 33 }, { ordinal: 3 }, { parent: 3 }, { kind: "terminal" }]) {
    expect(acpView({ ...partial, items: [{ ...tool, ...changes }, child] }, target, direct)).toBeNull();
  }
});

it("accepts a shrinking root without treating ordinal gaps as retired history", () => {
  const held = { ...live, terminals: 0 };
  const scope = { ...direct, live: held };
  const remaining = { ...report(), unavailable: { ...held, toolCalls: 0 }, items: [{ ...tool, ordinal: 16 }] };
  expect(acpView(remaining, target, scope)).toEqual(remaining);
  expect(acpView(remaining, target, direct)).toBeNull();
});
