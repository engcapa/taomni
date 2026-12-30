import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { pgStatsExample as example } from "../../stubs/commands/orchestrationPgStats";
import {
  databaseAction, databaseCapabilities, mysqlAction, pgForeignKeyAction, pgIndexesAction, pgStatsAction,
  readDatabaseCatalog, reviewDatabase, validPgStats, type PgStatsTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { discardStats, prepareStats, startStats, statsCatalog, statsHistory, type StatsScope } from "./postgresStats";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const owner = "subscriber";
const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const route = { mode: "settings" } as const;
const consent = { acceptApproximation: true, noBusinessAccess: true };
const scope = (): StatsScope => ({ binding: { ...binding }, owner, route, target: structuredClone(example) });
const catalog = (...targets: unknown[]) => ({ ...binding, status: "catalog", targets, route });
const preview = () => ({
  ...binding, status: "review", target: structuredClone(example), route, statsOwner: owner, review, expiresAtMs: Date.now() + 50000,
});
const started = () => ({
  ...binding, status: "started", statsTarget: example.targetRef, operationId, review, expiresAtMs: Date.now() + 80000,
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return prepareStats(scope());
};

beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.useRealTimers(); });

it("only offers the dedicated main plan and rejects each projected or write combination", () => {
  const capabilities = databaseCapabilities(["run.plan", pgStatsAction, pgForeignKeyAction], "main", { postgresStats: true });
  expect(capabilities).toEqual(["run.plan", pgStatsAction]);
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = {
    objective: "Estimate scale", projectId: "repo", baseRef: "main", leadAgent: "Codex", requestPostgresStats: true,
  };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", pgStatsAction]);
  const mixed: Partial<RunPlan>[] = [
    { requestPostgres: true }, { requestMysql: true }, { requestPostgresForeignKey: true }, { requestPostgresStats: false },
    { redisProjection: "keys" }, { indexAction: pgIndexesAction }, { requestModel: true }, { allowWrite: true },
    { leadAgent: "untrusted" }, { continuationOf: { runId: "r", createdAtMs: 10, generation: "qa" } },
  ];
  for (const patch of mixed) expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  for (const label of ["main", "detached"]) {
    const other = databaseCapabilities(capabilities, label, {
      postgresStats: label === "detached", postgresForeignKey: true, postgresMetadata: true, postgresIndexes: true,
    });
    expect(other).not.toContain(pgStatsAction);
    expect(planScope(plan, { ...ctx, capabilities: other })).toBeNull();
  }
});

it("keeps the initial file number equal to its heap OID and validates each independent namespace", () => {
  expect(validPgStats(example)).toBe(true);
  const stats = example.relationStats;
  expect(validPgStats({ ...example, schema: "dev", relationStats: { ...stats, namespaceOid: 18000 } })).toBe(true);
  expect(validPgStats({ ...example, schema: "dev" })).toBe(false);
  for (const key of Object.keys(stats)) {
    for (const value of [0, -1, 16383, 17000.2, 4294967296, Number.NaN, "17000", null]) {
      expect(validPgStats({ ...example, relationStats: { ...stats, [key]: value } })).toBe(false);
    }
  }
});

it("excludes extra columns, incompatible servers, system databases and unrecognized catalog properties", async () => {
  for (const patch of [
    { columns: ["x"] }, { columns: undefined }, { credentials: "withheld" }, { indexes: [] }, { foreignKey: null },
    { relationStats: { ...example.relationStats, pages: 0 } }, { targetRef: "0".repeat(64) }, { environment: "production" },
    { serverMajor: 17 }, { serverMajor: 13 }, { schema: "pg_catalog" }, { database: "postgres" }, { database: "template1" },
  ]) {
    invoke.mockResolvedValueOnce(catalog({ ...example, ...patch }));
    await expect(statsCatalog(binding)).rejects.toThrow();
  }
});

it("blocks aliasing readers, oversized lists and generic metadata approvals", async () => {
  const alias = { ...example, id: "second", targetRef: "a".repeat(64) };
  invoke.mockResolvedValueOnce(catalog(example, alias));
  await expect(statsCatalog(binding)).rejects.toThrow();
  const list = Array.from({ length: 33 }, (_, i) => ({
    ...example, id: "table_" + i, principal: "role_" + i, targetRef: (i + 1).toString(16).padStart(64, "0"),
  }));
  invoke.mockResolvedValueOnce(catalog(...list));
  await expect(statsCatalog(binding)).rejects.toThrow();
  invoke.mockResolvedValueOnce(catalog(...list.slice(1)));
  expect((await statsCatalog(binding)).targets).toHaveLength(32);
  for (const action of [databaseAction, mysqlAction, pgForeignKeyAction, pgIndexesAction] as const) {
    invoke.mockResolvedValueOnce(catalog(example));
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  await expect(reviewDatabase(binding, example, route)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(7);
});

it("checks the entire verified target, route, subscriber, lifetime and envelope before enabling consent", async () => {
  for (const patch of [
    { taskId: "T-142" }, { generation: "changed" }, { dispatchId: "other" }, { statsOwner: "other" },
    { review: "wrong" }, { expiresAtMs: Date.now() - 10 }, { expiresAtMs: Date.now() + 120000 },
    { route: { mode: "direct" } }, { route: { mode: "settings", url: "http://example.invalid" } },
    { target: { ...example, principal: "changed" } }, { target: { ...example, table: "different" } },
    { target: { ...example, relationStats: { ...example.relationStats, fileNode: 20000 } } },
    { estimatedRows: 42 },
  ]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...patch });
    await expect(prepareStats(scope())).rejects.toThrow();
  }
});

