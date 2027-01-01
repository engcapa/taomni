import { beforeEach, expect, it, vi } from "vitest";
import { setFixture as target } from "../../stubs/commands/orchestrationRedisSet";
import { hashFixture } from "../../stubs/commands/orchestrationRedisHash";
import {
  databaseCapabilities, decideDatabase, readDatabaseCatalog, readDatabaseHistory,
  redisFlagAction, redisCountersAction, redisKeysAction, redisHashAction, redisSetAction,
  reviewDatabase, validSetTarget, type PublicSetTarget,
} from "./databaseSession";
import { reviewSet, decideSet, startSetReceipt } from "./redisMembership";
import { createSelectionReceipts } from "./catalogSelection";
import { planScope, type RunPlan } from "./runPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const binding = { generation: "test-generation", taskId: "T-141", dispatchId: "disp-141" };
const owner = "original-subscriber";
const route = { mode: "settings" } as const;
const review = "430bd130-fa2f-4561-8e1f-a4bdc35f1252";
const operationId = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
const pin = target.redis;
const spec = pin.publicSet;
const catalog = (...targets: unknown[]) => ({ ...binding, status: "catalog", targets, route });
const preview = () => ({ ...binding, status: "review", review, expiresAtMs: Date.now() + 50_000,
  target: structuredClone(target), route, setOwner: owner });
const started = () => ({ ...binding, status: "started", review, operationId,
  expiresAtMs: Date.now() + 80_000, publicSetTarget: target.targetRef });
const promise = (row: PublicSetTarget) => decideSet(binding, row, route, owner, review, true);

beforeEach(() => { invoke.mockReset(); });

async function choose() {
  invoke.mockResolvedValueOnce(catalog(structuredClone(target)));
  const [row] = (await readDatabaseCatalog(binding, redisSetAction)).targets;
  if (!validSetTarget(row)) throw new Error();
  return row;
}
async function approved() {
  const row = await choose();
  invoke.mockResolvedValueOnce(preview());
  const ticket = await reviewSet(binding, row, route, owner);
  expect(ticket.review).toBe(review);
  return row;
}

it("requires the set-specific main capability and exactly one read-only task", () => {
  const capabilities = databaseCapabilities(["run.plan", "redis.flag", "redis.hashFlags"], "main", { redisSetMembers: true });
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  const plan: RunPlan = { objective: "Public options", projectId: "repo", baseRef: "main", leadAgent: "Codex", redisProjection: "setMembers" };
  expect(capabilities).toEqual(["run.plan", "redis.setMembers"]);
  expect(planScope(plan, ctx)).toEqual(["worktree:read", redisSetAction]);
  for (const patch of [{ requestRedisVersion: true }, { allowWrite: true }, { requestMysql: true }, { requestModel: true },
    { redisProjection: "hashFlags" as const }, { redisProjection: "boolean" as const }, { redisProjection: "counters" as const },
    { redisProjection: "keys" as const }, { continuationOf: { runId: "r", createdAtMs: 10, generation: "g" } }]) {
    expect(planScope({ ...plan, ...patch }, ctx)).toBeNull();
  }
  for (const label of ["main", "detached"]) {
    const other = databaseCapabilities(["run.plan", "redis.setMembers"], label,
      { redisSetMembers: label === "detached", redisHashFlags: true, redisCounters: true, redisKeys: true, redisFlag: true });
    expect(planScope(plan, { ...ctx, capabilities: other })).toBeNull();
  }
});

