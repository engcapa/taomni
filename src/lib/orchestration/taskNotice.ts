import { invoke } from "@tauri-apps/api/core";
import type { OrchestrationTask } from "./ipc";
import { fields, time, uuid } from "./workerOperation";

export type NoticeLanguage = "en" | "zh-CN";
type State = "completed" | "failed";

interface Target {
  runId: string;
  taskId: string;
  revision: string;
  attempt: number;
  updatedAtMs: number;
  state: State;
}

export interface NoticeOwner {
  generation: string;
  subscriptionId: string;
  context: string;
  target: Target;
}

type Command =
  | { type: "status" }
  | { type: "review"; language: NoticeLanguage }
  | { type: "cancel"; review: string }
  | { type: "submit"; review: string; language: NoticeLanguage; confirmed: true };

export interface NoticeReview {
  status: "review";
  review: string;
  language: NoticeLanguage;
  title: "Taomni";
  body: string;
  expiresAtMs: number;
}

export interface NoticeRecord {
  status: "accepted" | "notAccepted" | "uncertain";
  language: NoticeLanguage;
  attemptedAtMs: number;
  deliveryConfirmed: false;
}

export type NoticeStatus = { status: "available" }
  | { status: "rateLimited"; retryAtMs: number } | NoticeRecord;

type Reply = NoticeStatus | NoticeReview | { status: "unavailable" } | { status: "cancelled"; review: string };

export const taskStatusCapability = "notification.taskStatus";
export const noticeLanguage = (value: unknown): value is NoticeLanguage => value === "en" || value === "zh-CN";

const identifier = (value: string) => typeof value === "string" && value.length > 0
  && value.length <= 256 && !/[\s\p{Cc}\p{Cf}\p{Cs}]/u.test(value);

function valid(target: Target) {
  return fields(target, 6) && identifier(target.taskId) && identifier(target.runId)
    && typeof target.revision === "string" && /^[1-9][0-9]{0,18}$/.test(target.revision)
    && BigInt(target.revision) <= 9223372036854775807n
    && Number.isSafeInteger(target.attempt) && target.attempt >= 1 && target.attempt <= 4294967295
    && time(target.updatedAtMs) && target.updatedAtMs <= Date.now()
    && (target.state === "completed" || target.state === "failed");
}

// No free text, title, path, body, dispatch identifier or Worker-selected input.
export function noticeTarget(task: OrchestrationTask): Target | undefined {
  const { state, id, runId, revision, attemptCount, updatedAtMs } = task;
  if ((state !== "completed" && state !== "failed") || task.parentTaskId != null || task.activeDispatchId != null
    || task.slotHeld || task.planOnly || task.operationId != null || task.failureReason === "EFFECT_UNKNOWN"
    || task.uiKind === "unknown" || (task.dispatchState != null && task.dispatchState !== "settled")) return;
  const target = { runId, taskId: id, revision, attempt: attemptCount, updatedAtMs, state } satisfies Target;
  if (valid(target)) return target;
}

export function noticeBody(language: NoticeLanguage, state: State) {
  if (language === "en") return state === "completed" ? "A task completed." : "A task failed.";
  return state === "completed" ? "一项任务已完成。" : "一项任务失败。";
}

function sameBinding(a: NoticeOwner, b: NoticeOwner) {
  return fields(b, 4) && b.generation === a.generation && b.context === a.context
    && b.subscriptionId === a.subscriptionId && valid(b.target)
    && b.target.runId === a.target.runId && b.target.taskId === a.target.taskId
    && b.target.attempt === a.target.attempt && b.target.revision === a.target.revision
    && b.target.updatedAtMs === a.target.updatedAtMs && b.target.state === a.target.state;
}

async function request(binding: NoticeOwner, command: Command) {
  if (!fields(binding, 4) || !identifier(binding.generation) || !identifier(binding.subscriptionId)
    || !uuid(binding.context) || !valid(binding.target)) throw new Error();
  const reply = await invoke<{ binding: NoticeOwner; result: Reply }>(
    "orchestration_local_notice", { request: { binding, command } },
  );
  if (!fields(reply, 2) || !sameBinding(binding, reply.binding)) throw new Error();
  return reply.result;
}

function record(owner: NoticeOwner, reply: Reply, language?: NoticeLanguage) {
  if ((reply.status === "accepted" || reply.status === "notAccepted" || reply.status === "uncertain")
    && fields(reply, 4) && noticeLanguage(reply.language) && (!language || language === reply.language)
    && time(reply.attemptedAtMs) && reply.attemptedAtMs >= owner.target.updatedAtMs
    && reply.attemptedAtMs <= Date.now() && reply.deliveryConfirmed === false) return reply;
  throw new Error();
}

// A missing outcome row can resolve after a later local read. A recorded
// attempt cannot disappear or be replaced by a different attempt or result.
export function matchesNoticeRecord(previous: NoticeRecord, result: NoticeStatus) {
  return "attemptedAtMs" in result && previous.attemptedAtMs === result.attemptedAtMs
    && previous.language === result.language && (previous.status === "uncertain" || previous.status === result.status);
}

// Status is a local read. No transport discovery, new ticket or automatic retry.
export async function checkNotice(owner: NoticeOwner): Promise<NoticeStatus> {
  const result = await request(owner, { type: "status" });
  if (result.status === "available" && fields(result, 1)) return result;
  if (result.status === "rateLimited" && fields(result, 2)
    && time(result.retryAtMs) && result.retryAtMs <= Date.now() + 60001) return result;
  return record(owner, result);
}

function validPreview(owner: NoticeOwner, preview: NoticeReview) {
  return fields(preview, 6) && preview.status === "review" && uuid(preview.review)
    && noticeLanguage(preview.language) && preview.title === "Taomni"
    && preview.body === noticeBody(preview.language, owner.target.state)
    && time(preview.expiresAtMs) && preview.expiresAtMs > Date.now() && preview.expiresAtMs <= Date.now() + 30000;
}

export async function reviewNotice(owner: NoticeOwner, language: NoticeLanguage) {
  if (!noticeLanguage(language)) throw new Error();
  const result = await request(owner, { type: "review", language });
  if (result.status === "unavailable" && fields(result, 1)) return result;
  if (result.status !== "review" || language !== result.language || !validPreview(owner, result)) throw new Error();
  return result;
}

export async function cancelNotice(owner: NoticeOwner, review: string) {
  if (!uuid(review)) throw new Error();
  const result = await request(owner, { type: "cancel", review });
  if (result.status !== "cancelled" || !fields(result, 2) || result.review !== review) throw new Error();
}

export async function submitNotice(owner: NoticeOwner, preview: NoticeReview, confirmed: boolean) {
  if (confirmed !== true || !validPreview(owner, preview)) throw new Error();
  const { language, review } = preview;
  const notBefore = Date.now();
  const result = await request(owner, { type: "submit", language, review, confirmed });
  const receipt = record(owner, result, language);
  if (receipt.attemptedAtMs < notBefore || receipt.attemptedAtMs >= preview.expiresAtMs) throw new Error();
  return receipt;
}
