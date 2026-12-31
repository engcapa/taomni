import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  beginGraph, dismissGraph, graphHistory, inspectHeader, revokeGraph, shareGraph,
  validGraphChoice, type GraphReview,
} from "./includeGraph";
import type { WorktreeOwner } from "./worktreeDisclosure";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner: WorktreeOwner = {
  agentId: "Codex", revision: "5", runId: "run", subscriptionId: "sub", generation: "g", taskId: "t", dispatchId: "d",
};
const binding = { generation: "g", taskId: "t", dispatchId: "d" };
const base = { ...binding, runId: "run", revision: "5", subscriptionId: "sub" };
const now = 1849000000000;
const deadline = now + 60000;
const operationId = "8bf5c693-4bfe-488b-ac28-4a0f8c8ec5c2";
const ids = [
  "ef299721-73d3-46e8-a422-bc02b49a8673",
  "3e9596eb-e537-4bc7-8b44-cddb6a31d34f",
  "c3f17f8f-6049-4bc4-8d1a-d449f97aa966",
];
const names = ["main.cpp", "src/test.cpp", "src/wrapper.hpp", "src/common/item.hpp"];
const choice = { entries: names.slice(0, 2), maximum: 2 };
const step = (i: number) => invoke.mock.calls[i][1].request.command.graph.step;
const reply = (payload: unknown) => invoke.mockResolvedValueOnce(payload);

function ticket(opened: number) {
  const graph = {
    entries: 2, maximum: 2, links: [[3, 4], [4], [4], []].slice(0, opened), impacts: [[1], [1, 2]],
    files: names.slice(0, opened).map((relative, i) => ({ relative, bytes: i + 1, sha256: String(i).repeat(64) })),
    pending: names.slice(opened),
  };
  return { ...base, agentId: owner.agentId, status: "review", digest: String(opened).repeat(64),
    review: ids[opened - 2], expiresAtMs: deadline, graph };
}

async function start() {
  reply(ticket(2));
  return beginGraph(owner, choice);
}

async function full() {
  let review = await start();
  for (const opened of [3, 4]) {
    reply(ticket(opened));
    review = await inspectHeader(owner, review);
  }
  return review;
}

const approve = (view: GraphReview) => shareGraph(owner, view, true, true);
beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(now);
  invoke.mockReset().mockRejectedValue(new Error());
});
afterEach(() => { vi.useRealTimers(); });

