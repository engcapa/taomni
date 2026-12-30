import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { oracleExample as original } from "../../stubs/commands/orchestrationOracle";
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
  databaseAction, databaseCapabilities, pgStatsAction, mariaAction, panweiAction, clickhouseAction, starrocksAction, mysqlIndexesAction, oracleAction,
  validTrino, trinoAction, validOracle, reviewDatabase, readDatabaseCatalog, type OracleTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { oracleColumns as api, type OracleScope } from "./oracleColumns";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "subscriber";
const route = { mode: "settings" } as const;
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const scope = (): OracleScope => ({ binding: { ...binding }, owner, route, target: structuredClone(original) });
const checks = { exactAuthority: true, exactProjection: true };
const preview = () => ({
  ...binding, status: "review", target: structuredClone(original), route, oracleOwner: owner, review,
  expiresAtMs: Date.now() + 50000,
});
const opened = () => ({
  ...binding, review, operationId, status: "started", oracleTarget: original.targetRef, expiresAtMs: Date.now() + 80000,
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return api.prepare(scope());
};
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const pin = (patch: Partial<OracleTarget["oracle"]>) => ({ ...original, oracle: { ...original.oracle, ...patch } });

beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.useRealTimers(); });

it("requires a separate main Oracle plan and never converts a PG or MariaDB grant", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres", mariaAction, oracleAction], "main", { oracleMetadata: true });
  expect(capabilities).toEqual(["run.plan", oracleAction]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = {
    projectId: "repo", baseRef: "main", leadAgent: "Codex", objective: "Inspect catalog", requestOracle: true,
  };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", oracleAction]);
  const conflicts: Partial<RunPlan>[] = [
    { requestOracle: false }, { requestSqlserver: true }, { requestPresto: true }, { requestTrino: true }, { requestStarrocks: true }, { requestClickhouse: true }, { requestPostgres: true }, { requestMysql: true }, { requestMariadb: true }, { requestPanwei: true },
    { requestPostgresStats: true }, { requestPostgresForeignKey: true }, { indexAction: mysqlIndexesAction },
    { requestModel: true }, { allowWrite: true }, { redisProjection: "keys" }, { leadAgent: "Taomni Built-in" },
    { continuationOf: { runId: "r", createdAtMs: 10, generation: "qa" } },
  ];
  for (const extra of conflicts) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  for (const windowLabel of ["main", "detached"]) {
    const alternate = databaseCapabilities(capabilities, windowLabel, {
      postgresMetadata: true, mariadbMetadata: true, oracleMetadata: windowLabel === "detached",
    });
    expect(alternate).not.toContain(oracleAction);
    expect(planScope(plan, { ...ctx, capabilities: alternate, windowLabel })).toBeNull();
  }
});

it("requires a dedicated DNS endpoint and rejects alternate engines, system objects and production", () => {
  expect(validOracle(original)).toBe(true);
  expect(validOracle(mariaExample)).toBe(false);
  expect(validOracle(pgStatsExample)).toBe(false);
  for (const patch of [
    { engine: "presto" }, { engine: "trino" }, { engine: "starrocks" }, { engine: "postgresql" }, { engine: "panweidb" }, { serverMajor: 15 }, { environment: "production" },
    { host: "127.0.0.1" }, { host: "localhost" }, { host: "DB.invalid" }, { host: "db.test:5432" },
    { host: "db.23" }, { host: "::1" }, { port: 8123 }, { port: 9000 }, { port: 9440 }, { port: 443 }, { port: 65536 }, { database: "pdb_root", schema: "default" }, { database: "system", schema: "system" },
    { schema: "pg_catalog" }, { table: "pg_tables" }, { principal: "default" }, { principal: "or_" },
    { starrocks: starrocksExample.starrocks }, { clickhouse: clickhouseExample.clickhouse }, { mysql: null }, { panwei: panweiExample.panwei }, { mariadb: mariaExample.mariadb }, { relationStats: pgStatsExample.relationStats },
    { password: "private" }, { targetRef: "0".repeat(64) }, { oracle: null },
  ]) expect(validOracle({ ...original, ...patch } as OracleTarget)).toBe(false);
});

