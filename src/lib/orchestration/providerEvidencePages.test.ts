import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createAccountOrigins, readAccountEvidence, type AccountPage, type AccountTurn } from "./providerAccountEvidence";
import type { Catalog, Identity } from "./providerAccounts";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const login: Identity = {
  accountAlias: "a".repeat(16), instanceAlias: "b".repeat(16), credentialGeneration: "1",
  slotRef: "c".repeat(64), active: true,
};
const catalog: Catalog = {
  generation: "g", provider: "codex", review: "d".repeat(64), unavailable: 0,
  items: [login], requiresSelection: false,
};
const ref = (n: number) => n.toString(16).padStart(64, "0");
function turn(index: number): AccountTurn {
  return {
    turnRef: ref(index), instanceAlias: login.instanceAlias, credentialGeneration: login.credentialGeneration,
    sameCredential: true, bound: true, records: 0, unassignedOnDispatch: false,
    scopes: 1, heldScopes: 1, status: "reserved", maxHoldNano: "120000000", settledNano: null, invoice: null,
  };
}

function page(offset: number, total = 25): AccountPage {
  return {
    generation: catalog.generation, provider: catalog.provider, review: catalog.review, slotRef: login.slotRef,
    accountAlias: login.accountAlias, total, offset,
    items: Array.from({ length: Math.min(8, total - offset) }, (_, i) => turn(offset + i + 1)),
    next: offset + 8 < total ? { offset: offset + 8, checkpoint: ref(100 + offset) } : null,
  };
}
function read(data: AccountPage, previous?: AccountPage, slot = login) {
  invoke.mockResolvedValueOnce(data);
  return readAccountEvidence(catalog, slot, previous);
}
beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});
afterEach(() => {
  vi.unstubAllGlobals();
  invoke.mockReset();
});

it.each(["turn", "checkpoint", "first turn on last page"])("rejects reuse of a nonadjacent %s", async (reason) => {
  const one = await read(page(0));
  const two = await read(page(8), one);
  const three = page(16);
  if (reason === "first turn on last page") {
    const last = page(24);
    last.items[0].turnRef = one.items[0].turnRef;
    await expect(read(last, await read(three, two))).rejects.toThrow();
  } else {
    if (reason === "turn") three.items[7].turnRef = one.items[4].turnRef;
    if (reason === "checkpoint") three.next!.checkpoint = one.next!.checkpoint;
    await expect(read(three, two)).rejects.toThrow();
  }
});

it.each(["cursor", "total", "slot", "instance", "credential", "copy", "reuse"])(
  "does not send a substituted or consumed %s", async (reason) => {
    const first = await read(page(0));
    const identity = { ...login };
    const snapshot = structuredClone(catalog);
    if (reason === "cursor") first.next!.checkpoint = ref(202);
    if (reason === "total") first.total++;
    if (reason === "slot") identity.slotRef = ref(98);
    if (reason === "instance") identity.instanceAlias = "f".repeat(16);
    if (reason === "credential") identity.credentialGeneration = "2";
    if (reason === "reuse") await read(page(8), first);
    snapshot.items = [identity];
    invoke.mockClear().mockResolvedValueOnce(page(8));
    await expect(readAccountEvidence(snapshot, identity, reason === "copy" ? structuredClone(first) : first)).rejects.toThrow();
    expect(invoke).not.toHaveBeenCalled();
  },
);

it("claims a cursor before waiting for IPC and recovers only from a fresh first page on failure", async () => {
  const first = await read(page(0));
  let complete!: () => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { complete = () => resolve({ ...page(8), total: 50 }); }));
  const pending = readAccountEvidence(catalog, login, first);
  await expect(readAccountEvidence(catalog, login, first)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
  complete();
  await expect(pending).rejects.toThrow();
  await expect(readAccountEvidence(catalog, login, first)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(await read(page(0))).toEqual(page(0));
});

