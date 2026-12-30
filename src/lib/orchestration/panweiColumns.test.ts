import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { panweiExample as original } from "../../stubs/commands/orchestrationPanwei";
import { mariaExample } from "../../stubs/commands/orchestrationMaria";
import { mariaColumns } from "./mariaColumns";
import { pgStatsExample } from "../../stubs/commands/orchestrationPgStats";
import { selectionHistory } from "./catalogSelection";
import {
  databaseAction, databaseCapabilities, pgStatsAction, mariaAction, mysqlIndexesAction, panweiAction,
  validPanwei, reviewDatabase, readDatabaseCatalog, type PanweiTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { panweiColumns as api, type PanweiScope } from "./panweiColumns";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "subscriber";
const route = { mode: "settings" } as const;
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const scope = (): PanweiScope => ({ binding: { ...binding }, owner, route, target: structuredClone(original) });
const checks = { exactAuthority: true, exactProjection: true };
const preview = () => ({
  ...binding, status: "review", target: structuredClone(original), route, panweiOwner: owner, review,
  expiresAtMs: Date.now() + 50000,
});
const opened = () => ({
  ...binding, review, operationId, status: "started", panweiTarget: original.targetRef, expiresAtMs: Date.now() + 80000,
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return api.prepare(scope());
};
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const pin = (patch: Partial<PanweiTarget["panwei"]>) => ({ ...original, panwei: { ...original.panwei, ...patch } });

beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.useRealTimers(); });

it("requires a separate main PanWeiDB plan and never converts a PG or MariaDB grant", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres", mariaAction, panweiAction], "main", { panweiMetadata: true });
  expect(capabilities).toEqual(["run.plan", panweiAction]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = {
    projectId: "repo", baseRef: "main", leadAgent: "Codex", objective: "Inspect catalog", requestPanwei: true,
  };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", panweiAction]);
  const conflicts: Partial<RunPlan>[] = [
    { requestPanwei: false }, { requestPostgres: true }, { requestMysql: true }, { requestMariadb: true },
    { requestPostgresStats: true }, { requestPostgresForeignKey: true }, { indexAction: mysqlIndexesAction },
    { requestModel: true }, { allowWrite: true }, { redisProjection: "keys" }, { leadAgent: "Taomni Built-in" },
    { continuationOf: { runId: "r", createdAtMs: 10, generation: "qa" } },
  ];
  for (const extra of conflicts) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  for (const windowLabel of ["main", "detached"]) {
    const alternate = databaseCapabilities(capabilities, windowLabel, {
      postgresMetadata: true, mariadbMetadata: true, panweiMetadata: windowLabel === "detached",
    });
    expect(alternate).not.toContain(panweiAction);
    expect(planScope(plan, { ...ctx, capabilities: alternate, windowLabel })).toBeNull();
  }
});

it("requires a dedicated DNS endpoint and rejects alternate engines, system objects and production", () => {
  expect(validPanwei(original)).toBe(true);
  expect(validPanwei(mariaExample)).toBe(false);
  expect(validPanwei(pgStatsExample)).toBe(false);
  for (const patch of [
    { engine: "postgresql" }, { engine: "openGauss" }, { serverMajor: 16 }, { environment: "production" },
    { host: "127.0.0.1" }, { host: "localhost" }, { host: "DB.invalid" }, { host: "db.test:5432" },
    { host: "db.23" }, { host: "::1" }, { database: "gaussdb" }, { schema: "public" }, { schema: "dbe_perf" },
    { schema: "pg_catalog" }, { table: "gs_tables" }, { principal: "omm" }, { principal: "pw_" },
    { mysql: null }, { mariadb: mariaExample.mariadb }, { relationStats: pgStatsExample.relationStats },
    { password: "private" }, { targetRef: "0".repeat(64) }, { panwei: null },
  ]) expect(validPanwei({ ...original, ...patch } as PanweiTarget)).toBe(false);
});

