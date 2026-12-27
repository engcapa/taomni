import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  copyMailWebLink,
  getMailWebLinkDefaultTarget,
  getMailWebLinkDefaultTargetViaHost,
  isMailWebLinkHostAvailable,
  isMailWebLinkHostAvailableViaHost,
  MAIL_WEB_LINK_INVALID_ERROR,
  MAIL_WEB_LINK_SYSTEM_ERROR,
  openMailWebLink,
  openMailWebLinkViaHost,
  type MailWebLinkHostService,
} from "./webLinks";

const mocks = vi.hoisted(() => ({
  shellOpen: vi.fn(),
  openWebLink: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-shell", () => ({ open: mocks.shellOpen }));
vi.mock("../browser/openWebLink", async (original) => {
  const actual = await original<typeof import("../browser/openWebLink")>();
  return { ...actual, openWebLink: mocks.openWebLink };
});

function installHost(service: Partial<MailWebLinkHostService>): void {
  Object.defineProperty(globalThis, "__taomniMailRendererHost", {
    value: { webLinks: service },
    configurable: true,
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.shellOpen.mockResolvedValue(undefined);
  mocks.openWebLink.mockResolvedValue({ ok: true, target: "internal", requestId: "r1" });
});

afterEach(() => {
  Reflect.deleteProperty(globalThis, "__taomniMailRendererHost");
});

describe("mail web link host boundary (renderer side)", () => {
  it("prefers the host callback and forwards source, target and requestId", async () => {
    const open = vi.fn(async () => ({ ok: true, target: "internal" as const, deduplicated: false }));
    installHost({
      openMailWebLink: open,
      getMailWebLinkDefaultTarget: () => "internal",
      isMailWebLinkHostAvailable: () => true,
    });
    const result = await openMailWebLink("https://example.test/a", "mail", "system", "gesture-1");
    expect(result).toEqual({ ok: true, target: "internal", deduplicated: false });
    expect(open).toHaveBeenCalledWith("https://example.test/a", "mail", "system", "gesture-1");
    expect(mocks.shellOpen).not.toHaveBeenCalled();
    expect(getMailWebLinkDefaultTarget()).toBe("internal");
    expect(isMailWebLinkHostAvailable()).toBe(true);
  });

  it("does not fall back to the system browser when the host callback fails", async () => {
    const open = vi.fn(async () => ({ ok: false, error: "Could not open the link in the built-in browser.", code: "internal-failed", retryable: true }));
    installHost({
      openMailWebLink: open,
      getMailWebLinkDefaultTarget: () => "internal",
      isMailWebLinkHostAvailable: () => true,
    });
    const result = await openMailWebLink("https://example.test/a", "mail", "default");
    expect(result).toMatchObject({ ok: false, code: "internal-failed", retryable: true });
    expect(mocks.shellOpen).not.toHaveBeenCalled();
  });

  it("keeps the previous external behaviour on older hosts without a webLinks service", async () => {
    installHost({});
    expect(isMailWebLinkHostAvailable()).toBe(false);
    expect(getMailWebLinkDefaultTarget()).toBe("system");
    const result = await openMailWebLink("https://example.test/a", "mail", "internal");
    expect(result).toEqual({ ok: true, target: "system" });
    expect(mocks.shellOpen).toHaveBeenCalledWith("https://example.test/a");

    // Non-web links are never forwarded through the web-link boundary.
    expect(await openMailWebLink("mailto:dev@example.test")).toMatchObject({ ok: false, code: "invalid-url" });
    expect(mocks.shellOpen).toHaveBeenCalledTimes(1);
  });

  it("reports a system-open failure with a URL-free retryable message", async () => {
    installHost({});
    mocks.shellOpen.mockRejectedValueOnce(new Error("xdg-open failed for https://example.test/?token=secret"));
    const result = await openMailWebLink("https://example.test/a");
    expect(result).toMatchObject({ ok: false, target: "system", code: "system-failed", retryable: true });
    expect(result.error).toBe(MAIL_WEB_LINK_SYSTEM_ERROR);
    expect(result.error).not.toContain("secret");
  });

  it("reports a missing host and invalid URLs without touching the system browser", async () => {
    Reflect.deleteProperty(globalThis, "__taomniMailRendererHost");
    expect(isMailWebLinkHostAvailable()).toBe(false);
    expect(getMailWebLinkDefaultTarget()).toBe("system");
    expect(await openMailWebLink("javascript:alert(1)")).toMatchObject({ ok: false, error: MAIL_WEB_LINK_INVALID_ERROR });
    expect(mocks.shellOpen).not.toHaveBeenCalled();
  });

  it("copies through the host when available and falls back to the shared clipboard", async () => {
    const copy = vi.fn(async () => ({ ok: true }));
    installHost({
      openMailWebLink: vi.fn(),
      getMailWebLinkDefaultTarget: () => "internal",
      isMailWebLinkHostAvailable: () => true,
      copyMailWebLink: copy,
    });
    expect(await copyMailWebLink("https://example.test/a")).toEqual({ ok: true });
    expect(copy).toHaveBeenCalledWith("https://example.test/a");
  });
});

describe("mail web link host implementation", () => {
  it("maps unified dispatch results onto the narrow host shape", async () => {
    mocks.openWebLink.mockResolvedValueOnce({ ok: true, target: "internal", requestId: "r1" });
    expect(await openMailWebLinkViaHost("https://example.test/a", "mail", "internal", "r1")).toEqual({
      ok: true,
      target: "internal",
    });
    expect(mocks.openWebLink).toHaveBeenCalledWith({
      href: "https://example.test/a",
      source: "mail",
      moduleId: "taomni-plugin-mail",
      target: "internal",
      requestId: "r1",
    });

    mocks.openWebLink.mockResolvedValueOnce({
      ok: false,
      error: "Could not open the link in the built-in browser.",
      code: "internal-failed",
      retryable: true,
      target: "internal",
    });
    expect(await openMailWebLinkViaHost("https://example.test/a")).toEqual({
      ok: false,
      error: "Could not open the link in the built-in browser.",
      code: "internal-failed",
      retryable: true,
      target: "internal",
    });
  });

  it("exposes the current default target and availability to the host boundary", () => {
    expect(getMailWebLinkDefaultTargetViaHost()).toBe("internal");
    expect(isMailWebLinkHostAvailableViaHost()).toBe(true);
  });
});
