import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { mariaExample as example } from "../../stubs/commands/orchestrationMaria";
import { pgStatsExample } from "../../stubs/commands/orchestrationPgStats";
import {
  databaseAction, databaseCapabilities, mariaAction, mysqlAction, mysqlIndexesAction, pgStatsAction,
  readDatabaseCatalog, reviewDatabase, validMaria, type MariaTarget,
} from "./databaseSession";
import { selectionHistory } from "./catalogSelection";
import { planScope, type RunPlan } from "./runPlan";
import { prepareStats, startStats } from "./postgresStats";
import { mariaColumns as api, type MariaScope } from "./mariaColumns";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const owner = "subscriber";
const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const route = { mode: "settings" } as const;
const consent = { exactAuthority: true, columnsOnly: true };
const scope = (): MariaScope => ({ binding: { ...binding }, owner, route, target: structuredClone(example) });
const catalog = (...targets: unknown[]) => ({ ...binding, status: "catalog", targets, route });
const preview = () => ({
  ...binding, status: "review", target: structuredClone(example), route, mariadbOwner: owner, review, expiresAtMs: Date.now() + 50000,
});
const started = () => ({
  ...binding, status: "started", mariadbTarget: example.targetRef, operationId, review, expiresAtMs: Date.now() + 80000,
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return api.prepare(scope());
};
beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.useRealTimers(); });

