import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { prestoExample as original } from "../../stubs/commands/orchestrationPresto";
import { trinoExample } from "../../stubs/commands/orchestrationTrino";
import { trinoColumns } from "./trinoColumns";
import { starrocksExample } from "../../stubs/commands/orchestrationStarrocks";
import { clickhouseExample } from "../../stubs/commands/orchestrationClickhouse";
import { panweiExample } from "../../stubs/commands/orchestrationPanwei";
import { mariaExample } from "../../stubs/commands/orchestrationMaria";
import { mariaColumns } from "./mariaColumns";
import { pgStatsExample } from "../../stubs/commands/orchestrationPgStats";
import { selectionHistory } from "./catalogSelection";
import {
  databaseAction, databaseCapabilities, pgStatsAction, mariaAction, panweiAction, clickhouseAction, starrocksAction, mysqlIndexesAction, prestoAction,
  validTrino, trinoAction, validPresto, reviewDatabase, readDatabaseCatalog, type PrestoTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { prestoColumns as api, type PrestoScope } from "./prestoColumns";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "subscriber";
const route = { mode: "settings" } as const;
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const scope = (): PrestoScope => ({ binding: { ...binding }, owner, route, target: structuredClone(original) });
const checks = { exactAuthority: true, exactProjection: true };
const preview = () => ({
  ...binding, status: "review", target: structuredClone(original), route, prestoOwner: owner, review,
  expiresAtMs: Date.now() + 50000,
});
const opened = () => ({
  ...binding, review, operationId, status: "started", prestoTarget: original.targetRef, expiresAtMs: Date.now() + 80000,
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return api.prepare(scope());
};
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const pin = (patch: Partial<PrestoTarget["presto"]>) => ({ ...original, presto: { ...original.presto, ...patch } });

beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.useRealTimers(); });

it("requires a separate main Presto plan and never converts a PG or MariaDB grant", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres", mariaAction, prestoAction], "main", { prestoMetadata: true });
  expect(capabilities).toEqual(["run.plan", prestoAction]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = {
    projectId: "repo", baseRef: "main", leadAgent: "Codex", objective: "Inspect catalog", requestPresto: true,
  };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", prestoAction]);
  const conflicts: Partial<RunPlan>[] = [
    { requestPresto: false }, { requestTrino: true }, { requestStarrocks: true }, { requestClickhouse: true }, { requestPostgres: true }, { requestMysql: true }, { requestMariadb: true }, { requestPanwei: true },
    { requestPostgresStats: true }, { requestPostgresForeignKey: true }, { indexAction: mysqlIndexesAction },
    { requestModel: true }, { allowWrite: true }, { redisProjection: "keys" }, { leadAgent: "Taomni Built-in" },
    { continuationOf: { runId: "r", createdAtMs: 10, generation: "qa" } },
  ];
  for (const extra of conflicts) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  for (const windowLabel of ["main", "detached"]) {
    const alternate = databaseCapabilities(capabilities, windowLabel, {
      postgresMetadata: true, mariadbMetadata: true, prestoMetadata: windowLabel === "detached",
    });
    expect(alternate).not.toContain(prestoAction);
    expect(planScope(plan, { ...ctx, capabilities: alternate, windowLabel })).toBeNull();
  }
});

it("requires a dedicated DNS endpoint and rejects alternate engines, system objects and production", () => {
  expect(validPresto(original)).toBe(true);
  expect(validPresto(mariaExample)).toBe(false);
  expect(validPresto(pgStatsExample)).toBe(false);
  for (const patch of [
    { engine: "trino" }, { engine: "starrocks" }, { engine: "postgresql" }, { engine: "panweidb" }, { serverMajor: 16 }, { environment: "production" },
    { host: "127.0.0.1" }, { host: "localhost" }, { host: "DB.invalid" }, { host: "db.test:5432" },
    { host: "db.23" }, { host: "::1" }, { port: 8123 }, { port: 9000 }, { port: 9440 }, { port: 443 }, { port: 65536 }, { database: "default", schema: "default" }, { database: "system", schema: "system" },
    { schema: "pg_catalog" }, { table: "pg_tables" }, { principal: "default" }, { principal: "ps_" },
    { starrocks: starrocksExample.starrocks }, { clickhouse: clickhouseExample.clickhouse }, { mysql: null }, { panwei: panweiExample.panwei }, { mariadb: mariaExample.mariadb }, { relationStats: pgStatsExample.relationStats },
    { password: "private" }, { targetRef: "0".repeat(64) }, { presto: null },
  ]) expect(validPresto({ ...original, ...patch } as PrestoTarget)).toBe(false);
});

