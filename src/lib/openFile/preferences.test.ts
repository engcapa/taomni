import { beforeEach, describe, expect, it } from "vitest";
import { DEFAULT_FILE_OPEN_PREFERENCES, FILE_OPEN_PREFERENCES_KEY, resetFileOpenPreferences, setFileOpenPreferences, useFileOpenPreferences } from "./preferences";
import { activeViewerCommands } from "./viewerCommands";
import { useAppStore } from "../../stores/appStore";
import { useDocumentStore } from "../../stores/documentStore";
beforeEach(() => { localStorage.clear(); resetFileOpenPreferences(); useAppStore.setState({ tabs: [], activeTabId: null, activeSideTab: "sessions" }); useDocumentStore.setState({ documents: {} }); });
describe("file-open preferences", () => {
  it("persists partial updates and restores exact defaults", () => {
    setFileOpenPreferences({ associations: { txt: "system" }, fontSize: 24 });
    setFileOpenPreferences({ wrap: false });
    expect(useFileOpenPreferences.getState()).toMatchObject({ associations: { txt: "system" }, fontSize: 24, wrap: false });
    expect(JSON.parse(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)!)).toMatchObject({ wrap: false, fontSize: 24 });
    resetFileOpenPreferences(); expect(useFileOpenPreferences.getState()).toEqual(DEFAULT_FILE_OPEN_PREFERENCES);
  });
  it("bounds malformed preference values", () => {
    setFileOpenPreferences({ fontSize: 1000, associations: { "../x": "system", md: "taomni" } });
    expect(useFileOpenPreferences.getState().fontSize).toBe(32);
    expect(useFileOpenPreferences.getState().associations).toEqual({ md: "taomni" });
    expect(useFileOpenPreferences.getState()).not.toHaveProperty("htmlProxyMode");
    expect(JSON.parse(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)!)).not.toHaveProperty("htmlScripts");
  });
  it.each([
    { htmlNetwork: "ask" },
    { htmlScripts: false, htmlNetwork: "ask", htmlProxyMode: "none" },
    { htmlScripts: "malformed", htmlCustomProxy: { host: "previous", password_ref: "legacy" } },
  ])("preserves the original HTML fields and their absence during unrelated edits and resets", original => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, JSON.stringify(original));
    setFileOpenPreferences({ markdownProxyMode: "none", wrap: false });
    resetFileOpenPreferences();
    const raw = JSON.parse(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)!);
    expect(Object.fromEntries(Object.entries(raw).filter(([key]) => key.startsWith("html")))).toEqual(original);
    expect(raw).toMatchObject({ markdownProxyMode: "app", wrap: true });
    expect(useFileOpenPreferences.getState()).not.toHaveProperty("htmlCustomProxy");
  });
  it.each(["broken", '{"htmlScripts":false,"htmlScripts":true}'])("leaves damaged evidence intact (%s)", raw => {
    localStorage.setItem(FILE_OPEN_PREFERENCES_KEY, raw);
    setFileOpenPreferences({ markdownImageDir: "recovered" });
    expect(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)).toBe(raw);
    window.dispatchEvent(new StorageEvent("storage", { key: FILE_OPEN_PREFERENCES_KEY }));
    expect(useFileOpenPreferences.getState().markdownImageDir).toBe("recovered");
    resetFileOpenPreferences();
    expect(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)).toBe(raw);
    expect(useFileOpenPreferences.getState()).toEqual(DEFAULT_FILE_OPEN_PREFERENCES);
  });
  it("does not contribute save commands for unrelated tabs", () => {
    expect(activeViewerCommands()).toBeNull();
  });
});
