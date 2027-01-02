import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { beginOfsReviewClock, bindOfsReviewClock, remainingOfsReview } from "./ofsReviewDeadline";

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1700000000000);
});
afterEach(() => vi.useRealTimers());

it("bounds the original OFS offer from before the inspection IPC, not from its late receipt", () => {
  const original = beginOfsReviewClock();
  vi.advanceTimersByTime(15000);
  expect(bindOfsReviewClock(original, "original", Date.now() + 60000)).toBe(true);
  expect(remainingOfsReview(original, "other")).toBe(0);
  expect(remainingOfsReview(original, "original")).toBe(45000);
  vi.advanceTimersByTime(44999);
  expect(remainingOfsReview(original, "original")).toBe(1);
  vi.advanceTimersByTime(1);
  expect(remainingOfsReview(original, "original")).toBe(0);
  vi.setSystemTime(1700000001000);
  expect(remainingOfsReview(original, "original")).toBe(0);
  const fresh = beginOfsReviewClock();
  expect(bindOfsReviewClock(fresh, "fresh", Date.now() + 60000)).toBe(true);
  expect(remainingOfsReview(fresh, "fresh")).toBe(60000);
});

it("only tightens the server deadline and irreversibly rejects an earlier observed wall instant", () => {
  const original = beginOfsReviewClock();
  expect(bindOfsReviewClock(original, "original", Date.now() + 20000)).toBe(true);
  vi.advanceTimersByTime(5000);
  expect(remainingOfsReview(original, "original")).toBe(15000);
  vi.setSystemTime(1700000010000);
  expect(remainingOfsReview(original, "original")).toBe(10000);
  vi.setSystemTime(1700000009000);
  expect(remainingOfsReview(original, "original")).toBe(0);
  vi.setSystemTime(1700000010000);
  expect(remainingOfsReview(original, "original")).toBe(0);
});

it("never binds a late or rewound inspection to a revived original clock", () => {
  const elapsed = beginOfsReviewClock();
  vi.advanceTimersByTime(61000);
  vi.setSystemTime(1700000001000);
  expect(bindOfsReviewClock(elapsed, "late", Date.now() + 60000)).toBe(false);
  expect(remainingOfsReview(elapsed, "late")).toBe(0);
  const rewound = beginOfsReviewClock();
  vi.setSystemTime(1700000000000);
  expect(bindOfsReviewClock(rewound, "rewound", Date.now() + 60000)).toBe(false);
  expect(bindOfsReviewClock(rewound, "different", Date.now() + 60000)).toBe(false);
});
