import { expect, it } from "vitest";
import {
  acceptedReview, canReanchor, canResolveOutdated, excerpt, reviewChange, reviewedChange, targetLines,
  type Review, type ReviewNote,
} from "./reanchor";

const zero = "0".repeat(64);
const old: ReviewNote = {
  taskId: "task", id: "old", snapshotId: "prior", filePath: "src/old.ts", startLine: 1, endLine: 1,
  originalSnippet: "", body: "  blank line\n", status: "outdated", revision: "9007199254740993",
  side: "modified", baseBlob: zero, reviewedBlob: "a".repeat(40),
};
const review: Review = {
  id: "current", path: "src/new.ts", oldPath: old.filePath,
  baseBlob: zero, reviewedBlob: "b".repeat(64),
  lines: [
    { kind: "del", text: "gone", line: 1 },
    { kind: "add", text: "", line: 1 },
    { kind: "ctx", text: "  line", line: 2 },
  ],
};
const range = { startLine: 1, endLine: 2 };

it("retains empty source and target lines, untouched text and exact i64 revisions", () => {
  const lines = targetLines(review);
  expect(excerpt(lines, { ...range, endLine: 1 })).toBe("");
  expect(excerpt(lines, range)).toBe("\n  line");
  expect(canReanchor(old, { ...review, path: old.filePath, oldPath: null })).toBe(true);
  expect(reviewChange("g", old, review, range)?.params).toMatchObject({
    reanchor: { body: old.body, revision: old.revision },
    filePath: review.path, startLine: 1, endLine: 2,
  });
  expect(reviewChange("", old, review, range)).toBeNull();
});

it("never infers a file, line, revision, source side or reviewed blob", () => {
  for (const revision of [undefined, "", "01", "0", "1e3", "-2", "9223372036854775807"]) {
    expect(canResolveOutdated({ ...old, revision }, review)).toBe(false);
  }
  expect(canResolveOutdated({ ...old, snapshotId: review.id }, review)).toBe(false);
  for (const patch of [
    { side: undefined }, { side: "original" }, { originalSnippet: null }, { originalSnippet: "a\nb" },
    { filePath: "src/other.ts" }, { baseBlob: "ab" }, { reviewedBlob: zero }, { body: "字".repeat(2731) },
  ]) {
    expect(canResolveOutdated({ ...old, ...patch }, review)).toBe(true);
    expect(reviewChange("g", { ...old, ...patch }, review, range)).toBeNull();
  }
  for (const patch of [
    { oldPath: undefined }, { reviewedBlob: zero }, { baseBlob: "A".repeat(40) },
    { lines: review.lines.slice(0, 1) }, { lines: review.lines.slice(2) },
    { lines: [...review.lines, review.lines[2]] },
    { lines: [...review.lines, { ...review.lines[2], line: 4 }] },
  ]) {
    expect(reviewChange("g", old, { ...review, ...patch }, range)).toBeNull();
  }
  for (const [startLine, endLine] of [[0, 1], [2, 1], [1, 3], [1, 1.5], [1, NaN], [1, Infinity]]) {
    expect(reviewChange("g", old, review, { startLine, endLine })).toBeNull();
  }
});

it("requires an unambiguous receipt and exact old and new projections, preserving the original revision precision", () => {
  const reply = { ok: true, requestId: "r", result: { taskId: "task" } };
  expect(acceptedReview(reply, "r", "task")).toBe(true);
  expect(acceptedReview(reply, "other", "task")).toBe(false);
  expect(acceptedReview(reply, "r", "other")).toBe(false);
  expect(acceptedReview({ ...reply, next: "x" }, "r", "task")).toBe(false);
  const closed: ReviewNote = { ...old, status: "resolved", revision: "9007199254740994", originalSnippet: null };
  const draft: ReviewNote = {
    ...old, ...range, status: "draft", revision: "1", snapshotId: review.id, id: "new",
    filePath: review.path, baseBlob: zero, reviewedBlob: review.reviewedBlob!, originalSnippet: null,
  };
  const check = (notes: ReviewNote[]) => reviewedChange(notes, old, review, draft.id, range);
  expect(reviewedChange([closed], old, review)).toBe(true);
  expect(check([closed, draft])).toBe(true);
  expect(check([closed, closed, draft])).toBe(false);
  expect(check([closed, draft, draft])).toBe(false);
  expect(check([{ ...closed, revision: "9007199254740993" }, draft])).toBe(false);
  expect(check([{ ...closed, body: "different" }, draft])).toBe(false);
  expect(check([closed])).toBe(false);
  expect(check([closed, { ...draft, status: "sent" }])).toBe(false);
  expect(check([closed, { ...draft, taskId: "other" }])).toBe(false);
  expect(check([closed, { ...draft, body: old.body.trim() }])).toBe(false);
  expect(check([closed, { ...draft, endLine: 1 }])).toBe(false);
  expect(check([closed, { ...draft, reviewedBlob: old.reviewedBlob }])).toBe(false);
});
