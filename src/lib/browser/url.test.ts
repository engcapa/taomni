import { describe, expect, it } from "vitest";
import {
  buildSearchUrl,
  classifyAddressInput,
  DEFAULT_SEARCH_TEMPLATE,
  DUCKDUCKGO_SEARCH_TEMPLATE,
  encodeQueryValue,
  GOOGLE_SEARCH_TEMPLATE,
  knownSearchEngine,
  normalizeUrlKey,
  sanitizeDownloadFilename,
  setReservedLocalPorts,
  validateSearchTemplate,
  validateWebUrl,
} from "./url";

describe("address-bar input classification", () => {
  it("navigates explicit URLs and host-like input with the documented scheme defaults", () => {
    const cases: [string, string][] = [
      ["https://example.org/a?q=1", "https://example.org/a?q=1"],
      ["http://intranet:8080", "http://intranet:8080/"],
      ["example.org/docs", "https://example.org/docs"],
      ["localhost:3000/app", "http://localhost:3000/app"],
      ["127.0.0.1:8080", "http://127.0.0.1:8080/"],
      ["[::1]:9000/x", "http://[::1]:9000/x"],
      ["192.168.1.10:8080", "https://192.168.1.10:8080/"],
      ["intranet:8443", "https://intranet:8443/"],
    ];
    for (const [input, expected] of cases) {
      expect(classifyAddressInput(input), input).toEqual({ kind: "navigate", url: expected });
    }
  });

  it("treats plain words and Chinese phrases as searches only", () => {
    for (const input of ["git 合并分支", "example", "rust lang", "中文 + & 100%"]) {
      const decision = classifyAddressInput(input, DEFAULT_SEARCH_TEMPLATE);
      expect(decision.kind, input).toBe("search");
      if (decision.kind === "search") {
        expect(decision.query).toBe(input);
        expect(decision.url.startsWith("https://www.bing.com/search?q=")).toBe(true);
      }
    }
    const decision = classifyAddressInput("中文 + & 100%", DEFAULT_SEARCH_TEMPLATE);
    expect(decision).toEqual({
      kind: "search",
      query: "中文 + & 100%",
      url: "https://www.bing.com/search?q=%E4%B8%AD%E6%96%87%20%2B%20%26%20100%25",
    });
  });

  it("errors on invalid explicit addresses without sending a search", () => {
    const cases: [string, string][] = [
      ["", "empty"],
      ["   ", "empty"],
      ["javascript:alert(1)", "unsupported-scheme"],
      ["data:text/html,<b>x</b>", "unsupported-scheme"],
      ["file:///etc/passwd", "unsupported-scheme"],
      ["blob:https://example.org/id", "unsupported-scheme"],
      ["tauri://localhost/index.html", "unsupported-scheme"],
      ["foo://example.org", "unsupported-scheme"],
      ["https://user:pass@example.org/", "credentials"],
      ["example.org/path\nnext", "control"],
      ["/etc/passwd", "file-path"],
      ["./relative.html", "file-path"],
      ["../parent", "file-path"],
      ["C:\\Windows\\system32", "file-path"],
      ["\\\\server\\share", "file-path"],
      ["http://tauri.localhost/", "reserved-address"],
      ["https://ipc.localhost/", "reserved-address"],
      ["http://localhost:1980/", "reserved-address"],
      ["http://work.localhost:1980/", "reserved-address"],
      ["http://[::ffff:127.0.0.1]:1980/", "reserved-address"],
      ["http://[::ffff:169.254.169.254]/", "reserved-address"],
      ["http://0.0.0.0/", "reserved-address"],
      ["https://169.254.169.254/latest/meta-data/", "reserved-address"],
    ];
    for (const [input, reason] of cases) {
      expect(classifyAddressInput(input, DEFAULT_SEARCH_TEMPLATE), JSON.stringify(input)).toEqual({ kind: "error", reason });
    }
  });

  it("reserves configured QA/dev ports without blocking ordinary localhost sites", () => {
    setReservedLocalPorts([45999]);
    try {
      expect(classifyAddressInput("http://127.0.0.1:45999/")).toEqual({ kind: "error", reason: "reserved-address" });
      expect(classifyAddressInput("http://127.0.0.1:45998/")).toEqual({ kind: "navigate", url: "http://127.0.0.1:45998/" });
    } finally {
      setReservedLocalPorts([]);
    }
  });
});

describe("URL and search validation", () => {
  it("validates web URLs and rejects credentials, non-HTTP schemes and app origins", () => {
    expect(validateWebUrl("https://example.org/").ok).toBe(true);
    expect(validateWebUrl("http://localhost:4321/").ok).toBe(true);
    for (const bad of [
      "javascript:alert(1)", "data:text/html,hi", "file:///tmp/a.html",
      "blob:https://example.org/x", "tauri://localhost", "https://u:p@example.org/",
      "not a url", "http://",
    ]) {
      expect(validateWebUrl(bad).ok, bad).toBe(false);
    }
  });

  it("validates search templates as HTTPS with a single {query} query value", () => {
    expect(knownSearchEngine(DEFAULT_SEARCH_TEMPLATE)).toBe("bing");
    expect(knownSearchEngine(GOOGLE_SEARCH_TEMPLATE)).toBe("google");
    expect(knownSearchEngine(DUCKDUCKGO_SEARCH_TEMPLATE)).toBe("duckduckgo");
    expect(knownSearchEngine("https://search.example.org/?q={query}")).toBe("custom");
    expect(validateSearchTemplate("https://search.example.org/find?q={query}&lang=zh").ok).toBe(true);
    for (const bad of [
      "http://www.bing.com/search?q={query}",
      "https://example.org/search?q={query}&q2={query}",
      "https://example.org/search?q={query}{query}",
      "https://example.org/search?q={query}#frag",
      "https://user:pass@example.org/?q={query}",
      "https://example.org/search?q={query",
      "https://example.org/search?q=hello",
      "https://example.org/{query}",
      "https://taomni.localhost/?q={query}",
    ]) {
      expect(validateSearchTemplate(bad).ok, bad).toBe(false);
    }
  });

  it("encodes the query exactly once", () => {
    const built = buildSearchUrl("https://search.example.org/find?q={query}&lang=zh", "a b&c%");
    expect(built.ok).toBe(true);
    if (built.ok) {
      expect(built.url.href).toBe("https://search.example.org/find?q=a%20b%26c%25&lang=zh");
    }
    expect(encodeQueryValue("a b&c%!'()*")).toBe("a%20b%26c%25%21%27%28%29%2A");
  });

  it("normalizes bookmark keys without fragments or default ports", () => {
    expect(normalizeUrlKey("HTTPS://Example.ORG:443/a?b=1#frag")).toBe("https://example.org/a?b=1");
    expect(normalizeUrlKey("http://example.org:80/")).toBe("http://example.org/");
    expect(normalizeUrlKey("javascript:alert(1)")).toBeNull();
  });

  it("sanitizes download filenames", () => {
    expect(sanitizeDownloadFilename("../../etc/passwd")).toBe("passwd");
    expect(sanitizeDownloadFilename("C:\\temp\\report.pdf")).toBe("report.pdf");
    expect(sanitizeDownloadFilename("CON.txt")).toBe("_CON.txt");
    expect(sanitizeDownloadFilename("bad:name?.txt")).toBe("badname.txt");
    expect(sanitizeDownloadFilename("..")).toBe("download");
    expect(sanitizeDownloadFilename("   ")).toBe("download");
    expect(sanitizeDownloadFilename("a".repeat(400)).length).toBeLessThanOrEqual(160);
  });
});