it("rejects cross-projection catalogs, reader aliases, unsupported versions, private and ambiguous fields", async () => {
  for (const action of [redisKeysAction, redisFlagAction, redisCountersAction, redisHashAction] as const) {
    invoke.mockResolvedValueOnce(catalog(target));
    await expect(readDatabaseCatalog(binding, action)).rejects.toThrow();
  }
  const alias = { ...target, id: "other", targetRef: "d".repeat(64) };
  for (const other of [alias, { ...alias, host: "alias.invalid" }, { ...alias, redis: { ...pin, runId: "7".repeat(40) } }]) {
    invoke.mockResolvedValueOnce(catalog(target, other));
    await expect(readDatabaseCatalog(binding, redisSetAction)).rejects.toThrow();
  }
  for (const row of [hashFixture, { ...target, classification: "internal" }, { ...target, principal: "root" },
    { ...target, engine: "mysql" }, { ...target, targetRef: "0".repeat(64) }, { ...target, principal: "standard" },
    { ...target, principal: "superuser" }, { ...target, environment: "production" }, { ...target, sessionId: "other" }]) {
    invoke.mockResolvedValueOnce(catalog(row));
    await expect(readDatabaseCatalog(binding, redisSetAction)).rejects.toThrow();
  }
  for (const patch of [{ projection: "hashFlags" }, { projection: "keys" }, { projection: "counters" },
    { databaseIndex: 1 }, { serverVersion: "8.0.1" }, { runId: "0".repeat(40) }, { rootSha256: "0".repeat(64) },
    { rootSha256: undefined }, { keys: [] }, { keys: ["public_set:shipping", "public_set:other"] },
    { keys: ["public_set:*"] }, { keys: ["public_flags:shipping"] }, { keys: ["public_set:role"] },
    { publicSet: null }, { publicHash: hashFixture.redis.publicHash }, { publicSet: { ...spec, allMembersPublic: false } },
    { publicSet: { ...spec, raw: true } }]) {
    invoke.mockResolvedValueOnce(catalog({ ...target, redis: { ...pin, ...patch } }));
    await expect(readDatabaseCatalog(binding, redisSetAction)).rejects.toThrow();
  }
});

it("allows one to eight non-sensitive enum labels in their exact registered order", async () => {
  for (const members of [["a"], [..."abcdefgh"]]) {
    invoke.mockResolvedValueOnce(catalog({ ...target, redis: { ...pin, publicSet: { ...spec, members } } }));
    expect((await readDatabaseCatalog(binding, redisSetAction)).targets).toHaveLength(1);
  }
  for (const members of [[], [..."abcdefghi"], ["pickup", "pickup"], ["new_cart", "admin"], ["x".repeat(33)],
    ["my_user"], ["service_account"], ["tenant"], ["x__x"], ["child:*"], ["api_token"], ["key"], ["UPPER"],
    ["secret"], ["otp"], ["team_role"], ["profile"], ["pin"], ["production"], ["x2"], ["a_b_c_d_e"], ["a\nb"]]) {
    invoke.mockResolvedValueOnce(catalog({ ...target, redis: { ...pin, publicSet: { ...spec, members } } }));
    await expect(readDatabaseCatalog(binding, redisSetAction)).rejects.toThrow();
  }
});

