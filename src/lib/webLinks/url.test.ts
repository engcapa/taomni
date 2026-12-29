import { afterEach, describe, expect, it } from "vitest";
import { MAX_URL_LENGTH } from "./limits";
import { displayHost, setReservedLocalPorts, validateWebUrl } from "./url";

afterEach(() => setReservedLocalPorts([]));

describe("Core web destinations without the address bar", () => {
  it("preserves the full destination and limits status labels to the hostname", () => {
    const input = "https://Example.test:8443/path?v=one%20two#anchor";
    const destination = validateWebUrl(input);
    expect(destination.ok && destination.url.href).toBe("https://example.test:8443/path?v=one%20two#anchor");
    expect(displayHost(input)).toBe("example.test");
    expect(displayHost("not a destination")).toBe("");
  });

  it("enforces the shared maximum on the trimmed destination", () => {
    const target = "https://example.test/".padEnd(MAX_URL_LENGTH, "x");
    expect(validateWebUrl(" " + target + " ").ok).toBe(true);
    expect(validateWebUrl(target + "x")).toEqual({ ok: false, reason: "too-long" });
  });

  it.each(["http://localhost:1980", "http://work.localhost:1980", "http://[::ffff:127.0.0.1]:1980/",
    "https://ipc.localhost", "http://tauri.localhost", "https://taomni-preview.localhost",
    "http://[::ffff:169.254.169.254]/", "http://0.0.0.0/", "https://169.254.169.254/latest/meta-data/"])(
    "reserves the application and metadata destination %s", href => {
      expect(validateWebUrl(href)).toEqual({ ok: false, reason: "reserved-address" });
    },
  );

  it("updates additional local control ports without rejecting ordinary local links", () => {
    setReservedLocalPorts([45999]);
    expect(validateWebUrl("http://127.0.0.1:45999/")).toEqual({ ok: false, reason: "reserved-address" });
    expect(validateWebUrl("http://127.0.0.1:45998/").ok).toBe(true);
    expect(validateWebUrl("http://localhost:4321/").ok).toBe(true);
    setReservedLocalPorts([]);
    expect(validateWebUrl("http://127.0.0.1:45999/").ok).toBe(true);
    expect(validateWebUrl("http://localhost:1980/").ok).toBe(false);
  });

  it.each(["hello world", "/tmp/report", "javascript:alert(1)", "data:text/html,hi", "file:///tmp/a.html",
    "blob:https://example.org/x", "tauri://localhost", "https://u:p@example.org/", "not a url", "http://"])(
    "never upgrades %s into a web address or search", raw => {
      expect(validateWebUrl(raw).ok).toBe(false);
    },
  );
});
