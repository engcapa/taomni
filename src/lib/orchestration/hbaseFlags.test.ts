import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { hbaseFlagsExample as example } from "../../stubs/commands/orchestrationHbaseFlags";
import { hbaseFixture as legacy } from "../../stubs/commands/orchestrationDatabase";
import { oracleExample } from "../../stubs/commands/orchestrationOracle";
import { oracleColumns } from "./oracleColumns";
import { hbaseFlags as service, type HbaseFlagsScope } from "./hbaseFlags";
import { checkAssignment, flagAssignment, flagDigest } from "./hbaseFlagsTarget";
import {
  databaseCapabilities, hbaseAction, hbaseFlagsAction, oracleAction, reviewDatabase,
  readDatabaseCatalog, validHbaseFlags, type HbaseFlagsTarget, type DatabaseTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "main-subscriber";
const route = { mode: "settings" } as const;
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const scope = (): HbaseFlagsScope => ({ binding: { ...binding }, owner, route, target: structuredClone(example) });
const checks = { exactAuthority: true, exactProjection: true };
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const preview = (enroll = false) => ({
  ...binding, review, flagsOwner: owner, status: enroll ? "readerTokenRequired" : "review",
  expiresAtMs: Date.now() + 50000, target: scope().target, route,
});
const ticket = (enroll = false) => {
  invoke.mockResolvedValueOnce(preview(enroll));
  return service.prepare(scope());
};
const opening = () => ({ ...binding, status: "started", review, operationId, expiresAtMs: Date.now() + 80000, flagsTarget: example.targetRef });
const token = "a".repeat(64);
const pin = (extra: Partial<HbaseFlagsTarget["hbaseFlags"]>) => ({ ...example, hbaseFlags: { ...example.hbaseFlags, ...extra } });
const submitted = (type: string) => invoke.mock.calls.filter(([, data]) => data.request.command.type === type)
  .map(([, data]) => data.request.command);

beforeEach(async () => {
  invoke.mockReset();
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
});
afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it("requires main-window capabilities and an exclusive plan separate from the v1 reader", () => {
  const all = ["run.plan", "hbase.flag", hbaseFlagsAction, oracleAction];
  const capabilities = databaseCapabilities(all, "main", { hbaseFlags: true });
  expect(capabilities).toEqual(["run.plan", hbaseFlagsAction]);
  const plan: RunPlan = { projectId: "repo", baseRef: "main", leadAgent: "Codex", objective: "Check statuses", requestHbaseFlags: true };
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", hbaseFlagsAction]);
  const both = databaseCapabilities(all, "main", { hbaseFlag: true, hbaseFlags: true });
  expect(planScope({ ...plan, requestHbaseFlags: undefined, requestHbaseFlag: true }, { ...ctx, capabilities: both }))
    .toEqual(["worktree:read", hbaseAction]);
  for (const extra of [{ requestHbaseFlags: false }, { requestHbaseFlag: true }, { requestOracle: true },
    { requestPostgres: true }, { requestMysql: true }, { requestModel: true }, { allowWrite: true },
    { leadAgent: "Taomni Built-in" }, { continuationOf: { runId: "r", createdAtMs: 5, generation: "qa" } }]) {
    expect(planScope({ ...plan, ...extra }, { ...ctx, capabilities: both })).toBeNull();
  }
  expect(databaseCapabilities(all, "detached", { hbaseFlags: true })).toEqual(["run.plan"]);
  expect(planScope(plan, { ...ctx, capabilities: databaseCapabilities(all, "main", { hbaseFlag: true }) })).toBeNull();
});

it("requires the original endpoint and fixed public family and qualifier", () => {
  expect(validHbaseFlags(example)).toBe(true);
  for (const extra of [
    { host: "localhost" }, { host: "127.0.0.1" }, { host: "::1" }, { host: "a.invalid." },
    { host: "a.invalid/extra" }, { port: 8443 }, { principal: "root" }, { principal: "hb_0" },
    { classification: "internal" }, { environment: "production" }, { hbase: legacy.hbase },
    { serverMajor: 2 }, { targetRef: "0".repeat(64) }, { scopeSha256: "0".repeat(64) },
  ]) expect(validHbaseFlags({ ...example, ...extra } as DatabaseTarget)).toBe(false);
  for (const extra of [
    { namespace: "system" }, { family: "other" }, { qualifier: "other" }, { table: "accounts" },
    { serviceId: "0".repeat(32) }, { clusterId: example.hbaseFlags.clusterId.toUpperCase() },
    { certificateSha256: example.hbaseFlags.rootSha256 }, { rootSha256: example.hbaseFlags.principalSha256 },
    { tokenSha256: "a".repeat(65) }, { principalSha256: "0".repeat(64) }, { address: "secret" },
  ]) expect(validHbaseFlags({ ...example, hbaseFlags: { ...example.hbaseFlags, ...extra } } as DatabaseTarget)).toBe(false);
});

it("limits complete registration to 2–8 distinct public names and distinct rows", () => {
  for (let n = 0; n <= 9; n++) {
    const cells = Array.from({ length: n }, (_, i) => ({ row: "flag_n" + i, name: "status_n" + i }));
    expect(validHbaseFlags(pin({ cells }))).toBe(n >= 2 && n <= 8);
  }
  expect(validHbaseFlags(pin({ cells: Array(2) }))).toBe(false);
  const [a, b] = example.hbaseFlags.cells;
  for (const change of [{ name: a.name }, { row: a.row }, { name: b.row }, { row: b.name }, { name: "status_" },
    { row: "flag_0" }, { row: "flag_x:b" }, { name: "status_ABC" }, { name: "status_" + "a".repeat(26) },
    { key: "extra" }]) {
    expect(validHbaseFlags(pin({ cells: [a, { ...b, ...change }] }))).toBe(false);
  }
});

it("matches the exact desktop and deployment digest without sorting or dropping cells", async () => {
  expect(await flagDigest(flagAssignment(example).join("\0"))).toBe(example.scopeSha256);
  await checkAssignment(example);
  const reordered = pin({ cells: [...example.hbaseFlags.cells].reverse() });
  await expect(checkAssignment(reordered)).rejects.toThrow();
  await expect(checkAssignment(pin({ tokenSha256: "1".repeat(64) }))).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog(example));
  expect(await service.list(binding)).toEqual({ targets: [example], route });
  for (const other of [legacy, oracleExample, reordered, { ...example, principal: "hb_other" }]) {
    invoke.mockResolvedValueOnce(catalog(other));
    await expect(service.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(example));
  await expect(readDatabaseCatalog(binding, hbaseAction)).rejects.toThrow();
  await expect(reviewDatabase(binding, example, route)).rejects.toThrow();
  expect(submitted("review")).toHaveLength(0);
});

it("rejects profile reuse even with a different digest and accepts independent clusters", async () => {
  const other = pin({
    serviceId: "2".repeat(32), clusterId: operationId, certificateSha256: "4".repeat(64),
    principalSha256: "5".repeat(64), tokenSha256: "6".repeat(64),
  });
  Object.assign(other, { id: "peer", targetRef: "7".repeat(64), host: "other.invalid", principal: "hb_other" });
  const test = async (peer: HbaseFlagsTarget) => {
    peer.scopeSha256 = await flagDigest(flagAssignment(peer).join("\0"));
    invoke.mockResolvedValueOnce(catalog(example, peer));
    return service.list(binding);
  };
  expect((await test(other)).targets).toHaveLength(2);
  for (const k of ["host", "principal", "targetRef", "id"] as const) {
    await expect(test({ ...other, [k]: example[k] })).rejects.toThrow();
  }
  for (const k of ["serviceId", "clusterId", "certificateSha256", "tokenSha256", "principalSha256"] as const) {
    await expect(test({ ...other, hbaseFlags: { ...other.hbaseFlags, [k]: example.hbaseFlags[k] } })).rejects.toThrow();
  }
});

it("drops a reordered reply, a substituted subscriber, unknown fields and a changed request in flight", async () => {
  for (const fields of [{ flagsOwner: "other" }, { dispatchId: "foreign" }, { oracleOwner: owner },
    { expiresAtMs: 1 }, { review: operationId.toUpperCase() }, { target: legacy }, { status: "ready" },
    { target: pin({ cells: [...example.hbaseFlags.cells].reverse() }) }, { target: pin({ certificateSha256: "2".repeat(64) }) },
    { route: { mode: "direct" } }]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...fields });
    await expect(service.prepare(scope())).rejects.toThrow();
  }
  const request = scope();
  invoke.mockImplementationOnce(() => {
    request.target.hbaseFlags.cells.reverse();
    return preview();
  });
  await expect(service.prepare(request)).rejects.toThrow();
  expect(submitted("start")).toHaveLength(0);
});

