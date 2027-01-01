import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import {
  conflictSides, copyReceiptDigest, dismissCopyReceipt, inspectCopyReceipt, inspectStage, registerCopyReceipt,
  registrationReadback, reviewCopyReceipt, reviewStage, type ConflictSide, type RecoveryOwner,
} from "./stageRecovery";
import { listCheckouts } from "./worktreeRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const owner: RecoveryOwner = { generation: "browser-stub-gen-1", runId: "run-billing-1", subscriptionId: "original-main" };
const initial = location.href;
const path = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1"
  + "&stageRecovery=1&retainedConflicts=1&conflictRecovery=1&copyReconciliation=1&stagePending=1";
const consent = { public: true, receiptOnly: true };
const live = () => true;
const now = 1800000000000;
const fresh = () => crypto.randomUUID();
const actions = () => invoke.mock.calls.map(([, args]) => args.request.command.operation.action).filter(Boolean);

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  vi.spyOn(Date, "now").mockReturnValue(now);
  window.history.replaceState({}, "", path);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  window.history.replaceState({}, "", initial);
});

async function existing(side?: ConflictSide) {
  const page = await listCheckouts(owner);
  const row = page.items[side ? 4 : 6];
  const status = await inspectStage(owner, row, page.archivedAtMs, side);
  if (status.status !== "uncertain") throw new Error();
  return status;
}

async function inspection(side?: ConflictSide) {
  const result = await inspectCopyReceipt(owner, await existing(side), side);
  if (result.status !== "receiptScope") throw new Error();
  return result;
}

async function opened(side?: ConflictSide) {
  const scope = await inspection(side);
  const readback = await reviewCopyReceipt(owner, scope, true, side);
  return { scope, readback };
}

function alter(patch: Record<string, unknown>) {
  invoke.mockImplementationOnce(async (cmd, args) => ({
    ...await invokeOrchestration<Record<string, unknown>>(cmd, args), ...patch,
  }));
}

it("reconciles only the original pending operation on stage zero and each separate conflict side", async () => {
  const ids = new Set<string>();
  for (const side of [undefined, ...conflictSides]) {
    const { scope, readback } = await opened(side);
    expect(Object.isFrozen(scope)).toBe(true);
    expect(Object.isFrozen(readback)).toBe(true);
    expect(ids.has(scope.operationId)).toBe(false);
    ids.add(scope.operationId);
    const registered = await registerCopyReceipt(owner, scope, readback, consent, live, side);
    expect(registered.filesChanged).toBe(false);
    expect(registrationReadback(scope, readback, side)).toBeUndefined();
    expect(registered.quarantined).toBe(true);
    expect(registered.operationId).toBe(scope.operationId);
    expect(registered.flushedAtMs).toBe(scope.flushedAtMs);
    expect(registered.registeredAtMs).toBe(now);
    expect(invoke.mock.calls.at(-1)![1].request.command.operation).toEqual({
      type: side ? "conflictRecovery" : "stageRecovery", ...(side ? { side } : {}), subscriptionId: owner.subscriptionId,
      action: {
        type: "reconcile", worktreeId: scope.worktreeId, operationId: scope.operationId,
        decision: {
          type: "register", review: readback.review, position: scope.position, confirmed: true,
          acknowledgePublic: true, acknowledgeReceiptOnly: true, displayDigest: expect.stringMatching(/^[0-9a-f]{64}$/),
        },
      },
    });
    const count = invoke.mock.calls.length;
    await expect(registerCopyReceipt(owner, scope, readback, consent, live, side)).rejects.toThrow();
    expect(invoke.mock.calls).toHaveLength(count);
    const page = await listCheckouts(owner);
    const status = await inspectStage(owner, page.items[side ? 4 : 6], page.archivedAtMs, side);
    if (status.status !== "scope") throw new Error();
    expect(status.stored).toBe(registered.operationId);
    const result = await reviewStage(owner, status, side);
    expect(result.status).toBe("opened");
    expect(result.text).toBe(readback.text);
  }
  expect(ids.size).toBe(4);
  expect(actions().some((op) => op.type === "save")).toBe(false);
  expect(JSON.stringify(invoke.mock.calls)).not.toMatch(/public\.txt|paragraph|preserve the separate|objectId|sourcePath|outputPath/i);
});