it("requires exact product proof, three distinct digests and all five registered object numbers", () => {
  expect(validPanwei(pin({ release: "V3.0-S3.5.0", versionFunction: "version" }))).toBe(true);
  expect(validPanwei(pin({ relationOid: original.panwei.fileNode }))).toBe(true);
  for (const patch of [
    { release: "V3.0-S3.5.0_B021" }, { versionFunction: "custom.pw_version" }, { password: "never" }, { ddl: null },
  ]) expect(validPanwei({ ...original, panwei: { ...original.panwei, ...patch } } as PanweiTarget)).toBe(false);
  for (const key of ["versionSha256", "rootSha256", "certificateSha256"]) {
    for (const v of ["0".repeat(64), "A".repeat(64), "b".repeat(63), null]) expect(validPanwei(pin({ [key]: v }))).toBe(false);
  }
  expect(validPanwei(pin({ certificateSha256: original.panwei.rootSha256 }))).toBe(false);
  for (const key of ["roleOid", "databaseOid", "namespaceOid", "relationOid", "fileNode"]) {
    for (const v of [0, 2200, 16383, 4294967296, 17003.5, Number.NaN]) expect(validPanwei(pin({ [key]: v }))).toBe(false);
    for (const v of [16384, 4294967295]) expect(validPanwei(pin({ [key]: v }))).toBe(true);
  }
});

it("checks ordered, unique physical column numbers independently from ordered names", () => {
  for (const attributeNumbers of [[], [1], [1, 1], [0, 1], [1, 1601], [2, 2.5], Array<number>(2)]) {
    expect(validPanwei(pin({ attributeNumbers }))).toBe(false);
  }
  for (const columns of [[], ["a"], ["a", "a"], ["a", "*"], ["Upper", "a"], Array<string>(2)]) {
    expect(validPanwei({ ...original, columns })).toBe(false);
  }
  for (const count of [1, 32, 33]) {
    const columns = Array.from({ length: count }, (_, i) => "field_" + i);
    const attributeNumbers = columns.map((_, i) => 1600 - i);
    expect(validPanwei({ ...pin({ attributeNumbers }), columns })).toBe(count <= 32);
  }
});

