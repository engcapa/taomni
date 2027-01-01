import { afterEach, expect, it, vi } from "vitest";
import { readAccountEvidence, type AccountPage, type AccountTurn } from "./providerAccountEvidence";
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
afterEach(() => { invoke.mockReset(); });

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
