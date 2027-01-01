import { beforeEach, expect, it, vi } from "vitest";
import { objectPathsExample as example } from "../../stubs/commands/orchestrationObjectPaths";
import {
  databaseCapabilities, objectFieldsAction, objectPathsAction, objectListAction, objectSizeAction, objectVerifyAction,
} from "./databaseSession";
import { planScope, type RunPlan } from "./runPlan";
import { readStorageCatalog, reviewStorage, validObjectPaths, type ObjectTarget } from "./storageSession";
import { createObjectPathSession, objectPaths as service } from "./objectPaths";
import { validPaths, type ObjectPath } from "./objectPathPolicy";
import { checkedCatalogHistory } from "./catalogReceipts";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const binding = { generation: "qa", taskId: "T-141", dispatchId: "disp-141" };
const owner = "main-subscriber";
const route = { mode: "settings" } as const;
const review = "73147966-8832-4bbd-971f-3155fb16ac17";
const operationId = "85aa51b6-f8e9-4541-be4c-1ace6b1f050b";
const source = () => ({ binding: { ...binding }, owner, route: { ...route }, target: structuredClone(example) });
const checks = { exactAuthority: true, exactProjection: true, approvedNames: ["available_units", "build_ready"] };
const catalog = (...targets: unknown[]) => ({ ...binding, route, status: "catalog", targets });
const preview = () => ({
  ...binding, route, pathsOwner: owner, review, expiresAtMs: Date.now() + 50000, target: structuredClone(example), status: "review",
});
const ticket = () => {
  invoke.mockResolvedValueOnce(preview());
  return service.prepare(source());
};
const opening = () => ({ ...binding, status: "started", review, operationId, expiresAtMs: Date.now() + 80000, pathsTarget: example.targetRef });
const submitted = (type: string) => invoke.mock.calls.filter(([, data]) => data.request.command.type === type)
  .map(([, data]) => data.request.command);
const { paths } = example.object;

beforeEach(() => { invoke.mockReset(); });

it("requires independent main-window authority and never piggybacks on another task", () => {
  const all = ["run.plan", "storage.paths", "storage.fields"];
  const capabilities = databaseCapabilities(all, "main", { objectPaths: true });
  expect(capabilities).toEqual(["run.plan", "storage.paths"]);
  const plan: RunPlan = { projectId: "repo", baseRef: "main", leadAgent: "Codex", objective: "Check public fields",
    remoteCheck: objectPathsAction };
  const ctx = { windowLabel: "main", acpV2Peer: null, ptyPresets: [], capabilities };
  expect(planScope(plan, ctx)).toEqual(["worktree:read", objectPathsAction]);
  for (const extra of [{ requestHbaseFlag: true }, { requestPostgres: true }, { requestMysql: true },
    { requestModel: true }, { allowWrite: true }, { leadAgent: "Taomni Built-in" },
    { remoteCheck: objectFieldsAction }, { continuationOf: { runId: "r", createdAtMs: 5, generation: "qa" } }] as const) {
    expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  }
  expect(databaseCapabilities(all, "detached", { objectPaths: true })).toEqual(["run.plan"]);
  expect(planScope(plan, { ...ctx, capabilities: databaseCapabilities(all, "main", { objectFields: true }) })).toBeNull();
});

it("requires a provider-specific immutable version and a strong quoted ETag", () => {
  expect(validObjectPaths(example)).toBe(true);
  expect(validPaths("minio", { ...paths, versionId: review })).toBe(true);
  const azure = { versionId: "2025-11-05T01:01:02.1234567Z", etag: '"0x8DA76B16217994C"', select: paths.select };
  expect(validPaths("azure", azure)).toBe(true);
  expect(validPaths("aws", { ...paths, versionId: "+/.=~-_a".repeat(32) })).toBe(true);
  for (const versionId of ["null", "", "abc&x=23", "a".repeat(257), "code?a=b", "version%91"]) {
    expect(validPaths("aws", { ...paths, versionId })).toBe(false);
  }
  for (const etag of ['W/"abc"', paths.etag.slice(1, -1), paths.etag.toUpperCase(), '"abc-2"', azure.etag]) {
    expect(validPaths("aws", { ...paths, etag })).toBe(false);
  }
  for (const versionId of ["2025-02-29T01:01:02.1234567Z", "2025-11-05T01:01:60.1234567Z", "2025-11-05T01:01:02.123Z"]) {
    expect(validPaths("azure", { ...azure, versionId })).toBe(false);
  }
  expect(validPaths("azure", { ...azure, etag: paths.etag })).toBe(false);
  expect(validPaths("minio", paths)).toBe(false);
  expect(validPaths("minio", { ...paths, versionId: review.toUpperCase() })).toBe(false);
});