it("uses a fixed UTF-8 approval vector that covers direction, audience, exact bytes and original times", async () => {
  const source = await opened("ours");
  const scope = {
    ...source.scope, review: "8c07727a-e589-424b-bd75-bb6ec4ffb586", operationId: "75298f17-045d-475d-952e-bf8e05f56852",
  };
  const view = {
    ...source.readback, review: "847d39fe-327e-4758-9b87-f39ad48aee35", inspection: scope.review, operationId: scope.operationId,
    bytes: 8, text: "公开\nA",
  };
  const expected = "d9d97c7e2b1648b5d32b910f724d46bec39d94a6506cbde7712b65dd4f3d49e6";
  expect(await copyReceiptDigest(scope, view, "ours")).toBe(expected);
  expect(await copyReceiptDigest(scope, view)).not.toBe(expected);
  expect(await copyReceiptDigest(scope, view, "base")).not.toBe(expected);
  for (const patch of [
    { generation: "next" }, { runId: "run-2" }, { taskId: "other" }, { dispatchId: "other" }, { worktreeId: "other" },
    { subscriptionId: "new" }, { operationId: fresh() }, { position: 7 }, { expiresAtMs: 2 }, { authorizedAtMs: 3 },
    { preservedAtMs: 4 }, { flushedAtMs: 5 },
  ]) expect(await copyReceiptDigest({ ...scope, ...patch }, view, "ours")).not.toBe(expected);
  for (const patch of [{ review: fresh() }, { inspection: fresh() }, { text: "公开\nB" }, { bytes: 9 }, { onlyStaged: true }]) {
    expect(await copyReceiptDigest(scope, { ...view, ...patch }, "ours")).not.toBe(expected);
  }
});

it("withholds all body and registration handles when the original flush witness is absent", async () => {
  window.history.replaceState({}, "", path + "&receiptUnproven=1");
  const prior = await existing("theirs");
  const unavailable = await inspectCopyReceipt(owner, prior, "theirs");
  expect(unavailable).toEqual({ ...prior, status: "unproven", quarantined: true });
  expect(unavailable).not.toHaveProperty("text");
  expect(unavailable).not.toHaveProperty("review");
  await expect(inspectCopyReceipt(owner, prior, "theirs")).rejects.toThrow();
  expect(actions().map((entry) => entry.type)).toEqual(["inspect", "reconcile"]);
});

it("does not accept a manually assembled reservation, stale subscription or a changed side", async () => {
  const prior = await existing("base");
  const changed = { ...owner, subscriptionId: "other-main" };
  const count = invoke.mock.calls.length;
  await expect(inspectCopyReceipt(owner, { ...prior }, "base")).rejects.toThrow();
  await expect(inspectCopyReceipt(owner, prior)).rejects.toThrow();
  await expect(inspectCopyReceipt(owner, prior, "ours")).rejects.toThrow();
  await expect(inspectCopyReceipt(changed, prior, "base")).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(count);
  const scope = await inspection("ours");
  await expect(reviewCopyReceipt(changed, scope, true, "ours")).rejects.toThrow();
  await expect(reviewCopyReceipt(owner, { ...scope }, true, "ours")).rejects.toThrow();
  await expect(reviewCopyReceipt(owner, scope, true, "theirs")).rejects.toThrow();
  await expect(reviewCopyReceipt(owner, scope, false, "ours")).rejects.toThrow();
  const readback = await reviewCopyReceipt(owner, scope, true, "ours");
  await expect(reviewCopyReceipt(owner, scope, true, "ours")).rejects.toThrow();
  await expect(registerCopyReceipt(owner, scope, readback, consent, live, "base")).rejects.toThrow();
  await expect(registerCopyReceipt(changed, scope, readback, consent, live, "ours")).rejects.toThrow();
  await expect(registerCopyReceipt(owner, scope, { ...readback }, consent, live, "ours")).rejects.toThrow();
  await expect(registerCopyReceipt(owner, { ...scope }, readback, consent, live, "ours")).rejects.toThrow();
  expect(actions().some((entry) => entry.decision?.type === "register")).toBe(false);
});

