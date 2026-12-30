import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { sqlserverExample as original } from "../../stubs/commands/orchestrationSqlserver";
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
  databaseAction, databaseCapabilities, pgStatsAction, mariaAction, panweiAction, clickhouseAction, starrocksAction, mysqlIndexesAction, sqlserverAction,
  validTrino, trinoAction, validSqlserver, reviewDatabase, readDatabaseCatalog, type SqlserverTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { sqlserverColumns as api, type SqlserverScope } from "./sqlserverColumns";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "subscriber";
const route = { mode: "settings" } as const;
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const scope = (): SqlserverScope => ({ binding: { ...binding }, owner, route, target: structuredClone(original) });
const checks = { exactAuthority: true, exactProjection: true };
const preview = () => ({
  ...binding, status: "review", target: structuredClone(original), route, sqlserverOwner: owner, review,
  expiresAtMs: Date.now() + 50000,
});
const opened = () => ({
  ...binding, review, operationId, status: "started", sqlserverTarget: original.targetRef, expiresAtMs: Date.now() + 80000,
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return api.prepare(scope());
};
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const pin = (patch: Partial<SqlserverTarget["sqlserver"]>) => ({ ...original, sqlserver: { ...original.sqlserver, ...patch } });

beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.useRealTimers(); });

it("requires a separate main SQL Server plan and never converts a PG or MariaDB grant", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres", mariaAction, sqlserverAction], "main", { sqlserverMetadata: true });
  expect(capabilities).toEqual(["run.plan", sqlserverAction]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = {
    projectId: "repo", baseRef: "main", leadAgent: "Codex", objective: "Inspect catalog", requestSqlserver: true,
  };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", sqlserverAction]);
  const conflicts: Partial<RunPlan>[] = [
    { requestSqlserver: false }, { requestPresto: true }, { requestTrino: true }, { requestStarrocks: true }, { requestClickhouse: true }, { requestPostgres: true }, { requestMysql: true }, { requestMariadb: true }, { requestPanwei: true },
    { requestPostgresStats: true }, { requestPostgresForeignKey: true }, { indexAction: mysqlIndexesAction },
    { requestModel: true }, { allowWrite: true }, { redisProjection: "keys" }, { leadAgent: "Taomni Built-in" },
    { continuationOf: { runId: "r", createdAtMs: 10, generation: "qa" } },
  ];
  for (const extra of conflicts) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  for (const windowLabel of ["main", "detached"]) {
    const alternate = databaseCapabilities(capabilities, windowLabel, {
      postgresMetadata: true, mariadbMetadata: true, sqlserverMetadata: windowLabel === "detached",
    });
    expect(alternate).not.toContain(sqlserverAction);
    expect(planScope(plan, { ...ctx, capabilities: alternate, windowLabel })).toBeNull();
  }
});

it("requires a dedicated DNS endpoint and rejects alternate engines, system objects and production", () => {
  expect(validSqlserver(original)).toBe(true);
  expect(validSqlserver(mariaExample)).toBe(false);
  expect(validSqlserver(pgStatsExample)).toBe(false);
  for (const patch of [
    { engine: "presto" }, { engine: "trino" }, { engine: "starrocks" }, { engine: "postgresql" }, { engine: "panweidb" }, { serverMajor: 15 }, { environment: "production" },
    { host: "127.0.0.1" }, { host: "localhost" }, { host: "DB.invalid" }, { host: "db.test:5432" },
    { host: "db.23" }, { host: "::1" }, { port: 8123 }, { port: 9000 }, { port: 9440 }, { port: 443 }, { port: 65536 }, { database: "tempdb", schema: "default" }, { database: "system", schema: "system" },
    { schema: "pg_catalog" }, { table: "pg_tables" }, { principal: "default" }, { principal: "sq_" },
    { starrocks: starrocksExample.starrocks }, { clickhouse: clickhouseExample.clickhouse }, { mysql: null }, { panwei: panweiExample.panwei }, { mariadb: mariaExample.mariadb }, { relationStats: pgStatsExample.relationStats },
    { password: "private" }, { targetRef: "0".repeat(64) }, { sqlserver: null },
  ]) expect(validSqlserver({ ...original, ...patch } as SqlserverTarget)).toBe(false);
});

