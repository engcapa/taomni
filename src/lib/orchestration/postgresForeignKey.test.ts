import { beforeEach, expect, it, vi } from "vitest";
import { foreignKeyExample as target } from "../../stubs/commands/orchestrationForeignKey";
import {
  databaseAction, databaseCapabilities, mysqlAction, pgForeignKeyAction, pgIndexesAction, readDatabaseCatalog,
  reviewDatabase, validForeignKey, type ForeignKeyTarget,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { decideForeignKey, reviewForeignKey } from "./postgresForeignKey";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding = { generation: "test-generation", taskId: "T-141", dispatchId: "disp-141" };
const owner = "original-subscriber";
const route = { mode: "settings" } as const;
const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
const operationId = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
const pin = target.foreignKey;
const catalog = (...targets: unknown[]) => ({ ...binding, status: "catalog", targets, route });
const preview = () => ({ ...binding, status: "review", review, expiresAtMs: Date.now() + 50000,
  target: structuredClone(target), route, foreignKeyOwner: owner });
const started = () => ({ ...binding, status: "started", review, operationId,
  expiresAtMs: Date.now() + 80000, foreignKeyTarget: target.targetRef });
const approve = (row: ForeignKeyTarget) => decideForeignKey(binding, row, route, owner, review, true);

beforeEach(() => { invoke.mockReset(); });

async function approved() {
  const row = structuredClone(target);
  invoke.mockResolvedValueOnce(preview());
  expect((await reviewForeignKey(binding, row, route, owner)).review).toBe(review);
  return row;
}

it("requires a new main capability and an unmixed read-only plan", () => {
  const capabilities = databaseCapabilities(["run.plan", "db.postgres", pgIndexesAction], "main", { postgresForeignKey: true });
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = { objective: "Check mapping", projectId: "repo", baseRef: "main", leadAgent: "Codex", requestPostgresForeignKey: true };
  expect(capabilities).toEqual(["run.plan", pgForeignKeyAction]);
  expect(planScope(plan, ctx)).toEqual(["worktree:read", pgForeignKeyAction]);
  for (const patch of [
    { requestPostgres: true }, { allowWrite: true }, { requestMysql: true }, { requestModel: true }, { requestPostgresForeignKey: false },
    { redisProjection: "keys" as const }, { continuationOf: { runId: "r", createdAtMs: 10, generation: "g" } },
  ]) expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  expect(planScope({ ...plan, indexAction: pgIndexesAction }, ctx)).toBeNull();
  for (const label of ["main", "detached"]) {
    const other = databaseCapabilities(["run.plan", pgForeignKeyAction], label, {
      postgresForeignKey: label === "detached", postgresMetadata: true, postgresIndexes: true,
    });
    expect(planScope(plan, { ...ctx, capabilities: other })).toBeNull();
  }
});

it("refuses ordinary column or index actions and duplicate reader endpoints", async () => {
  for (const action of [databaseAction, pgIndexesAction, mysqlAction] as const) {
    invoke.mockResolvedValueOnce(catalog(target));
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(catalog(target, { ...target, id: "second", targetRef: "c".repeat(64) }));
  await expect(readDatabaseCatalog(binding, pgForeignKeyAction)).rejects.toThrow();
  await expect(reviewDatabase(binding, target, route)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(4);
});

it("accepts only two distinct ordinary PostgreSQL tables with an exact supported pin", async () => {
  for (const row of [
    { ...target, host: "https://host" }, { ...target, schema: "pg_catalog" }, { ...target, principal: "postgres" },
    { ...target, serverMajor: 17 }, { ...target, serverMajor: 13 }, { ...target, engine: "mysql" },
    { ...target, classification: "internal" }, { ...target, indexes: ["idx"] }, { ...target, foreignKey: null },
    { ...target, columns: ["one"] }, { ...target, columns: ["one", "one"] }, { ...target, targetRef: "0".repeat(64) },
  ]) {
    invoke.mockResolvedValueOnce(catalog(row));
    await expect(readDatabaseCatalog(binding, pgForeignKeyAction)).rejects.toThrow();
  }
  for (const patch of [
    { table: target.table }, { table: "public.palettes" }, { columns: ["bad", "bad"] }, { columns: ["bad", "*"] },
    { schema: "other" }, { targetOid: pin.sourceOid }, { sourceOid: 16383 }, { targetOid: 0.5 }, { constraintOid: 4294967296 },
    { constraintOid: "21002" }, { name: "Bad" }, { ddl: "wrong" },
  ]) {
    invoke.mockResolvedValueOnce(catalog({ ...target, foreignKey: { ...pin, ...patch } }));
    await expect(readDatabaseCatalog(binding, pgForeignKeyAction)).rejects.toThrow();
  }
  for (const n of [0, 1, 16, 17]) {
    const columns = Array.from({ length: n }, (_, i) => "name_" + i);
    expect(validForeignKey({ ...target, columns, foreignKey: { ...pin, columns } })).toBe(n > 0 && n <= 16);
  }
  invoke.mockResolvedValueOnce(catalog(target));
  expect((await readDatabaseCatalog(binding, pgForeignKeyAction)).targets).toEqual([target]);
});

it("requires identical endpoint, role, user, route, catalog order and both sides in the review", async () => {
  const row = structuredClone(target);
  for (const patch of [
    { foreignKeyOwner: "other" }, { generation: "other" }, { route: { mode: "direct" } },
    { expiresAtMs: Date.now() - 5 }, { expiresAtMs: Date.now() + 78000 }, { extra: "unexpected" },
    { target: { ...target, host: "other.test" } }, { target: { ...target, principal: "other" } },
    { target: { ...target, columns: [...target.columns].reverse() } },
    { target: { ...target, foreignKey: { ...pin, columns: [...pin.columns].reverse() } } },
    { target: { ...target, foreignKey: { ...pin, constraintOid: 30000 } } },
    { target: { ...target, foreignKey: { ...pin, table: "other" } } },
  ]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...patch });
    await expect(reviewForeignKey(binding, row, route, owner)).rejects.toThrow();
    await expect(approve(row)).rejects.toThrow();
  }
  await expect(reviewForeignKey(binding, target, { mode: "custom", url: "http://a:b@localhost:3000" }, owner)).rejects.toThrow();
  await expect(reviewForeignKey(binding, target, route, "")).rejects.toThrow();
});

it("rejects replacement of a current decision during an earlier asynchronous review", async () => {
  let resolve!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  const first = reviewForeignKey(binding, target, route, owner);
  invoke.mockResolvedValueOnce(preview());
  await reviewForeignKey(binding, target, route, owner);
  resolve(preview());
  await expect(first).rejects.toThrow();
  invoke.mockResolvedValueOnce(started());
  expect(await approve(target)).toBe(operationId);
  await expect(approve(target)).rejects.toThrow();
});

it("requires the original subscriber and unaltered target throughout consent and start", async () => {
  for (const change of ["owner", "route", "binding", "pin", "clone"]) {
    const row = await approved();
    if (change === "pin") row.foreignKey.columns.reverse();
    await expect(decideForeignKey(change === "binding" ? { ...binding, dispatchId: "other" } : binding,
      change === "clone" ? structuredClone(row) : row, change === "route" ? { mode: "direct" } : route,
      change === "owner" ? "other" : owner, review, true)).rejects.toThrow();
  }
  const current = await approved();
  invoke.mockImplementationOnce(async () => {
    current.foreignKey.constraintOid++;
    return started();
  });
  await expect(approve(current)).rejects.toThrow();
});

it("acknowledges each ordered pair explicitly and dismisses without invoking a read", async () => {
  const rejected = await approved();
  invoke.mockResolvedValueOnce({ ...binding, status: "dismissed", review });
  await decideForeignKey(binding, rejected, route, owner, review, false);
  await expect(approve(rejected)).rejects.toThrow();
  expect(invoke.mock.calls[1][1].request.command).toEqual({ type: "dismiss", review });
  const row = await approved();
  invoke.mockResolvedValueOnce(started());
  expect(await approve(row)).toBe(operationId);
  expect(invoke.mock.calls[3][1]).toEqual({ request: { ...binding, command: {
    type: "start", review, confirmed: true, acknowledgeForeignKey: {
      confirmed: true, bothTables: true, targetRef: row.targetRef, foreignKeyOwner: owner,
      schema: row.schema, table: row.table, columns: row.columns, foreignKey: pin,
    },
  } } });
});

it("never retries an ambiguous or mismatched start receipt", async () => {
  for (const patch of [
    { operationId: review }, { review: operationId }, { dispatchId: "other" }, { foreignKeyTarget: "9".repeat(64) },
    { pairs: [] }, { expiresAtMs: Date.now() + 120000 }, { expiresAtMs: Date.now() - 10 }, { status: "ready" },
  ]) {
    const row = await approved();
    invoke.mockResolvedValueOnce({ ...started(), ...patch });
    await expect(approve(row)).rejects.toThrow();
    await expect(approve(row)).rejects.toThrow();
  }
  const lost = await approved();
  invoke.mockRejectedValueOnce(new Error("lost"));
  await expect(approve(lost)).rejects.toThrow();
  const count = invoke.mock.calls.length;
  await expect(approve(lost)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(count);
});
