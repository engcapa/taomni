import { expect, it, vi } from "vitest";
import { loadCraftFonts } from "./craftFrame.js";

it("shares font requests across groups and loads up to four together", async () => {
  const pending = new Map();
  const load = vi.fn((family) => new Promise((resolve) => {
    pending.set(family, resolve);
  }));
  const complete = loadCraftFonts({
    families: ["A", "B", "C", "D", "E"],
    fallbacks: [["B", "F"], ["C", "G"]],
  }, load);
  expect([...pending.keys()]).toEqual(["A", "B", "C", "D"]);
  pending.get("A")(true);
  await vi.waitFor(() => expect(pending.has("E")).toBe(true));
  pending.get("B")(false);
  pending.get("C")(true);
  pending.get("D")(true);
  pending.get("E")(true);
  await vi.waitFor(() => expect(pending.has("F")).toBe(true));
  pending.get("F")(true);
  await complete;
  expect(load.mock.calls.flat()).toEqual(["A", "B", "C", "D", "E", "F"]);
});
