import { afterEach, describe, expect, it, vi } from "vitest";
import { buildMailWebLinkMenuRows } from "./mailWebLinkMenu";

function installHost(webLinks: Record<string, unknown>): void {
  Object.defineProperty(globalThis, "__taomniMailRendererHost", { value: { webLinks }, configurable: true });
}

afterEach(() => {
  Reflect.deleteProperty(globalThis, "__taomniMailRendererHost");
});

describe("mail reader link menu rows", () => {
  it.each(["ask", "plugin"])("shows module options without claiming a built-in browser for %s", (target) => {
    installHost({
      openMailWebLink: vi.fn(),
      getMailWebLinkDefaultTarget: () => target,
      isMailWebLinkHostAvailable: () => true,
    });
    const rows = buildMailWebLinkMenuRows({ href: "https://example.test/a", open: vi.fn(), copy: vi.fn() });
    expect(rows[0]).toMatchObject({ label: "Browser module options…", checked: target === "plugin" });
    expect(rows[1]).toMatchObject({ label: "Open in system browser", checked: false });
    expect(rows[2].label).toBe("Copy link");
  });

  it("offers default-marked one-time internal/system choices plus copy when the host supports the boundary", () => {
    installHost({
      openMailWebLink: vi.fn(),
      getMailWebLinkDefaultTarget: () => "internal",
      isMailWebLinkHostAvailable: () => true,
    });
    const open = vi.fn();
    const copy = vi.fn();
    const rows = buildMailWebLinkMenuRows({ href: "https://example.test/a", open, copy });
    expect(rows.map((row) => row.testId)).toEqual([
      "context-menu-item-web-open-internal",
      "context-menu-item-web-open-system",
      "context-menu-item-web-copy-link",
    ]);
    expect(rows[0]).toMatchObject({ checked: true, detail: "Default", role: "menuitemradio" });
    expect(rows[1]).toMatchObject({ checked: false, role: "menuitemradio" });
    rows[0].onClick();
    rows[1].onClick();
    rows[2].onClick();
    expect(open).toHaveBeenNthCalledWith(1, "https://example.test/a", "internal");
    expect(open).toHaveBeenNthCalledWith(2, "https://example.test/a", "system");
    expect(copy).toHaveBeenCalledWith("https://example.test/a");
  });

  it("marks system as default when the preference says so", () => {
    installHost({
      openMailWebLink: vi.fn(),
      getMailWebLinkDefaultTarget: () => "system",
      isMailWebLinkHostAvailable: () => true,
    });
    const rows = buildMailWebLinkMenuRows({ href: "https://example.test/a", open: vi.fn(), copy: vi.fn() });
    expect(rows[0].checked).toBe(false);
    expect(rows[1]).toMatchObject({ checked: true, detail: "Default" });
  });

  it("keeps the legacy single action on older hosts and for non-web anchors", () => {
    installHost({});
    const open = vi.fn();
    const copy = vi.fn();
    const legacy = buildMailWebLinkMenuRows({ href: "https://example.test/a", open, copy });
    expect(legacy.map((row) => row.label)).toEqual(["Copy link address", "Open link in browser"]);
    legacy[1].onClick();
    expect(open).toHaveBeenCalledWith("https://example.test/a");

    installHost({
      openMailWebLink: vi.fn(),
      getMailWebLinkDefaultTarget: () => "internal",
      isMailWebLinkHostAvailable: () => true,
    });
    const mailto = buildMailWebLinkMenuRows({ href: "mailto:dev@example.test", open, copy });
    expect(mailto.map((row) => row.label)).toEqual(["Copy link address", "Open link in browser"]);
    mailto[1].onClick();
    expect(open).toHaveBeenLastCalledWith("mailto:dev@example.test");
  });
});
