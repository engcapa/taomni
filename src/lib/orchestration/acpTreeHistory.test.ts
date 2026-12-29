import { expect, it } from "vitest";
import { acpView, validTreeSummary, type AcpCounts, type AcpTreeSummary } from "./acpControl";

const target = { generation: "g", taskId: "task", dispatchId: "dispatch" };
const counts = (terminals: number, toolCalls: number, subagents: number): AcpCounts => ({
  terminals, toolCalls, subagents, other: 0, reported: terminals + toolCalls + subagents > 0,
});
const live = counts(0, 0, 1);
const closed = { root: counts(0, 0, 0), total: counts(1, 1, 1), originalLevels: 3 };
const summary: AcpTreeSummary = { version: 2, levels: 2, root: live, total: counts(1, 0, 2), closed };

function current() {
  return { ...target, status: "available", review: "70000000-0000-4000-8000-000000000001",
    expiresAtMs: Date.now() + 50_000, tree: { version: 2, closed, nodes: [
      { kind: "subagent", ordinal: 1, parent: 0, mode: "unavailable" },
      { kind: "subagent", ordinal: 2, parent: 1, mode: "waiting" },
      { kind: "terminal", ordinal: 3, parent: 2, mode: "ready" },
    ] }, items: [{ kind: "terminal", ordinal: 3, parent: 2, attempted: false }] };
}

it("allows a deep-only completion with no closed direct member and rejects downgraded controls", () => {
  const data = current();
  const scope = { summary, live };
  expect(validTreeSummary(summary, live)).toBe(true);
  expect(acpView(data, target, scope)).toEqual(data);
  expect(acpView(data, target)).toBeNull();
  for (const patch of [{ version: 1 }, { closed: undefined }, { closed: { ...closed, originalLevels: 2 } },
    { closed: { ...closed, total: counts(1, 0, 1) } }, { closed: { ...closed, privateId: "old" } }]) {
    expect(acpView({ ...data, tree: { ...data.tree, ...patch } }, target, scope)).toBeNull();
  }
  const legacy = { version: 1 as const, levels: 2, root: live, total: summary.total };
  expect(acpView(data, target, { live, summary: legacy })).toBeNull();
  expect(acpView({ ...data, tree: { nodes: data.tree.nodes, version: 1 } }, target, scope)).toBeNull();
});

it("rejects fabricated archive cardinalities, hidden fields, inconsistent depth and totals over 32", () => {
  for (const bad of [
    { version: 1 as const }, { closed: undefined }, { levels: 1 }, { closed: { ...closed, originalLevels: 1 } },
    { closed: { ...closed, originalLevels: 4 } }, { closed: { ...closed, originalLevels: 2.5 } },
    { closed: { ...closed, root: counts(2, 0, 0) } }, { closed: { ...closed, root: { ...closed.root, reported: true } } },
    { closed: { ...closed, total: counts(0, 0, 0) } }, { closed: { ...closed, total: counts(27, 2, 1) } },
    { closed: { ...closed, total: { ...closed.total, privateSession: "old" } } },
    { closed: { ...closed, root: { ...closed.root, other: 1 } } },
  ]) expect(validTreeSummary({ ...summary, ...bad }, live)).toBe(false);
});

it("refuses a control or ordinal that only fits when counting an already closed object", () => {
  const view = current();
  view.items[0].ordinal = 4;
  view.tree.nodes[2].ordinal = 4;
  expect(acpView(view, target, { summary, live })).toBeNull();
  const extra = current();
  extra.tree.nodes.push({ kind: "toolCall", ordinal: 4, parent: 2, mode: "ready" });
  extra.items.push({ kind: "toolCall", ordinal: 4, parent: 2, attempted: false });
  expect(acpView(extra, target, { summary, live })).toBeNull();
});
