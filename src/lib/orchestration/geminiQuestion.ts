// An unapproved Gemini question has no dispatch, secret, or model permit.
// Its review cannot be passed to the normal request/answer IPC branch.
import { geminiProvider, safeGeminiText } from "./geminiReview";

export interface QuestionTarget {
  generation: string;
  subscriptionId: string;
  runId: string;
  taskId: string;
  revision: string;
}

interface Details extends QuestionTarget {
  model: string;
  provider: typeof geminiProvider;
  accountAlias: string;
  question: string;
  limitNano: string;
  expiresAtMs: number;
}

export interface PairedQuestion extends Details {
  status: "paired";
  previousQuestionBytes: number;
  previousAnswerBytes: number;
  review: string;
}

interface SeparateQuestion extends Details {
  status: "questionOnly";
  previousRunId: string;
  previousTaskId: string;
}

export type QuestionReview = PairedQuestion | SeparateQuestion | (QuestionTarget & { status: "ordinary" });

const envelope = ["generation", "subscriptionId", "runId", "taskId", "revision", "status"];
const details = ["provider", "model", "accountAlias", "question", "limitNano", "expiresAtMs"];

function fields(value: object, ...additional: string[]) {
  const expected = [...envelope, ...additional];
  return Object.keys(value).length === expected.length && expected.every((key) => Object.hasOwn(value, key));
}

function revision(value: unknown): value is string {
  return typeof value === "string" && /^[1-9][0-9]{0,18}$/.test(value) && BigInt(value) < (1n << 63n);
}

function exact(value: unknown, target: QuestionTarget): value is Record<string, unknown> {
  if (!value || Array.isArray(value) || typeof value !== "object") return false;
  const row = value as Record<string, unknown>;
  return row.subscriptionId === target.subscriptionId && row.generation === target.generation
    && row.taskId === target.taskId && row.runId === target.runId
    && row.revision === target.revision && revision(row.revision);
}

function distinct(run: unknown, task: unknown, target: QuestionTarget): run is string {
  return typeof run === "string" && /^run-[0-9a-f]{32}$/.test(run) && run !== target.runId
    && typeof task === "string" && /^task-[0-9a-f]{32}$/.test(task) && task !== target.taskId;
}

function bytes(n: unknown, limit: number) {
  return typeof n === "number" && Number.isSafeInteger(n) && n > 0 && n <= limit;
}

export function questionReview(row: unknown, target: QuestionTarget, expected: string): row is QuestionReview {
  if (!exact(row, target)) return false;
  if (row.status === "ordinary") return fields(row);
  const now = Date.now();
  if (row.provider !== geminiProvider || typeof row.model !== "string"
    || !/^gemini-[a-z0-9.-]{0,88}[a-z0-9]$/.test(row.model) || row.model.includes("..")
    || typeof row.accountAlias !== "string" || !/^[0-9a-f]{16}$/.test(row.accountAlias)
    || typeof expected !== "string" || row.question !== expected || expected.trim() !== expected || !safeGeminiText(expected, 4096)
    || typeof row.limitNano !== "string" || !/^[1-9][0-9]{0,17}$/.test(row.limitNano)
    || typeof row.expiresAtMs !== "number" || !Number.isSafeInteger(row.expiresAtMs)
    || row.expiresAtMs <= now || row.expiresAtMs > now + 300_000) return false;
  if (row.status === "questionOnly") {
    return fields(row, ...details, "previousRunId", "previousTaskId") && distinct(row.previousRunId, row.previousTaskId, target);
  }
  return row.status === "paired" && fields(row, ...details, "previousQuestionBytes", "previousAnswerBytes", "review")
    && typeof row.review === "string" && /^[a-f0-9]{64}$/.test(row.review)
    && bytes(row.previousQuestionBytes, 16384) && bytes(row.previousAnswerBytes, 32768);
}

export function sameQuestion(actual: unknown, expected: PairedQuestion, target: QuestionTarget) {
  return questionReview(actual, target, expected.question) && actual.status === "paired"
    && actual.model === expected.model && actual.accountAlias === expected.accountAlias
    && actual.review === expected.review && actual.limitNano === expected.limitNano
    && actual.expiresAtMs === expected.expiresAtMs
    && actual.previousAnswerBytes === expected.previousAnswerBytes
    && actual.previousQuestionBytes === expected.previousQuestionBytes;
}

export function questionDecision(target: QuestionTarget, offer: PairedQuestion) {
  if (!questionReview(offer, target, offer.question)) throw new Error();
  const { generation, runId, taskId, revision, subscriptionId } = target;
  return {
    generation, runId, taskId, revision, subscriptionId,
    followup: {
      action: "replace", review: offer.review, question: offer.question, limitNano: offer.limitNano,
      cancelPreviousPlan: true, discardPair: true, createNewPlan: true, approveNewLimit: true,
    },
  };
}

export function replacementTarget(row: unknown, target: QuestionTarget, offer: PairedQuestion): QuestionTarget | undefined {
  if (!exact(row, target) || !fields(row, "review", "expiresAtMs", "nextRunId", "nextTaskId", "nextRevision",
    "limitNano", "question", "previousCancelled", "requiresApproval", "sharesPair")
    || !questionReview(offer, target, offer.question)
    || row.status !== "replaced" || row.review !== offer.review || row.question !== offer.question
    || row.limitNano !== offer.limitNano || row.expiresAtMs !== offer.expiresAtMs
    || row.previousCancelled !== true || row.requiresApproval !== true || row.sharesPair !== false
    || typeof row.nextTaskId !== "string" || !distinct(row.nextRunId, row.nextTaskId, target)
    || !revision(row.nextRevision)) return;
  return { generation: target.generation, subscriptionId: target.subscriptionId,
    runId: row.nextRunId, taskId: row.nextTaskId, revision: row.nextRevision };
}

export function separateReceipt(value: unknown, next: QuestionTarget, prior: PairedQuestion): boolean {
  return questionReview(value, next, prior.question) && value.status === "questionOnly"
    && value.previousRunId === prior.runId && value.previousTaskId === prior.taskId
    && value.expiresAtMs === prior.expiresAtMs && value.limitNano === prior.limitNano
    && value.accountAlias === prior.accountAlias && value.model === prior.model;
}