it("requires PrestoDB 0.300, the declared read-only Hive policy and dedicated coordinator", () => {
  for (const release of ["0.299", "0.300.0", "0.301", "0.300 ", "300", "484", "Trino"]) {
    expect(validPresto(pin({ release }))).toBe(false);
  }
  for (const nodeId of ["", "abc\n", "ab", "x--y", "-node", "node-", "Invalid", "node.id", "a".repeat(64)]) {
    expect(validPresto(pin({ nodeId }))).toBe(false);
  }
  for (const connector of ["iceberg", "mysql", "Hive", "system", "hive2", "hive"]) {
    expect(validPresto(pin({ connector }))).toBe(false);
  }
  for (const accessControl of ["allow-all", "read-only", "sql-standard", "disabled"]) {
    expect(validPresto(pin({ accessControl }))).toBe(false);
  }
  for (const name of ["sys", "information_schema", "jmx", "system", "tpch", "tpcds"]) {
    expect(validPresto({ ...original, database: name })).toBe(false);
    expect(validPresto({ ...original, schema: name })).toBe(false);
  }
  for (const key of ["certificateSha256", "rootSha256"]) {
    for (const v of ["0".repeat(64), "A".repeat(64), "b".repeat(63), null]) expect(validPresto(pin({ [key]: v }))).toBe(false);
  }
  expect(validPresto(pin({ certificateSha256: original.presto.rootSha256 }))).toBe(false);
});

it("checks each name, type and nullable flag in order before offering any column", () => {
  const spec = { dataType: "bigint", nullable: false };
  for (const columns of [
    [], [spec], [spec, { ...spec, dataType: "JSON" }], [spec, { ...spec, dataType: "varchar(50)" }],
    [spec, { ...spec, dataType: "int" }], [spec, { ...spec, dataType: "int\n" }], Array<typeof spec>(2),
  ]) expect(validPresto(pin({ columns }))).toBe(false);
  for (const nullable of [1, "true", null, undefined]) {
    expect(validPresto(pin({ columns: [spec, { ...spec, nullable: nullable as unknown as boolean }] }))).toBe(false);
  }
  for (const columns of [["shape_id", "shape_id"], ["Name", "id"], ["a.b", "id"], Array<string>(2)]) {
    expect(validPresto({ ...original, columns })).toBe(false);
  }
  for (const count of [1, 32, 33]) {
    const columns = Array.from({ length: count }, (_, i) => "column_" + i);
    const evidence = columns.map(() => spec);
    expect(validPresto({ ...pin({ columns: evidence }), columns })).toBe(count <= 32);
  }
});