it("binds one member decision to the exact subscription and route and sends only the declared names", async () => {
  const row = await choose();
  invoke.mockClear();
  await expect(reviewDatabase(binding, row, route, owner)).rejects.toThrow();
  await expect(reviewSet(binding, row, route, "")).rejects.toThrow();
  await expect(reviewSet({ ...binding, dispatchId: null }, row, route, owner)).rejects.toThrow();
  await expect(promise(row)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce(preview());
  const reviewTicket = await reviewSet(binding, row, route, owner);
  expect(reviewTicket).toMatchObject({ review, hostChanged: false });
  expect(invoke).toHaveBeenLastCalledWith("orchestration_database_session", { request: { ...binding,
    command: { type: "review", targetRef: target.targetRef, route, setOwner: owner },
  } });
  invoke.mockResolvedValueOnce(started());
  expect(await promise(row)).toBe(operationId);
  expect(invoke).toHaveBeenLastCalledWith("orchestration_database_session", { request: { ...binding,
    command: { type: "start", review, confirmed: true, acknowledgePublicSet: {
      confirmed: true, allMembersPublic: true, setOwner: owner, targetRef: target.targetRef,
      key: pin.keys[0], members: ["standard", "express", "pickup"],
    } },
  } });
  await expect(promise(row)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(2);
});

it("rejects changed owner and target replies, even when the reference or key is unchanged", async () => {
  const row = await choose();
  for (const patch of [{ setOwner: "other" }, { route: { mode: "direct" } }, { dispatchId: "new" },
    { review: "invalid" }, { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 120_000 },
    { target: { ...target, host: "alias.invalid" } },
    { target: { ...target, redis: { ...pin, publicSet: { ...spec, members: [...spec.members].reverse() } } } },
    { target: { ...target, redis: { ...pin, databaseIndex: 1 } } }, { hashOwner: owner }]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...patch });
    await expect(reviewSet(binding, row, route, owner)).rejects.toThrow();
    await expect(promise(row)).rejects.toThrow();
  }
  const changed = await approved();
  changed.redis.publicSet.members.reverse();
  await expect(promise(changed)).rejects.toThrow();
  changed.redis.publicSet.members.reverse();
  await expect(promise(changed)).rejects.toThrow();
  await expect(decideSet(binding, await approved(), { mode: "direct" }, owner, review, true)).rejects.toThrow();
  await expect(decideSet(binding, await approved(), route, "foreign", review, true)).rejects.toThrow();
});

it("consumes a dropped, dismissed, late or mismatched one-time decision even when its acknowledgment is lost", async () => {
  const row = await approved();
  invoke.mockResolvedValueOnce({ ...binding, status: "dismissed", review });
  expect(await decideSet(binding, row, route, owner, review, false)).toBeUndefined();
  await expect(promise(row)).rejects.toThrow();
  for (const patch of [{ publicSetTarget: "a".repeat(64) }, { publicHashTarget: target.targetRef },
    { operationId: review }, { review: operationId }, { members: [] }, { status: "ready" },
    { expiresAtMs: Date.now() + 120_000 }, { expiresAtMs: Date.now() - 10 }, { taskId: "T-142" }]) {
    const current = await approved();
    invoke.mockResolvedValueOnce({ ...started(), ...patch });
    await expect(promise(current)).rejects.toThrow();
    await expect(promise(current)).rejects.toThrow();
  }
  const current = await approved();
  invoke.mockClear().mockRejectedValueOnce(new Error("lost receipt"));
  await expect(promise(current)).rejects.toThrow();
  await expect(promise(current)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
  invoke.mockResolvedValueOnce(started());
  await expect(decideDatabase(binding, review, true)).rejects.toThrow();
});

it("never accepts membership values, key labels or duplicated ready states on general history", async () => {
  const now = Date.now();
  const record = { operationId, state: "ready", dispatchId: binding.dispatchId,
    startedAtMs: now - 1000, updatedAtMs: now, expiresAtMs: now + 60000 };
  for (const items of [[{ ...record, members: [] }], [{ ...record, key: pin.keys[0] }], [record, record],
    [record, { ...record, operationId: review }]]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items });
    await expect(readDatabaseHistory(binding)).rejects.toThrow();
  }
});

it("does not accept a late preview over a newer owner decision or release on another dispatch", async () => {
  const row = await choose();
  let finish!: (value: unknown) => void;
  invoke.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const first = reviewSet(binding, row, route, owner);
  const ownerTwo = "replacement";
  const direct = { mode: "direct" } as const;
  const later = { ...preview(), setOwner: ownerTwo, route: direct, review: operationId };
  invoke.mockResolvedValueOnce(later);
  const second = await reviewSet(binding, row, direct, ownerTwo);
  expect(second.review).toBe(operationId);
  finish(preview());
  await expect(first).rejects.toThrow();
  const count = invoke.mock.calls.length;
  await expect(promise(row)).rejects.toThrow();
  await expect(decideSet({ ...binding, dispatchId: "disp-142" }, row, direct, ownerTwo, operationId, true)).rejects.toThrow();
  await expect(decideSet(binding, row, direct, ownerTwo, operationId, true)).rejects.toThrow();
  expect(invoke.mock.calls.length).toBe(count);
});

