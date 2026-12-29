import { retiredBrowserIpc } from "../../../test/retiredBrowserIpc";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Terminal } from "@xterm/xterm";
import { resetWebLinkState } from "../../../lib/webLinks/openWebLink";
import {
  installTerminalWebLinks,
  resolveTerminalWebLink,
  terminalWebLinkHrefFromText,
  terminalWebLinkMenu,
} from "./webLinks";

const mocks = vi.hoisted(() => ({
  openWebLink: vi.fn(),
  openExternalUrl: vi.fn(),
  prepare: vi.fn(),
  decide: vi.fn(),
  handler: null as null | ((event: MouseEvent, uri: string) => void),
  options: null as null | { hover?: (event: MouseEvent, text: string) => void; leave?: (event: MouseEvent, text: string) => void },
  disposed: false,
}));

vi.mock("../../../lib/webLinks/client", () => ({
  prepareWebLink: mocks.prepare,
  decideWebLink: mocks.decide,
  readWebLinkPreference: vi.fn(async () => ({ target: "ask", revision: "choice:1", warning: false })),
  listenWebLinkPreference: vi.fn(async () => () => {}),
}));
vi.mock("../../../lib/sftp", async (original) => ({
  ...await original<typeof import("../../../lib/sftp")>(),
  openExternalUrl: mocks.openExternalUrl,
}));
vi.mock("@xterm/addon-web-links", () => ({
  WebLinksAddon: class {
    constructor(handler: (event: MouseEvent, uri: string) => void, options: typeof mocks.options) {
      mocks.handler = handler;
      mocks.options = options;
    }
    dispose() { mocks.disposed = true; }
  },
}));
vi.mock("../../../lib/webLinks/openWebLink", async (original) => ({
  ...await original<typeof import("../../../lib/webLinks/openWebLink")>(),
  openWebLink: mocks.openWebLink,
}));

function fakeTerminal(): Terminal & { element: HTMLElement } {
  const element = document.createElement("div");
  document.body.append(element);
  return {
    element,
    loadAddon: vi.fn(),
  } as unknown as Terminal & { element: HTMLElement };
}

beforeEach(() => {
  resetWebLinkState();
  vi.clearAllMocks();
  mocks.handler = null;
  mocks.options = null;
  mocks.disposed = false;
  mocks.prepare.mockImplementation(async (request) => ({ ...request, warning: false, token: "terminal" }));
  mocks.decide.mockResolvedValue({ main: true });
  mocks.openWebLink.mockResolvedValue({ ok: true, target: "internal", requestId: "test" });
  mocks.openExternalUrl.mockResolvedValue(undefined);
});

afterEach(() => {
  document.body.innerHTML = "";
  resetWebLinkState();
});

describe("terminal web link resolution", () => {
  it("resolves selection URLs, including URLs embedded in selected text, and rejects file paths", () => {
    expect(terminalWebLinkHrefFromText("https://example.test/path?q=1")).toBe("https://example.test/path?q=1");
    expect(terminalWebLinkHrefFromText("see https://example.test/docs now")).toBe("https://example.test/docs");
    expect(terminalWebLinkHrefFromText("/tmp/report.html")).toBeNull();
    expect(terminalWebLinkHrefFromText("file:///tmp/report.html")).toBeNull();
    expect(terminalWebLinkHrefFromText("mailto:dev@example.test")).toBeNull();
    expect(resolveTerminalWebLink(null, "https://example.test/a")).toEqual({ href: "https://example.test/a", from: "selection" });
    expect(resolveTerminalWebLink(null, "/tmp/report.html:9")).toBeNull();
  });

  it("falls back to the hovered WebLinks target only when there is no selection", () => {
    const term = fakeTerminal();
    const registration = installTerminalWebLinks(term, { onOpenError: vi.fn() });
    mocks.options?.hover?.(new MouseEvent("mousemove"), "https://example.test/hovered");
    expect(resolveTerminalWebLink(term, "")).toEqual({ href: "https://example.test/hovered", from: "hover" });
    // A selection that is not a web link must not silently substitute the hovered link.
    expect(resolveTerminalWebLink(term, "/tmp/report.html")).toBeNull();
    expect(resolveTerminalWebLink(term, "https://example.test/selected")).toEqual({ href: "https://example.test/selected", from: "selection" });
    mocks.options?.leave?.(new MouseEvent("mouseleave"), "https://example.test/hovered");
    expect(resolveTerminalWebLink(term, "")).toBeNull();
    registration.dispose();
    expect(mocks.disposed).toBe(true);
  });
});

