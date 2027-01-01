import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { scoreFixture as example } from "../../stubs/commands/orchestrationRedisScores";
import { setFixture } from "../../stubs/commands/orchestrationRedisSet";
import {
  databaseCapabilities, readDatabaseCatalog, readDatabaseHistory, redisFlagAction, redisSetAction, redisHashAction,
  redisScoresAction, redisCountersAction, redisKeysAction, reviewDatabase, validPublicScores,
  type DatabaseTarget,
} from "./databaseSession";
import { redisScores as service, type RedisScoresScope } from "./redisScores";
import { planScope, type RunPlan } from "./runPlan";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "subscriber-a";
const route = { mode: "settings" } as const;
const review = "8a94ee68-6ff2-4135-b29e-a86c9a46c972";
const operationId = "5c594f33-5e21-4af0-a146-c1df33163bf9";
const checks = { exactAuthority: true, exactProjection: true, approvedNames: ["cedar", "alder", "elm"] };
const submitted = (kind: string) => invoke.mock.calls.filter(([, data]) => data.request.command.type === kind)
  .map(([, data]) => data.request.command);
const source = (): RedisScoresScope => ({
  binding: { ...binding }, owner, route: { ...route }, target: structuredClone(example),
});
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const preview = () => ({
  ...binding, route, status: "review", review, scoreOwner: owner, target: structuredClone(example), expiresAtMs: Date.now() + 50000,
});
const opening = () => ({
  ...binding, review, operationId, status: "started", publicScoresTarget: example.targetRef, expiresAtMs: Date.now() + 80000,
});
function ticket() {
  invoke.mockResolvedValueOnce(preview());
  return service.prepare(source());
}

beforeEach(() => { invoke.mockReset(); });
afterEach(() => { vi.restoreAllMocks(); });

it("requires a separate capability and an exclusive root read plan on the original main window", () => {
  const all = ["run.plan", "redis.setMembers", "redis.publicScores", "redis.hashFlags", "redis.counters"];
  const capabilities = databaseCapabilities(all, "main", { redisPublicScores: true });
  expect(capabilities).toEqual(["run.plan", "redis.publicScores"]);
  const ctx = { capabilities, windowLabel: "main", acpV2Peer: null, ptyPresets: [] };
  const plan: RunPlan = { projectId: "repo", baseRef: "main", objective: "Review scores", leadAgent: "Codex", redisProjection: "publicScores" };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", redisScoresAction]);
  for (const projection of ["keys", "counters", "boolean", "hashFlags", "setMembers"] as const) {
    expect(planScope({ ...plan, redisProjection: projection }, ctx)).toBeNull();
  }
  for (const extra of [{ requestRedisVersion: true }, { requestPostgres: true }, { requestHbaseFlags: true },
    { allowWrite: true }, { requestModel: true }, { requestDirectory: true }, { leadAgent: "Taomni Built-in" }]) {
    expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  }
  expect(planScope(plan, { ...ctx, windowLabel: "detached" })).toBeNull();
  expect(planScope(plan, { ...ctx, capabilities: ["run.plan", "redis.setMembers"] })).toBeNull();
  expect(databaseCapabilities(all, "other", { redisPublicScores: true })).toEqual(["run.plan"]);
  expect(databaseCapabilities(all, "main", { redisHashFlags: true })).toEqual(["run.plan", "redis.hashFlags"]);
});

it("verifies public identity, disjoint names, pinned instance and single exact key", () => {
  expect(validPublicScores(example)).toBe(true);
  expect(validPublicScores(setFixture as DatabaseTarget)).toBe(false);
  const pin = example.redis;
  for (const edit of [
    { environment: "production" }, { host: "cedar.test" }, { id: "cedar" }, { classification: "internal" },
    { principal: "admin" }, { principal: "win_preview" }, { principal: "elm" }, { principal: "default" },
    { targetRef: "0".repeat(64) }, { serverMajor: 8 }, { value: 1 }, { credentialId: "private" },
  ]) expect(validPublicScores({ ...example, ...edit } as DatabaseTarget)).toBe(false);
  for (const edit of [
    { databaseIndex: 1 }, { runId: "0".repeat(40) }, { runId: "A".repeat(40) }, { publicScores: null },
    { rootSha256: undefined }, { rootSha256: "0".repeat(64) }, { serverVersion: "7a0.15" }, { serverVersion: "7.0.15\n" },
    { keys: ["public_scores:builds:*"] }, { keys: ["public_scores:cedar"] }, { keys: ["public_set:builds"] },
    { keys: ["public_scores:builds", "public_scores:more"] }, { publicSet: null }, { publicHash: {} },
    { projection: "setMembers" }, { projection: "boolean" }, { projection: "keys" },
  ]) expect(validPublicScores({ ...example, redis: { ...pin, ...edit } } as DatabaseTarget)).toBe(false);
});