it("rejects forged assignments even when the reply repeats the same stale fingerprint", async () => {
  const changed = scope();
  changed.target.hbaseFlags.cells[1].row = "flag_changed";
  invoke.mockResolvedValueOnce({ ...preview(), target: structuredClone(changed.target) });
  await expect(service.prepare(changed)).rejects.toThrow();
  expect(submitted("start")).toHaveLength(0);
});

it("allows rejection once and never reuses a cloned ticket, a spent grant or a foreign protocol", async () => {
  const hold = await ticket();
  await expect(service.start(scope(), { ...hold }, checks)).rejects.toThrow();
  await expect(oracleColumns.start({ ...scope(), target: oracleExample }, hold, checks)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...binding, review, status: "dismissed" });
  await service.discard(hold);
  await service.discard(hold);
  expect(submitted("dismiss")).toEqual([{ type: "dismiss", review }]);
  await expect(service.start(scope(), hold, checks)).rejects.toThrow();
  expect(submitted("start")).toHaveLength(0);
});

it("requires the same route, task, dispatch, principal, ordered names, row assignments and both decisions", async () => {
  for (const extra of [
    { owner: "other" }, { route: { mode: "direct" as const } },
    { binding: { ...binding, taskId: "other" } }, { binding: { ...binding, generation: "new" } },
    { binding: { ...binding, dispatchId: "replacement" } }, { target: { ...example, principal: "hb_other" } },
    { target: pin({ cells: [...example.hbaseFlags.cells].reverse() }) }, { target: pin({ clusterId: operationId }) },
    { target: pin({ tokenSha256: "e".repeat(64) }) }, { target: { ...example, scopeSha256: "1".repeat(64) } },
  ]) {
    const hold = await ticket();
    await expect(service.start({ ...scope(), ...extra }, hold, checks)).rejects.toThrow();
    await expect(service.start(scope(), hold, checks)).rejects.toThrow();
  }
  for (const reviewChecks of [{ ...checks, exactAuthority: false }, { ...checks, exactProjection: false }, { ...checks, value: true }]) {
    await expect(service.start(scope(), await ticket(), reviewChecks)).rejects.toThrow();
  }
  expect(submitted("start")).toHaveLength(0);
});

