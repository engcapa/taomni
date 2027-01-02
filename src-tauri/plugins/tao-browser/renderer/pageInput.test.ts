import { expect, it } from "vitest";
import { keyMask, PointerClicks, scrollDistance } from "./pageInput";

it("counts double and triple clicks but resets on unrelated input", () => {
  const clicks = new PointerClicks();
  const down = (time: number, button = 0, x = 25) => clicks.count("down", button, time, x, 16);
  expect(down(12)).toBe(1);
  expect(clicks.count("move", 0, 13, 25, 16)).toBe(0);
  expect(down(112)).toBe(2);
  expect(clicks.count("up", 0, 144, 25, 16)).toBe(2);
  expect(down(212)).toBe(3);
  expect(down(218)).toBe(1);
  expect(down(229, 1)).toBe(1);
  expect(down(260, 1, 72)).toBe(1);
  expect(down(762, 1, 72)).toBe(1);
  clicks.reset();
  expect(down(763, 1, 72)).toBe(1);
});

it("keeps native modifiers and never sends an out of range wheel delta", () => {
  for (let n = 0; n < 16; ++n) {
    expect(keyMask({ shiftKey: !!(n & 1), ctrlKey: !!(n & 2), altKey: !!(n & 4), metaKey: !!(n & 8) })).toBe(n);
  }
  expect(scrollDistance(20, 16)).toBe(-320);
  expect(scrollDistance(-4000, 1200)).toBe(65536);
  expect(scrollDistance(4000, 1200)).toBe(-65536);
  expect(scrollDistance(NaN, 1)).toBe(0);
});
