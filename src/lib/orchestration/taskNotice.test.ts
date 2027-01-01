import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { OrchestrationTask } from "./ipc";
import {
  cancelNotice, checkNotice, matchesNoticeRecord, noticeBody, noticeTarget, reviewNotice, submitNotice,
  type NoticeOwner, type NoticeReview,
} from "./taskNotice";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const now = 1830000000000;
const task: OrchestrationTask = {
  id: "task-1", runId: "run-1", title: "private title", agentId: "Claude Code", branch: "private/branch",
  attemptCount: 2, state: "completed", retryFailureStreak: 0, revision: "7", createdAtMs: now - 3000,
  updatedAtMs: now - 1000, activeDispatchId: null, requestedScope: ["workspace.read"],
};
const owner: NoticeOwner = {
  generation: "g", subscriptionId: "s", context: "eda0716d-6ecc-4b49-baa2-a80df1ee6cdb",
  target: { runId: "run-1", taskId: "task-1", attempt: 2, state: "completed", revision: "7", updatedAtMs: now - 1000 },
};
const preview: NoticeReview = {
  status: "review", title: "Taomni", body: "A task completed.", language: "en",
  review: "6fcbfed7-7b93-49b1-828a-b0763297dc2d", expiresAtMs: now + 30000,
};
const accepted = { status: "accepted", attemptedAtMs: now, language: "en", deliveryConfirmed: false };
function reply(result: unknown, binding: unknown = owner) {
  invoke.mockResolvedValueOnce({ binding, result });
}

beforeEach(() => {
  invoke.mockReset();
  vi.spyOn(Date, "now").mockReturnValue(now);
});
afterEach(() => { vi.restoreAllMocks(); });

it("projects only a settled local task attempt with no title path scope or content", () => {
  expect(noticeTarget(task)).toEqual(owner.target);
  expect(noticeTarget({ ...task, state: "failed" })).toEqual({ ...owner.target, state: "failed" });
  for (const change of [
    { planOnly: true }, { parentTaskId: "parent" }, { operationId: "fx" }, { activeDispatchId: "old" },
    { slotHeld: true }, { dispatchState: "fenced" }, { state: "running" }, { state: "cancelled" },
    { uiKind: "unknown" }, { failureReason: "EFFECT_UNKNOWN" }, { attemptCount: 0 }, { revision: "07" },
    { revision: "9223372036854775808" }, { updatedAtMs: now + 1 }, { runId: "a\nb" },
  ] satisfies Partial<OrchestrationTask>[]) expect(noticeTarget({ ...task, ...change })).toBeUndefined();
});

it("accepts ordinary task characters and rejects invisible boundaries before calling the host", async () => {
  const id = "task-Subscription-Build.c1";
  expect(noticeTarget({ ...task, id })).toEqual({ ...owner.target, taskId: id });
  for (const marker of [" ", "\n", "\t", "\u0000", "\u007f", "\u00a0", "\u200b", "\u202e", "\u2066", "\ud800"]) {
    const forged = id + marker + "more";
    expect(noticeTarget({ ...task, id: forged })).toBeUndefined();
    await expect(checkNotice({ ...owner, subscriptionId: forged })).rejects.toThrow();
    await expect(checkNotice({ ...owner, generation: forged })).rejects.toThrow();
  }
  expect(invoke).not.toHaveBeenCalled();
});

it("sends no free text on either the check review or submission command", async () => {
  reply({ status: "available" });
  reply(preview);
  reply(accepted);
  expect(await checkNotice(owner)).toEqual({ status: "available" });
  expect(await reviewNotice(owner, "en")).toEqual(preview);
  expect(await submitNotice(owner, preview, true)).toEqual(accepted);
  const request = (command: object) => ["orchestration_local_notice", { request: { binding: owner, command } }];
  expect(invoke.mock.calls).toEqual([
    request({ type: "status" }), request({ type: "review", language: "en" }),
    request({ type: "submit", language: "en", review: preview.review, confirmed: true }),
  ]);
});

