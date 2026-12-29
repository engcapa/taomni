import { expect, it } from "vitest";
import { acpView, treePath, validTreeSummary, type AcpTreeNode, type AcpTreeSummary } from "./acpControl";

const target = { generation: "g", taskId: "task", dispatchId: "dispatch" };
const live = { reported: true, terminals: 0, toolCalls: 0, subagents: 1, other: 0 };

function sample(levels = 4) {
  const summary: AcpTreeSummary = { version: 1, levels, root: live,
    total: { ...live, terminals: 1, subagents: levels } };
  const nodes: AcpTreeNode[] = Array.from({ length: levels }, (_, n) => ({
    kind: "subagent", ordinal: n + 1, parent: n, mode: n === 0 ? "unavailable" : "waiting",
  }));
  nodes.push({ ordinal: levels + 1, parent: levels, mode: "requested", kind: "terminal" });
  const view = { ...target, status: "available", review: "70000000-0000-4000-8000-000000000001",
    expiresAtMs: Date.now() + 60_000, tree: { version: 1 as const, nodes },
    items: [{ kind: "terminal", ordinal: levels + 1, parent: levels, attempted: true }] };
  return { view, scope: { summary, live } };
}

it("keeps inactive ancestors visible and never infers additional actions", () => {
  const { scope, view } = sample();
  expect(acpView(view, target)).toBeNull();
  const result = acpView(view, target, scope);
  expect(result).toEqual(view);
  expect(treePath(result!.tree!, 5).map((n) => n.ordinal)).toEqual([1, 2, 3, 4, 5]);
  expect(result!.items).toHaveLength(1);
  expect(result!.items[0].attempted).toBe(true);
});

it("rejects depth overflow, cycles, unbound parents, aliased ordinals and unsupported fields", () => {
  const deep = sample(5);
  expect(acpView(deep.view, target, deep.scope)).toBeNull();
  for (const mutation of ["cycle", "self", "alias", "lost", "nonChild", "wrongRole", "extra", "unknown", "ended", "ordinal"]) {
    const { scope, view } = sample();
    const rows = view.tree.nodes;
    switch (mutation) {
      case "cycle": rows[1].parent = 4; break;
      case "self": rows[2].parent = 3; break;
      case "alias": rows[2].ordinal = 2; break;
      case "lost": rows[2].parent = 25; break;
      case "nonChild": rows[2].parent = 5; break;
      case "wrongRole": rows[1].kind = "toolCall"; break;
      case "extra": Object.assign(rows[1], { sessionId: "private" }); break;
      case "unknown": Object.assign(rows[1], { mode: "new" }); break;
      case "ended": rows[4].mode = "waiting"; break;
      case "ordinal": rows[4].ordinal = 33; break;
    }
    expect(acpView(view, target, scope), mutation).toBeNull();
  }
});

it("requires the action set to match the reviewed tree and currently held root", () => {
  const { scope, view } = sample();
  const action = view.items[0];
  for (const items of [[], [action, action], [{ ...action, parent: 2 }], [{ ...action, attempted: false }],
    [{ ...action, kind: "toolCall" }], [{ ...action, ordinal: 1, kind: "subagent", parent: 0 }]]) {
    expect(acpView({ ...view, items }, target, scope)).toBeNull();
  }
  expect(acpView(view, target, { ...scope, live: { ...live, subagents: 2 } })).toBeNull();
  expect(acpView({ ...view, tree: { ...view.tree, path: "hidden" } }, target, scope)).toBeNull();
  expect(acpView({ ...view, tree: { ...view.tree, version: 2 } }, target, scope)).toBeNull();
});

it("rejects ambiguous tree totals and counts that can no longer fit the original depth", () => {
  const { scope } = sample();
  expect(validTreeSummary(scope.summary, live)).toBe(true);
  for (const change of [{ levels: 0 }, { levels: 1 }, { levels: 5 }, { levels: 1.5 }, { dispatchId: "old" },
    { total: { ...scope.summary.total, subagents: 3 } }, { total: { ...scope.summary.total, terminals: 29 } },
    { total: { ...scope.summary.total, other: 1 } }, { root: { ...live, reported: false } }]) {
    expect(validTreeSummary({ ...scope.summary, ...change }, live)).toBe(false);
  }
});
