import { expect, it } from "vitest";
import { localExample } from "../../stubs/commands/orchestrationLocalPeriod";
import { matchesRollover, validLocalOffer, type LocalOffer } from "./periodRollover";

const runId = "run-billing-1";
const terms = { expectedResetAtMs: Date.UTC(2020, 0, 1), resetAtMs: Date.UTC(2098, 0, 1), limitNano: "4000000000" };

function example(shared: boolean) {
  return localExample({
    turns: 3, scopeKey: "acct:demo|src:codex|env:local|run:*|reset:1546300800000", target: { runId },
    accountScope: true, allRuns: true, allProjects: true, allRotations: true, includeIdleWindows: true,
    ...(shared ? { includeSharedCycles: true as const } : {}), ticket: "a6246f3b-11ae-4d6a-8512-6dd99154ae69",
  }, terms);
}

it.each([false, true])("requires the chosen layout, exact receipt and both paid endpoints with shared cycles %s", (shared) => {
  const offer = example(shared);
  const valid = (value: LocalOffer, idle = true) => validLocalOffer(value, terms, 3, false, "codex", runId, true, true, shared, idle);
  expect(valid(offer)).toBe(true);
  expect(valid(offer, false)).toBe(false);
  const { receipt } = offer;
  expect(matchesRollover({ ...receipt }, receipt)).toBe(true);
  for (const idleWindows of [undefined, 0, 1.5, 2, -1, "1", true]) {
    const altered = Object.assign({}, receipt, { idleWindows });
    expect(matchesRollover(altered, receipt)).toBe(false);
    expect(valid({ ...offer, receipt: altered })).toBe(false);
  }
  const [first, middle, last] = offer.logins!;
  const without = { ...receipt };
  delete without.idleWindows;
  expect(matchesRollover(without, receipt)).toBe(false);
  expect(matchesRollover(receipt, without)).toBe(false);
  for (const patch of [
    ...[undefined, -1, 1025, NaN, "0", null, 0.25, false].map((otherClaims) => ({ otherClaims })),
    { localIdle: false }, { localIdle: undefined }, { netNano: "0" }, { coveredNano: "0" }, { turns: 1 },
    { reports: 1 }, { dispatches: 1 }, { firstUseMs: middle.activatedAtMs }, { lastEvidenceMs: middle.activatedAtMs },
    { review: first.review }, { credentialGeneration: first.credentialGeneration }, { slot: "hidden" },
    { activatedAtMs: middle.expiresAtMs }, { approvedStartMs: middle.approvedStartMs! - 1 },
    { active: true }, { seriesApproval: undefined }, { seriesApproval: { ...middle.seriesApproval, position: 2 } },
  ]) {
    const corrupt = Object.assign({}, middle, patch);
    expect(valid({ ...offer, logins: [first, corrupt, last] })).toBe(false);
  }
  for (const otherClaims of [0, 1024]) {
    const current = Object.assign({}, middle, { otherClaims });
    expect(valid({ ...offer, logins: [first, current, last] })).toBe(true);
    expect(valid({ ...offer, logins: [Object.assign({}, first, { otherClaims }), middle, last] })).toBe(false);
  }
  for (const logins of [[middle, last], [first, middle], [first, last], [first, middle, middle, last],
    [first, middle, { ...last, seriesApproval: { ...last.seriesApproval!, approvedAtMs: last.scheduledAtMs! } }],
    [first, middle, { ...last, scheduledAtMs: middle.activatedAtMs! + 1 }],
  ]) expect(valid({ ...offer, logins })).toBe(false);
});