it("denies credential aliases on either the endpoint or certificate, and rejects generic review", async () => {
  const other = { ...original, id: "another", targetRef: "e".repeat(64) };
  const alternate = { ...other, host: "alias.invalid" };
  const moved = { ...other, panwei: { ...original.panwei, certificateSha256: "f".repeat(64) } };
  for (const extra of [other, alternate, moved, pgStatsExample, mariaExample]) {
    invoke.mockResolvedValueOnce(catalog(original, extra));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(original, { ...alternate, principal: "pw_another" }));
  expect((await api.list(binding)).targets).toHaveLength(2);
  for (const action of [databaseAction, pgStatsAction, mariaAction] as const) {
    invoke.mockResolvedValueOnce(catalog(original));
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  await expect(reviewDatabase(binding, original, route)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(9);
});

it("rejects a detached, stale, reordered, late or cross-product preview", async () => {
  for (const patch of [
    { panweiOwner: "other" }, { taskId: "other" }, { dispatchId: "other" }, { generation: "other" },
    { status: "started" }, { review: "untrusted" }, { route: { mode: "direct" } },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 61000 }, { server: "not allowed" },
    { target: mariaExample }, { target: { ...original, schema: "other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
    { target: pin({ attributeNumbers: [1, 2] }) }, { target: pin({ certificateSha256: "e".repeat(64) }) },
  ]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...patch });
    await expect(api.prepare(scope())).rejects.toThrow();
  }
});

it("confirms one exact projection, with no password, raw SQL or extra fields", async () => {
  const token = await ticket();
  invoke.mockResolvedValueOnce(opened());
  expect(await api.start(scope(), token, checks)).toBe(operationId);
  expect(invoke.mock.calls.map(([, args]) => args.request)).toEqual([
    { ...binding, command: { type: "review", route, targetRef: original.targetRef, panweiOwner: owner } },
    { ...binding, command: { type: "start", confirmed: true, review, acknowledgePanwei: {
      confirmed: true, metadataOnly: true, panweiOwner: owner, targetRef: original.targetRef, database: "geometry",
      schema: "approved", table: "shapes", columns: original.columns, panwei: original.panwei,
    } } },
  ]);
  await expect(api.start(scope(), token, checks)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("keeps the MariaDB and PanWeiDB approvals disjoint for the same subscriber and ticket ID", async () => {
  const one = await ticket();
  const other = { owner, binding, route, target: mariaExample };
  invoke.mockResolvedValueOnce({ ...binding, route, target: mariaExample, review, mariadbOwner: owner,
    status: "review", expiresAtMs: Date.now() + 50000 });
  const two = await mariaColumns.prepare(other);
  await expect(api.start(scope(), two, checks)).rejects.toThrow();
  await expect(mariaColumns.start(other, one, { exactAuthority: true, columnsOnly: true })).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
  invoke.mockResolvedValueOnce(opened());
  expect(await api.start(scope(), one, checks)).toBe(operationId);
});

it("binds every pin and the exact address, owner, task and ordered names before submission", async () => {
  const changes: Partial<PanweiScope>[] = [
    { owner: "changed" }, { binding: { ...binding, generation: "new" } }, { binding: { ...binding, dispatchId: "new" } },
    { route: { mode: "custom", url: "http://different.invalid" } }, { target: { ...original, host: "new.invalid" } },
    { target: { ...original, principal: "pw_other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
  ];
  for (const patch of [
    { release: "V3.0-S3.5.0" }, { versionFunction: "version" }, { versionSha256: "e".repeat(64) },
    { certificateSha256: "e".repeat(64) }, { rootSha256: "f".repeat(64) },
    { roleOid: 17701 }, { namespaceOid: 17702 }, { databaseOid: 17703 },
    { relationOid: 17704 }, { fileNode: 17705 }, { attributeNumbers: [1, 2] },
  ] satisfies Partial<PanweiTarget["panwei"]>[]) changes.push({ target: pin(patch) });
  for (const change of changes) {
    await expect(api.start({ ...scope(), ...change }, await ticket(), checks)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(changes.length);
});

it("rejects expired or cloned decisions and consumes even an incomplete acknowledgement", async () => {
  vi.useFakeTimers();
  const token = await ticket();
  await expect(api.start(scope(), { ...token }, checks)).rejects.toThrow();
  vi.advanceTimersByTime(51000);
  await expect(api.start(scope(), token, checks)).rejects.toThrow();
  for (const invalid of [{ exactAuthority: false }, { exactProjection: false }, { extra: true }]) {
    const grant = await ticket();
    await expect(api.start(scope(), grant, { ...checks, ...invalid })).rejects.toThrow();
    await expect(api.start(scope(), grant, checks)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("prevents an in-flight mutation or dismissed review from starting a connection", async () => {
  const mutable = scope();
  invoke.mockResolvedValueOnce(preview());
  const preparing = api.prepare(mutable);
  mutable.target.panwei.attributeNumbers.reverse();
  await expect(preparing).rejects.toThrow();
  const hold = await ticket();
  invoke.mockResolvedValueOnce({ ...binding, review, status: "dismissed" });
  await api.discard(hold);
  await api.discard(hold);
  await expect(api.start(scope(), hold, checks)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("never resends after a missing, stale or substituted opening receipt", async () => {
  for (const patch of [
    { operationId: review }, { review: operationId }, { operationId: "bad" }, { taskId: "other" },
    { panweiTarget: "e".repeat(64) }, { expiresAtMs: Date.now() + 100000 }, { token: "unexpected" }, null,
  ]) {
    const hold = await ticket();
    if (patch) invoke.mockResolvedValueOnce({ ...opened(), ...patch });
    else invoke.mockRejectedValueOnce(new Error());
    await expect(api.start(scope(), hold, checks)).rejects.toThrow();
    await expect(api.start(scope(), hold, checks)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(16);
});

it("requires authoritative newest-first history without metadata or simultaneous live entries", async () => {
  const now = Date.now();
  const row = { operationId, dispatchId: binding.dispatchId, state: "ready",
    startedAtMs: now - 4000, updatedAtMs: now - 100, expiresAtMs: now + 40000 };
  const previous = { ...row, operationId: review, state: "revoked", updatedAtMs: now - 1500 };
  const history = (...items: unknown[]) => ({ ...binding, status: "history", items });
  for (const items of [[previous, row], [row, row], [row, { ...previous, state: "reading" }], [{ ...row, panwei: {} }]]) {
    invoke.mockResolvedValueOnce(history(...items));
    await expect(selectionHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(history(row, previous));
  expect(await selectionHistory(binding)).toEqual([row, previous]);
});
