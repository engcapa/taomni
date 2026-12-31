import { describe, expect, it } from "vitest";
import type { DesktopWindow } from "./api";
import { refreshTargets } from "./windowTargets";

const editor: DesktopWindow = {
  id: "win:14", pid: 2, x: 1, y: 1, width: 100, height: 50, minimized: false,
  title: "QA editor", app_name: "Notes", focused: false, kind: "desktop",
};

describe("desktop targets returned by older servers", () => {
  it("ignores the legacy launch and persistence response, including missing or malformed flags", () => {
    for (const persistent_sites of [undefined, true, false, "true", 1, {}, null]) {
      const legacy = { ...editor, id: "tauri:mobile-remote-browser", kind: "tauri", focused: true, persistent_sites };
      expect(refreshTargets([legacy])).toEqual({ windows: [], selected: null });
      expect(refreshTargets([{ ...legacy, id: "win:5", kind: "tauri_browser" }]).windows).toEqual([]);
    }
  });

  it("hides only the old host and its duplicate, retaining an unrelated editor with the same title", () => {
    const legacy = { ...editor, pid: 5, id: "tauri:mobile-remote-browser", focused: true };
    const duplicate = { ...legacy, id: "win:54" };
    expect(refreshTargets([duplicate, editor, legacy])).toEqual({ windows: [editor], selected: null });
    expect(refreshTargets([legacy, editor], editor).selected).toEqual(editor);
  });

  it("does not pick a replacement after an ambiguous, lost or reused handle", () => {
    const other = { ...editor, pid: 3, id: "win:15", focused: true };
    expect(refreshTargets([editor, other]).selected).toBe(other);
    expect(refreshTargets([editor, other], editor).selected).toBe(editor);
    expect(refreshTargets([other], editor).selected).toBeNull();
    expect(refreshTargets([other], null).selected).toBeNull();
    expect(refreshTargets([editor, { ...editor, pid: 10 }], editor)).toEqual({ windows: [], selected: null });
    expect(refreshTargets([{ ...editor, pid: 10 }], editor).selected).toBeNull();
    expect(refreshTargets([{ ...editor, title: "Renamed" }], editor).selected?.title).toBe("Renamed");
  });
});
