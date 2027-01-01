import { expect, it } from "vitest";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import { portableFixture, portableExample } from "../../stubs/commands/orchestrationPortableHandoff";
import {
  portableCandidate, portableSelection, portableBytes, readPortablePreview, type PortablePreview,
} from "./portableHandoff";
import { handoffSelection, readHandoffPreview } from "./taskHandoff";
import { itemIdentity, reviewIdentity, observedReview, matchingDelivery } from "../../components/agents/handoffOwner";

function sample(budgetTokens = 1000, includeSummary = true, includeRecent = true, unicode = false) {
  const state = createSeedState();
  portableFixture(state);
  const source = state.tasks.find((row) => row.id === "T-145")!;
  const target = state.tasks.find((row) => row.id === "T-147")!;
  if (unicode) {
    source.id = '任务-🧭-"\\';
    target.dependsOn = [source.id];
  }
  const portable = { budgetTokens, includeSummary, includeRecent };
  const choice = portableSelection(source, target, "review", [], portable)!;
  const preview = portableExample(choice, "c".repeat(32), true);
  const reply = { ok: true, requestId: "check", result: preview };
  const read = (result: unknown = preview) => readPortablePreview({ ...reply, result }, "check", choice, source, target, Date.now());
  return { source, target, portable, choice, preview, reply, read };
}

it("permits only active, held, directly dependent Codex verification of a completed implementation", () => {
  const { source, target, portable } = sample();
  expect(portableCandidate(source, target)).toBe(true);
  expect(portableCandidate({ ...source, agentId: "ACP · Gemini" }, target)).toBe(true);
  expect(portableCandidate(source, { ...target, title: "A different title" })).toBe(true);
  for (const change of [
    { agentId: "Codex" }, { agentId: "custom" }, { activeDispatchId: "live" }, { parentTaskId: "child" },
    { state: "waiting_input" as const }, { planOnly: true }, { slotHeld: true }, { handoffSource: false },
    { dependsOn: undefined }, { dependsOn: [target.id] }, { requestedScope: ["db.describe_table"] },
    { requestedScope: ["worktree:write"] }, { requestedScope: ["worktree:read", "worktree:read"] },
  ]) expect(portableCandidate({ ...source, ...change }, target)).toBe(false);
  for (const change of [
    { agentId: "Claude Code" }, { slotHeld: false }, { activeDispatchId: "" }, { handoffTarget: false },
    { state: "ready" as const, activeDispatchId: null, attemptCount: 0 }, { dispatchState: "starting" },
    { dependsOn: [] }, { dependsOn: ["other", source.id] }, { dependsOn: [source.id, source.id] },
    { dependsOn: ["other"] }, { runId: "other" }, { parentTaskId: "child" }, { operationId: "unknown" },
    { requestedScope: ["worktree:read"] }, { requestedScope: ["worktree:read", "model.request"] },
  ]) expect(portableCandidate(source, { ...target, ...change })).toBe(false);
  expect(portableSelection(source, target, "diagnose", [], portable)).toBeNull();
  expect(portableSelection(source, target, "review", ["taskState"], portable)).toBeNull();
  expect(handoffSelection(source, target, "review", [])).toBeNull();
  expect(handoffSelection(source, target, "review", ["taskState"])).toBeTruthy();
  for (const bad of [999, 64001, 1000.5, "16000", NaN, undefined, null]) {
    expect(portableSelection(source, target, "review", [], { ...portable, budgetTokens: bad })).toBeNull();
  }
  for (const bad of [{ includeSummary: 1 }, { includeRecent: "yes" }, { private: true }]) {
    expect(portableSelection(source, target, "review", [], { ...portable, ...bad })).toBeNull();
  }
});

it.each([1000, 1001, 2048, 2800, 3000, 3200, 16000, 64000])(
  "accounts for the exact JSON envelope, escaped ID and UTF-8 at a %i token cap", (budget) => {
    const { preview, source, read, choice, reply } = sample(budget, true, true, true);
    expect(read()).toEqual(preview);
    expect(preview.totalBytes).toBeLessThanOrEqual(budget);
    const wire = JSON.stringify({
      handoffId: preview.handoffId, sourceTaskId: source.id, deliveryMode: "native", deliveryState: "pending",
      purpose: "review", untrustedData: true, items: preview.selectedItems,
      portable: { budgetTokens: budget, earlier: 7, omittedCount: preview.omittedRanges.length },
    });
    expect(preview.totalBytes).toBe(new TextEncoder().encode(wire).length);
    expect(read({ ...preview, totalBytes: wire.length })).toBeNull();
    expect(preview.selectedItems.length + preview.omittedRanges.length).toBe(35);
    expect(readHandoffPreview(reply, "check", choice, "Codex", Date.now(), source)).toBeNull();
    expect(readPortablePreview(reply, "other", choice, source, sample().target, Date.now())).toBeNull();
  });

