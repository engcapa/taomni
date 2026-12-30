import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { clickhouseExample as original } from "../../stubs/commands/orchestrationClickhouse";
import { panweiExample } from "../../stubs/commands/orchestrationPanwei";
import { mariaExample } from "../../stubs/commands/orchestrationMaria";
import { mariaColumns } from "./mariaColumns";
import { pgStatsExample } from "../../stubs/commands/orchestrationPgStats";
import { selectionHistory } from "./catalogSelection";
import {
  databaseAction, databaseCapabilities, pgStatsAction, mariaAction, panweiAction, mysqlIndexesAction, clickhouseAction,
  validClickhouse, reviewDatabase, readDatabaseCatalog, type ClickhouseTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { clickhouseColumns as api, type ClickhouseScope } from "./clickhouseColumns";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "subscriber";
const route = { mode: "settings" } as const;
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const scope = (): ClickhouseScope => ({ binding: { ...binding }, owner, route, target: structuredClone(original) });
const checks = { exactAuthority: true, exactProjection: true };
const preview = () => ({
  ...binding, status: "review", target: structuredClone(original), route, clickhouseOwner: owner, review,
  expiresAtMs: Date.now() + 50000,
});
const opened = () => ({
  ...binding, review, operationId, status: "started", clickhouseTarget: original.targetRef, expiresAtMs: Date.now() + 80000,
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return api.prepare(scope());
};
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const pin = (patch: Partial<ClickhouseTarget["clickhouse"]>) => ({ ...original, clickhouse: { ...original.clickhouse, ...patch } });

beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.useRealTimers(); });

it("requires a separate main ClickHouse plan and never converts a PG or MariaDB grant", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres", mariaAction, clickhouseAction], "main", { clickhouseMetadata: true });
  expect(capabilities).toEqual(["run.plan", clickhouseAction]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = {
    projectId: "repo", baseRef: "main", leadAgent: "Codex", objective: "Inspect catalog", requestClickhouse: true,
  };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", clickhouseAction]);
  const conflicts: Partial<RunPlan>[] = [
    { requestClickhouse: false }, { requestPostgres: true }, { requestMysql: true }, { requestMariadb: true }, { requestPanwei: true },
    { requestPostgresStats: true }, { requestPostgresForeignKey: true }, { indexAction: mysqlIndexesAction },
    { requestModel: true }, { allowWrite: true }, { redisProjection: "keys" }, { leadAgent: "Taomni Built-in" },
    { continuationOf: { runId: "r", createdAtMs: 10, generation: "qa" } },
  ];
  for (const extra of conflicts) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  for (const windowLabel of ["main", "detached"]) {
    const alternate = databaseCapabilities(capabilities, windowLabel, {
      postgresMetadata: true, mariadbMetadata: true, clickhouseMetadata: windowLabel === "detached",
    });
    expect(alternate).not.toContain(clickhouseAction);
    expect(planScope(plan, { ...ctx, capabilities: alternate, windowLabel })).toBeNull();
  }
});

it("requires a dedicated DNS endpoint and rejects alternate engines, system objects and production", () => {
  expect(validClickhouse(original)).toBe(true);
  expect(validClickhouse(mariaExample)).toBe(false);
  expect(validClickhouse(pgStatsExample)).toBe(false);
  for (const patch of [
    { engine: "postgresql" }, { engine: "panweidb" }, { serverMajor: 16 }, { environment: "production" },
    { host: "127.0.0.1" }, { host: "localhost" }, { host: "DB.invalid" }, { host: "db.test:5432" },
    { host: "db.23" }, { host: "::1" }, { port: 8123 }, { port: 9000 }, { port: 9440 }, { port: 443 }, { port: 65536 }, { database: "default", schema: "default" }, { database: "system", schema: "system" },
    { schema: "pg_catalog" }, { table: "pg_tables" }, { principal: "default" }, { principal: "ch_" },
    { mysql: null }, { panwei: panweiExample.panwei }, { mariadb: mariaExample.mariadb }, { relationStats: pgStatsExample.relationStats },
    { password: "private" }, { targetRef: "0".repeat(64) }, { clickhouse: null },
  ]) expect(validClickhouse({ ...original, ...patch } as ClickhouseTarget)).toBe(false);
});

it("requires the exact 26.3 release, HTTPS trust pins and three distinct object UUIDs", () => {
  expect(validClickhouse(pin({ release: "26.3.65535.65535", sessionPort: 9440 }))).toBe(true);
  for (const patch of [
    { release: "26.4.1.1" }, { release: "26.3.1.0" }, { release: "26.3.1.65536" }, { release: "26.3.1.1b" },
    { release: "26.3.1.01" }, { release: "26.3.1" }, { sessionPort: 8443 }, { sessionPort: 9001 },
    { serverUuid: original.clickhouse.tableUuid }, { databaseUuid: original.clickhouse.tableUuid },
    { metadataVersion: 1499999999 }, { metadataVersion: 4102444801 }, { metadataVersion: 1775433600.9 },
    { password: "never" }, { ddl: null }, { readerProfile: "default" }, { readerProfile: "taomni_ro_" + "0".repeat(32) },
  ]) expect(validClickhouse({ ...original, clickhouse: { ...original.clickhouse, ...patch } } as ClickhouseTarget)).toBe(false);
  for (const key of ["rootSha256", "certificateSha256"]) {
    for (const v of ["0".repeat(64), "A".repeat(64), "b".repeat(63), null]) expect(validClickhouse(pin({ [key]: v }))).toBe(false);
  }
  expect(validClickhouse(pin({ certificateSha256: original.clickhouse.rootSha256 }))).toBe(false);
  for (const key of ["serverUuid", "databaseUuid", "tableUuid"]) {
    for (const v of ["", 2200, "ab".repeat(16), review.toUpperCase(), review.replace("-4bbd", "-1bbd")]) {
      expect(validClickhouse(pin({ [key]: v }))).toBe(false);
    }
    expect(validClickhouse(pin({ [key]: review }))).toBe(true);
  }
});