describe("terminal web link activation and menu", () => {
  it("dispatches left-click activation through openWebLink and ignores right-click/menu activation", async () => {
    const term = fakeTerminal();
    const onOpenError = vi.fn();
    const registration = installTerminalWebLinks(term, { onOpenError });
    mocks.handler?.(new MouseEvent("click", { button: 0 }), "https://example.test/a");
    await vi.waitFor(() => expect(mocks.openWebLink).toHaveBeenCalledWith({
      href: "https://example.test/a", source: "terminal", signal: expect.any(AbortSignal), isValid: expect.any(Function),
    }));
    mocks.handler?.(new MouseEvent("click", { button: 2 }), "https://example.test/a");
    mocks.handler?.(new MouseEvent("click", { button: 0 }), "file:///tmp/a.txt");
    await Promise.resolve();
    expect(mocks.openWebLink).toHaveBeenCalledTimes(1);
    registration.dispose();
  });

  it("reports an activation failure instead of falling back", async () => {
    const term = fakeTerminal();
    const onOpenError = vi.fn();
    mocks.openWebLink.mockResolvedValueOnce({ ok: false, error: "Could not open the link in the built-in browser.", code: "internal-failed", retryable: true });
    const registration = installTerminalWebLinks(term, { onOpenError });
    mocks.handler?.(new MouseEvent("click", { button: 0 }), "https://example.test/a");
    await vi.waitFor(() => expect(onOpenError).toHaveBeenCalledWith("Could not open the link in the built-in browser."));
    registration.dispose();
  });

  it("keeps ask unmarked and sends only the frozen selection or hovered link", async () => {
    const term = fakeTerminal();
    const report = vi.fn();
    const translate = (key: string) => `tr:${key}`;
    const registration = installTerminalWebLinks(term, { onOpenError: report });
    mocks.options?.hover?.(new MouseEvent("mousemove"), "https://example.test/hovered");
    const items = terminalWebLinkMenu(term, "", report, translate);
    expect(items.map((item) => item.testId)).toEqual(expect.arrayContaining([
      "context-menu-item-web-open-internal",
      "context-menu-item-web-open-system",
      "context-menu-item-web-copy-link",
    ]));
    const internal = items.find((item) => item.testId === "context-menu-item-web-open-internal")!;
    const system = items.find((item) => item.testId === "context-menu-item-web-open-system")!;
    expect(internal.detail).toBeUndefined();
    expect(internal.checked).toBe(false);
    expect(system.checked).toBe(false);
    system.onClick?.();
    await vi.waitFor(() => expect(mocks.decide).toHaveBeenCalledWith("terminal", "system"));
    expect(mocks.prepare).toHaveBeenCalledWith(expect.objectContaining({
      href: "https://example.test/hovered", target: "system", source: "terminal",
    }));
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(retiredBrowserIpc).not.toHaveBeenCalled();
    registration.dispose();
  });

  it("keeps file:// selections out of the web menu even when the terminal is local", () => {
    const term = fakeTerminal();
    expect(terminalWebLinkMenu(term, "/tmp/report.html:9", vi.fn())).toEqual([]);
    expect(terminalWebLinkMenu(term, "file:///tmp/report.html", vi.fn())).toEqual([]);
    expect(terminalWebLinkMenu(term, "", vi.fn())).toEqual([]);
  });

  it("becomes a no-op when the terminal source is no longer connected", async () => {
    const term = fakeTerminal();
    term.element.remove();
    const report = vi.fn();
    const items = terminalWebLinkMenu(term, "https://example.test/a", report, (key) => key);
    const internal = items.find((item) => item.testId === "context-menu-item-web-open-internal")!;
    internal.onClick?.();
    await Promise.resolve();
    expect(mocks.openWebLink).not.toHaveBeenCalled();
    expect(report).not.toHaveBeenCalled();
  });
});

it("retires a pending click, late error, hover and menu when an addon is replaced", async () => {
  const term = fakeTerminal();
  let finish!: (result: { ok: false; error: string }) => void;
  mocks.openWebLink.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const report = vi.fn();
  const first = installTerminalWebLinks(term, { onOpenError: report });
  const click = mocks.handler!;
  const hover = mocks.options!.hover!;
  const items = terminalWebLinkMenu(term, "https://example.test/a", report);
  click(new MouseEvent("click"), "https://example.test/a");
  const request = mocks.openWebLink.mock.calls[0][0];
  expect(request.isValid()).toBe(true);
  expect(request.signal.aborted).toBe(false);
  const next = installTerminalWebLinks(term, { onOpenError: report });
  mocks.options!.hover!(new MouseEvent("mousemove"), "https://example.test/current");
  hover(new MouseEvent("mousemove"), "https://example.test/stale");
  first.dispose();
  expect(request.isValid()).toBe(false);
  expect(request.signal.aborted).toBe(true);
  expect(resolveTerminalWebLink(term, "")?.href).toBe("https://example.test/current");
  items.find((row) => row.testId === "context-menu-item-web-open-system")!.onClick?.();
  click(new MouseEvent("click"), "https://example.test/a");
  finish({ ok: false, error: "old terminal" });
  await Promise.resolve();
  expect(mocks.openWebLink).toHaveBeenCalledOnce();
  expect(mocks.prepare).not.toHaveBeenCalled();
  expect(report).not.toHaveBeenCalled();
  next.dispose();
});

it("rejects a replaced terminal element even if its old element is connected", async () => {
  const term = fakeTerminal();
  const menu = terminalWebLinkMenu(term, "https://example.test/a", vi.fn());
  Object.defineProperty(term, "element", { value: document.body });
  menu.find((row) => row.testId === "context-menu-item-web-open-system")!.onClick?.();
  await Promise.resolve();
  expect(mocks.prepare).not.toHaveBeenCalled();
  expect(mocks.decide).not.toHaveBeenCalled();
});

it("cancels a prepared system handoff if the PTY is disposed before the offer returns", async () => {
  const term = fakeTerminal();
  const report = vi.fn();
  const registration = installTerminalWebLinks(term, { onOpenError: report });
  let finish!: (value: unknown) => void;
  mocks.prepare.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const items = terminalWebLinkMenu(term, "https://example.test/held", report);
  items.find((row) => row.testId === "context-menu-item-web-open-system")!.onClick?.();
  await vi.waitFor(() => expect(mocks.prepare).toHaveBeenCalledOnce());
  registration.dispose();
  finish({ token: "pending-offer", href: "https://example.test/held", warning: false, target: "system" });
  await vi.waitFor(() => expect(mocks.decide).toHaveBeenCalledWith("pending-offer", "cancel"));
  expect(mocks.decide).toHaveBeenCalledOnce();
  expect(report).not.toHaveBeenCalled();
  expect(mocks.openExternalUrl).not.toHaveBeenCalled();
  expect(retiredBrowserIpc).not.toHaveBeenCalled();
});
