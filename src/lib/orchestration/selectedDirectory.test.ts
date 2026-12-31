import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  allowDirectory, directoryHistory, dismissDirectory, inspectDirectory, validChoice,
  withdrawDirectory, type DirectoryChoice, type DirectoryOwner, type DirectoryReview,
} from "./selectedDirectory";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner: DirectoryOwner = {
  agentId: "Codex", revision: "4", runId: "run", subscriptionId: "sub", generation: "gen", taskId: "t", dispatchId: "d",
};
const binding = { generation: "gen", taskId: "t", dispatchId: "d" };
const base = { ...binding, runId: "run", revision: "4", subscriptionId: "sub" };
const now = 1_849_000_000_000;
const review = "aa3dd3e5-beb8-4d96-bd4d-b228bc9ee452";
const operationId = "d3d96c60-bd0a-45dc-aa25-ceb94fabe4ab";
const digest = "a".repeat(64);
const folder: DirectoryChoice = { relative: "manual", kind: "regular-file", maximum: 2 };
const names = ["A.md", "b.txt"];
const expiresAtMs = now + 60000;
const view = { ...base, status: "review", agentId: owner.agentId, names, folder, review, digest, expiresAtMs };
const started = { ...base, status: "started", operationId, review, digest, expiresAtMs };
const row = { operationId, dispatchId: "d", startedAtMs: now, updatedAtMs: now + 1, expiresAtMs, state: "ready" };
const reply = (payload: unknown) => invoke.mockResolvedValueOnce(payload);
const inspect = () => inspectDirectory(owner, folder);
const allow = (v: DirectoryReview) => allowDirectory(owner, v, true, true);

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(now);
  invoke.mockReset().mockRejectedValue(new Error());
});
afterEach(() => { vi.useRealTimers(); });