it("rejects extra or substituted metadata and inconsistent chronology before releasing the public entry", async () => {
  for (const patch of [
    { status: "scope" }, { taskId: "wrong" }, { worktreeId: "wt-other" }, { dispatchId: "other" }, { side: "base" },
    { generation: "stale" }, { subscriptionId: "other" }, { operationId: fresh() }, { quarantined: false },
    { format: 1 }, { position: 129 }, { limitBytes: 8193 }, { expiresAtMs: now + 60001 },
    { flushedAtMs: now + 1 }, { authorizedAtMs: 1 }, { flushedAtMs: now - 51000 }, { preservedAtMs: now },
    { text: "private" }, { review: "stale" }, { path: "other" },
  ]) {
    const pending = await existing("ours");
    alter(patch);
    await expect(inspectCopyReceipt(owner, pending, "ours")).rejects.toThrow();
  }
  expect(actions().some((entry) => entry.decision?.type === "review")).toBe(false);
});

it("rejects foreign, corrupted or binary readbacks and exposure beyond the one selected body", async () => {
  const text = (value: string) => ({ text: value, bytes: new TextEncoder().encode(value).length });
  for (const patch of [
    { status: "opened" }, { worktreeId: "wt-x" }, { operationId: fresh() }, { review: null }, { inspection: fresh() },
    { authorizedAtMs: 2 }, { flushedAtMs: 3 }, { expiresAtMs: now + 1 }, { onlyStaged: null }, { bytes: 8193 },
    { source: "raw" }, { position: 2 }, { quarantined: false }, { side: "theirs" }, { format: 2 },
    text("#!/bin/sh"), text("MZ binary"), text("%PDF-1.7"), text("data:text"), text("javascript:example"),
    text("api_key=private"), text("report.public.txt"), text("\u202espoof"), text("directory/file"), text(" "),
    text("a".repeat(8193)),
  ]) {
    const scope = await inspection("base");
    alter(patch);
    await expect(reviewCopyReceipt(owner, scope, true, "base")).rejects.toThrow();
  }
  expect(actions().some((entry) => entry.decision?.type === "register")).toBe(false);
});

it("requires two new approvals and live authority after computing the digest", async () => {
  const { scope, readback } = await opened();
  await expect(registerCopyReceipt(owner, scope, readback, { ...consent, public: false }, live)).rejects.toThrow();
  await expect(registerCopyReceipt(owner, scope, readback, { ...consent, receiptOnly: false }, live)).rejects.toThrow();
  await expect(registerCopyReceipt(owner, scope, readback, consent, () => false)).rejects.toThrow();
  const changed = vi.fn().mockReturnValueOnce(true).mockReturnValue(false);
  await expect(registerCopyReceipt(owner, scope, readback, consent, changed)).rejects.toThrow();
  expect(registrationReadback(scope, readback)).toBeUndefined();
  await expect(registerCopyReceipt(owner, scope, readback, consent, live)).rejects.toThrow();
  expect(actions().some((entry) => entry.decision?.type === "register")).toBe(false);
});

it("consumes dismissed metadata and readback handles and binds the dismissal to its original target", async () => {
  const scope = await inspection("theirs");
  await expect(dismissCopyReceipt(owner, scope, "ours")).rejects.toThrow();
  await dismissCopyReceipt(owner, scope, "theirs");
  await expect(reviewCopyReceipt(owner, scope, true, "theirs")).rejects.toThrow();
  const { scope: freshScope, readback } = await opened();
  alter({ operationId: fresh() });
  await expect(dismissCopyReceipt(owner, readback)).rejects.toThrow();
  await expect(registerCopyReceipt(owner, freshScope, readback, consent, live)).rejects.toThrow();
  await expect(dismissCopyReceipt(owner, readback)).rejects.toThrow();
  expect(actions().filter((entry) => entry.decision?.type === "dismiss")).toHaveLength(2);
});