it("requires the exact profile, object and nonzero content evidence within 16 KiB", () => {
  const o = example.object;
  const full = (bytes: number) => ({ ...o.verify, bytes });
  expect(validObjectPaths({ ...example, object: { ...o, verify: full(16384) } })).toBe(true);
  for (const extra of [
    { prefix: "other/" }, { key: "public/.env" }, { key: "public/secrets.json" }, { key: "public/../x.json" },
    { key: "public/not.jsonl" }, { expectedOwner: "wrong" }, { bucket: "other" }, { region: "us-east-2" },
    { rootSha256: "d".repeat(64) }, { verify: full(0) }, { verify: full(16385) }, { verify: full(1.5) },
    { verify: { ...o.verify, sha256: "0".repeat(64) } }, { verify: undefined }, { list: {} }, { fields: [] },
    { paths: null }, { extra: true },
  ]) expect(validObjectPaths({ ...example, object: { ...o, ...extra } } as ObjectTarget)).toBe(false);
});

it("accepts one through sixteen ordered unique public aliases with two through four plain segments", () => {
  const select: ObjectPath[] = Array.from({ length: 16 }, (_, i) => {
    const name = "n" + String(i).padStart(2, "0");
    return { name, kind: "integer", segments: ["a", "b", "c", name] };
  });
  for (const subset of [select.slice(0, 1), select]) expect(validPaths("aws", { ...paths, select: subset })).toBe(true);
  const first = paths.select[0];
  const last = paths.select[1];
  for (const invalid of [[], [...select, { ...last, name: "z" }], [last, first], [first, { ...last, name: first.name }],
    [first, { ...last, segments: first.segments }], [first, { ...last, segments: ["release", "inventory"] }],
    [last, { ...first, name: "z", segments: ["release", "ready", "enabled"] }]]) {
    expect(validPaths("aws", { ...paths, select: invalid })).toBe(false);
  }
  for (const segments of [["a"], ["a", "b", "c", "d", "e"], ["a", "0"], ["a", "*"], ["a", "b.c"],
    ["a", "pin"], ["a", "jwt"], ["a", "session_id"], ["a", "constructor"], ["a", "private_data"]]) {
    expect(validPaths("aws", { ...paths, select: [{ ...last, segments }] })).toBe(false);
  }
  for (const extra of [{ name: "secret" }, { name: "api_key" }, { kind: "string" }, { extra: true }]) {
    expect(validPaths("aws", { ...paths, select: [{ ...last, ...extra } as ObjectPath] })).toBe(false);
  }
});

it("keeps old storage grants and legacy review commands separate", async () => {
  for (const old of [objectListAction, objectSizeAction, objectVerifyAction, objectFieldsAction] as const) {
    invoke.mockResolvedValueOnce(catalog(example));
    await expect(readStorageCatalog(binding, old)).rejects.toThrow();
  }
  await expect(reviewStorage(binding, example, route, objectPathsAction)).rejects.toThrow();
  expect(submitted("review")).toHaveLength(0);
  const { paths: omitted, ...flat } = example.object;
  const target = { ...example, object: { ...flat, fields: omitted.select.map(({ name, kind }) => ({ name, kind })) } };
  invoke.mockResolvedValueOnce(catalog(target));
  expect((await readStorageCatalog(binding, objectFieldsAction)).targets[0]).toEqual(target);
  invoke.mockResolvedValueOnce(catalog(target));
  await expect(service.list(binding)).rejects.toThrow();
});