it("requires two to four explicit relative public sources and an exact header budget", async () => {
  expect(validGraphChoice(choice)).toBe(true);
  expect(validGraphChoice({ entries: ["a.cpp", "b.cpp", "dir/c.cpp", "dir/d.cpp"], maximum: 8 })).toBe(true);
  for (const entries of [[], ["a.cpp"], ["a.cpp", "A.cpp"], ["App/a.cpp", "app/b.cpp"],
    ["a.cpp", "b.cpp", "c.cpp", "d.cpp", "e.cpp"],
    ...[".", "a.h", " a.cpp", ".hidden.cpp", "A/../a.cpp", "a//c.cpp", "a/b/c/d/e/f.cpp",
      "src/vendor/a.cpp", "app/token.cpp", "/host/a.cpp", "C:\\a.cpp", "a.cpp\n", "a.cpp\u202e"].map((s) => ["b.cpp", s]),
  ]) await expect(beginGraph(owner, { entries, maximum: 2 })).rejects.toThrow();
  for (const maximum of [0, 1.5, 9, Number.NaN]) {
    await expect(beginGraph(owner, { ...choice, maximum })).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("advances exactly one header while holding immutable earlier identities and a single expiry", async () => {
  const first = await start();
  expect(invoke).toHaveBeenCalledWith("orchestration_workspace_job", { request: {
    ...binding, command: { type: "includeGraph", graph: {
      runId: "run", revision: "5", subscriptionId: "sub", step: { type: "begin", ...choice, inspectEntries: true },
    } },
  } });
  expect(Object.isFrozen(first.graph.files[1])).toBe(true);
  expect(Object.isFrozen(first.graph.links[0])).toBe(true);
  expect(Object.isFrozen(first.graph.pending)).toBe(true);
  await expect(approve(first)).rejects.toThrow();
  reply(ticket(3));
  const next = await inspectHeader(owner, first);
  expect(step(1)).toEqual({ type: "read", review: first.review, digest: first.digest, ordinal: 3,
    relative: names[2], inspectHeader: true });
  await expect(inspectHeader(owner, first)).rejects.toThrow();
  await expect(dismissGraph(owner, first)).rejects.toThrow();
  expect(next.graph.pending).toEqual([names[3]]);
  reply({ ...base, status: "dismissed", review: next.review });
  await dismissGraph(owner, next);
  expect(step(2)).toEqual({ type: "dismiss", review: next.review });
  await expect(inspectHeader(owner, next)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("compares the complete graph before the separate one-time approval", async () => {
  const review = await full();
  await expect(inspectHeader(owner, review)).rejects.toThrow();
  await expect(shareGraph(owner, review, false, true)).rejects.toThrow();
  await expect(shareGraph(owner, review, true, false)).rejects.toThrow();
  await expect(approve({ ...review })).rejects.toThrow();
  await expect(shareGraph({ ...owner, dispatchId: "other" }, review, true, true)).rejects.toThrow();
  reply({ ...base, review: review.review, digest: review.digest, operationId, expiresAtMs: deadline, status: "started" });
  await expect(approve(review)).resolves.toBe(operationId);
  expect(step(3)).toEqual({ type: "start", review: review.review, digest: review.digest, graph: ticket(4).graph,
    publicGraph: true, shareOnce: true });
  await expect(approve(review)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("never accepts a renamed path, invalid parent edge, extra payload, cycle or forged impact", async () => {
  const expected = ticket(2).graph;
  const hidden = { ...expected.files[0], body: "not allowed" };
  for (const changes of [
    { links: [[4, 3], [4]] }, { links: [[3], [5]] }, { links: [[3, 4], [2]] }, { links: [[3, 3, 4], [4]] },
    { links: [[3, 4], []] }, { links: [["3", 4], [4]] }, { impacts: [[1], [2]] }, { impacts: [[1], [1, 2, 2]] },
    { pending: ["src/../bad.h", names[3]] }, { pending: ["a.h", "b.h"] }, { pending: ["A.h", "a.h"] },
    { files: [hidden, expected.files[1]] }, { files: [...expected.files].reverse() },
    { maximum: 8 }, { entries: 3 }, { paths: [] }, { files: null }, { links: "3" },
  ]) {
    reply({ ...ticket(2), graph: { ...expected, ...changes } });
    await expect(beginGraph(owner, choice)).rejects.toThrow();
  }
  for (const links of [[[3, 4], [4], [3]], [[3, 4], [4], [2]], [[3, 4], [4], [4, 4]]]) {
    const first = await start();
    reply({ ...ticket(3), graph: { ...ticket(3).graph, links } });
    await expect(inspectHeader(owner, first)).rejects.toThrow();
  }
});

it("rejects a same-name substitution, altered earlier edge, reused review or expanded lifetime", async () => {
  const expected = ticket(3);
  const files = expected.graph.files;
  for (const bad of [
    { ...expected, review: ids[0] }, { ...expected, digest: ticket(2).digest },
    { ...expected, agentId: "Other" }, { ...expected, revision: "6" }, { ...expected, subscriptionId: "next" },
    { ...expected, expiresAtMs: deadline - 1 }, { ...expected, expiresAtMs: deadline + 1 },
    { ...expected, graph: { ...expected.graph, pending: ["src/other.hpp"] } },
    { ...expected, graph: { ...expected.graph, links: [[3], [4], [4]] } },
    ...[{ bytes: 7 }, { sha256: "a".repeat(64) }, { bytes: 131073 }, { sha256: "not-a-digest" }].map((patch) =>
      ({ ...expected, graph: { ...expected.graph, files: [{ ...files[0], ...patch }, ...files.slice(1)] } })),
  ]) {
    const first = await start();
    reply(bad);
    await expect(inspectHeader(owner, first)).rejects.toThrow();
    await expect(inspectHeader(owner, first)).rejects.toThrow();
  }
});

it("accepts a shared descendant reached through a later numbered wrapper", async () => {
  const entries = ["first.cpp", "other.cpp"];
  for (const opened of [2, 3, 4]) {
    const graph = ticket(opened).graph;
    const active = [...entries, "lib/api.h", "lib/wrapper.h"];
    graph.files.forEach((f, index) => { f.relative = active[index]; });
    graph.pending = active.slice(opened);
    graph.links = [[3], [4], [], [3]].slice(0, opened);
    graph.impacts = opened === 4 ? [[1, 2], [2]] : [[1], [2]];
    reply({ ...ticket(opened), graph });
  }
  const first = await beginGraph(owner, { entries, maximum: 2 });
  const final = await inspectHeader(owner, await inspectHeader(owner, first));
  expect(final.graph.impacts).toEqual([[1, 2], [2]]);
});

it("discards disconnected final components and stale worktree owner identities", async () => {
  const file = ticket(2);
  file.graph.links = [[3], [4]];
  file.graph.impacts = [[1], [2]];
  reply(file);
  const first = await beginGraph(owner, choice);
  for (const stale of [{ runId: "other" }, { dispatchId: null }, { subscriptionId: "changed" }, { revision: "8" },
    { taskId: "next" }, { generation: "h" }, { agentId: "not mine" }]) {
    await expect(inspectHeader({ ...owner, ...stale }, first)).rejects.toThrow();
  }
  for (const n of [3, 4]) {
    const view = ticket(n);
    view.graph.links = [[3], [4], [], []].slice(0, n);
    view.graph.impacts = [[1], [2]];
    reply(view);
  }
  await expect(inspectHeader(owner, await inspectHeader(owner, first))).rejects.toThrow();
});

it("refuses replies and reuse after expiry or a lost start acknowledgement", async () => {
  const view = await full();
  reply({ ...base, status: "started", review: view.review, digest: "c".repeat(64), operationId, expiresAtMs: deadline });
  await expect(approve(view)).rejects.toThrow();
  await expect(approve(view)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(4);
  const next = await full();
  vi.setSystemTime(deadline);
  await expect(approve(next)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(7);
});

it("treats status separately from graph evidence and uses only the exact original operation to revoke", async () => {
  const row = { operationId, dispatchId: "d", startedAtMs: now, updatedAtMs: now + 1, expiresAtMs: deadline, state: "ready" };
  for (const changed of [{ ...row, graph: {} }, { ...row, dispatchId: "other" }, { ...row, state: "unknown" },
    { ...row, expiresAtMs: deadline + 1 }, { ...row, updatedAtMs: deadline }]) {
    reply({ ...base, status: "history", items: [changed] });
    await expect(graphHistory(owner)).rejects.toThrow();
  }
  reply({ ...base, status: "history", items: [row] });
  await expect(graphHistory(owner)).resolves.toEqual([row]);
  reply({ ...base, operationId: ids[1], status: "revoked" });
  await expect(revokeGraph(owner, operationId)).rejects.toThrow();
  reply({ ...base, operationId, status: "revoked" });
  await expect(revokeGraph(owner, operationId)).resolves.toBe("revoked");
  expect(step(invoke.mock.calls.length - 1)).toEqual({ type: "cancel", operationId });
});