it("requires SQL Server 2022 Developer, a canonical build, original database and object evidence", () => {
  for (const release of ["15.0.4245.2", "16.0.4245", "16.0.04245.2", "16.0.999.0", "16.0.4245.00", "16.0.65536.0",
    "17.0.4245.2", "16.1.4245.2", "16.0.4245.2 ", "16.0.4245.2\n", "16.0.4245.65536"]) {
    expect(validSqlserver(pin({ release }))).toBe(false);
  }
  for (const serverName of ["", "abc\n", "x--y", "-node", "node-", "node.id", "server\\instance", "a".repeat(64)]) {
    expect(validSqlserver(pin({ serverName }))).toBe(false);
  }
  for (const brokerGuid of ["", "00000000-0000-0000-0000-000000000000", original.sqlserver.brokerGuid.toUpperCase()]) {
    expect(validSqlserver(pin({ brokerGuid }))).toBe(false);
  }
  for (const databaseId of [0, 1, 4, 6.2, 32768]) expect(validSqlserver(pin({ databaseId }))).toBe(false);
  for (const objectId of [-1, 0, 3.4, 2147483648]) expect(validSqlserver(pin({ objectId }))).toBe(false);
  for (const modifiedAt of ["2025-02-29 03:05:03.003", "2026-01-02 03:04:04.000", "2026-01-02T03:05:06.003Z",
    "2026-02-30 00:00:00.000", "2026-04-30 24:00:00.000", "2026-02-03 12:45:30"]) {
    expect(validSqlserver(pin({ modifiedAt }))).toBe(false);
  }
  for (const name of ["sys", "information_schema", "master", "system", "msdb", "guest", "dbo", "public", "pg_catalog"]) {
    expect(validSqlserver({ ...original, database: name })).toBe(false);
    expect(validSqlserver({ ...original, schema: name })).toBe(false);
    expect(validSqlserver({ ...original, table: name })).toBe(false);
  }
  for (const key of ["loginSidSha256", "rootSha256"]) {
    for (const v of ["0".repeat(64), "A".repeat(64), "b".repeat(63), null]) expect(validSqlserver(pin({ [key]: v }))).toBe(false);
  }
  expect(validSqlserver(pin({ loginSidSha256: original.sqlserver.rootSha256 }))).toBe(false);
});

it("checks each name, type and nullable flag in order before offering any column", () => {
  const spec = { dataType: "bigint", maxBytes: 8, nullable: false };
  for (const columns of [
    [], [spec], [spec, { ...spec, dataType: "JSON" }], [spec, { ...spec, dataType: "varchar(50)" }],
    [spec, { ...spec, dataType: "int" }], [spec, { ...spec, dataType: "int\n" }], Array<typeof spec>(2),
  ]) expect(validSqlserver(pin({ columns }))).toBe(false);
  for (const nullable of [1, "true", null, undefined]) {
    expect(validSqlserver(pin({ columns: [spec, { ...spec, nullable: nullable as unknown as boolean }] }))).toBe(false);
  }
  for (const columns of [["shape_id", "shape_id"], ["Name", "id"], ["a.b", "id"], Array<string>(2)]) {
    expect(validSqlserver({ ...original, columns })).toBe(false);
  }
  for (const count of [1, 32, 33]) {
    const columns = Array.from({ length: count }, (_, i) => "column_" + i);
    const evidence = columns.map(() => spec);
    expect(validSqlserver({ ...pin({ columns: evidence }), columns })).toBe(count <= 32);
  }
});

