import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { languageRecipes, references, rename } from "./languageJob";
import {
  discardDiscovery, discoveryDigest, finishDiscovery, inspectEntry, readMember,
  type DiscoveryContext, type DiscoveryReview,
} from "./headerDiscovery";
import { headersDigest, proof, startHeaders, type HeadersReview } from "./languageHeaders";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const path = "src/example.cpp";
const query = { identifier: "total", position: { line: 1, character: 20 }, dryRun: false };
const recipe = languageRecipes.find((r) => r.action === references)!;
const binding = { generation: "gen", taskId: "T-142", dispatchId: "disp-142" };
const c: DiscoveryContext = {
  binding, recipe, relativePath: path, query, limit: 2, subscriptionId: "main", runId: "run", agentId: "Codex",
};
const base = {
  ...recipe, query, relativePath: path, head: "a".repeat(40), base: "b".repeat(40),
  bytes: 63, sha256: "d".repeat(64), timeoutMs: 30000,
};
const members = [
  { name: "bridge.hpp", parent: 0, ordinal: 1, bytes: 72, sha256: "e".repeat(64) },
  { name: "math.hpp", parent: 1, ordinal: 2, bytes: 46, sha256: "f".repeat(64) },
];
const audience = { ...binding, agentId: c.agentId, runId: c.runId, subscriptionId: c.subscriptionId };
const wire = (index: number) => invoke.mock.calls[index][1].request.command.discovery;
let deadline: number;

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  invoke.mockReset();
  deadline = Date.now() + 179000;
});
afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); });

async function proposal(count: number, modify?: (r: DiscoveryReview) => void) {
  const known = members[count];
  const row: DiscoveryReview = {
    ...audience, status: "dependencies", review: crypto.randomUUID(), expiresAtMs: Date.now() + 58000,
    target: { ...structuredClone(base), discovery: { limit: 2, deadline, reviewed: structuredClone(members.slice(0, count)),
      next: known ? { ordinal: known.ordinal, parent: known.parent, name: known.name } : null, indexDigest: "" } },
  };
  modify?.(row);
  row.target.discovery.indexDigest = await discoveryDigest(row.subscriptionId, row.target);
  return row;
}

async function complete(count = 2) {
  invoke.mockResolvedValueOnce(await proposal(0));
  let review = await inspectEntry(c, true);
  for (let i = 1; i <= count; i++) {
    invoke.mockResolvedValueOnce(await proposal(i));
    review = await readMember(c, review, true);
  }
  return review;
}

async function approval(modify?: (r: HeadersReview) => void) {
  const row: HeadersReview = {
    ...audience, review: crypto.randomUUID(), expiresAtMs: Date.now() + 55000, status: "review",
    target: { ...structuredClone(base), headerSet: { manifestDigest: "",
      members: members.map(({ name, ...item }) => ({ ...item, relativePath: "src/" + name, input: "/review/" + name })) } },
  };
  modify?.(row);
  row.target.headerSet.manifestDigest = await headersDigest(row.target);
  return row;
}

it("binds the ordered preview, query, subscriber and unopened name to the fixed Rust wire representation", async () => {
  deadline = 1950000000000;
  const row = await proposal(1);
  expect(row.target.discovery.indexDigest).toBe("af1d4c13b0b9117f5652c9d40bb88b85166d607a2401f25c1ebbb1a45c89a9c5");
  expect(await discoveryDigest("other", row.target)).not.toBe(row.target.discovery.indexDigest);
});