it("rejects duplicate or ambiguous saved identities before a review", async () => {
  invoke.mockResolvedValueOnce(catalog(example));
  expect((await service.list(binding)).targets).toEqual([example]);
  for (const other of [{ ...example, id: "label" }, { ...example, targetRef: "d".repeat(64) }]) {
    invoke.mockResolvedValueOnce(catalog(example, other));
    await expect(service.list(binding)).rejects.toThrow();
  }
});

it("binds the prepared review to the original selection throughout the round trip", async () => {
  for (const extra of [{ status: "started" }, { dispatchId: "other" }, { taskId: "other" }, { pathsOwner: "other" },
    { generation: "other" }, { route: { mode: "direct" } }, { review: "bad" }, { expiresAtMs: Date.now() - 10 },
    { expiresAtMs: Date.now() + 120000 }, { extra: true }]) {
    invoke.mockResolvedValueOnce({ ...preview(), ...extra });
    await expect(service.prepare(source())).rejects.toThrow();
  }
  const scope = source();
  invoke.mockResolvedValueOnce(preview());
  const pending = service.prepare(scope);
  scope.target.object.paths.select[0].segments[1] = "other";
  await expect(pending).rejects.toThrow();
  expect(submitted("start")).toHaveLength(0);
});

it("invalidates local tickets on identity, version, route or recipient changes", async () => {
  for (const variant of ["owner", "generation", "dispatch", "agent", "version", "digest", "alias", "route"]) {
    const scope = source();
    const pending = await ticket();
    if (variant === "owner") scope.owner += "2";
    if (variant === "generation") scope.binding.generation += "2";
    if (variant === "dispatch") scope.binding.dispatchId += "2";
    if (variant === "agent") scope.binding.taskId += "2";
    if (variant === "version") scope.target.object.paths.versionId += "2";
    if (variant === "digest") scope.target.object.verify.sha256 = "c".repeat(64);
    if (variant === "alias") scope.target.object.paths.select[0].name = "available";
    await expect(service.start(variant === "route" ? { ...scope, route: { mode: "direct" } } : scope, pending, checks)).rejects.toThrow();
    await expect(service.start(source(), pending, checks)).rejects.toThrow();
  }
  expect(submitted("start")).toHaveLength(0);
});

it("requires both independent decisions and each ordered name before IPC", async () => {
  const [a, b] = checks.approvedNames;
  for (const extra of [{ exactAuthority: false }, { exactProjection: false }, { approvedNames: undefined },
    ...[[], [a], [a, a], [b, a], [a, "other"], [a, b, "extra"]].map((approvedNames) => ({ approvedNames }))]) {
    await expect(service.start(source(), await ticket(), { ...checks, ...extra })).rejects.toThrow();
  }
  expect(submitted("start")).toHaveLength(0);
});

it("refuses a copied ticket, dismisses only once and rejects a dismissed review", async () => {
  const pending = await ticket();
  await expect(service.start(source(), { ...pending }, checks)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...binding, status: "dismissed", review });
  await service.discard(pending);
  await service.discard(pending);
  expect(submitted("dismiss")).toEqual([{ type: "dismiss", review }]);
  await expect(service.start(source(), pending, checks)).rejects.toThrow();
  expect(submitted("start")).toHaveLength(0);
});

it("consumes approval before sending and rejects stale or changed receipts", async () => {
  for (const extra of [{ operationId: review }, { operationId: "invalid" }, { pathsTarget: "e".repeat(64) }, { status: "ready" },
    { review: operationId }, { taskId: "other" }, { generation: "other" }, { dispatchId: "other" }, { extra: true },
    { expiresAtMs: Date.now() - 200 }, { expiresAtMs: Date.now() + 120000 }]) {
    const pending = await ticket();
    invoke.mockResolvedValueOnce({ ...opening(), ...extra });
    await expect(service.start(source(), pending, checks)).rejects.toThrow();
    await expect(service.start(source(), pending, checks)).rejects.toThrow();
  }
  const pending = await ticket();
  invoke.mockResolvedValueOnce(opening());
  const sent = service.start(source(), pending, checks);
  await expect(service.start(source(), pending, checks)).rejects.toThrow();
  expect(await sent).toBe(operationId);
  expect(submitted("start")).toHaveLength(12);
  for (const [cmd] of invoke.mock.calls) expect(cmd).toBe("orchestration_storage_session");
});

