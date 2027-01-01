import { beforeEach, expect, it, vi } from "vitest";
import { scanPeriod, type PeriodProgress } from "./periodScan";
import { compareWindows } from "./periodWindows";
import { inspectRollover } from "./periodRollover";
import { inspectIndependent } from "./independentPeriods";
import { reviewLimit } from "./independentLimit";
import { comparisonStep, type Balance } from "./subscriptionBalance";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const owner = "main-generation";
const target = { runId: "run-billing-1", scopeKey: "run:run-billing-1", renewalReview: "1".repeat(64), resetAtMs: 1000 };
const terms = { expectedResetAtMs: 1000, resetAtMs: Date.UTC(2099, 0, 1), limitNano: "100" };
const participant = {
  issuerAlias: "2".repeat(16), accountAlias: "3".repeat(16), planId: "starter", provider: "codex",
  revision: "1", endMs: terms.resetAtMs,
} as const;
const balance: Balance = {
  provider: participant.provider, accountAlias: participant.accountAlias, planId: participant.planId, revision: "1",
  cycleRef: "4".repeat(64), currency: "USD", cycleStartMs: 1, cycleEndMs: 1000, observedAtMs: 900,
  issuedAtMs: 999, grantedNano: "3", usedNano: "1", remainingNano: "2",
};
const readers: [string, (page: PeriodProgress) => Promise<unknown>][] = [
  ["period", (page) => scanPeriod(owner, target, page)],
  ["window", (page) => compareWindows(owner, target, page)],
  ["rollover", (page) => inspectRollover(owner, target, terms, page)],
  ["independent selection", (page) => inspectIndependent(owner, target, page)],
  ["personal limit", (page) => reviewLimit(owner, { ...target, turns: 35, participant, change: { type: "withdraw" } }, page)],
  ["comparison", (page) => comparisonStep(owner, balance, page)],
];

beforeEach(() => { invoke.mockReset().mockRejectedValue(new Error("transport reached")); });

it.each(readers)("rejects a stale, malformed or complete %s cursor before IPC", async (_, read) => {
  const page = { ticket: crypto.randomUUID(), turns: 35, checked: 16, expiresAtMs: Date.now() + 260000 };
  for (const patch of [
    { ticket: "bad" }, { checked: -16 }, { checked: 0.5 }, { checked: 15 }, { checked: 17 }, { checked: 35 },
    { checked: 48 }, { checked: 16, turns: 16 }, { turns: 1025 }, { turns: 17.5 }, { turns: 0, checked: 0 },
    { expiresAtMs: Date.now() }, { expiresAtMs: Date.now() + 600000 }, { expiresAtMs: Number.NaN },
  ]) {
    await expect(read({ ...page, ...patch })).rejects.toThrow();
    expect(invoke).not.toHaveBeenCalled();
  }
});

it.each(readers)("forwards only the original ticket and exact %s position for an unfinished page", async (_, read) => {
  const ticket = crypto.randomUUID();
  for (const checked of [0, 16, 32]) {
    const progress = { ticket, checked, turns: 35, expiresAtMs: Date.now() + 200000 };
    await expect(read(progress)).rejects.toThrow("transport reached");
    const [, args] = invoke.mock.calls.at(-1)!;
    expect(args.request.generation).toBe(owner);
    expect(args.request.action.operation).toEqual({ type: "advance", ticket, checked });
  }
  expect(invoke).toHaveBeenCalledTimes(3);
});