it("requires picked summary, option flags, ordered short codes, and no sourceRead, raw values or extra fields", () => {
  const { preview, read, source, target, reply, choice } = sample();
  const first = preview.selectedItems[0];
  const rejected = [
    { sourceRead: null }, { earlier: -1 }, { earlier: 2 ** 32 }, { earlier: undefined }, { earlier: 7.5 },
    { targetAgent: "other" }, { targetThread: "other" }, { sourceRevision: "1" }, { sourceTaskId: target.id },
    { budgetBytes: 256 }, { totalBytes: preview.totalBytes + 1 }, { private: "text" },
    { selection: { ...choice, fields: ["taskState"] } },
    { selection: { ...choice, portable: { ...choice.portable, includeSummary: false } } },
    { selection: { ...choice, portable: { ...choice.portable, includeRecent: false } } },
    { selection: { ...choice, targetDispatch: "new" } }, { selection: { ...choice, sourceRevision: "2" } },
    { deliveryState: "pending" }, { previewHash: "0" }, { handoffId: "ho-x" }, { expiresAtMs: Date.now() },
    ...[{ content: "message" }, { label: "public" }, { priority: "4" }, { kind: "other" }, { extra: true }].map((m) =>
      ({ selectedItems: [{ ...first, ...m }, ...preview.selectedItems.slice(1)] })),
  ];
  for (const change of rejected) expect(read({ ...preview, ...change })).toBeNull();
  expect(readPortablePreview(reply, "check", choice, source, { ...target, activeDispatchId: "newer" }, Date.now())).toBeNull();
  expect(readPortablePreview(reply, "check", choice, source, target, preview.expiresAtMs)).toBeNull();
  expect(readPortablePreview(null as never, "check", choice, source, target, Date.now())).toBeNull();
  const attacks: ((p: PortablePreview) => void)[] = [
    (p) => { p.selectedItems.reverse(); }, (p) => { p.selectedItems.splice(2, 1); },
    (p) => { p.selectedItems[1].content = "planReadApproved"; },
    (p) => { p.selectedItems[2].content = "analysis"; },
    (p) => { p.selectedItems[3].itemId = "recent2"; },
    (p) => { p.selectedItems[3].content = "reviewSent:07"; },
    (p) => { p.selectedItems[3].content = "reviewSent:0"; },
    (p) => { p.selectedItems[3].content = "reviewSent:1000000"; },
    (p) => { p.selectedItems[3].content = "reviewSent:1.5"; },
    (p) => { p.omittedRanges[0].originalBytes = 11; }, (p) => { p.omittedRanges[0].originalBytes = 18; },
    (p) => { p.omittedRanges.reverse(); }, (p) => { p.omittedRanges.shift(); },
    (p) => { p.omittedRanges.push(p.omittedRanges[0]); },
    (p) => { p.omittedRanges[0].itemId = "recent1"; },
    (p) => { Object.assign(p.omittedRanges[0], { reason: "other" }); },
    (p) => { Object.assign(p.omittedRanges[0], { text: "secret" }); },
    (p) => {
      const last = p.selectedItems.pop()!;
      p.omittedRanges.unshift({ itemId: last.itemId, reason: "budget_exceeded", originalBytes: last.content.length });
    },
  ];
  for (const mutate of attacks) {
    const changed = structuredClone(preview);
    mutate(changed);
    changed.totalBytes = portableBytes(changed);
    expect(read(changed)).toBeNull();
  }
});

it("permits empty optional selections and a legitimate empty recent history", () => {
  for (const include of [false, true]) {
    const { preview, read } = sample(16000, false, include);
    preview.selectedItems = preview.selectedItems.slice(0, 2);
    preview.earlier = 0;
    preview.totalBytes = portableBytes(preview);
    expect(read()).toEqual(preview);
    expect(read({ ...preview, earlier: 1 })).toBeNull();
  }
});

it("keeps portable item order and omissions disjoint from compact facts and diagnostic masks", () => {
  const { preview, source, target } = sample();
  const fields = preview.selectedItems.map((i) => i.itemId);
  const omittedCount = preview.omittedRanges.length;
  const row = {
    fields, omittedCount, recipient: target.id, sourceTaskId: source.id, handoffId: preview.handoffId,
    deliveryState: "awaiting_confirmation",
  };
  expect(observedReview(row, preview)).toBe(true);
  expect(observedReview({ ...row, omittedCount: undefined }, preview)).toBe(false);
  const mask = reviewIdentity(preview);
  expect(mask).toBe(itemIdentity(fields, omittedCount));
  expect(mask).not.toBe(itemIdentity(fields, omittedCount - 1));
  expect(itemIdentity(fields)).toBe(0);
  expect(itemIdentity(fields, 33)).toBe(0);
  expect(itemIdentity([...fields, "readIssue"], 0)).toBe(0);
  expect(itemIdentity(["taskState"], 1)).toBe(0);
  const sent = { ...row, deliveryId: "del-" + "e".repeat(32), deliveryState: "injected" };
  const expected = { handoffId: row.handoffId, recipient: row.recipient, mask };
  expect(matchingDelivery(source, sent, expected, [source, target])).toBe(true);
  expect(matchingDelivery(source, sent, expected, [source, { ...target, dependsOn: [] }])).toBe(false);
  expect(matchingDelivery(source, { ...sent, omittedCount: omittedCount - 1 }, expected, [source, target])).toBe(false);
});