it("requires public entry permission and bounds the cap and request before any IPC", async () => {
  await expect(inspectEntry(c, false)).rejects.toThrow();
  for (const change of [
    { limit: 0 }, { limit: 9 }, { limit: 2.5 }, { limit: NaN }, { relativePath: "../example.cpp" },
    { relativePath: "src/example.h" }, { subscriptionId: "中".repeat(43) }, { agentId: "" },
    { binding: { ...binding, dispatchId: null } }, { recipe: { ...recipe, args: [...recipe.args, "--help"] } },
    { recipe: languageRecipes.find((r) => r.action === rename)! }, { query: { ...query, dryRun: true } },
  ]) await expect(inspectEntry({ ...c, ...change }, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("passes an exact new request per member and never implicitly starts the approved tree", async () => {
  const row = await complete();
  expect(wire(0)).toEqual({ subscriptionId: "main", command: {
    type: "begin", relativePath: path, query, publicSource: true, recipe: recipe.recipe, limit: 2,
  } });
  for (const file of members) {
    expect(wire(file.ordinal)).toEqual({ subscriptionId: "main", command: {
      type: "read", review: expect.any(String), indexDigest: expect.stringMatching(/^[0-9a-f]{64}$/),
      ordinal: file.ordinal, parent: file.parent, name: file.name, publicHeader: true,
    } });
  }
  await expect(finishDiscovery(c, row, false)).rejects.toThrow();
  invoke.mockResolvedValueOnce(await approval());
  const selection = await finishDiscovery(c, row, true);
  expect(wire(3).command).toEqual({
    type: "finish", review: row.review, indexDigest: row.target.discovery.indexDigest, confirmedIndex: true,
  });
  expect(invoke).toHaveBeenCalledTimes(4);
  if (selection.view !== "publicHeaders") throw new Error();
  const { target, review } = selection.approval;
  const operationId = crypto.randomUUID();
  invoke.mockResolvedValueOnce({ ...binding, operationId, review, status: "started", view: "publicHeaders",
    manifestDigest: target.headerSet.manifestDigest, subscriptionId: "main", expiresAtMs: Date.now() + 80000 });
  const proofs = target.headerSet.members.map(proof);
  expect(await startHeaders(binding, "main", selection.approval, proofs)).toBe(operationId);
  await expect(startHeaders(binding, "main", selection.approval, proofs)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(5);
});

it("rejects pre-opened, substituted or oversized entry receipts even with recomputed digests", async () => {
  const changes: Array<(r: DiscoveryReview) => void> = [
    (r) => { r.taskId = "other"; }, (r) => { r.subscriptionId = "other"; }, (r) => { r.agentId = "other"; },
    (r) => { r.runId = "other"; }, (r) => { r.target.bytes = 131073; }, (r) => { r.target.discovery.limit = 3; },
    (r) => { r.target.discovery.deadline += 10000; }, (r) => { r.expiresAtMs = Date.now() - 1; },
    (r) => { r.target.query.identifier = "other"; }, (r) => { r.target.discovery.next = null; },
    (r) => { Object.assign(r.target, { body: "not a preview" }); }, (r) => { r.target.timeoutMs = 60000; },
  ];
  for (const change of changes) {
    invoke.mockResolvedValueOnce(await proposal(0, change));
    await expect(inspectEntry(c, true)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(await proposal(1));
  await expect(inspectEntry(c, true)).rejects.toThrow();
});

it("refuses secret-looking, path-like, ambiguous and invalid next items", async () => {
  for (const name of ["sub/name.h", "..", "token.hpp", "API_key.h", "cookie.h", "x".repeat(65) + ".h",
    "abc" + "d".repeat(25) + ".hpp", "authorization.h", "name.hpp\n", "A\u202eB.h"]) {
    invoke.mockResolvedValueOnce(await proposal(0, (r) => { r.target.discovery.next!.name = name; }));
    await expect(inspectEntry(c, true)).rejects.toThrow();
  }
});

it("never finishes a partial index or reads another member without a new consent", async () => {
  const row = await complete(0);
  await expect(finishDiscovery(c, row, true)).rejects.toThrow();
  await expect(readMember(c, row, false)).rejects.toThrow();
  await expect(readMember(c, structuredClone(row), true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  invoke.mockResolvedValueOnce({ ...binding, status: "discarded", review: row.review, subscriptionId: "main" });
  await discardDiscovery(c, row);
  expect(wire(1).command).toEqual({ type: "discard", review: row.review, indexDigest: row.target.discovery.indexDigest });
  await expect(discardDiscovery(c, row)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("invalidates a mutated, expired or wrong-owner ticket locally", async () => {
  const changed = await complete(0);
  changed.target.discovery.next!.name = "other.h";
  await expect(readMember(c, changed, true)).rejects.toThrow();
  const wrong = await complete(0);
  await expect(readMember({ ...c, subscriptionId: "new" }, wrong, true)).rejects.toThrow();
  await expect(readMember(c, wrong, true)).rejects.toThrow();
  const stale = await complete(0);
  vi.spyOn(Date, "now").mockReturnValue(stale.expiresAtMs);
  await expect(readMember(c, stale, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("does not replay a lost acknowledgement or duplicate a concurrent request", async () => {
  const row = await complete(0);
  let release!: (r: DiscoveryReview) => void;
  invoke.mockReturnValueOnce(new Promise<DiscoveryReview>((resolve) => { release = resolve; }));
  const first = readMember(c, row, true);
  await expect(readMember(c, row, true)).rejects.toThrow();
  release(await proposal(1));
  const next = await first;
  invoke.mockRejectedValueOnce(new Error());
  await expect(readMember(c, next, true)).rejects.toThrow();
  await expect(readMember(c, next, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("rejects reordered prefixes, duplicate hashes, incorrect parents and case aliases", async () => {
  const changes: Array<(r: DiscoveryReview) => void> = [
    (r) => { r.target.discovery.reviewed[0].name = "other.hpp"; },
    (r) => { r.target.discovery.reviewed[0].sha256 = r.target.sha256; },
    (r) => { r.target.discovery.reviewed[0].ordinal = 2; },
    (r) => { r.target.discovery.next!.name = "BRIDGE.hpp"; },
    (r) => { r.target.discovery.next!.parent = 2; },
    (r) => { r.target.discovery.next!.ordinal = 3; },
    (r) => { r.target.head = "9".repeat(40); },
    (r) => { r.target.discovery.deadline -= 1; },
  ];
  for (const change of changes) {
    const row = await complete(0);
    invoke.mockResolvedValueOnce(await proposal(1, change));
    await expect(readMember(c, row, true)).rejects.toThrow();
  }
});

it("requires the same source bytes and every previously checked header across all readings", async () => {
  for (const field of ["source", "previous", "challenge", "digest"]) {
    const row = await complete(1);
    const next = await proposal(2, (r) => {
      if (field === "source") r.target.bytes++;
      if (field === "previous") r.target.discovery.reviewed[0].bytes++;
      if (field === "challenge") r.review = row.review;
    });
    if (field === "digest") next.target.discovery.indexDigest = "f".repeat(64);
    invoke.mockResolvedValueOnce(next);
    await expect(readMember(c, row, true)).rejects.toThrow();
  }
});

it("rejects a different final selection even with a coherent execution manifest", async () => {
  const changes: Array<(r: HeadersReview) => void> = [
    (r) => { r.target.headerSet.members[0].bytes++; },
    (r) => { r.target.headerSet.members[1].sha256 = "8".repeat(64); },
    (r) => { r.target.base = "9".repeat(40); },
    (r) => { r.subscriptionId = "other"; },
    (r) => { r.target.query.position.character--; },
  ];
  for (const change of changes) {
    const row = await complete();
    invoke.mockResolvedValueOnce(await approval(change));
    await expect(finishDiscovery(c, row, true)).rejects.toThrow();
  }
});

it("requires exact cancellation evidence and refuses to reuse an unknown discard", async () => {
  const row = await complete(1);
  invoke.mockResolvedValueOnce({ ...binding, status: "discarded", review: crypto.randomUUID(), subscriptionId: "main" });
  await expect(discardDiscovery(c, row)).rejects.toThrow();
  await expect(readMember(c, row, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(3);
});
