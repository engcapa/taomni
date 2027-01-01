import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { verifyProfileChange, type ProfileReceipt } from "./publicProfileWire";
import {
  listPublicProfiles, nameConsentDigest, profileHistory, reviewPublicProfile, startPublicProfile,
  type Available, type ProfileAudience, type PublicNameOffer,
} from "./publicProfile";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset();
});
afterEach(() => { vi.unstubAllGlobals(); });

function setup() {
  const target = { generation: "local", subscriptionId: "main", context: crypto.randomUUID(), taskId: "task", dispatchId: "dispatch" };
  const b: ProfileAudience = { ...target, runId: "run", agentId: "Codex" };
  const row: Available = { action: "session.create", operationId: crypto.randomUUID(), status: "matches",
    name: "Dev · Atlas local", authorizedAtMs: Date.now() - 4000 };
  const view: PublicNameOffer = { ...b, status: "review", review: crypto.randomUUID(), profileOperationId: row.operationId,
    expiresAtMs: Date.now() + 60000, projection: { name: row.name, protocol: "Browser", developmentOnly: true, hasCredentials: false } };
  return { b, target, row, view };
}

it("refuses hidden source data, duplicate rows and unrelated cursors even when the main reply otherwise looks current", async () => {
  const { b, target, row } = setup();
  const page = { ...target, status: "profiles", after: null, more: false, items: [row] };
  for (const change of [
    { after: crypto.randomUUID() }, { more: true }, { subscriptionId: "other" }, { context: "other" },
    { items: [row, row] }, { items: [{ ...row, status: "missing" }] }, { items: [{ ...row, status: "unavailable" }] },
    { items: [{ ...row, sessionId: "hidden" }] }, { items: [{ ...row, address: "http://localhost" }] },
    { items: [{ ...row, name: "Dev · Atlas\n" }] }, { items: [{ ...row, name: "Other" }] },
    { credentials: "private" },
  ]) {
    invoke.mockResolvedValueOnce({ ...page, ...change });
    await expect(listPublicProfiles(b)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(page);
  expect(await listPublicProfiles(b)).toEqual({ after: null, more: false, items: [row] });
  expect(invoke).toHaveBeenLastCalledWith("orchestration_browser_session", {
    request: { generation: b.generation, subscriptionId: b.subscriptionId, profile: { type: "share", request: {
      context: b.context, taskId: b.taskId, dispatchId: b.dispatchId, command: { type: "list", after: null },
    } } },
  });
});

it("binds the exact projection to the original task and selection without accepting credentials or endpoint fields", async () => {
  const { b, view, row } = setup();
  for (const update of [
    { context: "bad" }, { dispatchId: "other" }, { runId: "other" }, { agentId: "other" },
    { profileOperationId: view.review }, { review: row.operationId }, { expiresAtMs: Date.now() },
    { expiresAtMs: Date.now() + 500000 }, { token: "unexpected" },
    ...[{ name: "Dev · Changed" }, { host: "example" }, { port: 5000 }, { credentials: "vault:abc" },
      { protocol: "SSH" }, { hasCredentials: true }, { developmentOnly: false }].map((extra) => ({
      projection: { ...view.projection, ...extra },
    })),
  ]) {
    invoke.mockResolvedValueOnce({ ...view, ...update });
    await expect(reviewPublicProfile(b, row)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...view, review: crypto.randomUUID() });
  await expect(reviewPublicProfile(b, row, view)).rejects.toThrow();
  invoke.mockResolvedValueOnce(view);
  expect(await reviewPublicProfile(b, row, view)).toEqual(view);
});

it("rechecks after hashing and never accepts a mismatched one-use approval receipt", async () => {
  const { b, target, row, view } = setup();
  const digest = await nameConsentDigest(view);
  const changed = { ...view, projection: { ...view.projection, name: "Dev · Other" } };
  expect(await nameConsentDigest(changed)).not.toBe(digest);
  expect(await nameConsentDigest({ ...view, dispatchId: "other" })).not.toBe(digest);
  await expect(startPublicProfile(b, row, view, false, () => true)).rejects.toThrow();
  let checked = 0;
  await expect(startPublicProfile(b, row, view, true, () => ++checked === 1)).rejects.toThrow();
  await expect(startPublicProfile(b, row, changed, true, () => true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const ack = { ...target, status: "started", review: view.review, operationId: crypto.randomUUID(),
    expiresAtMs: view.expiresAtMs };
  for (const change of [{ operationId: row.operationId }, { operationId: view.review }, { operationId: b.context }, { address: "host" },
    { review: "stale" }, { expiresAtMs: view.expiresAtMs + 1 }, { dispatchId: "other" }]) {
    invoke.mockResolvedValueOnce({ ...ack, ...change });
    await expect(startPublicProfile(b, row, view, true, () => true)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(ack);
  expect(await startPublicProfile(b, row, view, true, () => true)).toEqual({ operationId: ack.operationId, expiresAtMs: ack.expiresAtMs });
});

it("keeps history bounded and rejects ambiguous delivery state or copied session metadata", async () => {
  const { b, target } = setup();
  const now = Date.now();
  const item = { operationId: crypto.randomUUID(), dispatchId: b.dispatchId, state: "ready",
    startedAtMs: now - 1000, updatedAtMs: now, expiresAtMs: now + 60000 };
  for (const items of [
    [item, item], [item, { ...item, operationId: crypto.randomUUID() }],
    [{ ...item, source: "profile" }], [{ ...item, state: "uploaded" }],
    [{ ...item, updatedAtMs: now - 5000 }], [{ ...item, expiresAtMs: now + 90000 }],
  ]) {
    invoke.mockResolvedValueOnce({ ...target, status: "history", items });
    await expect(profileHistory(b)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...target, status: "history", items: [item] });
  expect(await profileHistory(b)).toEqual([item]);
});

it("requires fresh grant identities and a non-regressing terminal withdrawal for the original decision", () => {
  const { b, target } = setup();
  const now = Date.now();
  const grant = { operationId: crypto.randomUUID(), expiresAtMs: now + 12000 };
  const original: ProfileReceipt = { ...grant, dispatchId: target.dispatchId, startedAtMs: now - 200, updatedAtMs: now, state: "ready" };
  const revoked: ProfileReceipt = { ...original, state: "revoked" };
  const withdrawal = (row: ProfileReceipt, state: "cancelling" | "revoked") =>
    verifyProfileChange(b, [original], [row], { original, withdrawal: state });
  expect(() => verifyProfileChange(b, [], [original], { grant })).not.toThrow();
  expect(() => verifyProfileChange(b, [revoked], [original], { grant })).toThrow();
  expect(() => verifyProfileChange(b, [], [{ ...original, dispatchId: "other" }], { grant })).toThrow();
  expect(() => withdrawal(revoked, "revoked")).not.toThrow();
  for (const status of ["revoked", "cancelled", "cancelling"] as const) {
    expect(() => withdrawal({ ...original, state: status }, "cancelling")).not.toThrow();
  }
  for (const change of [{ updatedAtMs: now - 1 }, { startedAtMs: now - 1 },
    { expiresAtMs: now + 2000 }, { dispatchId: "other" }, { operationId: crypto.randomUUID() }]) {
    expect(() => withdrawal({ ...revoked, ...change }, "revoked")).toThrow();
  }
  for (const status of ["consumed", "failed", "ready", "expired", "unconfirmed"] as const) {
    expect(() => withdrawal({ ...original, state: status }, "cancelling")).toThrow();
  }
});