it("checks complete ordered type evidence and rejects expressions, unsupported types and holes", () => {
  for (const columnTypes of [[], ["UInt64"], ["Nullable(Nullable(String))", "String"], ["Int64", "Array(String)"],
    ["Enum8('token'=1)", "String"], ["DateTime('Asia/Shanghai')", "Bool"], ["Bool", "String\n"], Array<string>(2)]) {
    expect(validClickhouse(pin({ columnTypes }))).toBe(false);
  }
  for (const columns of [["shape_id", "shape_id"], ["Name", "id"], ["a.b", "id"], Array<string>(2)]) {
    expect(validClickhouse({ ...original, columns })).toBe(false);
  }
  for (const count of [1, 32, 33]) {
    const columns = Array.from({ length: count }, (_, i) => "column_" + i);
    const columnTypes = columns.map(() => "Nullable(DateTime)");
    expect(validClickhouse({ ...pin({ columnTypes }), columns })).toBe(count <= 32);
  }
});

it("denies credential aliases on either the endpoint or certificate, and rejects generic review", async () => {
  const other = { ...original, id: "another", targetRef: "e".repeat(64) };
  const alternate = { ...other, host: "alias.invalid" };
  const moved = { ...other, clickhouse: { ...original.clickhouse, certificateSha256: "f".repeat(64) } };
  const distinct = { ...alternate, clickhouse: { ...original.clickhouse, readerProfile: "taomni_ro_" + "3".repeat(32) } };
  const changed = { ...distinct, clickhouse: { ...distinct.clickhouse, certificateSha256: "f".repeat(64) } };
  const reused = { ...alternate, principal: "ch_other" };
  const sharedUser = { ...changed, host: original.host, port: 8444,
    clickhouse: { ...changed.clickhouse, serverUuid: "acb609c2-4315-4016-8495-90bd72ea67b8" } };
  expect(validClickhouse(sharedUser)).toBe(true);
  for (const extra of [other, alternate, moved, pgStatsExample, mariaExample, panweiExample,
    distinct, changed, reused, sharedUser]) {
    invoke.mockResolvedValueOnce(catalog(original, extra));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(original, { ...distinct, principal: "ch_another" }));
  expect((await api.list(binding)).targets).toHaveLength(2);
  for (const action of [databaseAction, pgStatsAction, mariaAction, panweiAction] as const) {
    invoke.mockResolvedValueOnce(catalog(original));
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  await expect(reviewDatabase(binding, original, route)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(15);
});

it("rejects a detached, stale, reordered, late or cross-product preview", async () => {
  for (const patch of [
    { clickhouseOwner: "other" }, { taskId: "other" }, { dispatchId: "other" }, { generation: "other" },
    { status: "started" }, { review: "untrusted" }, { route: { mode: "direct" } },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 61000 }, { server: "not allowed" },
    { target: mariaExample }, { target: { ...original, schema: "other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
    { target: pin({ columnTypes: ["Int32", "Bool"] }) }, { target: pin({ certificateSha256: "e".repeat(64) }) },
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
    { ...binding, command: { type: "review", route, targetRef: original.targetRef, clickhouseOwner: owner } },
    { ...binding, command: { type: "start", confirmed: true, review, acknowledgeClickhouse: {
      confirmed: true, metadataOnly: true, clickhouseOwner: owner, targetRef: original.targetRef, database: "geometry",
      schema: "geometry", table: "shapes", columns: original.columns, clickhouse: original.clickhouse,
    } } },
  ]);
  await expect(api.start(scope(), token, checks)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("keeps the MariaDB and ClickHouse approvals disjoint for the same subscriber and ticket ID", async () => {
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
  const changes: Partial<ClickhouseScope>[] = [
    { owner: "changed" }, { binding: { ...binding, generation: "new" } }, { binding: { ...binding, dispatchId: "new" } },
    { route: { mode: "custom", url: "http://different.invalid" } }, { target: { ...original, host: "new.invalid" } },
    { target: { ...original, principal: "ch_other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
  ];
  for (const patch of [
    { release: "26.3.2.1" }, { sessionPort: 9440 }, { readerProfile: "taomni_ro_" + "e".repeat(32) },
    { certificateSha256: "e".repeat(64) }, { rootSha256: "f".repeat(64) },
    { serverUuid: review }, { databaseUuid: review }, { tableUuid: review },
    { metadataVersion: 1775433601 }, { columnTypes: ["UInt32", "String"] },
  ] satisfies Partial<ClickhouseTarget["clickhouse"]>[]) changes.push({ target: pin(patch) });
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
  mutable.target.clickhouse.columnTypes.reverse();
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
    { clickhouseTarget: "e".repeat(64) }, { expiresAtMs: Date.now() + 100000 }, { token: "unexpected" }, null,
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
  for (const items of [[previous, row], [row, row], [row, { ...previous, state: "reading" }], [{ ...row, clickhouse: {} }]]) {
    invoke.mockResolvedValueOnce(history(...items));
    await expect(selectionHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(history(row, previous));
  expect(await selectionHistory(binding)).toEqual([row, previous]);
});
