import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { listPublicProfiles, type Available, type ProfileAudience } from "./publicProfile";
import {
  authorizeGroup, dismissGroup, groupConsentDigest, groupHistory, groupPage, reviewGroup, withdrawGroup, type ProfileGroup,
} from "./publicProfiles";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset();
});
afterEach(() => { vi.unstubAllGlobals(); });

function setup(count = 2) {
  const target = { generation: "g", subscriptionId: "sub", context: crypto.randomUUID(), taskId: "task", dispatchId: "dispatch" };
  const b: ProfileAudience = { ...target, runId: "run", agentId: "Codex" };
  const now = Date.now();
  const rows = Array.from({ length: count }, (_, i): Available => ({
    operationId: crypto.randomUUID(), authorizedAtMs: now - (i + 1) * 1000,
    action: i === 0 ? "session.create" : "session.duplicate", status: "matches", name: "Dev · 开发 " + i,
  }));
  const view: ProfileGroup = {
    ...b, status: "review", review: crypto.randomUUID(), expiresAtMs: now + 60000,
    profiles: rows.map((row) => ({ profileOperationId: row.operationId, name: row.name,
      protocol: "Browser", developmentOnly: true, hasCredentials: false })),
  };
  const checked = new Set(rows.map((row) => row.operationId));
  const receipt = { ...target, status: "started", review: view.review, expiresAtMs: view.expiresAtMs, operationId: crypto.randomUUID() };
  return { b, target, rows, view, checked, receipt };
}

it("binds the dedicated route and keeps single-name requests on the original contract", async () => {
  const { target, b, rows } = setup();
  const reply = { ...target, status: "profiles", items: rows, more: false, after: null };
  invoke.mockResolvedValue(reply);
  expect((await groupPage(b, [])).items).toEqual(rows);
  expect((await listPublicProfiles(b)).items).toEqual(rows);
  expect(invoke.mock.calls.map(([, args]) => args.request.profile.type)).toEqual(["shareNames", "share"]);
  expect(invoke.mock.calls[0]).toEqual(["orchestration_browser_session", { request: {
    generation: "g", subscriptionId: "sub", profile: { type: "shareNames", request: {
      context: b.context, dispatchId: "dispatch", taskId: "task", command: { type: "list", after: null },
    } },
  } }]);
});

it("refuses duplicate aliases, missing identities, stale page order and hidden fields across pages", async () => {
  const { target, b, rows: [a, b2, c] } = setup(3);
  const page = { ...target, status: "profiles", more: false, after: b2.operationId };
  for (const items of [[a], [b2], [c, c], [{ ...c, name: a.name.toLowerCase() }],
    [{ ...c, name: "Dev · lease-test" }], [{ ...c, protocol: "Browser" }], [{ ...c, status: "missing" }]]) {
    invoke.mockResolvedValueOnce({ ...page, items });
    await expect(groupPage(b, [a], b2)).rejects.toThrow();
  }
  for (const edit of [{ authorizedAtMs: a.authorizedAtMs - 1 }, { name: "Dev · Other" }, { action: "session.duplicate" }]) {
    invoke.mockResolvedValueOnce({ ...page, after: null, items: [{ ...a, ...edit }] });
    await expect(groupPage(b, [a])).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...page, items: [c] });
  expect((await groupPage(b, [a], b2)).items).toEqual([c]);
});

it("requests 2 to 8 unique decisions in click order and never sends a display name in the request", async () => {
  const { rows, view, b } = setup(8);
  for (const invalid of [[], [rows[0]], [...rows, ...setup(1).rows], [rows[0], rows[0]],
    [rows[0], { ...rows[1], name: rows[0].name }], [rows[0], { ...rows[1], operationId: "old" }]]) {
    await expect(reviewGroup(b, invalid)).rejects.toThrow();
  }
  await expect(reviewGroup({ ...b, dispatchId: null }, rows)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce(view);
  expect(await reviewGroup(b, rows)).toEqual(view);
  expect(invoke.mock.calls[0][1].request.profile.request.command).toEqual({
    type: "reviewNames", profileOperationIds: rows.map((row) => row.operationId),
  });
  expect(JSON.stringify(invoke.mock.calls)).not.toContain("Dev ·");
});

it("rejects an altered final row, recipient, evidence, shape or deadline before rendering", async () => {
  const { rows, b, view } = setup();
  const [first, last] = view.profiles;
  for (const change of [
    { context: crypto.randomUUID() }, { generation: "other" }, { subscriptionId: "other" },
    { taskId: "other" }, { dispatchId: "other" }, { runId: "other" }, { agentId: "other" },
    { review: rows[1].operationId }, { review: b.context }, { expiresAtMs: Date.now() },
    { expiresAtMs: Date.now() + 120000 }, { profiles: [first] }, { profiles: [last, first] },
    { profiles: [first, first] }, { projection: first },
    ...[{ name: first.name }, { protocol: "SSH" }, { developmentOnly: false }, { hasCredentials: true },
      { port: 5173 }, { sessionId: "secret" }, { source: "private" }, { address: "http://localhost" }]
      .map((patch) => ({ profiles: [first, { ...last, ...patch }] })),
  ]) {
    invoke.mockResolvedValueOnce({ ...view, ...change });
    await expect(reviewGroup(b, rows)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...view, review: crypto.randomUUID() });
  await expect(reviewGroup(b, rows, view)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...view, expiresAtMs: view.expiresAtMs - 1 });
  await expect(reviewGroup(b, rows, view)).rejects.toThrow();
  invoke.mockResolvedValueOnce(view);
  expect(await reviewGroup(b, rows, view)).toEqual(view);
  expect(invoke.mock.calls.at(-1)?.[1].request.profile.request.command).toEqual({ type: "check", review: view.review });
});