it("accepts just an explicit type, a known child or root and an exact inclusive 1–32 cap", async () => {
  expect(validChoice(folder)).toBe(true);
  expect(validChoice({ relative: ".", kind: "directory", maximum: 32 })).toBe(true);
  for (const relative of ["", "a/b", "a\\b", "/root", "~/mail", "a..b", "a.", ".git", "a\n", "x\u202e", "x".repeat(97),
    "PRIVATE", "token.md", "bearer-code", "service.pem", "my.auth", "a b", "github_pat_-1", "id_ed25519"]) {
    await expect(inspectDirectory(owner, { ...folder, relative })).rejects.toThrow();
  }
  for (const maximum of [0, 33, 3.5, Number.NaN, Infinity]) {
    await expect(inspectDirectory(owner, { ...folder, maximum })).rejects.toThrow();
  }
  for (const patch of [{ subscriptionId: "" }, { dispatchId: null }, { revision: "04" }, { revision: "9223372036854775808" }]) {
    await expect(inspectDirectory({ ...owner, ...patch }, folder)).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("rejects a different audience, stale task revision or unreviewed folder before using a response", async () => {
  for (const patch of [
    { taskId: "new" }, { runId: "other" }, { dispatchId: null }, { subscriptionId: "new" }, { agentId: "other" },
    { generation: "different" }, { revision: "5" }, { path: "/tmp" }, { expiresAtMs: now }, { expiresAtMs: expiresAtMs + 1 },
    { digest: digest.toUpperCase() }, { review: "stale" }, { folder: { ...folder, maximum: 3 } },
    { folder: { ...folder, relative: "." } }, { folder: { ...folder, kind: "directory" } }, { folder: { ...folder, cursor: 1 } },
  ]) {
    reply({ ...view, ...patch });
    await expect(inspect()).rejects.toThrow();
  }
  expect(invoke.mock.calls.every(([, args]) => args.request.command.selection.step.type !== "start")).toBe(true);
});

it("rejects excess, duplicate, unsafe, partial or reordered results before showing any name", async () => {
  for (const values of [
    null, {}, ["b.txt", "A.md"], ["a", "a"], ["a", "b", "c"], ["file.txt", "other/secret"], ["token"],
    ["api_KEY"], [".trial"], ["\u0000"], ["id_rsa"], ["x".repeat(97)], ["password.txt"], ["<a>"], ["a", 1],
    [{ name: "visible", type: "file" }], Array(1),
    ["pass.md", "word.md"], ["12-34.txt", "56-78.txt"], ["Pass", "wo_rd"], ["recover", "y"],
  ]) {
    reply({ ...view, names: values });
    await expect(inspect()).rejects.toThrow();
  }
  reply({ ...view, names: [] });
  expect((await inspect()).names).toEqual([]);
});

it("requires the immutable original review and both independent consents, then sends exactly once", async () => {
  reply(view);
  const ticket = await inspect();
  expect(invoke).toHaveBeenCalledWith("orchestration_workspace_job", { request: {
    ...binding, command: { type: "selectedList", selection: {
      runId: "run", revision: "4", subscriptionId: "sub", step: { type: "inspect", inspectNames: true, folder },
    } },
  } });
  expect(Object.isFrozen(ticket.names) && Object.isFrozen(ticket.folder)).toBe(true);
  await expect(allowDirectory(owner, ticket, true, false)).rejects.toThrow();
  await expect(allowDirectory(owner, ticket, false, true)).rejects.toThrow();
  await expect(allow({ ...ticket })).rejects.toThrow();
  await expect(allowDirectory({ ...owner, subscriptionId: "replaced" }, ticket, true, true)).rejects.toThrow();
  await expect(allowDirectory({ ...owner, revision: "5" }, ticket, true, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  reply(started);
  await expect(allow(ticket)).resolves.toBe(operationId);
  expect(invoke.mock.calls[1][1].request.command.selection.step).toEqual({
    type: "start", review, digest, names, folder, publicNames: true, shareOnce: true,
  });
  await expect(allow(ticket)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("never resends an uncertain start, including a missing reply, altered digest, destination or expiry", async () => {
  for (const answer of [
    undefined, { ...started, expiresAtMs: expiresAtMs + 1 }, { ...started, expiresAtMs: now },
    { ...started, status: "ready" }, { ...started, operationId: "bad" }, { ...started, dispatchId: "wrong" },
    { ...started, review: operationId }, { ...started, digest: "c".repeat(64) }, { ...started, names },
  ]) {
    reply(view);
    const ticket = await inspect();
    reply(answer);
    await expect(allow(ticket)).rejects.toThrow();
    const count = invoke.mock.calls.length;
    await expect(allow(ticket)).rejects.toThrow();
    expect(invoke).toHaveBeenCalledTimes(count);
  }
});

it("does not authorize a cancelled, refused, expired or detached preview", async () => {
  reply(view);
  const cancelled = await inspect();
  reply({ ...base, status: "dismissed", review });
  await dismissDirectory(owner, cancelled);
  await expect(allow(cancelled)).rejects.toThrow();
  reply(view);
  const refused = await inspect();
  reply({ ...base, status: "dismissed", review: operationId });
  await expect(dismissDirectory(owner, refused)).rejects.toThrow();
  await expect(allow(refused)).rejects.toThrow();
  reply(view);
  const timed = await inspect();
  vi.setSystemTime(expiresAtMs);
  await expect(allow(timed)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(5);
});

it("limits history to private, ordered, bounded metadata and exact operation withdrawal", async () => {
  const old = { ...row, dispatchId: "prior", operationId: review, state: "interrupted" };
  for (const items of [
    [row, row], [row, { ...row, operationId: review }], [{ ...row, folder }], [{ ...row, names }],
    [{ ...row, expiresAtMs: expiresAtMs + 1 }], [{ ...row, updatedAtMs: expiresAtMs }], [{ ...row, state: "route" }],
    [{ ...row, dispatchId: "different" }], [{ ...row, updatedAtMs: now - 1 }], [row, { ...old, updatedAtMs: now + 2 }],
  ]) {
    reply({ ...base, status: "history", items });
    await expect(directoryHistory(owner)).rejects.toThrow();
  }
  reply({ ...base, status: "history", items: [row, old] });
  await expect(directoryHistory(owner)).resolves.toEqual([row, old]);
  reply({ ...base, status: "history", dispatchId: null, items: [old] });
  await expect(directoryHistory({ ...owner, dispatchId: null })).resolves.toEqual([old]);
  reply({ ...base, operationId: review, status: "revoked" });
  await expect(withdrawDirectory(owner, operationId)).rejects.toThrow();
  for (const status of ["cancelling", "revoked"]) {
    reply({ ...base, operationId, status });
    await expect(withdrawDirectory(owner, operationId)).resolves.toBe(status);
  }
});