it("binds using only the reviewed operator grant, then requires an entirely new review", async () => {
  const hold = await ticket(true);
  expect(hold.needsFlagsReader).toBe(true);
  expect(hold.needsOracleReader).toBeUndefined();
  invoke.mockResolvedValueOnce({ ...binding, status: "readerBound", review, targetRef: example.targetRef, flagsOwner: owner });
  await service.bindReader(scope(), hold, token);
  expect(submitted("bindHbaseFlagsReader")).toEqual([{
    type: "bindHbaseFlagsReader", decision: { review, targetRef: example.targetRef, flagsOwner: owner,
      token, tokenSha256: example.hbaseFlags.tokenSha256, serviceId: example.hbaseFlags.serviceId,
      scopeSha256: example.scopeSha256, confirmed: true, serviceOnly: true },
  }]);
  await expect(service.bindReader(scope(), hold, token)).rejects.toThrow();
  await expect(service.start(scope(), hold, checks)).rejects.toThrow();
  await expect(service.start(scope(), await ticket(true), checks)).rejects.toThrow();
  await expect(service.bindReader(scope(), await ticket(), token)).rejects.toThrow();
  expect(submitted("start")).toHaveLength(0);
});

it("blocks malformed service grants and cannot reuse a lost service receipt", async () => {
  for (const v of ["A".repeat(64), "0".repeat(64), token + "\n", token + "a", "x"]) {
    await expect(service.bindReader(scope(), await ticket(true), v)).rejects.toThrow();
  }
  expect(submitted("bindHbaseFlagsReader")).toHaveLength(0);
  const hold = await ticket(true);
  invoke.mockResolvedValueOnce({ ...binding, status: "readerBound", review, targetRef: example.targetRef, oracleOwner: owner });
  await expect(service.bindReader(scope(), hold, token)).rejects.toThrow();
  await expect(service.bindReader(scope(), hold, token)).rejects.toThrow();
  expect(submitted("bindHbaseFlagsReader")).toHaveLength(1);
});

it("sends the exact ordered grant and never retries a mismatched or lost start receipt", async () => {
  const first = await ticket();
  invoke.mockResolvedValueOnce(opening());
  expect(await service.start(scope(), first, checks)).toBe(operationId);
  expect(submitted("start")).toEqual([{
    type: "start", review, confirmed: true,
    acknowledgeFlags: { confirmed: true, publicFlagsOnly: true, useVaultServiceToken: true, serviceSideLogin: true,
      independentReads: true, flagsOwner: owner, targetRef: example.targetRef,
      scopeSha256: example.scopeSha256, hbaseFlags: example.hbaseFlags },
  }]);
  await expect(service.start(scope(), first, checks)).rejects.toThrow();
  for (const extra of [{ flagsTarget: "b".repeat(64) }, { dispatchId: "other" }, { operationId: review }, { expiresAtMs: 0 },
    { extra: "unexpected" }, { review: operationId }, { status: "ok" }]) {
    const hold = await ticket();
    invoke.mockResolvedValueOnce({ ...opening(), ...extra });
    await expect(service.start(scope(), hold, checks)).rejects.toThrow();
    await expect(service.start(scope(), hold, checks)).rejects.toThrow();
  }
});

it("drops receipt mutations while the ordered assignment is being hashed", async () => {
  for (const patch of [
    { review: operationId }, { status: "readerTokenRequired" },
    { expiresAtMs: Date.now() + 51000 }, { flagsOwner: "different" },
  ]) {
    const response = preview();
    const grant = scope();
    const digest = crypto.subtle.digest.bind(crypto.subtle);
    const spy = vi.spyOn(crypto.subtle, "digest").mockImplementationOnce((algorithm, data) => {
      Object.assign(response, patch);
      return digest(algorithm, data);
    });
    try {
      invoke.mockResolvedValueOnce(response);
      await expect(service.prepare(grant)).rejects.toThrow();
      expect(spy).toHaveBeenCalledTimes(1);
    } finally {
      spy.mockRestore();
    }
  }
  expect(submitted("start")).toHaveLength(0);
  expect(submitted("bindHbaseFlagsReader")).toHaveLength(0);
});