it("supports independent reviews and transmits only each original cursor", async () => {
  const a = await read(page(0));
  const b = await read(page(0));
  const second = await read(page(8), a);
  const third = await read(page(16), second);
  const last = await read(page(24), third);
  expect(await read(page(8), b)).toEqual(page(8));
  expect(last).toEqual(page(24));
  expect(Object.keys(last)).toHaveLength(9);
  expect(invoke.mock.calls.map(([, args]) => args.request.evidence.cursor))
    .toEqual([null, null, a.next, second.next, third.next, b.next]);
  expect(JSON.stringify(invoke.mock.calls)).not.toContain("turnRef");
  expect(JSON.stringify(invoke.mock.calls)).not.toContain("maxHoldNano");
});

it("refuses an ambiguous catalog or switched account while waiting for the response", async () => {
  const changed = structuredClone(catalog);
  changed.items.push({ ...login });
  await expect(readAccountEvidence(changed, login)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  const fresh = structuredClone(catalog);
  const selected = fresh.items[0];
  invoke.mockImplementationOnce(async () => {
    selected.credentialGeneration = "2";
    const reply = page(0);
    reply.items.forEach((row) => { row.sameCredential = false; });
    return reply;
  });
  await expect(readAccountEvidence(fresh, selected)).rejects.toThrow();
});

it.each(["review", "generation", "slotRef", "accountAlias"] as const)("rejects a rewritten %s on the previous page", async (field) => {
  const first = await read(page(0));
  first[field] = "unexpected";
  await expect(readAccountEvidence(catalog, login, first)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});

async function accept(origins: ReturnType<typeof createAccountOrigins>, data: AccountPage) {
  const commit = await origins.prepare(data);
  return !!commit?.();
}

it("bounds retained origins by the account's reported turns without evicting older references", async () => {
  const origins = createAccountOrigins(catalog);
  expect(await accept(origins, page(0, 8))).toBe(true);
  const other = page(0, 8);
  other.items[0] = turn(9);
  expect(await accept(origins, other)).toBe(false);
  const swapped = page(0, 8);
  swapped.items[0].credentialGeneration = "2";
  swapped.items[0].sameCredential = false;
  expect(await accept(origins, swapped)).toBe(false);
  const larger = page(0, 9);
  larger.items[0] = turn(9);
  expect(await accept(origins, larger)).toBe(true);
  expect(await accept(origins, page(0, 9))).toBe(true);
  origins.clear();
  expect(await accept(origins, swapped)).toBe(true);
});

it("does not retain any new origin or invoice from an otherwise valid page rejected on its last row", async () => {
  const origins = createAccountOrigins(catalog);
  expect(await accept(origins, page(0, 9))).toBe(true);
  const altered = page(0, 9);
  altered.items[0] = { ...turn(9), credentialGeneration: "3", sameCredential: false };
  altered.items[1].invoice = { revision: "1", meteredAtMs: 1, currency: "USD", totalNano: "1", budgetNano: "1" };
  altered.items[7].instanceAlias = "a".repeat(16);
  altered.items[7].sameCredential = false;
  expect(await accept(origins, altered)).toBe(false);
  expect(await accept(origins, page(8, 9))).toBe(true);
  const normal = page(0, 9);
  normal.items[1].gatewayUsage = {
    requests: 1, measured: 1, cacheRead: 0, cacheWrite: null, reasoning: 0, inputTokens: 2, outputTokens: 1,
    responsesCache: { tokens: 0, ttl30mTokens: null, ttl12hTokens: null },
    responsesService: { default: 1, flex: 0, scale: 0, priority: 0, fast: 0, ultrafast: 0, auto: 0 },
    responsesEstimate: { referenceNanoUsd: "1" },
  };
  expect(await accept(origins, normal)).toBe(true);
});

it("keeps the full opaque turn, the signed inventory and each panel independent", async () => {
  const first = createAccountOrigins(catalog);
  const one = page(0, 2);
  expect(one.items[0].turnRef.slice(0, 16)).toBe(one.items[1].turnRef.slice(0, 16));
  one.items[0].credentialGeneration = "9";
  one.items[0].sameCredential = false;
  expect(await accept(first, one)).toBe(true);
  expect(await accept(first, { ...one, review: ref(8) })).toBe(false);
  expect(await accept(first, { ...one, provider: "claude-code" })).toBe(false);
  expect(await accept(first, { ...one, generation: "g2" })).toBe(false);
  expect(await accept(createAccountOrigins(catalog), page(0, 2))).toBe(true);
  expect(await accept(first, page(0, 2))).toBe(false);
});

type Invoice = NonNullable<AccountTurn["invoice"]>;
const original: Invoice = {
  revision: "9007199254740993", meteredAtMs: 2, currency: "EUR",
  totalNano: "100000000", budgetNano: "125000000",
};

function signed(invoice: Invoice | null = original) {
  const projection = page(0, 8);
  const row = projection.items[0];
  row.invoice = invoice && { ...invoice };
  row.status = "settled";
  row.settledNano = invoice?.budgetNano ?? original.budgetNano;
  row.heldScopes = 0;
  row.maxHoldNano = null;
  row.records = 1;
  return projection;
}

it.each([
  ["missing statement", null],
  ["older adjacent revision", { ...original, revision: "9007199254740992" }],
  ["same revision with new total", { ...original, totalNano: "100000001" }],
  ["same revision with new debit", { ...original, budgetNano: "125000001" }],
  ["same source amount converted differently", { ...original, revision: "9007199254740994", budgetNano: "125000001" }],
  ["correction in another currency", { ...original, revision: "9007199254740994", currency: "GBP" }],
  ["correction at another time", { ...original, revision: "9007199254740994", meteredAtMs: 1 }],
] as const)("rejects a structurally valid %s on a fresh read of a signed turn", async (_, replacement) => {
  const origins = createAccountOrigins(catalog);
  expect(await accept(origins, await read(signed()))).toBe(true);
  expect(await accept(origins, await read(signed(replacement)))).toBe(false);
  expect(await accept(origins, await read(signed()))).toBe(true);
});

it("accepts late statements and corrections to zero, retaining only the latest revision of each turn", async () => {
  const origins = createAccountOrigins(catalog);
  const held = page(0, 8);
  held.items[0].invoice = original;
  expect(await accept(origins, await read(page(0, 8)))).toBe(true);
  expect(await accept(origins, await read(held))).toBe(true);
  expect(await accept(origins, await read(signed()))).toBe(true);
  const correction = { ...original, revision: "9223372036854775807", budgetNano: "0", totalNano: "0" };
  expect(await accept(origins, await read(signed(correction)))).toBe(true);
  expect(await accept(origins, await read(signed(correction)))).toBe(true);
  expect(await accept(origins, await read(signed()))).toBe(false);
  origins.clear();
  expect(await accept(origins, await read(signed(null)))).toBe(true);
});

it("does not advance an earlier turn if the final signed revision on the page regresses", async () => {
  const origins = createAccountOrigins(catalog);
  const first = signed();
  first.items[7].invoice = { ...original };
  expect(await accept(origins, await read(first))).toBe(true);
  const fault = signed({ ...original, revision: "9007199254740994" });
  fault.items[7].invoice = { ...original, revision: "9007199254740992" };
  expect(await accept(origins, await read(fault))).toBe(false);
  expect(await accept(origins, await read(first))).toBe(true);
});

it.each(["totalNano", "budgetNano"] as const)("requires both amounts to be zero for a zero %s", async (field) => {
  await expect(read(signed({ ...original, [field]: "0" }))).rejects.toThrow();
  await expect(read(signed({ ...original, budgetNano: "0", totalNano: "0" }))).resolves.toBeDefined();
});

it("retires staged checks on a new read, on dismissal of the inventory and on first publication", async () => {
  const origins = createAccountOrigins(catalog);
  const superseded = await origins.prepare(signed());
  const cleared = await origins.prepare(signed());
  expect(superseded?.()).toBe(false);
  origins.clear();
  expect(cleared?.()).toBe(false);
  const fresh = await origins.prepare(signed(null));
  expect(fresh?.()).toBe(true);
  expect(fresh?.()).toBe(false);
});