it("strips inherited MariaDB and MySQL grants and requires the dedicated owner capability", () => {
  const capabilities = databaseCapabilities(["run.plan", mariaAction, "db.mysql", mysqlIndexesAction], "main", { mariadbMetadata: true });
  expect(capabilities).toEqual(["run.plan", mariaAction]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = {
    objective: "Inspect columns", projectId: "repo", baseRef: "main", leadAgent: "Codex", requestMariadb: true,
  };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", mariaAction]);
  const mixed: Partial<RunPlan>[] = [
    { requestPostgres: true }, { requestMysql: true }, { requestPostgresForeignKey: true }, { requestPostgresStats: true },
    { requestMariadb: false }, { redisProjection: "keys" }, { indexAction: mysqlIndexesAction }, { requestModel: true },
    { allowWrite: true }, { leadAgent: "untrusted" }, { continuationOf: { runId: "r", createdAtMs: 10, generation: "qa" } },
  ];
  for (const patch of mixed) expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  for (const label of ["main", "detached"]) {
    const other = databaseCapabilities(capabilities, label, {
      mariadbMetadata: label === "detached", mysqlMetadata: true, postgresMetadata: true, mysqlIndexes: true,
    });
    expect(other).not.toContain(mariaAction);
    expect(planScope(plan, { ...ctx, capabilities: other })).toBeNull();
  }
});

it("requires a canonical MariaDB 10.11 patch, explicit account address, server identity and independent hashes", () => {
  const original = example.mariadb;
  expect(validMaria(example)).toBe(true);
  const pin = (partial: Partial<MariaTarget["mariadb"]>) => validMaria({ ...example, mariadb: { ...original, ...partial } });
  expect(pin({ serverVersion: "10.11.6-MariaDB", serverId: 2, createdUnix: 1000000000 })).toBe(true);
  expect(pin({ serverVersion: "10.11.65535-MariaDB+deb12", serverId: 4294967295, createdUnix: 4102444799 })).toBe(true);
  for (const serverVersion of ["8.0.43", "10.11.5-MariaDB", "10.11.06-MariaDB", "10.11.65536-MariaDB",
    "10.11.11", "10.11.11-MariaDB-MariaDB", "11.0.0-MariaDB", "10.11.15-MariaDB\n", "10.11.15-mariadb"]) {
    expect(pin({ serverVersion })).toBe(false);
  }
  for (const accountHost of ["%", "*.internal", "127.0.00.1", "224.0.0.1", "255.255.255.255", "0.0.0.0", "::1"]) {
    expect(pin({ accountHost })).toBe(false);
  }
  for (const key of ["serverUidSha256", "rootSha256", "tableTagSha256"]) {
    for (const value of ["a", "0".repeat(64), "A".repeat(64), null]) expect(pin({ [key]: value })).toBe(false);
  }
  expect(pin({ rootSha256: original.serverUidSha256 })).toBe(false);
  for (const serverId of [1, 0, 4294967296, 1.5, Number.NaN]) expect(pin({ serverId })).toBe(false);
  for (const createdUnix of [0, 999999999, 4102444800, 1770000000.5]) expect(pin({ createdUnix })).toBe(false);
});

it("rejects foreign products, extra pins, sparse projections, hidden fields and non-development targets", async () => {
  const columns = Array.from({ length: 32 }, (_, i) => "col_" + i);
  expect(validMaria({ ...example, columns })).toBe(true);
  for (const patch of [
    { engine: "mysql" }, { columns: ["name", "name"] }, { columns: [] }, { columns: ["*"] }, { columns: Array(2) },
    { columns: [...columns, "extra"] }, { credentials: "withheld" }, { indexes: [] }, { mysqlIndexes: [] }, { mysql: null },
    { mariadb: { ...example.mariadb, account: "root" } }, { mariadb: undefined }, { targetRef: "0".repeat(64) },
    { principal: "root" }, { environment: "production" }, { serverMajor: 8 }, { schema: "pg_catalog" },
    { database: "mysql", schema: "mysql" }, { database: "different" }, { table: "bad.name" },
  ]) {
    invoke.mockResolvedValueOnce(catalog({ ...example, ...patch }));
    await expect(api.list(binding)).rejects.toThrow();
  }
});

it("rejects account aliases by endpoint or UID without merging two legitimate readers", async () => {
  const alias = { ...example, id: "second", targetRef: "e".repeat(64) };
  for (const row of [alias, { ...alias, host: "other.invalid" },
    { ...alias, mariadb: { ...alias.mariadb, serverUidSha256: "f".repeat(64) } }]) {
    invoke.mockResolvedValueOnce(catalog(example, row));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(example, { ...alias, principal: "another" }));
  expect((await api.list(binding)).targets).toHaveLength(2);
  for (const action of [databaseAction, mysqlAction, mysqlIndexesAction, pgStatsAction] as const) {
    invoke.mockResolvedValueOnce(catalog(example));
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  await expect(reviewDatabase(binding, example, route)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(8);
});

it("binds server, table, ordered fields, route, task and subscriber to the original preview", async () => {
  for (const patch of [
    { taskId: "T-142" }, { generation: "changed" }, { dispatchId: "other" }, { mariadbOwner: "other" },
    { review: "wrong" }, { expiresAtMs: Date.now() - 10 }, { expiresAtMs: Date.now() + 120000 },
    { route: { mode: "direct" } }, { route: { mode: "settings", url: "http://example.invalid" } },
    { target: { ...example, principal: "changed" } }, { target: { ...example, table: "different" } },
    { target: { ...example, columns: ["name", "shape_id"] } }, { target: pgStatsExample }, { serverUid: "unexpected" },
  ]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...patch });
    await expect(api.prepare(scope())).rejects.toThrow();
  }
});

it("sends a single typed decision for every ordered column and never sends a server password or SQL", async () => {
  const grant = await ticket();
  invoke.mockResolvedValueOnce(started());
  expect(await api.start(scope(), grant, consent)).toBe(operationId);
  expect(invoke.mock.calls.map(([, v]) => v.request)).toEqual([
    { ...binding, command: { type: "review", targetRef: example.targetRef, mariadbOwner: owner, route } },
    { ...binding, command: { type: "start", confirmed: true, review, acknowledgeMariadb: {
      confirmed: true, columnsOnly: true, targetRef: example.targetRef, mariadbOwner: owner, database: example.database,
      table: example.table, columns: example.columns, mariadb: example.mariadb,
    } } },
  ]);
  await expect(api.start(scope(), grant, consent)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("keeps incompatible grants separate even with identical ticket IDs and subscribers", async () => {
  const maria = await ticket();
  const other = { owner, binding, target: pgStatsExample, route };
  invoke.mockResolvedValueOnce({ ...binding, review, statsOwner: owner, route,
    target: pgStatsExample, status: "review", expiresAtMs: Date.now() + 50000 });
  const pg = await prepareStats(other);
  await expect(api.start(scope(), pg, consent)).rejects.toThrow();
  await expect(startStats(other, maria, { noBusinessAccess: true, acceptApproximation: true })).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
  invoke.mockResolvedValueOnce(started());
  expect(await api.start(scope(), maria, consent)).toBe(operationId);
});

it("rejects cloned or expired tickets and consumes invalid decisions without retry", async () => {
  vi.useFakeTimers();
  const original = await ticket();
  await expect(api.start(scope(), { ...original }, consent)).rejects.toThrow();
  vi.advanceTimersByTime(50100);
  await expect(api.start(scope(), original, consent)).rejects.toThrow();
  for (const patch of [{ exactAuthority: false }, { columnsOnly: false }, { allowRead: true }]) {
    const invalid = await ticket();
    await expect(api.start(scope(), invalid, { ...consent, ...patch })).rejects.toThrow();
    await expect(api.start(scope(), invalid, consent)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("rechecks every authority field, dispatch, route and exact column order immediately before sending", async () => {
  const variants: Partial<MariaScope>[] = [
    { target: { ...example, principal: "other" } }, { owner: "new" }, { target: { ...example, columns: ["name", "shape_id"] } },
    { binding: { ...binding, dispatchId: "new" } }, { route: { mode: "custom", url: "http://different.invalid" } },
  ];
  for (const patch of [
    { serverId: 1718 }, { createdUnix: 1770000001 }, { serverUidSha256: "e".repeat(64) }, { accountHost: "127.0.0.2" },
    { serverVersion: "10.11.12-MariaDB" }, { tableTagSha256: "f".repeat(64) }, { rootSha256: "a".repeat(64) },
  ]) variants.push({ target: { ...example, mariadb: { ...example.mariadb, ...patch } } });
  for (const patch of variants) {
    const grant = await ticket();
    await expect(api.start({ ...scope(), ...patch }, grant, consent)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(variants.length);
});

it("rejects in-flight mutations and explicit dismissal leaves nothing to replay", async () => {
  const mutable = scope();
  invoke.mockResolvedValueOnce(preview());
  const pending = api.prepare(mutable);
  mutable.target.columns.reverse();
  await expect(pending).rejects.toThrow();
  const grant = await ticket();
  invoke.mockResolvedValueOnce({ ...binding, status: "dismissed", review });
  await api.discard(grant);
  await api.discard(grant);
  await expect(api.start(scope(), grant, consent)).rejects.toThrow();
  expect(invoke.mock.calls[2][1].request.command).toEqual({ type: "dismiss", review });
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("never retries a dropped or substituted operation receipt", async () => {
  for (const patch of [
    { review: operationId }, { operationId: review }, { operationId: "wrong" }, { mariadbTarget: "d".repeat(64) },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 1000000 }, { raw: "untrusted" }, { taskId: "other" }, null,
  ]) {
    const grant = await ticket();
    if (patch) invoke.mockResolvedValueOnce({ ...started(), ...patch });
    else invoke.mockRejectedValueOnce(new Error());
    await expect(api.start(scope(), grant, consent)).rejects.toThrow();
    await expect(api.start(scope(), grant, consent)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(18);
});

it("accepts only MariaDB status history in reverse update order and rejects duplicate releases", async () => {
  const now = Date.now();
  const row = {
    operationId, dispatchId: binding.dispatchId, startedAtMs: now - 5000, updatedAtMs: now - 300, expiresAtMs: now + 50000, state: "ready",
  };
  const older = { ...row, updatedAtMs: now - 2000, operationId: review, state: "revoked" };
  const history = (...items: unknown[]) => ({ ...binding, status: "history", items });
  for (const invalid of [
    [older, row], [row, row], [{ ...row, columns: ["name"] }], [{ ...row, tableTagSha256: "x" }], [{ ...row, updatedAtMs: now + 60000 }],
    [{ ...row, updatedAtMs: now - 6000 }], [row, { ...older, state: "reading" }], [{ ...row, state: "consumedTwice" }],
  ]) {
    invoke.mockResolvedValueOnce(history(...invalid));
    await expect(selectionHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(history(row, older));
  expect(await selectionHistory(binding)).toEqual([row, older]);
});