it("blocks malformed endpoints and shared leaves, without inheriting an ordinary SQL grant", async () => {
  const copy = { ...original, id: "another", targetRef: "e".repeat(64) };
  const alias = { ...copy, host: "alias.invalid", principal: "ps_other" };
  const other = { ...copy, presto: { ...copy.presto, certificateSha256: "f".repeat(64) } };
  for (const extra of [copy, alias, other, starrocksExample, clickhouseExample, pgStatsExample, mariaExample, panweiExample]) {
    invoke.mockResolvedValueOnce(catalog(original, extra));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(original, { ...other, host: alias.host, presto: { ...other.presto, nodeId: "another" } }));
  expect((await api.list(binding)).targets).toHaveLength(2);
  for (const action of [databaseAction, pgStatsAction, mariaAction, panweiAction, clickhouseAction, starrocksAction] as const) {
    invoke.mockResolvedValueOnce(catalog(original));
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  await expect(reviewDatabase(binding, original, route)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(15);
});

it("rejects a detached, stale, reordered, late or cross-product preview", async () => {
  for (const patch of [
    { prestoOwner: "other" }, { taskId: "other" }, { dispatchId: "other" }, { generation: "other" },
    { status: "started" }, { review: "untrusted" }, { route: { mode: "direct" } },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 61000 }, { server: "not allowed" },
    { target: pin({ nodeId: "new-coordinator" }) }, { target: mariaExample }, { target: { ...original, schema: "other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
    { target: pin({ columns: [...original.presto.columns].reverse() }) }, { target: pin({ certificateSha256: "e".repeat(64) }) },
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
    { ...binding, command: { type: "review", route, targetRef: original.targetRef, prestoOwner: owner } },
    { ...binding, command: { type: "start", confirmed: true, review, acknowledgePresto: {
      confirmed: true, metadataOnly: true, useHttpsWithVault: true, readOnlyTransaction: true, acknowledgeSelectGrant: true, singleCoordinator: true,
      prestoOwner: owner, targetRef: original.targetRef, database: "sandbox",
      schema: "geometry", table: "shapes", columns: original.columns, presto: original.presto,
    } } },
  ]);
  await expect(api.start(scope(), token, checks)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("keeps the MariaDB and Presto approvals disjoint for the same subscriber and ticket ID", async () => {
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
  const changes: Partial<PrestoScope>[] = [
    { owner: "changed" }, { binding: { ...binding, generation: "new" } }, { binding: { ...binding, dispatchId: "new" } },
    { route: { mode: "custom", url: "http://different.invalid" } }, { target: { ...original, host: "new.invalid" } },
    { target: { ...original, database: "other" } }, { target: { ...original, schema: "other" } },
    { target: { ...original, table: "other" } }, { target: { ...original, principal: "ps_other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
  ];
  for (const patch of [
    { nodeId: "replacement" }, { release: "0.301" }, { connector: "iceberg" }, { accessControl: "read-only" },
    { certificateSha256: "e".repeat(64) }, { rootSha256: "f".repeat(64) },
    { columns: [{ dataType: "bigint", nullable: false }, original.presto.columns[1]] },
    { columns: [{ dataType: "integer", nullable: true }, original.presto.columns[1]] },
  ] satisfies Partial<PrestoTarget["presto"]>[]) changes.push({ target: pin(patch) });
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
  mutable.target.presto.columns[0].nullable = false;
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
    { prestoTarget: "e".repeat(64) }, { expiresAtMs: Date.now() + 100000 }, { token: "unexpected" }, null,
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
  for (const items of [[previous, row], [row, row], [row, { ...previous, state: "reading" }], [{ ...row, presto: {} }]]) {
    invoke.mockResolvedValueOnce(history(...items));
    await expect(selectionHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(history(row, previous));
  expect(await selectionHistory(binding)).toEqual([row, previous]);
});

it("binds the registered node independently of the leaf, endpoint and profile label", async () => {
  const second = {
    ...pin({ certificateSha256: "e".repeat(64) }),
    id: "another", host: "other.invalid", targetRef: "c".repeat(64), principal: "ps_second",
  };
  invoke.mockResolvedValueOnce(catalog(original, second));
  await expect(api.list(binding)).rejects.toThrow();
  expect(validPresto(trinoExample)).toBe(false);
  expect(validTrino(original)).toBe(false);
  expect(validTrino({ ...trinoExample, presto: original.presto })).toBe(false);
  expect(validPresto({ ...original, trino: trinoExample.trino })).toBe(false);
  invoke.mockResolvedValueOnce(catalog(original));
  await expect(readDatabaseCatalog(binding, trinoAction)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog(trinoExample));
  await expect(api.list(binding)).rejects.toThrow();
});

it("rejects a Trino ticket with the same ID, owner and account context", async () => {
  const one = await ticket();
  const trinoScope = { binding, route, owner, target: trinoExample };
  invoke.mockResolvedValueOnce({ ...binding, route, target: trinoExample, review, trinoOwner: owner,
    status: "review", expiresAtMs: Date.now() + 50000 });
  const two = await trinoColumns.prepare(trinoScope);
  await expect(api.start(scope(), two, checks)).rejects.toThrow();
  await expect(trinoColumns.start(trinoScope, one, checks)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});