it("matches the exact owner preview digest and commits the complete sequence of accepted decisions", async () => {
  const { b, target, view, rows, checked, receipt } = setup(8);
  const wire = JSON.stringify(["public-development-names-v1", "g", "run", "task", "dispatch", "Codex",
    target.context, view.review, view.expiresAtMs, rows.map((row) => [row.operationId, row.name, "Browser", true, false])]);
  const bytes = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(wire));
  const expected = Array.from(new Uint8Array(bytes), (byte) => byte.toString(16).padStart(2, "0")).join("");
  expect(await groupConsentDigest(view)).toBe(expected);
  expect(await groupConsentDigest({ ...view, profiles: [...view.profiles].reverse() })).not.toBe(expected);
  expect(await groupConsentDigest({ ...view, taskId: "other" })).not.toBe(expected);
  invoke.mockResolvedValueOnce(receipt);
  const submitting = vi.fn();
  expect(await authorizeGroup(b, rows, view, checked, () => true, submitting)).toEqual({ operationId: receipt.operationId, expiresAtMs: receipt.expiresAtMs });
  expect(submitting).toHaveBeenCalledOnce();
  expect(invoke.mock.calls[0][1].request.profile.request.command).toEqual({
    type: "startNames", confirmed: true, review: view.review, previewDigest: expected,
    approved: rows.map((r) => ({ profileOperationId: r.operationId, publicNameOnly: true })),
  });
});

it("rejects partial or stale approval before asynchronous hashing can start a disclosure", async () => {
  const { b, view, rows, checked } = setup();
  const submitting = vi.fn();
  for (const ids of [[], [rows[0].operationId], [rows[1].operationId, crypto.randomUUID()], [...checked, crypto.randomUUID()]]) {
    await expect(authorizeGroup(b, rows, view, new Set(ids), () => true, submitting)).rejects.toThrow();
  }
  let checkedOwner = 0;
  await expect(authorizeGroup(b, rows, view, checked, () => ++checkedOwner === 1, submitting)).rejects.toThrow();
  const blocked = authorizeGroup(b, rows, view, checked, () => true, submitting);
  checked.clear();
  await expect(blocked).rejects.toThrow();
  const changed = groupConsentDigest(view);
  view.profiles.reverse();
  await expect(changed).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  expect(submitting).not.toHaveBeenCalled();
});

it("treats a wrong operation, echo or new expiry as uncertain even after submitting", async () => {
  const { b, view, rows, checked, receipt } = setup();
  const submitting = vi.fn();
  for (const edit of [{ operationId: view.review }, { operationId: rows[1].operationId }, { operationId: b.context },
    { review: crypto.randomUUID() }, { expiresAtMs: view.expiresAtMs + 1000 }, { dispatchId: "other" }, { name: "private" }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...edit });
    await expect(authorizeGroup(b, rows, view, checked, () => true, submitting)).rejects.toThrow();
  }
  expect(submitting).toHaveBeenCalledTimes(7);
  expect(invoke).toHaveBeenCalledTimes(7);
});

it("allows only metadata history and a withdrawal bound to the original operation", async () => {
  const { b, target, receipt, view } = setup();
  const now = Date.now();
  const operationId = receipt.operationId;
  const item = { operationId, dispatchId: b.dispatchId, state: "ready", startedAtMs: now - 2000, updatedAtMs: now,
    expiresAtMs: now + 60000 };
  for (const items of [[item, item], [{ ...item, name: "hidden" }], [{ ...item, state: "claimed" }],
    [item, { ...item, operationId: crypto.randomUUID() }]]) {
    invoke.mockResolvedValueOnce({ ...target, status: "history", items });
    await expect(groupHistory(b)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...target, status: "history", items: [item] });
  expect(await groupHistory(b)).toEqual([item]);
  invoke.mockResolvedValueOnce({ ...target, status: "revoked", operationId: crypto.randomUUID() });
  await expect(withdrawGroup(b, operationId)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...target, status: "revoked", operationId });
  await withdrawGroup(b, operationId);
  invoke.mockResolvedValueOnce({ ...target, status: "dismissed", review: crypto.randomUUID() });
  await expect(dismissGroup(b, view.review)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...target, status: "dismissed", review: view.review });
  await dismissGroup(b, view.review);
  expect(invoke.mock.calls.every(([, args]) => args.request.profile.type === "shareNames")).toBe(true);
});
