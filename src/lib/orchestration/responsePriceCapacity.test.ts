import { afterEach, expect, it, vi } from "vitest";
import { readAccountEvidence, type AccountTurn, type ResponseEstimate } from "./providerAccountEvidence";
import type { Catalog, Identity } from "./providerAccounts";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => { invoke.mockReset(); });

const target: Identity = {
  slotRef: "a".repeat(64), accountAlias: "b".repeat(16), instanceAlias: "c".repeat(16),
  credentialGeneration: "1", active: true,
};
const catalog: Catalog = {
  provider: "codex", generation: "g", review: "d".repeat(64), items: [target],
  unavailable: 0, requiresSelection: false,
};
const service = { default: 1, priority: 1, scale: 0, fast: 0, ultrafast: 0, flex: 0, auto: 0 };
const usd = 1_000_000_000n;

function quote(earlier: bigint, later: bigint): ResponseEstimate {
  return {
    referenceNanoUsd: String(earlier + later),
    referenceWindows: [
      { requests: 1, referenceNanoUsd: String(earlier) },
      { requests: 1, referenceNanoUsd: String(later), afterUnusedRefresh: true, issuerChanges: 2 },
    ],
  };
}

function read(logged: boolean, price: ResponseEstimate | null, inputTokens: number, outputTokens: number) {
  const row: AccountTurn = {
    instanceAlias: target.instanceAlias, credentialGeneration: "1", sameCredential: true,
    turnRef: "1".repeat(64), bound: true, records: logged ? 2 : 0, unassignedOnDispatch: false,
    scopes: 1, heldScopes: 1, status: "unknown", maxHoldNano: "120000000", settledNano: null, invoice: null,
    gatewayUsage: {
      requests: 2, measured: 2, inputTokens, outputTokens, cacheRead: 0, cacheWrite: null, reasoning: 0,
      responsesService: service, responsesCache: { tokens: 0, ttl30mTokens: 0, ttl12hTokens: 0 },
      ...(logged
        ? { responsesComparison: { agree: 2, different: 0, partial: 0, service, ...price } }
        : price ? { responsesEstimate: price } : {}),
    },
  };
  invoke.mockResolvedValueOnce({
    generation: catalog.generation, provider: catalog.provider, review: catalog.review, slotRef: target.slotRef,
    accountAlias: target.accountAlias, total: 1, offset: 0, items: [row], next: null,
  });
  return readAccountEvidence(catalog, target);
}

for (const logged of [true, false]) {
  const mode = logged ? "matched" : "unlogged";

  it("rejects an unpriced " + mode + " response total outside the meter even by a single token", async () => {
    const output = 2 * 65536;
    const limit = 2 * 0xffff_ffff - output;
    await expect(read(logged, null, limit, output)).resolves.toMatchObject({ total: 1 });
    await expect(read(logged, null, limit + 1, output)).rejects.toThrow();
  });

  it("rejects a " + mode + " quote that reuses a fraction of a token between windows", async () => {
    // The totals match exactly. Two windows need two and three whole tokens.
    await expect(read(logged, quote(usd + 1n, 3n * usd - 1n), 2, 2)).rejects.toThrow();
  });

  it("respects the original " + mode + " request's combined u32 count even above MAX_SAFE_INTEGER", async () => {
    await expect(read(logged, quote(0xffffffffn * usd + 1n, 0n), 0xffffffff, 2)).rejects.toThrow();
  });

  it("cannot move " + mode + " output capacity to another request", async () => {
    await expect(read(logged, quote(65537n * usd + 1n, 0n), 1, 65540)).rejects.toThrow();
  });

  it("rejects impossible " + mode + " aggregate counts on a single price even at zero cost", async () => {
    await expect(read(logged, { referenceNanoUsd: "0" }, 2 * 0xffffffff, 2)).rejects.toThrow();
  });

  it("preserves feasible " + mode + " handovers, including zero and exact limits", async () => {
    for (const [price, input, output] of [
      [quote(usd + 1n, 3n * usd - 1n), 3, 2],
      [quote(0xffffffffn * usd, 0n), 0xfffffffe, 2],
      [quote(65537n * usd, 0n), 1, 65540],
      [{ referenceNanoUsd: "0" }, 2 * 0xfffffffe, 2],
    ] as const) await expect(read(logged, price, input, output)).resolves.toMatchObject({ total: 1 });
  });
}
