import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invokeOrchestration, resetOrchestrationStub } from "../../stubs/commands/orchestration";
import { inspectCompressed } from "./extendedIndex";
import { listCheckouts } from "./worktreeRecovery";
import { dismissStage, inspectStage, reviewStage, saveStage } from "./stageRecovery";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const owner = { generation: "browser-stub-gen-1", runId: "run-billing-1", subscriptionId: "original-main" };
const initial = location.href;
const path = "/?fleetFixture=archived-run&artifacts=1&cleanup=1&retained=1&retainedTree=1&retainedIndex=1&retainedIndexV4=1&stageRecovery=1";

beforeEach(() => {
  window.history.replaceState({}, "", path);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  window.history.replaceState({}, "", initial);
});

async function inspect() {
  const page = await listCheckouts(owner);
  const row = page.items[4];
  const scope = await inspectStage(owner, row, page.archivedAtMs);
  if (scope.status !== "scope") throw new Error();
  return { row, scope, page };
}

it("pins a single public ordinal to the original owner and never sends contents, paths or object names", async () => {
  const { scope } = await inspect();
  const view = await reviewStage(owner, scope);
  expect(view.status).toBe("preview");
  expect(view.review).not.toBe(scope.review);
  expect(view.expiresAtMs).toBe(scope.expiresAtMs);
  const receipt = await saveStage(owner, scope, view);
  expect(receipt.status).toBe("saved");
  expect(receipt.sourceChanged).toBe(false);
  expect(receipt.quarantined).toBe(true);
  const operation = invoke.mock.calls.at(-1)![1].request.command.operation;
  expect(operation).toEqual({ type: "stageRecovery", subscriptionId: owner.subscriptionId, action: {
    type: "save", review: view.review, operationId: view.operationId, worktreeId: scope.worktreeId,
    position: scope.position, confirmed: true, acknowledgePublic: true, acknowledgePrivateCopy: true,
  } });
  await expect(saveStage(owner, scope, view)).rejects.toThrow();
  const next = await inspect();
  expect(next.scope.stored).toBe(view.operationId);
  const verified = await reviewStage(owner, next.scope);
  expect(verified.status).toBe("opened");
  expect(verified.review).toBeNull();
  expect(verified.text).toBe(view.text);
  expect(verified.storedAtMs).toBe(receipt.storedAtMs);
  const count = invoke.mock.calls.length;
  await expect(saveStage(owner, next.scope, verified)).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(count);
  for (const [, args] of invoke.mock.calls) {
    expect(JSON.stringify(args)).not.toContain(view.text);
    expect(JSON.stringify(args)).not.toContain("public.txt");
  }
});

it("rejects old or broadened checkout claims, role confusion and disclosure fields in the initial scope", async () => {
  const { page, row, scope } = await inspect();
  const prior = invoke.mock.calls.length;
  await expect(inspectStage(owner, { ...row, state: "check" }, page.archivedAtMs)).rejects.toThrow();
  await expect(inspectStage(owner, { ...row, quarantined: false }, page.archivedAtMs)).rejects.toThrow();
  await expect(inspectStage({ ...owner, subscriptionId: "" }, row, page.archivedAtMs)).rejects.toThrow();
  expect(invoke.mock.calls).toHaveLength(prior);
  for (const patch of [{ runId: "other" }, { generation: "foreign" }, { subscriptionId: "lost" },
    { taskId: "T-141" }, { worktreeId: "wt-d-07" }, { dispatchId: "d-06" }, { quarantined: false },
    { position: 0 }, { position: 129 }, { format: 1 }, { limitBytes: 8193 }, { checkout: "path" },
    { expiresAtMs: Date.now() - 1 }, { stored: scope.review }, { text: "unsafe" },
    { preservedAtMs: page.archivedAtMs + 1 }]) {
    invoke.mockResolvedValueOnce({ ...scope, ...patch });
    await expect(inspectStage(owner, row, page.archivedAtMs)).rejects.toThrow();
  }
});

it("never accepts unverified text, invalid UTF-8 lengths, secrets or a substituted stage during review", async () => {
  const { scope } = await inspect();
  const view = await reviewStage(owner, scope);
  for (const patch of [{ runId: "elsewhere" }, { inspection: crypto.randomUUID() }, { position: 2 },
    { review: scope.review }, { operationId: view.review }, { status: "opened" }, { bytes: view.bytes + 1 },
    { onlyStaged: 1 }, { storedAtMs: Date.now() }, { format: 3 }, { path: "member" },
    { expiresAtMs: view.expiresAtMs - 1 }, { subscriptionId: "other" }, { quarantined: false }]) {
    invoke.mockResolvedValueOnce({ ...view, ...patch });
    await expect(reviewStage(owner, scope)).rejects.toThrow();
  }
  for (const text of [" ", "a".repeat(8193), "\x1b[32m", "a\tb", "a\u202eb", "../src", "source.public.txt",
    "https://example.invalid", "Authorization", "api_key=m", "<img>", "file:\\x", "\udc00"]) {
    invoke.mockResolvedValueOnce({ ...view, text, bytes: new TextEncoder().encode(text).length });
    await expect(reviewStage(owner, scope)).rejects.toThrow();
  }
});

it("requires an exact verifiable receipt before claiming the private copy is available", async () => {
  const { scope } = await inspect();
  const view = await reviewStage(owner, scope);
  const receipt = await saveStage(owner, scope, view);
  for (const patch of [{ runId: "wrong" }, { review: scope.review }, { operationId: crypto.randomUUID() },
    { format: 2 }, { position: 4 }, { bytes: view.bytes - 1 }, { quarantined: false }, { sourceChanged: true },
    { storedAtMs: scope.expiresAtMs }, { onlyStaged: true }, { text: view.text }, { destination: "unauthorized" }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...patch });
    await expect(saveStage(owner, scope, view)).rejects.toThrow();
  }
  const latest = await inspect();
  invoke.mockResolvedValueOnce({ ...view, inspection: latest.scope.review, expiresAtMs: latest.scope.expiresAtMs });
  await expect(reviewStage(owner, latest.scope)).rejects.toThrow();
});

it("never borrows a compressed-index preservation decision or reuses the canceled approval", async () => {
  const { scope, row } = await inspect();
  const original = await inspectCompressed(owner, row, owner.subscriptionId);
  if (original.status !== "inspection") throw new Error();
  await expect(reviewStage(owner, scope)).rejects.toThrow();
  await expect(dismissStage(owner, original.review)).rejects.toThrow();
  const next = await inspect();
  const view = await reviewStage(owner, next.scope);
  await expect(saveStage({ ...owner, subscriptionId: "another" }, next.scope, view)).rejects.toThrow();
  await dismissStage(owner, view.review!);
  await expect(saveStage(owner, next.scope, view)).rejects.toThrow();
  await expect(dismissStage(owner, view.review!)).rejects.toThrow();
});