it("requires exact Oracle 19c versions, local service identity and registration proofs", () => {
  for (const release of ["19.19.0.0.0", "21.1.0.0.0", "19.021.0.0.0", "19.21.1.0.0", "19.21.0.0.0 "]) {
    expect(validOracle(pin({ release }))).toBe(false);
  }
  const p = original.oracle;
  for (const patch of [
    { instanceName: "dotted.alias" }, { instanceName: "db".repeat(9) }, { dbUniqueName: "sys_internal" },
    { serviceId: p.serviceId.toUpperCase() }, { serviceId: "0a1519b0-f3d3-189b-adc9-de71744bdeda" },
    { userId: p.ownerId }, { dataObjectId: 1.5 }, { objectId: 4294967296 }, { ownerId: 0 }, { sessionPort: 1521 },
    { createdAt: "2025-02-29 00:00:00" }, { lastDdlAt: "2025-12-31 00:00:00" },
    { certificateSha256: p.rootSha256 }, { databaseRootSha256: p.tokenSha256 }, { tokenSha256: "0".repeat(64) },
  ]) expect(validOracle(pin(patch))).toBe(false);
  for (const key of ["rootSha256", "databaseRootSha256", "certificateSha256", "tokenSha256"]) {
    for (const value of [1, "", "A".repeat(64), "abcdef", "0".repeat(64)]) {
      expect(validOracle(pin({ [key]: value }))).toBe(false);
    }
  }
});

it("checks every name, byte width, precision and nullability in order", () => {
  const spec = original.oracle.columns[0];
  for (const columns of [
    [], [spec], [spec, { ...spec, dataType: "json" }], [spec, { ...spec, dataType: "int" }],
    [spec, { ...spec, precision: 0 }], [spec, { ...spec, precision: 19 }],
    [spec, { ...spec, maxBytes: 23 }], [spec, { ...spec, hidden: true }],
    [spec, { ...spec, nullable: null }], [spec, undefined],
  ]) expect(validOracle(pin({ columns: columns as OracleTarget["oracle"]["columns"] }))).toBe(false);
  for (const count of [1, 32, 33]) {
    const columns = Array.from({ length: count }, (_, i) => "n_" + i);
    const evidence = columns.map(() => spec);
    expect(validOracle({ ...pin({ columns: evidence }), columns })).toBe(count <= 32);
  }
});

