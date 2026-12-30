import { beforeEach, expect, it, vi } from "vitest";
import { hashFixture } from "../../stubs/commands/orchestrationRedisHash";
import {
  databaseCapabilities, decideDatabase, isPublicHash, readDatabaseCatalog, readDatabaseHistory, redisCountersAction,
  redisFlagAction, redisHashAction, redisKeysAction, reviewDatabase, startHashRead,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding = { generation: "test-generation", taskId: "T-141", dispatchId: "disp-141" };
const owner = "original-subscriber";
const route = { mode: "settings" } as const;
const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
const operationId = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
const pin = hashFixture.redis;
const config = pin.publicHash;
const catalog = (target: unknown) => ({ ...binding, status: "catalog", targets: [target], route });
const start = () => ({ ...binding, status: "started", review, operationId, expiresAtMs: Date.now() + 80000,
  publicHashTarget: hashFixture.targetRef });

beforeEach(() => {
  invoke.mockReset();
});

async function approved() {
  invoke.mockResolvedValueOnce(catalog(hashFixture));
  const [target] = (await readDatabaseCatalog(binding, redisHashAction)).targets;
  if (target.engine !== "redis" || !isPublicHash(target)) throw new Error("Expected a public hash");
  return target;
}

it("requires a dedicated main-window capability and refuses mixed plans or inherited capabilities", () => {
  const capabilities = databaseCapabilities(["run.plan", "redis.flag", "redis.counters"], "main", { redisHashFlags: true });
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = { objective: "check", projectId: "repo", baseRef: "main", leadAgent: "Codex", redisProjection: "hashFlags" };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", redisHashAction]);
  for (const patch of [{ requestRedisVersion: true }, { allowWrite: true }, { requestMysql: true },
    { redisProjection: "keys" as const }, { redisProjection: "boolean" as const }, { redisProjection: "counters" as const },
    { requestModel: true }, { continuationOf: { runId: "r", createdAtMs: 10, generation: "g" } }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
  for (const label of ["main", "other"]) {
    const other = databaseCapabilities(["run.plan", "redis.hashFlags"], label,
      { redisHashFlags: label === "other", redisCounters: true, redisKeys: true, redisFlag: true });
    expect(planScope(plan, { ...ctx, capabilities: other })).toBeNull();
  }
});

it("rejects old projections, a private or ambiguous hash and sensitive, repeated or malformed field names", async () => {
  for (const old of [redisKeysAction, redisFlagAction, redisCountersAction] as const) {
    invoke.mockResolvedValueOnce(catalog(hashFixture));
    await expect(readDatabaseCatalog(binding, old)).rejects.toThrow();
  }
  for (const patch of [
    { classification: "internal" }, { environment: "production" }, { principal: "root" },
    { principal: "preview" }, { principal: "default" }, { targetRef: "0".repeat(64) }, { credentialId: "never" },
  ]) {
    invoke.mockResolvedValueOnce(catalog({ ...hashFixture, ...patch }));
    await expect(readDatabaseCatalog(binding, redisHashAction)).rejects.toThrow();
  }
  for (const patch of [
    { projection: "boolean" }, { projection: "counters" }, { keys: ["public_flags:*"] }, { keys: ["ordinary:checkout"] },
    { keys: ["public_flags:checkout", "public_flags:other"] }, { keys: ["public_flags:email"] }, { keys: [] },
    { databaseIndex: 1 }, { runId: "0".repeat(40) }, { rootSha256: "0".repeat(64) }, { rootSha256: undefined },
    { publicHash: null }, { publicHash: { ...config, allFieldsPublic: false } }, { publicHash: { ...config, raw: "x" } },
    ...[[], ["x", "x"], ["password"], ["api_token"], ["*"], ["foo\r"], ["foo1"], ["my_user"], ["a".repeat(33)],
      Array.from("abcdefghi")].map((fields) => ({ publicHash: { ...config, fields } })),
  ]) {
    invoke.mockResolvedValueOnce(catalog({ ...hashFixture, redis: { ...pin, ...patch } }));
    await expect(readDatabaseCatalog(binding, redisHashAction)).rejects.toThrow();
  }
  const { classification: _, ...oldTarget } = hashFixture;
  invoke.mockResolvedValueOnce(catalog({ ...oldTarget, redis: { ...pin, projection: "boolean" } }));
  await expect(readDatabaseCatalog(binding, redisFlagAction)).rejects.toThrow();
});

it("binds review to the original owner, field order, transport, dispatch and exact target", async () => {
  const target = await approved();
  const reply = { ...binding, route, status: "review", review, target, expiresAtMs: Date.now() + 30000, hashOwner: owner };
  await expect(reviewDatabase(binding, target, route)).rejects.toThrow();
  await expect(reviewDatabase({ ...binding, dispatchId: null }, target, route, owner)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  for (const patch of [
    { target: { ...target, redis: { ...pin, publicHash: { ...config, fields: [...config.fields].reverse() } } } },
    { target: { ...target, redis: { ...pin, runId: "e".repeat(40) } } }, { route: { mode: "direct" } },
    { dispatchId: "disp-142" }, { hashOwner: "replacement" }, { hashOwner: undefined },
    { target: { ...target, principal: "another_reader" } }, { expiresAtMs: Date.now() - 1 },
  ]) {
    invoke.mockResolvedValueOnce({ ...reply, ...patch });
    await expect(reviewDatabase(binding, target, route, owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(reply);
  expect(await reviewDatabase(binding, target, route, owner)).toEqual({ review, expiresAtMs: reply.expiresAtMs });
});

it("refuses generic receipts, changed targets, duplicate delivery fields and unknown starts without a retry", async () => {
  const target = await approved();
  const { publicHashTarget: _, ...legacy } = start();
  for (const reply of [legacy, { ...start(), publicHashTarget: "a".repeat(64) }, { ...start(), taskId: "T-142" },
    { ...start(), review: operationId }, { ...start(), flags: [] }, { ...start(), expiresAtMs: Date.now() + 120000 }]) {
    invoke.mockResolvedValueOnce(reply);
    await expect(startHashRead(binding, review, owner, target)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(start());
  await expect(decideDatabase(binding, review, true)).rejects.toThrow();
  invoke.mockResolvedValueOnce(start());
  expect(await startHashRead(binding, review, owner, target)).toEqual(operationId);
  const now = Date.now();
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{
    state: "ready", operationId, dispatchId: binding.dispatchId, startedAtMs: now - 5000,
    updatedAtMs: now, expiresAtMs: now + 70000, flags: [],
  }] });
  await expect(readDatabaseHistory(binding)).rejects.toThrow();
  invoke.mockClear().mockRejectedValueOnce(new Error("lost"));
  await expect(startHashRead(binding, review, owner, target)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});
