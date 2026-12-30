import { describe, expect, it } from "vitest";
import {
  entryPreviewRoute, externalPreviewHref, htmlFileAddress, isRouteValid, localPreviewHref, previewRoot,
  previewRoute, previewRouteUrl, pruneHtmlHistory, pushHtmlHistory, readHtmlBridgeMessage, validatePreviewSession,
} from "./localHtmlBridge";

const session = { token: "abc-123", url: "taomni-preview://localhost/abc-123/report.html" };

describe("local HTML token-bound navigation", () => {
  it.each([
    session,
    { token: "abc-123", url: "http://taomni-preview.localhost/abc-123/report.html" },
    { token: "abc-123", url: "http://127.0.0.1:54321/abc-123/report.html" },
  ])("handles native protocol platforms %s", (value) => {
    const href = localPreviewHref("assets/second%20page.html?q=1#title", value);
    expect(href).toContain("/abc-123/assets/second%20page.html?q=1#title");
    expect(previewRoute(href!, value)).toBe("assets/second%20page.html?q=1#title");
    expect(previewRouteUrl("assets/second%20page.html?q=1#title", value)).toBe(href);
    expect(localPreviewHref("../other.html", value)).toBeNull();
    expect(localPreviewHref("/different-token/secret.html", value)).toBeNull();
    expect(entryPreviewRoute(value)).toBe("report.html");
    expect(isRouteValid("assets/second%20page.html?q=1#title", value)).toBe(true);
    expect(isRouteValid("../other.html", value)).toBe(false);
  });

  it.each(["file:///etc/passwd", "javascript:alert(1)", "https://example.invalid/", "tauri://localhost/secret", "//other/path", "%252e%252e/secret", "assets/%2Fetc", "assets/%255csecret", "assets/%00", "assets/%E0%A4%A"])("rejects unsafe route %s", (href) => {
    expect(localPreviewHref(href, session)).toBeNull();
  });

  it("keeps same-root child-to-parent navigation and Unicode/percent filenames valid", () => {
    expect(localPreviewHref("../report.html", session, "taomni-preview://localhost/abc-123/sub/page.html")).toBe(session.url);
    expect(localPreviewHref("50%25.html", session)).toContain("50%25.html");
    expect(localPreviewHref("%E4%B8%AD%E6%96%87.html", session)).toContain("%E4%B8%AD%E6%96%87.html");
  });

  it.each([
    { token: "abc-123", url: "https://arbitrary.invalid/abc-123/report.html" },
    { token: "abc-123", url: "taomni-preview://localhost/other/report.html" },
    { token: "../bad", url: "taomni-preview://localhost/bad/report.html" },
    { token: "abc-123", url: "http://taomni-preview.localhost:9000/abc-123/report.html" },
    { token: "abc-123", url: "https://127.0.0.1:9000/abc-123/report.html" },
    { token: "abc-123", url: "http://127.0.0.1/abc-123/report.html" },
  ])("rejects invalid session root %s", (value) => expect(() => previewRoot(value)).toThrow());
});

describe("browser-only blob simulation", () => {
  const blob = { token: "stub-123", url: "blob:http://localhost:5000/registered" };
  it("accepts only the returned blob document and hash navigation in a browser", () => {
    expect(() => validatePreviewSession(blob)).not.toThrow();
    expect(localPreviewHref("#section", blob)).toBe(blob.url + "#section");
    expect(localPreviewHref("blob:http://localhost:5000/unrelated", blob)).toBeNull();
    expect(previewRoute(blob.url, blob)).toBe("");
    expect(previewRouteUrl("#section", blob)).toBe(blob.url + "#section");
    expect(previewRouteUrl("other.html", blob)).toBeNull();
    expect(isRouteValid("other.html", blob)).toBe(false);
  });
  it("never admits blob simulation into a native webview", () => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
    try { expect(() => validatePreviewSession(blob)).toThrow("Invalid HTML preview protocol"); }
    finally { delete (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__; }
  });
});