it("refuses additions noncanonical IDs and dangerous temporal ranges before IPC", async () => {
  const extended = { ...owner, note: "secret" };
  for (const entry of [
    extended, { ...owner, context: "context" }, { ...owner, subscriptionId: "" },
    { ...owner, generation: "re\u202everse" }, { ...owner, target: { ...owner.target, body: "secret" } },
    { ...owner, target: { ...owner.target, attempt: 4294967296 } },
  ]) await expect(checkNotice(entry)).rejects.toThrow();
  await expect(cancelNotice(owner, "bogus")).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("validates every echoed owner field and does not accept a different attempt", async () => {
  for (const mismatch of [
    { generation: "other" }, { subscriptionId: "previous" }, { context: preview.review },
    ...[{ taskId: "other" }, { runId: "other" }, { attempt: 1 }, { state: "failed" }, { revision: "8" },
      { updatedAtMs: now - 2 }, { debug: "secret" }].map((patch) => ({ target: { ...owner.target, ...patch } })),
  ]) {
    reply(accepted, { ...owner, ...mismatch });
    await expect(checkNotice(owner)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce({ binding: owner, result: accepted, serviceName: "private" });
  await expect(checkNotice(owner)).rejects.toThrow();
});

it("accepts only fixed status text for the explicitly selected translation", async () => {
  for (const state of ["completed", "failed"] as const) {
    for (const language of ["en", "zh-CN"] as const) {
      const binding = { ...owner, target: { ...owner.target, state } };
      const body = language === "en" ? (state === "completed" ? "A task completed." : "A task failed.")
        : (state === "completed" ? "一项任务已完成。" : "一项任务失败。");
      expect(noticeBody(language, state)).toBe(body);
      const valid = { ...preview, body, language };
      reply(valid, binding);
      expect(await reviewNotice(binding, language)).toEqual(valid);
    }
  }
});

it("rejects a forged message extra field expired ticket and unexpected language before confirmation", async () => {
  for (const override of [
    { title: "Private" }, { body: "A task failed." }, { body: "A task completed.\n" },
    { language: "zh-CN", body: "一项任务已完成。" }, { review: "replay" }, { token: "leaked" },
    { expiresAtMs: now }, { expiresAtMs: now + 30001 }, { expiresAtMs: Number.NaN }, { status: "accepted" },
  ]) {
    reply({ ...preview, ...override });
    await expect(reviewNotice(owner, "en")).rejects.toThrow();
  }
  reply({ status: "unavailable" });
  expect(await reviewNotice(owner, "en")).toEqual({ status: "unavailable" });
});

it("requires the same cancel receipt and does not emit submit after cancellation", async () => {
  reply({ status: "cancelled", review: owner.context });
  await expect(cancelNotice(owner, preview.review)).rejects.toThrow();
  reply({ status: "cancelled", review: preview.review });
  await cancelNotice(owner, preview.review);
  expect(invoke.mock.calls.map(([, arg]) => arg.request.command)).toEqual(
    Array(2).fill({ type: "cancel", review: preview.review }),
  );
});

it("rejects unchecked altered and expired previews without contacting the service", async () => {
  await expect(submitNotice(owner, preview, false)).rejects.toThrow();
  await expect(submitNotice(owner, { ...preview, body: "replacement" }, true)).rejects.toThrow();
  await expect(submitNotice(owner, { ...preview, expiresAtMs: now }, true)).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalled();
});

it("accepts all three limited outcomes while keeping delivery explicitly unconfirmed", async () => {
  for (const status of ["accepted", "notAccepted", "uncertain"]) {
    const row = { ...accepted, status };
    reply(row);
    expect(await submitNotice(owner, preview, true)).toEqual(row);
    reply(row);
    expect(await checkNotice(owner)).toEqual(row);
  }
});

it("does not convert a lost altered or unrelated receipt into acceptance or enqueue a retry", async () => {
  const invalid = [
    { deliveryConfirmed: true }, { sent: true }, { body: "secret" }, { status: "sent" },
    { attemptedAtMs: now - 2000 }, { attemptedAtMs: now + 1 }, { language: "zh-CN" },
  ];
  for (const override of invalid) {
    reply({ ...accepted, ...override });
    await expect(submitNotice(owner, preview, true)).rejects.toThrow();
  }
  invoke.mockRejectedValueOnce(new Error("synthetic"));
  await expect(submitNotice(owner, preview, true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(invalid.length + 1);
  expect(invoke.mock.calls.every(([, p]) => p.request.command.type === "submit")).toBe(true);
});

it("keeps rate-limit reads separate from reviews and rejects unbounded retry times", async () => {
  const limited = { status: "rateLimited", retryAtMs: now + 60001 };
  reply(limited);
  expect(await checkNotice(owner)).toEqual(limited);
  for (const invalid of [{ ...limited, retryAtMs: now + 60002 }, { ...limited, remaining: 3 },
    { status: "available", debug: "secret" }, preview, { status: "cancelled" }]) {
    reply(invalid);
    await expect(checkNotice(owner)).rejects.toThrow();
  }
  expect(invoke.mock.calls.every(([, p]) => p.request.command.type === "status")).toBe(true);
});

it("rejects earlier attempts as the result of a new notice submission", async () => {
  reply({ ...accepted, attemptedAtMs: now - 1 });
  await expect(submitNotice(owner, preview, true)).rejects.toThrow();
  reply({ ...accepted, attemptedAtMs: now - 1 });
  await expect(checkNotice(owner)).resolves.toMatchObject({ attemptedAtMs: now - 1 });
});

it("only resolves an uncertain attempt without reopening or replacing its recorded identity", () => {
  const row = { status: "accepted", language: "en", attemptedAtMs: now, deliveryConfirmed: false } as const;
  expect(matchesNoticeRecord(row, { ...row })).toBe(true);
  expect(matchesNoticeRecord({ ...row, status: "uncertain" }, row)).toBe(true);
  expect(matchesNoticeRecord({ ...row, status: "uncertain" }, { ...row, status: "notAccepted" })).toBe(true);
  expect(matchesNoticeRecord(row, { ...row, status: "uncertain" })).toBe(false);
  expect(matchesNoticeRecord(row, { ...row, status: "notAccepted" })).toBe(false);
  expect(matchesNoticeRecord(row, { ...row, language: "zh-CN" })).toBe(false);
  expect(matchesNoticeRecord(row, { ...row, attemptedAtMs: now - 1 })).toBe(false);
  expect(matchesNoticeRecord(row, { status: "available" })).toBe(false);
  expect(matchesNoticeRecord(row, { status: "rateLimited", retryAtMs: now + 1 })).toBe(false);
});

it("accepts a delayed reply only when its attempted time was inside the review window", async () => {
  for (const at of [preview.expiresAtMs, preview.expiresAtMs - 1]) {
    vi.mocked(Date.now).mockReturnValue(now);
    invoke.mockImplementationOnce(async () => {
      vi.mocked(Date.now).mockReturnValue(preview.expiresAtMs + 5000);
      return { binding: owner, result: { ...accepted, attemptedAtMs: at } };
    });
    const result = submitNotice(owner, preview, true);
    if (at === preview.expiresAtMs) await expect(result).rejects.toThrow();
    else await expect(result).resolves.toMatchObject({ attemptedAtMs: at });
  }
});