it("refuses ambiguous history, private columns and timestamps out of order", async () => {
  const now = Date.now();
  const row = { dispatchId: binding.dispatchId, operationId, state: "failed",
    startedAtMs: now - 1000, updatedAtMs: now, expiresAtMs: now + 89000 };
  for (const items of [[row, row], [{ ...row, versionId: paths.versionId }], [{ ...row, values: [] }],
    [{ ...row, updatedAtMs: now + 100000 }], [{ ...row, updatedAtMs: now - 1001 }],
    [{ ...row, updatedAtMs: now - 1 }, { ...row, operationId: review }]]) {
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items });
    await expect(service.history(binding)).rejects.toThrow();
  }
});

it("keeps the original dispatch and timing even when the first history query was made after re-opening", () => {
  const now = Date.now();
  const reading = { operationId, dispatchId: binding.dispatchId, state: "reading" as const,
    startedAtMs: now - 4000, updatedAtMs: now - 2000, expiresAtMs: now + 1000 };
  const ready = { ...reading, state: "ready" as const, updatedAtMs: now - 1000 };
  for (const rows of [[], [{ ...ready, operationId: review }], [{ ...ready, dispatchId: "other" }],
    [{ ...ready, startedAtMs: reading.startedAtMs + 1 }], [{ ...ready, expiresAtMs: reading.expiresAtMs - 1 }],
    [{ ...ready, updatedAtMs: reading.updatedAtMs - 1 }]]) {
    expect(() => checkedCatalogHistory(binding, rows, [reading])).toThrow();
  }
  expect(() => checkedCatalogHistory(binding, [ready], [reading])).not.toThrow();
  const source = { ...reading, notBeforeMs: reading.startedAtMs };
  const confirmed = checkedCatalogHistory(binding, [reading], [], source);
  expect(confirmed?.observed).toEqual(reading);
  expect(() => checkedCatalogHistory(binding, [ready], [], { ...source, notBeforeMs: reading.startedAtMs + 1 })).toThrow();
  expect(() => checkedCatalogHistory({ ...binding, dispatchId: "other" }, [ready], [], confirmed)).toThrow();
  expect(() => checkedCatalogHistory(binding, [{ ...ready, expiresAtMs: now + 2000 }], [], confirmed)).toThrow();
});

it("never turns a ready, cancelling, cancelled or unconfirmed read into an earlier state", () => {
  const now = Date.now();
  const row = { operationId, dispatchId: binding.dispatchId, state: "reading" as const,
    startedAtMs: now - 1500, updatedAtMs: now - 500, expiresAtMs: now + 1000 };
  const reading = { ...row, updatedAtMs: now };
  const ready = { ...reading, state: "ready" as const };
  const consumed = { ...reading, state: "consumed" as const };
  const cancelling = { ...row, state: "cancelling" as const };
  const unconfirmed = { ...reading, state: "unconfirmed" as const };
  expect(() => checkedCatalogHistory(binding, [reading], [ready])).toThrow();
  for (const prior of [cancelling, unconfirmed, { ...row, state: "cancelled" as const }]) {
    for (const next of [reading, ready, consumed]) {
      expect(() => checkedCatalogHistory(binding, [next], [prior])).toThrow();
    }
  }
  expect(() => checkedCatalogHistory(binding, [unconfirmed], [cancelling])).not.toThrow();
  expect(() => checkedCatalogHistory(binding, [consumed], [ready])).not.toThrow();
  expect(() => checkedCatalogHistory(binding, [], [consumed, { ...row, operationId: review, dispatchId: "older" }])).not.toThrow();
});