it("treats any changed completion as unknown without resending the registration", async () => {
  for (const patch of [
    { status: "saved" }, { operationId: fresh() }, { review: fresh() }, { quarantined: false }, { filesChanged: true },
    { registeredAtMs: now - 1 }, { registeredAtMs: now + 1 }, { runId: "other" }, { side: "ours" }, { text: "unexpected" },
    { position: 9 }, { bytes: 0 }, { flushedAtMs: now + 1 }, { onlyStaged: true },
  ]) {
    resetOrchestrationStub();
    const { scope, readback } = await opened("theirs");
    alter(patch);
    await expect(registerCopyReceipt(owner, scope, readback, consent, live, "theirs")).rejects.toThrow();
    const count = invoke.mock.calls.length;
    await expect(registerCopyReceipt(owner, scope, readback, consent, live, "theirs")).rejects.toThrow();
    expect(invoke.mock.calls).toHaveLength(count);
  }
});

async function missingAcknowledgement(side?: ConflictSide, fixture = "&receiptLost=1") {
  window.history.replaceState({}, "", path + fixture);
  const page = await listCheckouts(owner);
  const row = page.items[side ? 4 : 6];
  const { scope, readback } = await opened(side);
  expect(registrationReadback(scope, readback, side)).toBeUndefined();
  await expect(registerCopyReceipt(owner, scope, readback, consent, live, side)).rejects.toThrow();
  expect(registrationReadback({ ...scope }, readback, side)).toBeUndefined();
  expect(registrationReadback(scope, { ...readback }, side)).toBeUndefined();
  expect(registrationReadback(scope, readback, side ? undefined : "theirs")).toBeUndefined();
  const original = registrationReadback(scope, readback, side);
  if (!original) throw new Error();
  expect(registrationReadback(scope, readback, side)).toBeUndefined();
  expect(Object.isFrozen(original)).toBe(true);
  expect(original.operationId).toBe(scope.operationId);
  expect(original.purpose).toBe("registration");
  for (const value of [scope.review, readback.review, "paragraph"]) expect(JSON.stringify(original)).not.toContain(value);
  return { original, page, row, scope, readback };
}

it("binds the unknown registration to one owner, retained item, operation, side and fresh inspection", async () => {
  const { original, page, row, scope, readback } = await missingAcknowledgement("ours");
  const before = invoke.mock.calls.length;
  await expect(inspectStage(owner, row, page.archivedAtMs, "ours", { ...original })).rejects.toThrow();
  await expect(inspectStage(owner, row, page.archivedAtMs, "theirs", original)).rejects.toThrow();
  await expect(inspectStage(owner, page.items[6], page.archivedAtMs, "ours", original)).rejects.toThrow();
  await expect(inspectStage({ ...owner, subscriptionId: "next" }, row, page.archivedAtMs, "ours", original)).rejects.toThrow();
  await expect(inspectStage({ ...owner, generation: "next" }, row, page.archivedAtMs, "ours", original)).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(before);
  const inspect = () => inspectStage(owner, row, page.archivedAtMs, "ours", original);
  for (const patch of [
    { review: scope.review }, { review: readback.review }, { side: "theirs" }, { generation: "next" },
    { position: 2 }, { format: 3 }, { taskId: "T-147" }, { preservedAtMs: scope.preservedAtMs + 1 },
    { stored: fresh() }, { stored: null }, { quarantined: false }, { expiresAtMs: now + 59000 },
  ]) {
    alter(patch);
    await expect(inspect()).rejects.toThrow();
  }
  expect(actions().every((a) => !["review", "save"].includes(a.type))).toBe(true);
  const result = await inspect();
  if (result.status !== "scope") throw new Error();
  expect(result.stored).toBe(scope.operationId);
  expect((await reviewStage(owner, result, "ours")).text).toBe(readback.text);
  expect(actions().filter((a) => a.decision?.type === "register")).toHaveLength(1);
});