it("rejects ambiguous aliases, sparse selections, private names and unregistered fields", () => {
  const config = example.redis.publicScores;
  const valid = (members: unknown[], extra: object = {}) => validPublicScores({
    ...example, redis: { ...example.redis, publicScores: { ...config, members, ...extra } },
  } as DatabaseTarget);
  expect(valid(config.members.slice(0, 1))).toBe(true);
  const eight = Array.from("abcdefgh", (letter) => ({ name: "source_" + letter, alias: "alias_" + letter }));
  expect(valid(eight)).toBe(true);
  expect(valid([...eight, { name: "other", alias: "ninth" }])).toBe(false);
  for (const extra of [{ allScoresPublic: false }, { value: 23 }, { score: true }]) {
    expect(valid(config.members, extra)).toBe(false);
  }
  expect(valid([{ name: "test", alias: "ninth_v" }])).toBe(true);
  for (const word of ["", "cedar", "builds", "linux_fast", "role", "private", "score_reader", "ip_address", "user",
    "hourly_pay", "one_two_three_four_five", "One", "a".repeat(33), "line\n", "a0", "entry_name:other"]) {
    expect(valid([...config.members, { name: "other", alias: word }])).toBe(false);
    expect(valid([...config.members, { name: word, alias: "other" }])).toBe(false);
  }
  for (const rows of [[], Array(1), [null], [{ name: "red", alias: "red" }], [{ name: "red", alias: "blue", key: "bad" }]]) {
    expect(valid(rows)).toBe(false);
  }
});

it("does not treat an old projection or same principal aliases as a second safe registration", async () => {
  invoke.mockResolvedValueOnce(catalog(example));
  expect(await service.list(binding)).toEqual({ targets: [example], route });
  const next = { ...example, id: "other", targetRef: "1".repeat(64) };
  for (const targets of [
    [example, example], [example, next], [example, { ...next, host: "other.invalid" }],
    [example, { ...next, redis: { ...example.redis, runId: "c".repeat(40) } }],
    [setFixture], [example, setFixture], [example, { ...example, principal: "another" }],
    [example, { ...next, environment: "production" }], [],
  ]) {
    invoke.mockResolvedValueOnce(catalog(...targets));
    await expect(service.list(binding)).rejects.toThrow();
  }
  for (const old of [redisKeysAction, redisSetAction, redisHashAction, redisCountersAction, redisFlagAction] as const) {
    invoke.mockResolvedValueOnce(catalog(example));
    await expect(readDatabaseCatalog(binding, old)).rejects.toThrow();
  }
  const count = invoke.mock.calls.length;
  await expect(reviewDatabase(binding, example, route)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(count);
});

it("pins original generation, dispatch, route and every approved pair before issuing a ticket", async () => {
  const other = source().target;
  other.redis.publicScores.members.reverse();
  for (const change of [
    { status: "readerTokenRequired" }, { review: "ref" }, { scoreOwner: "replacement" }, { target: other },
    { taskId: "t2" }, { generation: "other" }, { dispatchId: "d2" }, { route: { mode: "direct" } },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 120000 }, { member: "added" },
  ]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...change });
    await expect(service.prepare(source())).rejects.toThrow();
  }
  expect(submitted("start")).toHaveLength(0);
});

it("cannot start with incomplete or reordered checks, and consumes every attempted ticket", async () => {
  for (const change of [
    { exactAuthority: false }, { exactProjection: false }, { approvedNames: undefined }, { approvedNames: ["cedar"] },
    { approvedNames: ["elm", "alder", "cedar"] }, { approvedNames: ["cedar", "elm", "elm"] },
    { approvedNames: ["linux_fast", "mac_stable", "win_preview"] }, { approvedNames: [...checks.approvedNames, "oak"] },
    { decided: true },
  ]) {
    const picked = await ticket();
    await expect(service.start(source(), picked, { ...checks, ...change })).rejects.toThrow();
    await expect(service.start(source(), picked, checks)).rejects.toThrow();
  }
  expect(submitted("start")).toHaveLength(0);
});

it("rejects every source change between review and approval even with the previous reference", async () => {
  for (const key of ["owner", "route", "task", "dispatch", "name", "alias", "version", "root", "instance", "order", "role"]) {
    const picked = await ticket();
    const row = source();
    const r = row.target.redis;
    if (key === "owner") row.owner = "another";
    if (key === "route") row.route = { mode: "direct" };
    if (key === "task") row.binding.taskId = "t2";
    if (key === "dispatch") row.binding.dispatchId = "disp-2";
    if (key === "name") r.publicScores.members[0].name = "new_name";
    if (key === "alias") r.publicScores.members[1].alias = "birch";
    if (key === "order") r.publicScores.members.reverse();
    if (key === "instance") r.runId = "e".repeat(40);
    if (key === "version") r.serverVersion = "7.2.1";
    if (key === "root") r.rootSha256 = "d".repeat(64);
    if (key === "role") row.target.principal = "other_reader";
    await expect(service.start(row, picked, checks)).rejects.toThrow();
  }
  expect(submitted("start")).toHaveLength(0);
});

