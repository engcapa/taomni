import { describe, expect, it } from "vitest";
import { resolveBrowserShortcut, type BrowserShortcutInput } from "./browserShortcuts";

function input(overrides: Partial<BrowserShortcutInput>): BrowserShortcutInput {
  return {
    key: "",
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    platform: "linux",
    ...overrides,
  };
}

function command(overrides: Partial<BrowserShortcutInput>, platform: BrowserShortcutInput["platform"] = "linux"): string | null {
  return resolveBrowserShortcut(input({ platform, ...overrides }))?.command ?? null;
}

describe("browser shortcut table", () => {
  it("maps address, tab, find, bookmark, downloads and reload chords on Windows/Linux", () => {
    expect(command({ key: "l", ctrlKey: true })).toBe("location");
    expect(command({ key: "t", ctrlKey: true })).toBe("newTab");
    expect(command({ key: "T", ctrlKey: true, shiftKey: true })).toBe("reopen");
    expect(command({ key: "w", ctrlKey: true })).toBe("closeTab");
    expect(command({ key: "r", ctrlKey: true })).toBe("reload");
    expect(command({ key: "f5" })).toBe("reload");
    expect(command({ key: "f", ctrlKey: true })).toBe("find");
    expect(command({ key: "d", ctrlKey: true })).toBe("bookmark");
    expect(command({ key: "j", ctrlKey: true })).toBe("downloads");
    expect(command({ key: "s", ctrlKey: true })).toBe("localSave");
  });

  it("maps macOS Command chords and Command+[ / ] history", () => {
    expect(command({ key: "l", metaKey: true }, "macos")).toBe("location");
    expect(command({ key: "r", metaKey: true }, "macos")).toBe("reload");
    expect(command({ key: "[", metaKey: true }, "macos")).toBe("back");
    expect(command({ key: "]", metaKey: true }, "macos")).toBe("forward");
    expect(command({ key: "t", metaKey: true, shiftKey: true }, "macos")).toBe("reopen");
    // Ctrl (not Command) cycles browser tabs on macOS.
    expect(command({ key: "Tab", ctrlKey: true }, "macos")).toBe("nextTab");
    expect(command({ key: "Tab", ctrlKey: true, shiftKey: true }, "macos")).toBe("previousTab");
  });

  it("maps tab cycling, history arrows, zoom, F6 and numeric tab selection", () => {
    expect(command({ key: "Tab", ctrlKey: true })).toBe("nextTab");
    expect(command({ key: "Tab", ctrlKey: true, shiftKey: true })).toBe("previousTab");
    expect(command({ key: "ArrowLeft", altKey: true })).toBe("back");
    expect(command({ key: "ArrowRight", altKey: true })).toBe("forward");
    expect(command({ key: "f6" })).toBe("focusNext");
    expect(command({ key: "f6", shiftKey: true })).toBe("focusPrevious");
    expect(command({ key: "+", ctrlKey: true, shiftKey: true })).toBe("zoomIn");
    expect(command({ key: "=", ctrlKey: true })).toBe("zoomIn");
    expect(command({ key: "-", ctrlKey: true })).toBe("zoomOut");
    expect(command({ key: "0", ctrlKey: true })).toBe("zoomReset");
    expect(command({ key: "2", ctrlKey: true })).toBe("selectTab:2");
    expect(command({ key: "9", ctrlKey: true })).toBe("selectTab:9");
  });

  it("ignores composition, AltGr and open layers", () => {
    expect(command({ key: "t", ctrlKey: true, isComposing: true })).toBeNull();
    expect(command({ key: "t", ctrlKey: true, keyCode: 229 })).toBeNull();
    // AltGr arrives as Ctrl+Alt on many layouts; character keys must stay text.
    expect(command({ key: "l", ctrlKey: true, altKey: true })).toBeNull();
    expect(command({ key: "t", ctrlKey: true, altKey: true })).toBeNull();
    expect(command({ key: "t", ctrlKey: true, layerOpen: true })).toBeNull();
    expect(command({ key: "f6", layerOpen: true })).toBeNull();
  });

  it("keeps editing keys untouched and defers history/back over editable fields", () => {
    // Editing chords never appear in the browser shortcut table.
    expect(command({ key: "c", ctrlKey: true, editable: true })).toBeNull();
    expect(command({ key: "v", ctrlKey: true, editable: true })).toBeNull();
    expect(command({ key: "z", ctrlKey: true, editable: true })).toBeNull();
    expect(command({ key: "a", ctrlKey: true, editable: true })).toBeNull();
    // History chords are marked non-editable so the DOM composer defers them in inputs.
    const altLeft = resolveBrowserShortcut(input({ key: "ArrowLeft", altKey: true, editable: true }));
    expect(altLeft?.command).toBe("back");
    expect(altLeft?.allowInEditable).toBe(false);
    // Chrome-level chords remain available from the address bar.
    const back = resolveBrowserShortcut(input({ key: "ArrowLeft", altKey: true }));
    expect(back?.command).toBe("back");
    const toggle = resolveBrowserShortcut(input({ key: "t", ctrlKey: true, editable: true }));
    expect(toggle?.command).toBe("newTab");
    expect(toggle?.allowInEditable).toBe(true);
  });

  it("ignores unrelated keys and modified digit chords", () => {
    expect(command({ key: "Enter" })).toBeNull();
    expect(command({ key: "t" })).toBeNull();
    expect(command({ key: "2", ctrlKey: true, shiftKey: true })).toBeNull();
    expect(command({ key: "F6", altKey: true })).toBeNull();
  });
});
