import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { debugReceipts, retiredDebugIds } from "./debugReceipts";
import type { Accepted, Audience, Page, RecordRow } from "./debugStep";

const owner: Audience = { generation: "g", taskId: "task", dispatchId: "dispatch", subscriptionId: "main", runId: "run", agentId: "Codex" };
const original = "7ec4c178-9c4a-49fc-a330-cd687caed2f3";
const another = "4c867fa6-ffed-484a-a427-f75e29ebf5fc";
const review = "d5a97fcf-6e86-4877-978a-9be77dd28451";
const started = 1750000000000;
const expiresAtMs = started + 60000;
const receipt: Accepted = { operationId: original, expiresAtMs, targetDigest: "4".repeat(64) };
function row(state: RecordRow["state"], operationId = original): RecordRow {
  return { operationId, expiresAtMs, dispatchId: "dispatch", state, startedAtMs: started, updatedAtMs: started + 20 };
}
function page(operationId = original): Page {
  return { status: "history", items: [row("reading", operationId)], current: { ...receipt, operationId, state: "reading" } };
}
function create() {
  const guard = debugReceipts(owner, retiredDebugIds());
  guard.started(review, receipt, started - 1);
  guard.status(page());
  return guard;
}

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(started + 1000); });
afterEach(() => { vi.useRealTimers(); });

it("keeps only the authenticated ID on drift and does not use a history row as a stop permit", () => {
  const guard = create();
  for (const invalid of [
    page(another), { ...page(), items: [] }, { ...page(), items: [row("reading"), row("ready", another)] },
    { ...page(), items: [{ ...row("reading"), dispatchId: "other" }] },
    { ...page(), items: [{ ...row("reading"), startedAtMs: started - 1 }] },
    { ...page(), items: [{ ...row("reading"), updatedAtMs: started + 10 }] },
    { ...page(), items: [{ ...row("reading"), updatedAtMs: started + 2000 }] },
    { ...page(), items: [{ ...row("reading"), expiresAtMs: expiresAtMs + 1 }] },
    { ...page(), current: { ...receipt, state: "reading" as const, targetDigest: "6".repeat(64) } },
    { ...page(), current: { ...receipt, state: "reading" as const, stepCount: 2 } },
  ]) {
    expect(() => guard.status(invalid)).toThrow();
    expect(guard.stoppable()).toEqual({ operationId: original, expiresAtMs });
  }
  guard.status({ ...page(), current: null });
  expect(guard.stoppable()).toBeUndefined();
  expect(() => guard.status(page())).toThrow();
});

it.each(["revoked", "cancelling"] as const)("closes %s even when its row rolls out before unrelated work", outcome => {
  const guard = create();
  guard.beginStop(original);
  guard.stopped(original, outcome);
  expect(guard.stoppable()).toBeUndefined();
  expect(() => guard.status(page())).toThrow();
  expect(() => guard.status({ status: "history", items: [row("consumed")], current: null })).toThrow();
  guard.status({ status: "history", items: [], current: null });
  expect(() => guard.status(page())).toThrow();
  guard.started(review, { ...receipt, operationId: another }, started - 1);
  guard.status(page(another));
  expect(guard.stoppable()?.operationId).toBe(another);
});

it("requires a fresh status after an uncertain stop and enforces the original expiry boundary", () => {
  const guard = create();
  expect(() => guard.beginStop(another)).toThrow();
  guard.beginStop(original);
  expect(guard.stoppable()).toBeUndefined();
  expect(() => guard.beginStop(original)).toThrow();
  guard.status(page());
  expect(guard.stoppable()?.operationId).toBe(original);
  vi.setSystemTime(expiresAtMs);
  expect(() => guard.beginStop(original)).toThrow();
  guard.release();
  vi.setSystemTime(started + 1000);
  expect(() => guard.status(page())).toThrow();
});

it("never turns a review ID, old completion, or an unowned row into a new permit", () => {
  const guard = debugReceipts(owner, retiredDebugIds());
  guard.status({ status: "history", items: [row("revoked"), { ...row("ready", another), dispatchId: "old" }], current: null });
  expect(guard.stoppable()).toBeUndefined();
  for (const operationId of [review, original, another]) {
    expect(() => guard.started(review, { ...receipt, operationId }, started)).toThrow();
  }
});

it("preserves a real cancelling state until the watchdog reaches unconfirmed", () => {
  const guard = create();
  guard.beginStop(original);
  guard.stopped(original, "cancelling");
  for (const state of ["cancelling", "unconfirmed"] as const) {
    guard.status({ status: "history", items: [row(state)], current: null });
    expect(guard.stoppable()).toBeUndefined();
  }
  expect(() => guard.status(page())).toThrow();
});