it("checks publication and pickup strictly before expiry while preserving cleanup and old terminal records", () => {
  const now = Date.now();
  const expired = { operationId, dispatchId: binding.dispatchId, state: "expired" as const,
    startedAtMs: now - 5000, updatedAtMs: now, expiresAtMs: now - 1000 };
  for (const state of ["ready", "consumed"] as const) {
    const atDeadline = { ...expired, state, updatedAtMs: expired.expiresAtMs };
    expect(() => checkedCatalogHistory(binding, [atDeadline], [])).toThrow();
    expect(() => checkedCatalogHistory(binding, [{ ...atDeadline, updatedAtMs: expired.expiresAtMs - 1 }], [])).not.toThrow();
  }
  for (const state of ["reading", "cancelling", "revoked", "unconfirmed", "expired", "interrupted"] as const) {
    expect(() => checkedCatalogHistory(binding, [{ ...expired, state }], [])).not.toThrow();
  }
});

it("can withdraw an independently recovered live result after a lost start without resubmitting the review", async () => {
  const session = createObjectPathSession();
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [] });
  await session.history(binding);
  const reviewTicket = await ticket();
  invoke.mockRejectedValueOnce(new Error());
  await expect(session.start(source(), reviewTicket, checks)).rejects.toThrow();
  const now = Date.now();
  const row = { operationId, dispatchId: binding.dispatchId, state: "ready",
    startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 20000 };
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [row] });
  await session.history(binding);
  for (const patch of [{ taskId: "other" }, { generation: "other" }, { dispatchId: "other" }]) {
    await expect(session.cancel({ ...binding, ...patch }, operationId)).rejects.toThrow();
    await expect(session.history({ ...binding, ...patch })).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ ...binding, status: "revoked", operationId });
  await session.cancel(binding, operationId);
  await expect(session.cancel(binding, operationId)).rejects.toThrow();
  invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ ...row, state: "revoked" }] });
  expect((await session.history(binding))[0].state).toBe("revoked");
  expect(submitted("cancel")).toEqual([{ type: "cancel", operationId }]);
  expect(submitted("start")).toHaveLength(1);
  expect(submitted("history")).toHaveLength(3);
});

it("discards a late poll and accepts a withdrawal that overtook a read before the next poll", async () => {
  const session = createObjectPathSession();
  const now = Date.now();
  const source = { operationId, dispatchId: binding.dispatchId,
    startedAtMs: now - 1000, updatedAtMs: now, expiresAtMs: now + 20000 };
  const rows = (state: string) => ({ ...binding, status: "history", items: [{ ...source, state }] });
  invoke.mockResolvedValueOnce(rows("reading"));
  await session.history(binding);
  let late!: (data: unknown) => void;
  invoke.mockReturnValueOnce(new Promise((resolve) => { late = resolve; }));
  const pending = session.history(binding);
  invoke.mockResolvedValueOnce({ ...binding, status: "revoked", operationId });
  await session.cancel(binding, operationId);
  late(rows("consumed"));
  await expect(pending).rejects.toThrow();
  for (const wrong of ["ready", "consumed", "unconfirmed", "cancelled"]) {
    invoke.mockResolvedValueOnce(rows(wrong));
    await expect(session.history(binding)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(rows("revoked"));
  expect((await session.history(binding))[0].state).toBe("revoked");
  expect(submitted("cancel")).toHaveLength(1);
});

it("stops an overdue read but does not withdraw a result outside its retrieval window", async () => {
  const now = Date.now();
  const item = { operationId, dispatchId: binding.dispatchId, startedAtMs: now - 5000,
    updatedAtMs: now - 2000, expiresAtMs: now - 1000 };
  for (const state of ["ready", "reading"]) {
    const session = createObjectPathSession();
    invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ ...item, state }] });
    await session.history(binding);
    if (state === "ready") {
      await expect(session.cancel(binding, operationId)).rejects.toThrow();
      expect(submitted("cancel")).toHaveLength(0);
    } else {
      invoke.mockResolvedValueOnce({ ...binding, operationId, status: "cancelling" });
      await session.cancel(binding, operationId);
      invoke.mockResolvedValueOnce({ ...binding, status: "history", items: [{ ...item, state: "unconfirmed", updatedAtMs: now }] });
      expect((await session.history(binding))[0].state).toBe("unconfirmed");
    }
  }
  expect(submitted("cancel")).toHaveLength(1);
});