it("blocks malformed endpoints and shared identity, without inheriting an ordinary SQL grant", async () => {
  const copy = { ...original, id: "another", targetRef: "e".repeat(64) };
  const alias = { ...copy, host: "alias.invalid", principal: "sq_other" };
  const other = { ...copy, sqlserver: { ...copy.sqlserver, loginSidSha256: "f".repeat(64) } };
  for (const extra of [copy, alias, other, starrocksExample, clickhouseExample, pgStatsExample, mariaExample, panweiExample]) {
    invoke.mockResolvedValueOnce(catalog(original, extra));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(original, { ...other, host: alias.host, sqlserver: { ...other.sqlserver, serverName: "another",
    rootSha256: "3".repeat(64), brokerGuid: "c22b6451-e997-4004-b15c-ed063d75290a" } }));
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
    { sqlserverOwner: "other" }, { taskId: "other" }, { dispatchId: "other" }, { generation: "other" },
    { status: "started" }, { review: "untrusted" }, { route: { mode: "direct" } },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 61000 }, { server: "not allowed" },
    { target: pin({ serverName: "new-server" }) }, { target: mariaExample }, { target: { ...original, schema: "other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
    { target: pin({ columns: [...original.sqlserver.columns].reverse() }) }, { target: pin({ loginSidSha256: "e".repeat(64) }) },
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
    { ...binding, command: { type: "review", route, targetRef: original.targetRef, sqlserverOwner: owner } },
    { ...binding, command: { type: "start", confirmed: true, review, acknowledgeSqlserver: {
      confirmed: true, metadataOnly: true, useTlsWithVault: true, readOnlyDatabase: true, viewDefinitionOnly: true, dedicatedRoot: true,
      sqlserverOwner: owner, targetRef: original.targetRef, database: "sandbox",
      schema: "geometry", table: "shapes", columns: original.columns, sqlserver: original.sqlserver,
    } } },
  ]);
  await expect(api.start(scope(), token, checks)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("keeps the MariaDB and SQL Server approvals disjoint for the same subscriber and ticket ID", async () => {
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
  const changes: Partial<SqlserverScope>[] = [
    { owner: "changed" }, { binding: { ...binding, generation: "new" } }, { binding: { ...binding, dispatchId: "new" } },
    { route: { mode: "custom", url: "http://different.invalid" } }, { target: { ...original, host: "new.invalid" } },
    { target: { ...original, database: "other" } }, { target: { ...original, schema: "other" } },
    { target: { ...original, table: "other" } }, { target: { ...original, principal: "sq_other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
  ];
  for (const patch of [
    { serverName: "replacement" }, { release: "16.0.4245.3" }, { brokerGuid: "c22b6451-e997-4004-b15c-ed063d75290a" },
    { objectId: 42 }, { databaseId: 7 }, { createdAt: "2026-01-02 03:04:04.000" }, { modifiedAt: "2026-01-03 03:04:05.000" },
    { columns: [original.sqlserver.columns[0], { dataType: "nvarchar", maxBytes: 50, nullable: true }] },
    { loginSidSha256: "e".repeat(64) }, { rootSha256: "f".repeat(64) },
    { columns: [{ dataType: "bigint", maxBytes: 8, nullable: false }, original.sqlserver.columns[1]] },
    { columns: [{ dataType: "int", maxBytes: 4, nullable: true }, original.sqlserver.columns[1]] },
  ] satisfies Partial<SqlserverTarget["sqlserver"]>[]) changes.push({ target: pin(patch) });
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
  mutable.target.sqlserver.columns[0].nullable = true;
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
    { sqlserverTarget: "e".repeat(64) }, { expiresAtMs: Date.now() + 100000 }, { token: "unexpected" }, null,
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
  for (const items of [[previous, row], [row, row], [row, { ...previous, state: "reading" }], [{ ...row, sqlserver: {} }]]) {
    invoke.mockResolvedValueOnce(history(...items));
    await expect(selectionHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(history(row, previous));
  expect(await selectionHistory(binding)).toEqual([row, previous]);
});

it("binds the server independently of the login SID, endpoint and profile label", async () => {
  const second = {
    ...pin({ loginSidSha256: "e".repeat(64) }),
    id: "another", host: "other.invalid", targetRef: "c".repeat(64), principal: "sq_second",
  };
  invoke.mockResolvedValueOnce(catalog(original, second));
  await expect(api.list(binding)).rejects.toThrow();
  expect(validSqlserver(trinoExample)).toBe(false);
  expect(validTrino(original)).toBe(false);
  expect(validTrino({ ...trinoExample, sqlserver: original.sqlserver })).toBe(false);
  expect(validSqlserver({ ...original, trino: trinoExample.trino })).toBe(false);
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

it("allows only the registered physical widths and scalar types", () => {
  for (const [dataType, width] of [["tinyint", 1], ["int", 4], ["smallint", 2], ["bigint", 8],
    ["bit", 1], ["date", 3], ["varchar", 1], ["varchar", 8000], ["nvarchar", 8000]] as const) {
    const field = { dataType, maxBytes: width, nullable: false };
    expect(validSqlserver(pin({ columns: [field, original.sqlserver.columns[1]] }))).toBe(true);
    for (const maxBytes of [0, -1, 12.5, 8001, Number.NaN]) {
      expect(validSqlserver(pin({ columns: [{ ...field, maxBytes }, original.sqlserver.columns[1]] }))).toBe(false);
    }
  }
  for (const maxBytes of [1, 63, 7999]) {
    expect(validSqlserver(pin({ columns: [original.sqlserver.columns[0], { ...original.sqlserver.columns[1], maxBytes }] }))).toBe(false);
  }
});

it("refuses each overlapping registration independently of the visible name and digest", async () => {
  const next = {
    ...original, id: "next", targetRef: "a".repeat(64), principal: "sq_another", host: "another.invalid",
    sqlserver: {
      ...original.sqlserver, serverName: "OTHER", loginSidSha256: "f".repeat(64), rootSha256: "2".repeat(64),
      brokerGuid: "c22b6451-e997-4004-b15c-ed063d75290a",
    },
  };
  invoke.mockResolvedValueOnce(catalog(original, next));
  expect((await api.list(binding)).targets).toHaveLength(2);
  for (const patch of [
    { serverName: original.sqlserver.serverName.toLowerCase() }, { rootSha256: original.sqlserver.rootSha256 },
    { loginSidSha256: original.sqlserver.loginSidSha256 }, { brokerGuid: original.sqlserver.brokerGuid },
  ]) {
    invoke.mockResolvedValueOnce(catalog(original, { ...next, sqlserver: { ...next.sqlserver, ...patch } }));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(original, { ...next, host: original.host }));
  await expect(api.list(binding)).rejects.toThrow();
});