it("blocks malformed endpoints and shared identity, without inheriting an ordinary SQL grant", async () => {
  const copy = { ...original, id: "another", targetRef: "e".repeat(64) };
  const alias = { ...copy, host: "alias.invalid", principal: "or_other" };
  const other = { ...copy, oracle: { ...copy.oracle, certificateSha256: "f".repeat(64) } };
  for (const extra of [copy, alias, other, starrocksExample, clickhouseExample, pgStatsExample, mariaExample, panweiExample]) {
    invoke.mockResolvedValueOnce(catalog(original, extra));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(original, { ...other, host: alias.host, oracle: { ...other.oracle, instanceName: "another",
    databaseRootSha256: "3".repeat(64), tokenSha256: "2".repeat(64), dbUniqueName: "second", serviceId: "c22b6451-e997-4004-b15c-ed063d75290a" } }));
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
    { oracleOwner: "other" }, { taskId: "other" }, { dispatchId: "other" }, { generation: "other" },
    { status: "started" }, { review: "untrusted" }, { route: { mode: "direct" } },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 61000 }, { server: "not allowed" },
    { target: pin({ instanceName: "new-server" }) }, { target: mariaExample }, { target: { ...original, schema: "other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
    { target: pin({ columns: [...original.oracle.columns].reverse() }) }, { target: pin({ certificateSha256: "e".repeat(64) }) },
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
    { ...binding, command: { type: "review", route, targetRef: original.targetRef, oracleOwner: owner } },
    { ...binding, command: { type: "start", confirmed: true, review, acknowledgeOracle: {
      confirmed: true, metadataOnly: true, useVaultServiceToken: true, readOnlyTransaction: true, publicReadGrant: true, serviceSideLogin: true,
      oracleOwner: owner, targetRef: original.targetRef, database: "sandbox",
      schema: "geometry", table: "shapes", columns: original.columns, oracle: original.oracle,
    } } },
  ]);
  await expect(api.start(scope(), token, checks)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("keeps the MariaDB and Oracle approvals disjoint for the same subscriber and ticket ID", async () => {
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
  const changes: Partial<OracleScope>[] = [
    { owner: "changed" }, { binding: { ...binding, generation: "new" } }, { binding: { ...binding, dispatchId: "new" } },
    { route: { mode: "custom", url: "http://different.invalid" } }, { target: { ...original, host: "new.invalid" } },
    { target: { ...original, database: "other" } }, { target: { ...original, schema: "other" } },
    { target: { ...original, table: "other" } }, { target: { ...original, principal: "or_other" } }, { target: { ...original, columns: ["name", "shape_id"] } },
  ];
  for (const patch of [
    { instanceName: "replacement" }, { release: "19.25.0.0.0" }, { serviceId: "c22b6451-e997-4004-b15c-ed063d75290a" },
    { objectId: 42 }, { ownerId: 7 }, { userId: 1 }, { dataObjectId: 88 }, { pdbName: "next" }, { dbUniqueName: "alternate" },
    { databaseRootSha256: "6".repeat(64) }, { tokenSha256: "7".repeat(64) }, { createdAt: "2026-01-02 03:04:04" }, { lastDdlAt: "2026-01-03 03:04:05" },
    { columns: [original.oracle.columns[0], { dataType: "varchar2", maxBytes: 50, precision: 0, nullable: true }] },
    { certificateSha256: "e".repeat(64) }, { rootSha256: "f".repeat(64) },
    { columns: [{ dataType: "number", maxBytes: 22, precision: 7, nullable: false }, original.oracle.columns[1]] },
    { columns: [{ ...original.oracle.columns[0], nullable: true }, original.oracle.columns[1]] },
  ] satisfies Partial<OracleTarget["oracle"]>[]) changes.push({ target: pin(patch) });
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
  mutable.target.oracle.columns[0].nullable = true;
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
    { oracleTarget: "e".repeat(64) }, { expiresAtMs: Date.now() + 100000 }, { token: "unexpected" }, null,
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
  for (const items of [[previous, row], [row, row], [row, { ...previous, state: "reading" }], [{ ...row, oracle: {} }]]) {
    invoke.mockResolvedValueOnce(history(...items));
    await expect(selectionHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(history(row, previous));
  expect(await selectionHistory(binding)).toEqual([row, previous]);
});

it("binds the server independently of the service token, endpoint and profile label", async () => {
  const second = {
    ...pin({ certificateSha256: "e".repeat(64) }),
    id: "another", host: "other.invalid", targetRef: "c".repeat(64), principal: "or_second",
  };
  invoke.mockResolvedValueOnce(catalog(original, second));
  await expect(api.list(binding)).rejects.toThrow();
  expect(validOracle(trinoExample)).toBe(false);
  expect(validTrino(original)).toBe(false);
  expect(validTrino({ ...trinoExample, oracle: original.oracle })).toBe(false);
  expect(validOracle({ ...original, trino: trinoExample.trino })).toBe(false);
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

it("allows only the registered Oracle byte semantics and integer scale", () => {
  for (const [dataType, maxBytes, precision] of [["number", 22, 1], ["number", 22, 18], ["date", 7, 0],
    ["char", 1, 0], ["char", 2000, 0], ["varchar2", 1, 0], ["varchar2", 4000, 0]] as const) {
    const field = { dataType, maxBytes, precision, nullable: false };
    expect(validOracle(pin({ columns: [field, original.oracle.columns[1]] }))).toBe(true);
    for (const bad of [0, -1, 12.5, 4001, Number.NaN]) {
      expect(validOracle(pin({ columns: [{ ...field, maxBytes: bad }, original.oracle.columns[1]] }))).toBe(false);
    }
  }
});

it("refuses each overlapping registration independently of the visible name and digest", async () => {
  const next = {
    ...original, id: "next", targetRef: "a".repeat(64), principal: "or_another", host: "another.invalid",
    oracle: {
      ...original.oracle, instanceName: "other", certificateSha256: "f".repeat(64), rootSha256: "2".repeat(64),
      tokenSha256: "3".repeat(64), dbUniqueName: "second", databaseRootSha256: "4".repeat(64),
      serviceId: "c22b6451-e997-4004-b15c-ed063d75290a",
    },
  };
  invoke.mockResolvedValueOnce(catalog(original, next));
  expect((await api.list(binding)).targets).toHaveLength(2);
  for (const patch of [
    { dbUniqueName: original.oracle.dbUniqueName }, { databaseRootSha256: original.oracle.databaseRootSha256 },
    { tokenSha256: original.oracle.tokenSha256 },
    { certificateSha256: original.oracle.certificateSha256 }, { serviceId: original.oracle.serviceId },
  ]) {
    invoke.mockResolvedValueOnce(catalog(original, { ...next, oracle: { ...next.oracle, ...patch } }));
    await expect(api.list(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(original, { ...next, host: original.host }));
  await expect(api.list(binding)).rejects.toThrow();
});

async function enrollment() {
  invoke.mockResolvedValueOnce({ ...preview(), status: "readerTokenRequired" });
  return api.prepare(scope());
}
const receipt = { ...binding, status: "readerBound", review, targetRef: original.targetRef, oracleOwner: owner };
const serviceToken = "a".repeat(64);

it("requires a separate enrollment ticket and binds no login or SQL selector", async () => {
  const hold = await enrollment();
  expect(hold.needsOracleReader).toBe(true);
  await expect(api.bindReader(scope(), { ...hold }, serviceToken)).rejects.toThrow();
  invoke.mockResolvedValueOnce(receipt);
  await api.bindReader(scope(), hold, serviceToken);
  expect(invoke.mock.calls[1][1].request).toEqual({ ...binding, command: {
    type: "bindOracleReader", decision: {
      review, targetRef: original.targetRef, oracleOwner: owner, token: serviceToken, confirmed: true, serviceOnly: true,
      serviceId: original.oracle.serviceId, tokenSha256: original.oracle.tokenSha256,
    },
  } });
  await expect(api.bindReader(scope(), hold, serviceToken)).rejects.toThrow();
  await expect(api.start(scope(), hold, checks)).rejects.toThrow();
  await expect(api.start(scope(), await enrollment(), checks)).rejects.toThrow();
  await expect(api.bindReader(scope(), await ticket(), serviceToken)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("requires original ownership, token format and exact confirmation of the non-replacing save", async () => {
  for (const value of [serviceToken.toUpperCase(), "", serviceToken + "b", "0".repeat(64), "secret"]) {
    await expect(api.bindReader(scope(), await enrollment(), value)).rejects.toThrow();
  }
  for (const change of [{ owner: "other" }, { binding: { ...binding, dispatchId: "replacement" } },
    { target: pin({ tokenSha256: "8".repeat(64) }) }]) {
    await expect(api.bindReader({ ...scope(), ...change }, await enrollment(), serviceToken)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(8);
  const replies = [{ review: operationId }, { oracleOwner: "other" }, { targetRef: "3".repeat(64) },
    { token: "never" }, { taskId: "other" }, { status: "started" }, null];
  for (const change of replies) {
    const hold = await enrollment();
    if (change) invoke.mockResolvedValueOnce({ ...receipt, ...change });
    else invoke.mockRejectedValueOnce(new Error());
    await expect(api.bindReader(scope(), hold, serviceToken)).rejects.toThrow();
    await expect(api.bindReader(scope(), hold, serviceToken)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(8 + replies.length * 2);
});

it("expires enrollment and does not grant other services an enrollment state", async () => {
  vi.useFakeTimers();
  const hold = await enrollment();
  vi.advanceTimersByTime(51000);
  await expect(api.bindReader(scope(), hold, serviceToken)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...binding, route, target: trinoExample, review, trinoOwner: owner,
    status: "readerTokenRequired", expiresAtMs: Date.now() + 50000 });
  await expect(trinoColumns.prepare({ binding, route, owner, target: trinoExample })).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});