describe("opaque sandbox bridge authentication", () => {
  const frame = {} as Window;
  const data = { type: "taomni-html-preview", token: session.token, kind: "console", level: "warn", message: "fixture ready" };
  const event = (source: Window, payload: unknown) => ({ source, data: payload } as MessageEvent);

  it("requires both iframe source and token, not origin='null' alone", () => {
    expect(readHtmlBridgeMessage(event(frame, data), frame, session)?.message).toBe("fixture ready");
    expect(readHtmlBridgeMessage(event({} as Window, data), frame, session)).toBeNull();
    expect(readHtmlBridgeMessage(event(frame, { ...data, token: "stale-token" }), frame, session)).toBeNull();
    expect(readHtmlBridgeMessage(event(frame, { ...data, type: "other" }), frame, session)).toBeNull();
    expect(readHtmlBridgeMessage(event(frame, data), null, session)).toBeNull();
  });

  it("validates shape, bounds text, and maps unrecognized levels to log", () => {
    expect(readHtmlBridgeMessage(event(frame, { ...data, message: 4 }), frame, session)).toBeNull();
    expect(readHtmlBridgeMessage(event(frame, { ...data, href: "x".repeat(20000) }), frame, session)).toBeNull();
    const message = readHtmlBridgeMessage(event(frame, { ...data, level: "bogus", message: "x".repeat(10000) }), frame, session);
    expect(message?.level).toBe("log");
    expect(message?.message).toHaveLength(8192);
  });

  it.each(["abc-123", "ABC-123", "%61bc-123", "%2561bc-123", "%notvalid%61bc-123"])(
    "keeps the private root out of console entries and history (%s)", marker => {
      const route = "report.html?ref=" + marker;
      for (const kind of ["console", "blocked"]) {
        const payload = { ...data, kind, message: "Reading " + route, href: route };
        const message = readHtmlBridgeMessage(event(frame, payload), frame, session);
        expect(message).toMatchObject({ kind, message: "…", href: "…", level: "warn" });
      }
      const destination = localPreviewHref(route, session);
      expect(destination).toBeTruthy();
      expect(previewRoute(destination!, session)).toBeNull();
      expect(previewRouteUrl(route, session)).toBeNull();
      expect(pruneHtmlHistory({ entries: ["safe.html", route], index: 1 }, session))
        .toEqual({ entries: ["safe.html"], index: 0 });
    });

  it("keeps the private root only on the actual navigation message", () => {
    const href = "taomni-preview://localhost/abc-123/dir/chapter.html?q=100%25#first";
    const payload = { ...data, kind: "navigate", href };
    const message = readHtmlBridgeMessage(event(frame, payload), frame, session);
    expect(message?.href).toBe(href);
    expect(previewRoute(message!.href!, session)).toBe("dir/chapter.html?q=100%25#first");
    expect(readHtmlBridgeMessage(event(frame, { ...data, kind: ["console"] }), frame, session)).toBeNull();
    expect(readHtmlBridgeMessage(event(frame, { ...data, level: ["error"] }), frame, session)?.level).toBe("log");
  });

  it("accepts the full bridge kind set including navigate/external/blocked", () => {
    for (const kind of ["navigate", "external", "blocked"] as const) {
      const message = readHtmlBridgeMessage(event(frame, { type: "taomni-html-preview", token: "abc-123", kind, href: "x.html", message: "m" }), frame, session);
      expect(message).toMatchObject({ kind, href: "x.html", message: "m", level: "log" });
    }
    expect(readHtmlBridgeMessage(event(frame, { type: "taomni-html-preview", token: "abc-123", kind: "inject" }), frame, session)).toBeNull();
  });

  it.each(["file:///secret", "javascript:alert(1)", "tauri://localhost", "asset://localhost/secret", "https://user:password@example.invalid", "http://taomni-preview.localhost/other", "http://ipc.localhost/invoke", "http://asset.localhost/secret", "http://localhost/private", "http://localhost./private", "http://tauri.localhost./invoke", "http://127.0.0.1/private", "http://127.1/private", "http://[::1]/private", "http://[::ffff:127.0.0.1]/private"]) ("blocks non-public external href %s", (href) => expect(externalPreviewHref(href)).toBeNull());
  it("allows only ordinary HTTP(S) external navigation", () => expect(externalPreviewHref("https://example.invalid/docs")).toBe("https://example.invalid/docs"));
});

describe("local address and navigation history", () => {
  it("displays local file paths without exposing protocol tokens", () => {
    expect(htmlFileAddress("/docs/report.html")).toBe("file:///docs/report.html");
    expect(htmlFileAddress("\\\\server\\share\\report.html")).toBe("file://server/share/report.html");
    expect(htmlFileAddress("C:\\docs\\report.html", "child/page%20two.html", "report.html")).toBe("file:///C:/docs/child/page two.html");
    expect(htmlFileAddress("/docs/report.html", "report.html", "report.html")).toBe("file:///docs/report.html");
  });

  it("truncates forward history on new navigation and avoids duplicates", () => {
    const first = { entries: ["report.html"], index: 0 };
    const next = pushHtmlHistory(first, "two.html");
    expect(next).toEqual({ entries: ["report.html", "two.html"], index: 1 });
    expect(pushHtmlHistory(next, "two.html")).toBe(next);
    expect(pushHtmlHistory({ ...next, index: 0 }, "three.html")).toEqual({ entries: ["report.html", "three.html"], index: 1 });
  });

  it("prunes entries that fall outside the grant root", () => {
    const history = { entries: ["report.html", "sub/old.html", "../outside.html", "two.html"], index: 3 };
    const pruned = pruneHtmlHistory(history, session);
    expect(pruned).toEqual({ entries: ["report.html", "sub/old.html", "two.html"], index: 2 });
    expect(pruneHtmlHistory(pruned, session)).toBe(pruned);
  });
});
