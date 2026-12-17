import { describe, expect, it } from "vitest";
import {
  browserDetachedPreviewUrl,
  browserWindowLabel,
  browserWindowRouteHash,
  parseBrowserRoute,
} from "./browserWindow";

describe("browser window routing", () => {
  it("parses hash and query routes with a safe identifier", () => {
    expect(parseBrowserRoute("#browser=abc-123", "")).toEqual({ id: "abc-123" });
    expect(parseBrowserRoute("", "?browser=abc-123")).toEqual({ id: "abc-123" });
    expect(parseBrowserRoute("#browser=abc-123&x=1", "?other=1")).toEqual({ id: "abc-123" });
    expect(parseBrowserRoute("", "?foo=1&browser=win_42")).toEqual({ id: "win_42" });
  });

  it("rejects missing, malformed or unsafe identifiers", () => {
    expect(parseBrowserRoute("", "")).toBeNull();
    expect(parseBrowserRoute("#browser=", "")).toBeNull();
    expect(parseBrowserRoute("#browser=../secret", "")).toBeNull();
    expect(parseBrowserRoute("#browser=a/b", "")).toBeNull();
    expect(parseBrowserRoute("#browser=abc", "")).toBeNull();
    expect(parseBrowserRoute("#browser=" + "x".repeat(100) + "abc", "")).toBeNull();
    expect(parseBrowserRoute("#browser=<script>", "")).toBeNull();
    expect(parseBrowserRoute("#terminal=abc-123", "?browser=")).toBeNull();
  });

  it("builds the native window label, hash and preview URL", () => {
    expect(browserWindowLabel("abc-123")).toBe("browser-abc-123");
    expect(browserWindowRouteHash("abc-123")).toBe("#browser=abc-123");
    expect(browserWindowRouteHash("a b")).toBe("#browser=a%20b");
    const url = browserDetachedPreviewUrl("abc-123");
    expect(url).toContain("browser=abc-123");
    expect(url).not.toContain("#");
  });
});
