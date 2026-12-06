import { expect, it, vi } from "vitest";
import { loadCraftFonts } from "./craftFrame.js";

it("shares font requests across groups and loads up to four together", async () => {
  const pending = new Map();
  const load = vi.fn((family, style) => new Promise((resolve) => {
    expect(style).toBe("regular");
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
  expect(load.mock.calls.map(([family]) => family)).toEqual(["A", "B", "C", "D", "E", "F"]);
});

it("loads styles only for resolved families after reserving the regular font budget", async () => {
  const load = vi.fn(async (family, style) => family !== "Unavailable" && style !== "italic");
  await loadCraftFonts({
    families: ["Unavailable", "Microsoft YaHei"],
    fallbacks: [["Unavailable", "Microsoft YaHei", "Noto Sans CJK SC"]],
    styles: ["bold", "italic", "boldItalic"],
  }, load);
  expect(load.mock.calls).toEqual([
    ["Unavailable", "regular"], ["Microsoft YaHei", "regular"],
    ["Microsoft YaHei", "bold"], ["Microsoft YaHei", "italic"], ["Microsoft YaHei", "boldItalic"],
  ]);
});
