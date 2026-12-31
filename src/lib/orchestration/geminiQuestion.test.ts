import { expect, it } from "vitest";
import {
  questionDecision, questionReview, replacementTarget, sameQuestion, separateReceipt, type PairedQuestion,
  type QuestionTarget,
} from "./geminiQuestion";

const target: QuestionTarget = {
  generation: "g", subscriptionId: "sub-test", taskId: "task-" + "a".repeat(32),
  runId: "run-" + "b".repeat(32), revision: "1",
};
const model = "gemini-review";
const question = "Public question: <b>plain text</b>";
const next = { ...target, runId: "run-" + "d".repeat(32), taskId: "task-" + "e".repeat(32), revision: "2" };

function sample() {
  const common = {
    question, provider: "google-gemini" as const, model, limitNano: "20", accountAlias: "f".repeat(16),
    expiresAtMs: Date.now() + 120000,
  };
  const paired: PairedQuestion = {
    ...target, ...common, status: "paired", review: "9".repeat(64),
    previousQuestionBytes: 16384, previousAnswerBytes: 32768,
  };
  const fresh = { ...next, ...common, status: "questionOnly", previousRunId: target.runId, previousTaskId: target.taskId };
  const receipt = {
    ...target, review: paired.review, question, status: "replaced", nextRunId: next.runId, nextTaskId: next.taskId,
    nextRevision: next.revision, limitNano: paired.limitNano, expiresAtMs: common.expiresAtMs,
    previousCancelled: true, requiresApproval: true, sharesPair: false,
  };
  return { paired, fresh, receipt };
}

it("separates the ordinary first task, reviewed pair and independent question", () => {
  const { paired, fresh } = sample();
  expect(questionReview({ ...target, status: "ordinary" }, target, question)).toBe(true);
  expect(questionReview({ ...target, status: "ordinary", previous: "private" }, target, question)).toBe(false);
  expect(questionReview(paired, target, question)).toBe(true);
  expect(questionReview(fresh, next, question)).toBe(true);
  expect(questionReview({ ...fresh, review: paired.review }, next, question)).toBe(false);
  expect(questionReview({ ...paired, status: "questionOnly" }, target, question)).toBe(false);
  expect(questionReview({ ...paired, status: "ordinary" }, target, question)).toBe(false);
  for (const row of [null, [], 1, false]) expect(questionReview(row, target, question)).toBe(false);
});

it("checks the exact owner, envelope and maximum UTF-8 question size, with no hidden credentials", () => {
  const { paired } = sample();
  for (const bad of [
    { subscriptionId: "other" }, { generation: "stale" }, { revision: "2" }, { taskId: next.taskId },
    { runId: next.runId }, { provider: "acp" }, { model: "gemini-a..0" }, { model: 1 },
    { limitNano: "0" }, { limitNano: "2e10" }, { limitNano: "1".repeat(19) }, { accountAlias: "user" },
    { review: "a".repeat(63) }, { expiresAtMs: 1 }, { expiresAtMs: Date.now() + 305000 },
    { previousQuestionBytes: 16385 }, { previousAnswerBytes: 32769 }, { previousQuestionBytes: "1" },
    { previousAnswerBytes: -1 }, { text: "private" }, { key: null }, { previousRunId: null },
  ]) expect(questionReview({ ...paired, ...bad }, target, question)).toBe(false);
  const text = "好".repeat(1365) + "a";
  expect(questionReview({ ...paired, question: text }, target, text)).toBe(true);
  for (const value of ["", " ", " leading", "trailing ", text + "x", "AIza-key", "a\u202eb", "ghp_token", "a\0b"]) {
    expect(questionReview({ ...paired, question: value }, target, value)).toBe(false);
  }
});

it("authorizes only a matching second read after an owner decision", () => {
  const { paired } = sample();
  expect(sameQuestion({ ...paired }, paired, target)).toBe(true);
  for (const delta of [
    { model: "gemini-other" }, { previousQuestionBytes: 27 }, { previousAnswerBytes: 40 },
    { accountAlias: "a".repeat(16) }, { expiresAtMs: paired.expiresAtMs - 1 },
    { limitNano: "10" }, { review: "1".repeat(64) }, { question: "other" },
  ]) expect(sameQuestion({ ...paired, ...delta }, paired, target)).toBe(false);
  expect(() => questionDecision(next, paired)).toThrow();
  expect(() => questionDecision(target, { ...paired, expiresAtMs: 0 })).toThrow();
  expect(questionDecision(paired, paired)).toEqual({
    ...target, followup: {
      action: "replace", question, limitNano: "20", review: paired.review,
      cancelPreviousPlan: true, discardPair: true, createNewPlan: true, approveNewLimit: true,
    },
  });
});

it("does not accept a receipt for a reused run, new budget or automatic approval", () => {
  const { paired, receipt } = sample();
  expect(replacementTarget(receipt, target, paired)).toEqual(next);
  for (const bad of [
    { nextRunId: target.runId }, { nextTaskId: target.taskId }, { nextRunId: next.taskId },
    { nextTaskId: "another" }, { nextRevision: "0" }, { nextRevision: "9223372036854775808" },
    { previousCancelled: false }, { sharesPair: true }, { requiresApproval: false }, { question: "replacement" },
    { status: "accepted" }, { review: "a".repeat(64) }, { expiresAtMs: 0 }, { limitNano: "19" },
    { subscriptionId: "stale" }, { operationId: "injected" },
  ]) expect(replacementTarget({ ...receipt, ...bad }, target, paired)).toBeUndefined();
});

it("compares the replacement against both original and newly acknowledged plans", () => {
  const { paired, fresh } = sample();
  expect(separateReceipt(fresh, next, paired)).toBe(true);
  for (const bad of [
    { question: "another" }, { previousTaskId: fresh.taskId }, { previousRunId: "run-" + "9".repeat(32) },
    { taskId: target.taskId }, { subscriptionId: "lost" }, { model: "gemini-other" }, { limitNano: "100" },
    { status: "paired" }, { expiresAtMs: fresh.expiresAtMs + 1 }, { accountAlias: "c".repeat(16) },
    { key: "reused" }, { dialog: {} },
  ]) expect(separateReceipt({ ...fresh, ...bad }, next, paired)).toBe(false);
});