it("starts once with the exact sorted-set evidence and no client-provided score", async () => {
  const picked = await ticket();
  invoke.mockResolvedValueOnce(opening());
  await expect(service.start(source(), { ...picked }, checks)).rejects.toThrow();
  const started = service.start(source(), picked, checks);
  await expect(service.start(source(), picked, checks)).rejects.toThrow();
  expect(await started).toBe(operationId);
  expect(submitted("review")).toEqual([{ type: "review", targetRef: example.targetRef, route, scoreOwner: owner }]);
  expect(submitted("start")).toEqual([{
    type: "start", confirmed: true, review, acknowledgePublicScores: {
      confirmed: true, aliasesOnly: true, allScoresPublic: true, scoreOwner: owner,
      key: example.redis.keys[0], targetRef: example.targetRef, members: example.redis.publicScores.members,
    },
  }]);
});

it("burns a stale, dismissed or expired review without issuing a read", async () => {
  const first = await ticket();
  invoke.mockResolvedValueOnce({ ...binding, status: "dismissed", review });
  await service.discard(first);
  await service.discard(first);
  await expect(service.start(source(), first, checks)).rejects.toThrow();
  expect(submitted("dismiss")).toEqual([{ type: "dismiss", review }]);
  const expired = await ticket();
  vi.spyOn(Date, "now").mockReturnValue(expired.expiresAtMs);
  await expect(service.start(source(), expired, checks)).rejects.toThrow();
  expect(submitted("start")).toHaveLength(0);
});

it("rejects malformed or late openings, never resubmits on lost receipt", async () => {
  for (const change of [
    { status: "ready" }, { review: operationId }, { operationId: review }, { operationId: "x" },
    { publicScoresTarget: "6".repeat(64) }, { sessionId: "other" }, { alias: "cedar" },
    { expiresAtMs: 0 }, { expiresAtMs: Date.now() + 130000 }, { generation: "late" },
  ]) {
    const picked = await ticket();
    invoke.mockResolvedValueOnce({ ...opening(), ...change });
    await expect(service.start(source(), picked, checks)).rejects.toThrow();
    await expect(service.start(source(), picked, checks)).rejects.toThrow();
  }
  const picked = await ticket();
  invoke.mockRejectedValueOnce(new Error());
  await expect(service.start(source(), picked, checks)).rejects.toThrow();
  await expect(service.start(source(), picked, checks)).rejects.toThrow();
  expect(submitted("start")).toHaveLength(11);
});

it("discards a late in-flight opening after a replacement alias and preserves the submitted mapping", async () => {
  const selected = source();
  const picked = await ticket();
  invoke.mockImplementationOnce(async () => {
    selected.target.redis.publicScores.members[0].alias = "birch";
    return opening();
  });
  await expect(service.start(selected, picked, checks)).rejects.toThrow();
  expect(submitted("start")[0].acknowledgePublicScores.members).toEqual(example.redis.publicScores.members);
});

it("accepts public receipt status only, blocking member or score material in history", async () => {
  const row = { startedAtMs: 100, updatedAtMs: 150, expiresAtMs: 90100, dispatchId: binding.dispatchId, operationId, state: "revoked" };
  for (const extra of [{ alias: "one" }, { key: "k" }, { members: [] }, { scores: [] }, { scoreOwner: owner }]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ ...row, ...extra }] });
    await expect(readDatabaseHistory(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [row] });
  expect(await readDatabaseHistory(binding)).toEqual([row]);
});

it("pins a new score receipt to its own deadline and rejects reuse of a known operation", async () => {
  const prior = await ticket();
  const now = Date.now();
  const old = { operationId, dispatchId: "past", state: "consumed" as const, startedAtMs: now - 130000,
    updatedAtMs: now - 120000, expiresAtMs: now - 42000 };
  invoke.mockResolvedValueOnce(opening());
  await expect(service.startReceipt(source(), prior, checks, [old])).rejects.toThrow();
  await expect(service.startReceipt(source(), prior, checks, [])).rejects.toThrow();
  const fresh = await ticket();
  const receipt = opening();
  invoke.mockResolvedValueOnce(receipt);
  const accepted = await service.startReceipt(source(), fresh, checks, []);
  expect(accepted).toEqual({ operationId, dispatchId: binding.dispatchId, notBeforeMs: expect.any(Number),
    expiresAtMs: receipt.expiresAtMs });
  expect(accepted.notBeforeMs).toBeGreaterThanOrEqual(now);
  expect(submitted("start")).toHaveLength(2);
});