it("rejects expired approvals and unexpected proxy changes before opening any connection", async () => {
  const row = await approved();
  const count = invoke.mock.calls.length;
  const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 65_000);
  try { await expect(promise(row)).rejects.toThrow(); } finally { clock.mockRestore(); }
  await expect(promise(row)).rejects.toThrow();
  await expect(reviewSet(binding, row, { mode: "custom", url: "http://u:p@proxy.invalid:3128" }, owner)).rejects.toThrow();
  expect(invoke.mock.calls.length).toBe(count);
  const proxy = { mode: "custom", url: "socks5h://localhost:1080" } as const;
  invoke.mockResolvedValueOnce({ ...preview(), route: proxy });
  await reviewSet(binding, row, proxy, owner);
  await expect(decideSet(binding, row, { ...proxy, url: "socks5h://elsewhere:1080" }, owner, review, true)).rejects.toThrow();
  expect(invoke.mock.calls.length).toBe(count + 1);
});

it("pins the Redis set operation to its dispatch and first receipt time, and refuses known operation IDs", async () => {
  const session = createSelectionReceipts();
  const now = Date.now();
  const older = { operationId, state: "unconfirmed", dispatchId: "previous",
    startedAtMs: now - 5000, updatedAtMs: now - 4000, expiresAtMs: now + 60_000 };
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [older] });
  await session.history(binding);
  const first = await approved();
  invoke.mockResolvedValueOnce(started());
  await expect(session.start((previous) => startSetReceipt(binding, first, route, owner, review, previous))).rejects.toThrow();
  await expect(promise(first)).rejects.toThrow();
  const second = await approved();
  const next = { ...started(), operationId: "d9ea09ee-12c5-4c29-b891-eac320d345cf" };
  invoke.mockResolvedValueOnce(next);
  expect(await session.start((previous) => startSetReceipt(binding, second, route, owner, review, previous))).toBe(next.operationId);
  const beginning = Date.now();
  const row = { operationId: next.operationId, dispatchId: binding.dispatchId, state: "reading",
    startedAtMs: beginning, updatedAtMs: beginning, expiresAtMs: next.expiresAtMs };
  for (const patch of [{ startedAtMs: now - 1000 }, { expiresAtMs: row.expiresAtMs - 1 },
    { dispatchId: "other" }, { operationId: review }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ ...row, ...patch }, older] });
    await expect(session.history(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [row, older] });
  expect(await session.history(binding)).toEqual([row, older]);
  expect(invoke.mock.calls.filter(([, { request }]) => request.command.type === "start")).toHaveLength(2);
});

it("allows stopping a Redis set read after expiry and rejects re-publication during cancellation", async () => {
  const session = createSelectionReceipts();
  const now = Date.now();
  const row = { operationId, dispatchId: binding.dispatchId, state: "reading",
    startedAtMs: now - 4000, updatedAtMs: now - 4000, expiresAtMs: now - 500 };
  const report = (state: string, updatedAtMs: number) => {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ ...row, state, updatedAtMs }] });
    return session.history(binding);
  };
  await report("reading", row.startedAtMs);
  invoke.mockResolvedValueOnce({ ...binding, status: "cancelling", operationId });
  await session.cancel(binding, operationId);
  await expect(report("ready", now - 2000)).rejects.toThrow();
  await report("cancelling", now - 1900);
  await expect(report("consumed", now - 1800)).rejects.toThrow();
  await expect(report("reading", now - 1700)).rejects.toThrow();
  expect((await report("unconfirmed", now))[0].state).toBe("unconfirmed");
  await expect(session.cancel(binding, operationId)).rejects.toThrow();
  expect(invoke.mock.calls.filter(([, { request }]) => request.command.type === "cancel")).toHaveLength(1);
});