it("requires the same placement, bytes and a registration inside the exact decision window after a late check", async () => {
  const { original, page, row, scope, readback } = await missingAcknowledgement();
  vi.mocked(Date.now).mockReturnValue(now + 120000);
  const inspect = async () => {
    const result = await inspectStage(owner, row, page.archivedAtMs, undefined, original);
    if (result.status !== "scope") throw new Error();
    return result;
  };
  for (const patch of [
    { storedAtMs: now - 1 }, { storedAtMs: scope.expiresAtMs }, { storedAtMs: scope.expiresAtMs + 1 },
    { onlyStaged: !readback.onlyStaged }, { bytes: readback.bytes - 1 }, { operationId: fresh() },
    { text: readback.text.replace("Public", "Hidden") }, { status: "preview" }, { review: fresh() },
  ]) {
    const checked = await inspect();
    alter(patch);
    await expect(reviewStage(owner, checked)).rejects.toThrow();
  }
  for (const storedAtMs of [now, scope.expiresAtMs - 1]) {
    const checked = await inspect();
    alter({ storedAtMs });
    expect((await reviewStage(owner, checked)).storedAtMs).toBe(storedAtMs);
  }
  expect(actions().filter((a) => a.decision?.type === "register")).toHaveLength(1);
  expect(actions().some((a) => a.type === "save")).toBe(false);
});

it("rejects still-pending evidence after registration even if its operation number is unchanged", async () => {
  const { original, row, page } = await missingAcknowledgement("theirs", "&receiptReplaced=1");
  await expect(inspectStage(owner, row, page.archivedAtMs, "theirs", original)).rejects.toThrow();
  expect(actions().filter((a) => a.decision).map((a) => a.decision.type)).toEqual(["inspect", "review", "register"]);
});

it.each([-1, 60000])("R2467 refuses a receipt read outside its window at offset %i before IPC", async (offset) => {
  const scope = await inspection("base");
  const count = invoke.mock.calls.length;
  vi.mocked(Date.now).mockReturnValue(now + offset);
  await expect(reviewCopyReceipt(owner, scope, true, "base")).rejects.toThrow();
  vi.mocked(Date.now).mockReturnValue(now);
  await expect(reviewCopyReceipt(owner, scope, true, "base")).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(count);
  const fresh = await opened("base");
  expect(fresh.readback.text).toContain("original base");
});

it("R2467 rejects a pending copy whose review completes before issuance", async () => {
  const scope = await inspection("ours");
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    vi.mocked(Date.now).mockReturnValue(now - 1);
    return reply;
  });
  await expect(reviewCopyReceipt(owner, scope, true, "ours")).rejects.toThrow();
  expect(actions().some((op) => op.decision?.type === "register")).toBe(false);
});

it.each(["before", "during"])("R2467 refuses rollback %s receipt hashing without an unknown submission", async (where) => {
  const { scope, readback } = await opened();
  const count = invoke.mock.calls.length;
  const digest = vi.spyOn(crypto.subtle, "digest");
  if (where === "before") vi.mocked(Date.now).mockReturnValue(now - 1);
  const attempt = registerCopyReceipt(owner, scope, readback, consent, live);
  if (where === "during") vi.mocked(Date.now).mockReturnValue(now - 1);
  await expect(attempt).rejects.toThrow();
  expect(digest.mock.calls.length > 0).toBe(where === "during");
  expect(registrationReadback(scope, readback)).toBeUndefined();
  vi.mocked(Date.now).mockReturnValue(now);
  await expect(registerCopyReceipt(owner, scope, readback, consent, live)).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(count);
  await dismissCopyReceipt(owner, readback);
  expect(actions().at(-1).decision.type).toBe("dismiss");
});

it("R2467 honors an exact in-window receipt delivered after expiry but never repeats registration", async () => {
  const { scope, readback } = await opened("theirs");
  vi.mocked(Date.now).mockReturnValue(scope.expiresAtMs - 1);
  invoke.mockImplementationOnce(async (cmd, args) => {
    const reply = await invokeOrchestration(cmd, args);
    vi.mocked(Date.now).mockReturnValue(scope.expiresAtMs + 1);
    return reply;
  });
  const result = await registerCopyReceipt(owner, scope, readback, consent, live, "theirs");
  expect(result.registeredAtMs).toBe(scope.expiresAtMs - 1);
  await expect(registerCopyReceipt(owner, scope, readback, consent, live, "theirs")).rejects.toThrow();
  expect(actions().filter((op) => op.decision?.type === "register")).toHaveLength(1);
});