it("sends only the enrolled IDs and affirmative choices on the second round trip", async () => {
  const grant = await ticket();
  expect(Object.isFrozen(grant)).toBe(true);
  invoke.mockResolvedValueOnce(started());
  expect(await startStats(scope(), grant, consent)).toBe(operationId);
  expect(invoke.mock.calls.map(([, args]) => args.request)).toEqual([
    { ...binding, command: { type: "review", targetRef: example.targetRef, statsOwner: owner, route } },
    { ...binding, command: { type: "start", confirmed: true, review, acknowledgeRelationStats: {
      ...consent, confirmed: true, targetRef: example.targetRef, statsOwner: owner, database: example.database,
      schema: example.schema, table: example.table, relationStats: example.relationStats,
    } } },
  ]);
  await expect(startStats(scope(), grant, consent)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("burns the local decision on incomplete acknowledgement and refuses forged or expired tickets", async () => {
  vi.useFakeTimers();
  const original = await ticket();
  await expect(startStats(scope(), { ...original }, consent)).rejects.toThrow();
  vi.advanceTimersByTime(50100);
  await expect(startStats(scope(), original, consent)).rejects.toThrow();
  for (const patch of [{ noBusinessAccess: false }, { acceptApproximation: false }, { allowRead: true }]) {
    const invalid = await ticket();
    await expect(startStats(scope(), invalid, { ...consent, ...patch })).rejects.toThrow();
    await expect(startStats(scope(), invalid, consent)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("does not transfer approval to a new role, dispatch, subscriber, route or file node", async () => {
  const changed: PgStatsTarget = { ...example, relationStats: { ...example.relationStats, fileNode: 29008 } };
  const variants: Partial<StatsScope>[] = [
    { target: changed }, { target: { ...example, principal: "other" } }, { owner: "new" },
    { binding: { ...binding, dispatchId: "new" } }, { route: { mode: "custom", url: "http://different.invalid" } },
  ];
  for (const patch of variants) {
    const grant = await ticket();
    await expect(startStats({ ...scope(), ...patch }, grant, consent)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(variants.length);
});

it("binds an in-flight reply to the unmodified selection and allows explicit rejection only once", async () => {
  const mutable = scope();
  invoke.mockResolvedValueOnce(preview());
  const pending = prepareStats(mutable);
  mutable.target.relationStats.fileNode++;
  await expect(pending).rejects.toThrow();
  const grant = await ticket();
  invoke.mockResolvedValueOnce({ ...binding, status: "dismissed", review });
  await discardStats(grant);
  await discardStats(grant);
  await expect(startStats(scope(), grant, consent)).rejects.toThrow();
  expect(invoke.mock.calls[2][1].request.command).toEqual({ type: "dismiss", review });
  expect(invoke).toHaveBeenCalledTimes(3);
});

it("never retries a lost or substituted operation receipt", async () => {
  for (const patch of [
    { review: operationId }, { operationId: review }, { operationId: "wrong" }, { statsTarget: "a".repeat(64) },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 1000000 }, { raw: "untrusted" }, { taskId: "other" }, null,
  ]) {
    const grant = await ticket();
    if (patch) invoke.mockResolvedValueOnce({ ...started(), ...patch });
    else invoke.mockRejectedValueOnce(new Error());
    await expect(startStats(scope(), grant, consent)).rejects.toThrow();
    await expect(startStats(scope(), grant, consent)).rejects.toThrow();
  }
  expect(invoke).toHaveBeenCalledTimes(18);
});

it("accepts only bounded status metadata in reverse update order and rejects duplicate releases", async () => {
  const now = Date.now();
  const row = {
    operationId, dispatchId: binding.dispatchId, startedAtMs: now - 5000, updatedAtMs: now - 300, expiresAtMs: now + 50000, state: "ready",
  };
  const older = { ...row, updatedAtMs: now - 2000, operationId: review, state: "revoked" };
  const history = (...items: unknown[]) => ({ ...binding, status: "history", items });
  for (const invalid of [
    [older, row], [row, row], [{ ...row, estimatedRows: null }], [{ ...row, updatedAtMs: now + 60000 }],
    [{ ...row, updatedAtMs: now - 6000 }], [row, { ...older, state: "reading" }], [{ ...row, state: "consumedTwice" }],
  ]) {
    invoke.mockResolvedValueOnce(history(...invalid));
    await expect(statsHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(history(row, older));
  expect(await statsHistory(binding)).toEqual([row, older]);
});
