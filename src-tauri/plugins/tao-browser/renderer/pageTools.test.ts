import { expect, it, vi } from "vitest";
import { PageTools, toolItems, toolShortcut, zoomShortcut, type ToolStatus } from "./pageTools";

it("zooms the active page without consuming AltGr, composition or a different platform modifier", () => {
  for (const mac of [true, false]) {
    const ctrl = (params: KeyboardEventInit) => zoomShortcut(new KeyboardEvent("keydown", {
      ctrlKey: !mac, metaKey: mac, ...params,
    }), mac);
    expect(ctrl({ key: "+" })).toBe("zoomIn");
    expect(ctrl({ key: "=" })).toBe("zoomIn");
    expect(ctrl({ code: "NumpadSubtract" })).toBe("zoomOut");
    expect(ctrl({ key: "0" })).toBe("zoomReset");
    expect(ctrl({ key: "0", altKey: true })).toBeUndefined();
    expect(ctrl({ key: "-", ctrlKey: mac, metaKey: !mac })).toBeUndefined();
    expect(ctrl({ key: "=", isComposing: true })).toBeUndefined();
  }
});

it("maps only the platform chords including macOS Option dead keys", () => {
  const check = (params: KeyboardEventInit, mac = false) => toolShortcut(new KeyboardEvent("keydown", params), mac);
  expect(check({ ctrlKey: true, key: "u" })).toBe("viewSource");
  expect(check({ ctrlKey: true, shiftKey: true, key: "I" })).toBe("showDevTools");
  expect(check({ ctrlKey: true, shiftKey: true, key: "I" }, true)).toBeUndefined();
  for (const mac of [true, false]) {
    expect(check({ key: "F12" }, mac)).toBe("toggleDevTools");
    expect(check({ key: "F12", altKey: true }, mac)).toBeUndefined();
    expect(check({ key: "F12", isComposing: true }, mac)).toBeUndefined();
    expect(check({ key: "u", ctrlKey: true, altKey: true }, mac)).toBeUndefined();
  }
  const dead = { key: "Dead", code: "KeyI", metaKey: true, altKey: true };
  expect(check(dead, true)).toBe("showDevTools");
  expect(check({ ...dead, code: "KeyU" }, true)).toBe("viewSource");
  expect(check({ ...dead, shiftKey: true }, true)).toBeUndefined();
  expect(check(dead)).toBeUndefined();
  expect(toolShortcut({ key: "u", ctrlKey: true, getModifierState: () => true } as unknown as KeyboardEvent)).toBeUndefined();
});

it("rejects an expired menu, forged receipt, changed protocol and duplicate requests", () => {
  const publish = vi.fn();
  const tools = new PageTools(publish);
  const dispatch = vi.fn();
  tools.capabilities(1, 1, 1);
  const status = publish.mock.calls[0][0];
  const hit = { x: 10, y: 12, frame: 8, viewport: 6 };
  const items = toolItems(status, dispatch, (en) => en, { hit });
  expect(items.map((item) => item.label)).toEqual(["Inspect element"]);
  items[0].onClick();
  expect(dispatch).toHaveBeenCalledWith("inspectElement", 1, hit);
  tools.capabilities(1, 1, 2);
  expect(tools.command("inspectElement", 1, hit)).toBeUndefined();
  expect(tools.command("inspectElement", 2, hit)).toEqual({ kind: "pageTool", action: "inspectElement",
    document: 2, request: 1, x: 10, y: 12, frame: 8 });
  expect(tools.command("showDevTools", 2)).toBeUndefined();
  expect(() => tools.receipt(2, 1, 1)).toThrow();
  expect(() => tools.receipt(2, 2, 2)).toThrow();
  expect(() => tools.receipt(10, 2, 1)).toThrow();
  tools.receipt(8, 2, 1);
  expect(publish.mock.lastCall?.[0]).toMatchObject({ error: 8, open: false });
  expect(() => tools.receipt(8, 2, 1)).toThrow();
  expect(() => tools.capabilities(2, 1, 2)).toThrow();
  expect(() => tools.capabilities(1, 2, 3)).toThrow();
});

it("requires independent context and supervisor receipts for a verified surface", () => {
  const changes: ToolStatus[] = [];
  const session = new PageTools((value) => changes.push(value));
  session.capabilities(7, 0x201, 0);
  expect(changes.at(-1)).toMatchObject({ transport: "chromeDefault", sandboxVerified: false });
  session.capabilities(7, 0x10201, 1);
  expect(changes.at(-1)).toMatchObject({ transport: "chromeDefault", sandboxVerified: true });
  expect(() => session.capabilities(7, 0x201, 1)).toThrow();
  expect(() => session.capabilities(7, 0x10101, 1)).toThrow();
  expect(() => session.capabilities(7, 0x10001, 1)).toThrow();
});
